//! 配置化内容层的共享工具：JSON 读取、场景组件合并。
//!
//! 每个领域的 loader 只做三件事：**读 JSON → 私有 enum / 领域资产 → 交给 Bevy**。
//! 这个模块只提供和领域无关的机械帮助，不定义任何领域类型。

use std::collections::HashSet;
use std::io::{self, Error};
use std::sync::Arc;

use bevy::asset::io::Reader;
use bevy::asset::meta::Settings;
use bevy::asset::{
    Asset, AssetId, AssetLoader, AssetPath, Assets, AsyncReadExt, Handle, LoadContext,
};
use bevy::ecs::bundle::{Bundle, BundleScratch};
use bevy::ecs::component::Component;
use bevy::ecs::error::Result as BevyResult;
use bevy::ecs::resource::Resource;
use bevy::ecs::template::{Template, TemplateContext};
use bevy::reflect::TypePath;
use bevy::scene::{
    EmptySceneEffect, ResolveContext, ResolveSceneError, ResolvedScene, ResolvedSceneRoot, Scene,
    SceneDependencies, ScenePatch,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// id → 资产路径（全局唯一约定：文件名 = {id}.{domain}.scn.json）
//
// 跨领域引用只写 id；这里集中做「id + 领域 → 资产根相对路径」的机械映射。
// 这不是跨领域 match：只是字符串约定，各领域 loader 仍各自解析自己的数据。
// ---------------------------------------------------------------------------

pub trait SceneSpec: Send + Sync + TypePath {
    type Meta: Sync + Send + TypePath + for<'a> Deserialize<'a>;
    type Settings: Settings + Default + Serialize + for<'a> Deserialize<'a>;
    type Unit: DeserializeOwned + Scene;
    const NAME: &'static str;
    const SUFFIX: &'static str;
}

pub struct Units<U: Scene>(Vec<U>);

// ==========================================
// 5. 为 Vec<U: Scene> 实现 Scene (将列表合并为单实体)
// ==========================================
impl<U> Scene for Units<U>
where
    U: Scene,
{
    fn resolve(
        self,
        context: &mut ResolveContext<'_>,
        scene: &mut ResolvedScene,
    ) -> Result<(), ResolveSceneError> {
        // 遍历列表，将所有组件都融入同一个 ResolvedScene
        for comp in self.0 {
            comp.resolve(context, scene)?;
        }
        Ok(())
    }

    fn register_dependencies(&self, deps: &mut SceneDependencies) {
        for comp in &self.0 {
            comp.register_dependencies(deps);
        }
    }
}

#[derive(Default, TypePath)]
pub struct SceneLoader<T>(std::marker::PhantomData<T>);

/// 尚未接入：等 `test_config` 把"信封 + include"验证完再迁进 content。
#[expect(dead_code, reason = "设计验证中，字段暂由 ScenePatch 直接使用")]
#[derive(Asset, TypePath)]
pub struct SceneAsset<T>
where
    T: Sync + Send + TypePath,
{
    meta: T,
    patch: ScenePatch,
}

#[derive(Deserialize)]
pub struct SceneAssetJson<T>
where
    T: SceneSpec,
{
    marker: std::marker::PhantomData<T>,
    meta: T::Meta,
    scenes: Vec<T::Unit>,
}

impl<T> AssetLoader for SceneLoader<T>
where
    T: SceneSpec,
{
    type Asset = SceneAsset<T::Meta>;

    type Settings = T::Settings;

    // todo
    type Error = Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut content = String::new();
        reader.read_to_string(&mut content).await?;

        // todo unwrap
        let SceneAssetJson { meta, scenes, .. }: SceneAssetJson<T> =
            serde_json::from_str(&content).unwrap();

        // 直接将 Vec<T::Unit> 作为 Scene 传给 ScenePatch
        let patch = ScenePatch::load_with(load_context, Units(scenes));

        Ok(SceneAsset { meta, patch })
    }

    fn extensions(&self) -> &[&str] {
        &[T::SUFFIX]
    }
}

