//! 配置化内容层的共享工具：JSON 读取、场景组件合并。
//!
//! 每个领域的 loader 只做三件事：**读 JSON → 私有 enum / 领域资产 → 交给 Bevy**。
//! 这个模块只提供和领域无关的机械帮助，不定义任何领域类型。

use std::io::{self, Error};

use bevy::asset::io::Reader;
use bevy::asset::meta::Settings;
use bevy::asset::{Asset, AssetLoader, AssetPath, AsyncReadExt, Handle, LoadContext};
use bevy::ecs::bundle::Bundle;
use bevy::ecs::component::Component;
use bevy::ecs::error::Result as BevyResult;
use bevy::ecs::resource::Resource;
use bevy::ecs::template::{Template, TemplateContext};
use bevy::reflect::TypePath;
use bevy::scene::{
    ResolveContext, ResolveSceneError, ResolvedScene, Scene, SceneDependencies, ScenePatch,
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

/// 一个场景配置文件里的组件指令列表，全部合并到**同一个实体**。
///
/// 这是 `crates/test_config` 里 `UnitComps` 的泛化：`C` 是各领域自己的私有 enum，
/// 只有 `C` 的 `Scene` 实现知道指令怎么变成组件。
pub struct SceneComponents<C>(pub Vec<C>);

impl<C: Scene> Scene for SceneComponents<C> {
    fn resolve(
        self,
        context: &mut ResolveContext<'_>,
        scene: &mut ResolvedScene,
    ) -> Result<(), ResolveSceneError> {
        for component in self.0 {
            component.resolve(context, scene)?;
        }
        Ok(())
    }

    fn register_dependencies(&self, dependencies: &mut SceneDependencies) {
        for component in &self.0 {
            component.register_dependencies(dependencies);
        }
    }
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
