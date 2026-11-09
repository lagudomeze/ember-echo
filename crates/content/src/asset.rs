//! 配置化内容层的共享工具：JSON 读取、场景组件合并。
//!
//! 每个领域的 loader 只做三件事：**读 JSON → 私有 enum / 领域资产 → 交给 Bevy**。
//! 这个模块只提供和领域无关的机械帮助，不定义任何领域类型。

use std::io;

use bevy::asset::io::Reader;
use bevy::asset::{AssetPath, AsyncReadExt};
use bevy::ecs::bundle::Bundle;
use bevy::ecs::component::Component;
use bevy::ecs::error::Result as BevyResult;
use bevy::ecs::template::{Template, TemplateContext};
use bevy::scene::{ResolveContext, ResolveSceneError, ResolvedScene, Scene, SceneDependencies};
use serde::de::DeserializeOwned;

// ---------------------------------------------------------------------------
// id → 资产路径（全局唯一约定：文件名 = {id}.{domain}.scn.json）
//
// 跨领域引用只写 id；这里集中做「id + 领域 → 资产根相对路径」的机械映射。
// 这不是跨领域 match：只是字符串约定，各领域 loader 仍各自解析自己的数据。
// ---------------------------------------------------------------------------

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
    serde_json::from_str(&content)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// 把 serde_json 错误转成 loader 的 `io::Error`（同步解析用）。
pub fn invalid_data(error: serde_json::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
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