/// 尚未接入的场景索引（设计验证中保留）。
#[expect(dead_code, reason = "设计验证中：等 include 方案定稿后接进来")]
#[derive(Resource)]
struct SceneAssetResoure<T: SceneSpec> {
    marker: std::marker::PhantomData<T>,
    scene_map: std::collections::HashMap<&'static str, (T::Meta, Handle<ScenePatch>)>,
}

// fn load_assets<T: SceneSpec>(mut commands: Commands, asset_server: Res<AssetServer>) {
//     info!("🚀 发起资产加载");
//     let handle = asset_server.load("hero.scn.json");
//     commands.insert_resource(HeroSceneAsset(handle));
// }

macro_rules! asset_path_helper {
    ($(#[$meta:meta])* $name:ident, $dir:literal, $suffix:literal) => {
        $(#[$meta])*
        pub fn $name(id: &str) -> AssetPath<'static> {
            AssetPath::from(format!(concat!($dir, "/{}.", $suffix), id))
        }
    };
}

asset_path_helper!(
    /// `talents/{id}.talent.scn.json`
    talent_path,
    "talents",
    "talent.scn.json"
);
asset_path_helper!(
    /// `effects/{id}.effect.scn.json`
    effect_path,
    "effects",
    "effect.scn.json"
);
asset_path_helper!(
    /// `damage_types/{id}.damage.scn.json`
    damage_path,
    "damage_types",
    "damage.scn.json"
);
asset_path_helper!(
    /// `objects/{id}.object.scn.json`
    object_path,
    "objects",
    "object.scn.json"
);
asset_path_helper!(
    /// `ai/{id}.ai.scn.json`
    ai_path,
    "ai",
    "ai.scn.json"
);
asset_path_helper!(
    /// `npcs/{id}.npc.scn.json`
    npc_path,
    "npcs",
    "npc.scn.json"
);
asset_path_helper!(
    /// `voxel/{id}.voxel.scn.json`
    voxel_path,
    "voxel",
    "voxel.scn.json"
);
asset_path_helper!(
    /// `variants/{id}.variant.scn.json`
    variant_path,
    "variants",
    "variant.scn.json"
);
asset_path_helper!(
    /// `crafting/recipes/{id}.recipe.scn.json`
    recipe_path,
    "crafting/recipes",
    "recipe.scn.json"
);
asset_path_helper!(
    /// `crafting/workbenches/{id}.workbench.scn.json`
    workbench_path,
    "crafting/workbenches",
    "workbench.scn.json"
);

/// 从资产 reader 读 JSON 并反序列化；错误统一成 `std::io::Error`（`AssetLoader::Error` 用）。
pub async fn read_json<T: DeserializeOwned>(reader: &mut dyn Reader) -> io::Result<T> {
    let mut content = String::new();
    reader.read_to_string(&mut content).await?;
    serde_json::from_str(&content).map_err(|error| Error::new(io::ErrorKind::InvalidData, error))
}

/// 把 serde_json 错误转成 loader 的 `io::Error`（同步解析用）。
pub fn invalid_data(error: serde_json::Error) -> Error {
    Error::new(io::ErrorKind::InvalidData, error)
}

/// 秒 → 秒。资产层保留 f32 秒；这里留一个显式边界方便以后换 `Duration`。
pub const fn seconds(value: f32) -> f32 {
    value
}

// ---------------------------------------------------------------------------
// 直接插入组件值（绕过 `bsn!` 的 Template 泛型地狱）
//
// `bsn! { value }` 要求 `T: Template`，而含 `Handle<T>` 字段的组件是 `!Unpin`，
// 拿不到 blanket `FromTemplate`。但 `ResolvedScene::insert_template` 只要求
// `Template<Output: Component>`；这里用一个单组件模板包一层即可。
// ---------------------------------------------------------------------------

/// 把任意 `Component` 值包成 `Template`（输出就是这个组件本身）。
pub struct ComponentValue<C>(pub C);

impl<C: Component + Clone> Template for ComponentValue<C> {
    type Output = C;

    fn build_template(&self, _context: &mut TemplateContext) -> BevyResult<Self::Output> {
        Ok(self.0.clone())
    }

    fn clone_template(&self) -> Self {
        Self(self.0.clone())
    }
}

/// 把一个已经构造好的组件值直接插进场景（用于含 `Handle` 字段、`!Unpin` 的组件）。
pub fn insert_component<C: Component + Clone>(scene: &mut ResolvedScene, value: C) {
    scene.insert_template(ComponentValue(value));
}

/// 单组件场景：把 `value` 插进当前实体（loader 给 NPC 补基础设施组件用）。
pub struct ComponentScene<C: Component + Clone>(pub C);

impl<C: Component + Clone> Scene for ComponentScene<C> {
    fn resolve(
        self,
        _context: &mut ResolveContext<'_>,
        scene: &mut ResolvedScene,
    ) -> Result<(), ResolveSceneError> {
        insert_component(scene, self.0);
        Ok(())
    }
}

/// 构造一个「只插一个组件值」的 `Scene`。
pub fn component_scene<C: Component + Clone>(value: C) -> ComponentScene<C> {
    ComponentScene(value)
}

// ---------------------------------------------------------------------------
// 插入整个 Bundle（属性派生链需要一次挂多个组件）
//
// `BaseStat::bundle` / `Computed::bundle` 返回的是多个组件（marker + Raw + Final），
// 它们不是单个 `Component`，`bsn!` 与 `insert_component` 都塞不进去。
// `ResolvedScene::push_bundle_template` 正好要求 `Template<Output: Bundle>`。
// ---------------------------------------------------------------------------

/// 把一个 `Bundle` 值包成 `Template`（输出就是这个 bundle）。
pub struct BundleValue<B: Bundle + Clone>(pub B);

impl<B: Bundle + Clone> Template for BundleValue<B> {
    type Output = B;

    fn build_template(&self, _context: &mut TemplateContext) -> BevyResult<Self::Output> {
        Ok(self.0.clone())
    }

    fn clone_template(&self) -> Self {
        Self(self.0.clone())
    }
}

/// 单 bundle 场景：把一组组件挂到当前实体。
pub struct BundleScene<B: Bundle + Clone>(pub B);

impl<B: Bundle + Clone> Scene for BundleScene<B> {
    fn resolve(
        self,
        _context: &mut ResolveContext<'_>,
        scene: &mut ResolvedScene,
    ) -> Result<(), ResolveSceneError> {
        scene.push_bundle_template(BundleValue(self.0));
        Ok(())
    }
}

/// 构造一个「挂一个 bundle」的 `Scene`。
pub fn bundle_scene<B: Bundle + Clone>(bundle: B) -> BundleScene<B> {
    BundleScene(bundle)
}

// ---------------------------------------------------------------------------
// 配置信封：`{ meta, scenes }`
//
// `scenes` 里每条要么是一个「单键对象」（`{ "damage": {..} }`），要么是
// `{"include": {"type": "talent", "id": "fragments/fire_damage"}}`。
// include 在**类型化之前**展开，随后按 key 合并成一个对象——后出现的覆盖先出现的。
// 这与实体场景的组合是同一套语义（声明顺序 = 覆盖顺序），只是产物是数据而不是组件。
// ---------------------------------------------------------------------------

/// include 的最大嵌套深度。
pub const MAX_INCLUDE_DEPTH: usize = 16;

/// 一个配置文件的内容。
#[derive(Clone, Debug, Default, Deserialize)]
pub struct SceneFile {
    /// 领域自定义的元信息（id / name / …）；不参与合并。
    #[serde(default)]
    pub meta: serde_json::Value,
    pub scenes: Vec<serde_json::Value>,
}

/// `{ "include": { "type": "talent", "id": "fragments/fire_damage" } }`
#[derive(Debug, Deserialize)]
struct IncludeSpec {
    #[serde(rename = "type")]
    kind: String,
    id: String,
}

/// 读 `{ meta, scenes }`，展开 include 并把所有条目合并成**一个对象**。
///
/// 返回 `(meta, merged)`；`dir`/`suffix` 是领域的路径约定（如 `talents` +
/// `talent.scn.json`），include 只能指向同领域文件。
pub async fn compose_scene_file(
    load_context: &mut LoadContext<'_>,
    dir: &str,
    suffix: &str,
    reader: &mut dyn Reader,
) -> io::Result<(serde_json::Value, serde_json::Value)> {
    let kind = suffix.trim_end_matches(".scn.json");
    let mut content = String::new();
    reader.read_to_string(&mut content).await?;
    let file: SceneFile = serde_json::from_str(&content).map_err(invalid_data)?;

    let mut merged = serde_json::Map::new();
    let mut stack = Vec::new();
    expand_into(
        load_context,
        dir,
        suffix,
        kind,
        &file.scenes,
        &mut merged,
        &mut stack,
    )
    .await?;
    Ok((file.meta, serde_json::Value::Object(merged)))
}

/// 递归合并 JSON 对象：`into` 覆盖 `from` 的字段，嵌套对象继续递归。
fn merge_value(into: &mut serde_json::Value, from: &serde_json::Value) {
    if let (Some(into), Some(from)) = (into.as_object_mut(), from.as_object()) {
        for (key, value) in from {
            match into.get_mut(key) {
                Some(existing) if existing.is_object() && value.is_object() => {
                    merge_value(existing, value);
                }
                _ => {
                    into.insert(key.clone(), value.clone());
                }
            }
        }
    }
}

async fn expand_into(
    load_context: &mut LoadContext<'_>,
    dir: &str,
    suffix: &str,
    kind: &str,
    scenes: &[serde_json::Value],
    merged: &mut serde_json::Map<String, serde_json::Value>,
    stack: &mut Vec<String>,
) -> io::Result<()> {
    for entry in scenes {
        if let Some(include) = entry.get("include") {
            let spec: IncludeSpec =
                serde_json::from_value(include.clone()).map_err(invalid_data)?;
            if spec.kind != kind {
                return Err(Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{kind} 领域不能 include {} 领域的 `{}`", spec.kind, spec.id),
                ));
            }
            if stack.iter().any(|id| id == &spec.id) {
                let mut chain = stack.clone();
                chain.push(spec.id.clone());
                return Err(Error::new(
                    io::ErrorKind::InvalidData,
                    format!("include 成环：{}", chain.join(" → ")),
                ));
            }
            if stack.len() >= MAX_INCLUDE_DEPTH {
                return Err(Error::new(
                    io::ErrorKind::InvalidData,
                    format!("include 深度超过 {MAX_INCLUDE_DEPTH}（在 `{}`）", spec.id),
                ));
            }
            let path = format!("{dir}/{}.{suffix}", spec.id);
            let bytes = load_context
                .read_asset_bytes(path.clone())
                .await
                .map_err(|error| Error::other(format!("读取 {path} 失败：{error}")))?;
            let child: SceneFile = serde_json::from_slice(&bytes)
                .map_err(|error| Error::other(format!("解析 {path} 失败：{error}")))?;
            stack.push(spec.id);
            Box::pin(expand_into(
                load_context,
                dir,
                suffix,
                kind,
                &child.scenes,
                merged,
                stack,
            ))
            .await?;
            stack.pop();
        } else {
            let object = entry.as_object().ok_or_else(|| {
                Error::new(
                    io::ErrorKind::InvalidData,
                    format!("scenes 的条目必须是对象：{entry}"),
                )
            })?;
            for (key, value) in object {
                // 后出现的覆盖先出现；对象**递归合并**，因此片段可以只覆盖组里的某几个字段。
                match merged.get_mut(key) {
                    Some(existing) if existing.is_object() && value.is_object() => {
                        merge_value(existing, value);
                    }
                    _ => {
                        merged.insert(key.clone(), value.clone());
                    }
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 实体场景：include 在 apply 时把父场景打到同一个实体上
//
// 为什么走 apply 而不是 `include_cached`：Bevy 的 cached scene 每个
// `ResolvedScene` 只能挂一个，且同类型组件会触发
// `Bundle has duplicate components` panic（写时复制只对
// `get_or_insert_erased_template` 注册的模板生效，`bsn!` 用的是普通模板）。
//
// 这里改成"父场景先落地、自己的组件最后写入"：
// 场景自身的组件走 `BundleWriter`，在 `apply_with` 末尾才 write，
// 所以同名组件天然由自己覆盖父。
// ---------------------------------------------------------------------------

/// 已经应用过的场景：同一实体上，菱形引用不会重复应用。
#[derive(Component, Default)]
pub struct AppliedScenes(HashSet<AssetId<ScenePatch>>);

/// 把一组场景在 apply 时**立即**打到当前实体上的模板（不产出组件）。
struct IncludeScenes {
    handles: Vec<Handle<ScenePatch>>,
}

impl Template for IncludeScenes {
    type Output = EmptySceneEffect;

    fn build_template(&self, context: &mut TemplateContext) -> BevyResult<Self::Output> {
        let resolved: Vec<(AssetId<ScenePatch>, Arc<ResolvedSceneRoot>)> = {
            let patches = context.resource::<Assets<ScenePatch>>();
            self.handles
                .iter()
                .filter_map(|handle| {
                    patches
                        .get(handle)
                        .and_then(|patch| patch.resolved.clone())
                        .map(|resolved| (handle.id(), resolved))
                })
                .collect()
        };

        let mut scratch = BundleScratch::default();
        for (id, scene) in resolved {
            if context
                .entity
                .get::<AppliedScenes>()
                .is_some_and(|applied| applied.0.contains(&id))
            {
                continue;
            }
            scene.apply(context.entity, &mut scratch)?;
            match context.entity.get_mut::<AppliedScenes>() {
                Some(mut applied) => {
                    applied.0.insert(id);
                }
                None => {
                    context.entity.insert(AppliedScenes(HashSet::from([id])));
                }
            }
        }
        Ok(EmptySceneEffect)
    }

    fn clone_template(&self) -> Self {
        Self {
            handles: self.handles.clone(),
        }
    }
}

/// 把 include 的场景与自己的指令合成一个实体场景。
pub struct MergeIntoEntity<C> {
    /// 被 include 的场景（必须在自有指令之前）。
    pub includes: Vec<AssetPath<'static>>,
    /// 本文件自己的指令。
    pub units: Vec<C>,
}

impl<C: Scene> Scene for MergeIntoEntity<C> {
    fn resolve(
        self,
        context: &mut ResolveContext<'_>,
        scene: &mut ResolvedScene,
    ) -> Result<(), ResolveSceneError> {
        if !self.includes.is_empty() {
            scene.push_template(IncludeScenes {
                handles: self
                    .includes
                    .iter()
                    .filter_map(|path| context.assets.get_handle::<ScenePatch>(path))
                    .collect(),
            });
        }
        for unit in self.units {
            unit.resolve(context, scene)?;
        }
        Ok(())
    }

    fn register_dependencies(&self, dependencies: &mut SceneDependencies) {
        for path in &self.includes {
            dependencies.register::<ScenePatch>(path.clone());
        }
        for unit in &self.units {
            unit.register_dependencies(dependencies);
        }
    }
}

/// 把 `scenes` 拆成「include 路径」与「自有指令」。
///
/// **include 必须写在所有自有指令之前**：父场景先落地、自己的组件最后覆盖，
/// 所以顺序反了语义就会错——这里在加载期直接拒绝。
pub fn split_includes(
    file: &SceneFile,
    dir: &str,
    suffix: &str,
) -> io::Result<(Vec<AssetPath<'static>>, Vec<serde_json::Value>)> {
    let kind = suffix.trim_end_matches(".scn.json");
    let mut includes = Vec::new();
    let mut units = Vec::new();
    for entry in &file.scenes {
        if let Some(include) = entry.get("include") {
            let spec: IncludeSpec =
                serde_json::from_value(include.clone()).map_err(invalid_data)?;
            if spec.kind != kind {
                return Err(Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{kind} 领域不能 include {} 领域的 `{}`", spec.kind, spec.id),
                ));
            }
            if !units.is_empty() {
                return Err(Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "include 必须写在自有指令之前（`{}` 出现在指令之后）",
                        spec.id
                    ),
                ));
            }
            includes.push(AssetPath::from(format!("{dir}/{}.{suffix}", spec.id)));
        } else {
            units.push(entry.clone());
        }
    }
    Ok((includes, units))
}
