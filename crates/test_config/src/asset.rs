//! 配置信封与跨文件组合。
//!
//! 所有领域共用同一份文件形状：
//!
//! ```json
//! {
//!   "meta": { "id": "hero", "name": "英雄" },
//!   "scenes": [
//!     { "include": { "type": "unit", "id": "six_attributes" } },
//!     { "include": { "type": "unit", "id": "beast_race" } },
//!     { "health": { "max": 200.0 } }
//!   ]
//! }
//! ```
//!
//! - `meta` 只放**展示信息**，不进入实体（作为标记子资产发布）；
//! - `scenes` 的每一项要么是一条 `SceneComponent` 指令，要么是一条 `include`；
//! - `include` **不读文件字节**：它只是 `dependencies.register::<ScenePatch>(path)`，
//!   成为普通资产依赖，句柄共享、热重载天然生效；
//! - 组合发生在**生成时**：实体挂上 [`SceneLayers`]，由 [`apply_scene_layers`]
//!   按"依赖在前、自己最后"的顺序把每个场景 `apply` 到同一实体上——
//!   同名组件是覆盖，所以**后声明的赢**。

use std::collections::HashSet;
use std::io;
use std::marker::PhantomData;
use std::sync::Arc;

use bevy::asset::AssetLoader;
use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetId, AssetPath, AsyncReadExt, LoadContext};
use bevy::ecs::bundle::BundleScratch;
use bevy::ecs::error::BevyError;
use bevy::ecs::template::{Template, TemplateContext};
use bevy::log::info;
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::scene::{
    EmptySceneEffect, ResolveContext, ResolveSceneError, ResolvedScene, ResolvedSceneRoot, Scene,
    SceneDependencies, ScenePatch,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;

// ---------------------------------------------------------------------------
// 领域
// ---------------------------------------------------------------------------

/// 领域表：**加一个领域只改这里一行**。
///
/// 类型名同时是目录名和后缀：`unit` → `unit/{id}.unit.scn.json`。
macro_rules! domains {
    ($($variant:ident => $name:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub(crate) enum AssetType {
            $($variant),*
        }

        impl AssetType {
            /// 磁盘上的类型标记（= 目录名 = 后缀前缀）。
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $name),*
                }
            }

            /// loader 的扩展名：`unit.scn.json`。
            pub const fn suffix(self) -> &'static str {
                match self {
                    $(Self::$variant => ::core::concat!($name, ".scn.json")),*
                }
            }
        }
    };
}

domains! {
    Unit => "unit",
    Item => "item",
}

impl AssetType {
    /// `unit/hero.unit.scn.json`
    pub fn path(self, id: &str) -> String {
        format!("{self}/{id}.{}", self.suffix())
    }

    /// 展示信息的路径：同一个文件上的标记子资产。
    pub fn meta_path(self, id: &str) -> AssetPath<'static> {
        AssetPath::from(self.path(id)).with_label(META_LABEL)
    }

    /// `unit/hero.unit.scn.json` → `(Unit, "hero")`。
    ///
    /// 只解析文件名里的类型标记，不枚举变体——加领域不需要改这里。
    pub fn parse_path(path: &AssetPath<'_>) -> Option<(Self, String)> {
        let file = path.path().file_name()?.to_str()?;
        let rest = file.strip_suffix(".scn.json")?;
        let (id, kind) = rest.rsplit_once('.')?;
        let kind: Self = serde_json::from_value(kind.into()).ok()?;
        Some((kind, id.to_string()))
    }
}

impl std::fmt::Display for AssetType {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

// ---------------------------------------------------------------------------
// 信封
// ---------------------------------------------------------------------------

/// 资产级展示信息，**不会**变成实体上的组件。
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub(crate) struct Meta {
    #[serde(default)]
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) name: String,
}

/// `{ "include": { "type": "unit", "id": "base_unit" } }`
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct IncludeSpec {
    #[serde(rename = "type")]
    pub(crate) kind: String,
    pub(crate) id: String,
}

impl IncludeSpec {
    pub(crate) fn path(&self) -> Result<String, String> {
        let ty: AssetType = serde_json::from_value(serde_json::Value::String(self.kind.clone()))
            .map_err(|_| format!("未知领域 `{}`", self.kind))?;
        Ok(ty.path(&self.id))
    }
}

/// 一个 `.scn.json` 的原始内容。
#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct SceneFile {
    #[serde(default)]
    pub(crate) meta: Meta,
    pub(crate) scenes: Vec<serde_json::Value>,
}

// ---------------------------------------------------------------------------
// 资产
// ---------------------------------------------------------------------------

/// 展示信息：`.scn.json` 上的标记子资产（label = `meta`）。
#[derive(Asset, TypePath, Debug, Clone)]
pub(crate) struct SceneMeta {
    pub(crate) id: String,
    pub(crate) name: String,
}

pub(crate) const META_LABEL: &str = "meta";

/// 一个领域的指令类型。
///
/// 领域只需要声明 `TYPE`；扩展名由它推导（[`AssetType::suffix`] 是 `const fn`）。
pub(crate) trait SceneDomain: Sized + Scene + DeserializeOwned + TypePath {
    const TYPE: AssetType;
    const EXTENSIONS: &'static [&'static str] = &[Self::TYPE.suffix()];
}

/// 通用 loader：一个领域声明 `SceneDomain` 即可，不再手写 `AssetLoader`。
#[derive(TypePath)]
pub(crate) struct SceneLoader<C: SceneDomain>(PhantomData<C>);

impl<C: SceneDomain> Default for SceneLoader<C> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<C: SceneDomain> AssetLoader for SceneLoader<C> {
    type Asset = ScenePatch;
    type Settings = ();
    type Error = io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        load_domain::<C>(load_context, reader).await
    }

    fn extensions(&self) -> &[&str] {
        C::EXTENSIONS
    }
}

/// 把本文件的指令合并到同一个实体，并把被 include 的场景登记成依赖。
///
/// 依赖登记有两个作用：
/// 1. 资产系统保证它们先加载、先解析；
/// 2. 它们会出现在 `ScenePatch::dependencies` 里——生成时据此还原 include 图，
///    所以**不需要额外的清单资产**。
pub(crate) struct MergeIntoEntity<C> {
    pub(crate) includes: Vec<AssetPath<'static>>,
    pub(crate) units: Vec<C>,
}

impl<C: Scene> Scene for MergeIntoEntity<C> {
    fn resolve(
        self,
        context: &mut ResolveContext<'_>,
        scene: &mut ResolvedScene,
    ) -> Result<(), ResolveSceneError> {
        // 先挂"应用父场景"的模板：它在 apply 时立即执行，
        // 而自己的组件走 BundleWriter 最后才写入，所以自己覆盖父。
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

/// 通用加载流程：信封 → 拆出 include 与自有指令 → 发布子资产。
pub(crate) async fn load_domain<C: SceneDomain>(
    load_context: &mut LoadContext<'_>,
    reader: &mut dyn Reader,
) -> io::Result<ScenePatch> {
    let mut content = String::new();
    reader.read_to_string(&mut content).await?;
    let raw: SceneFile = serde_json::from_str(&content).map_err(invalid_data)?;

    let mut includes = Vec::new();
    let mut units = Vec::new();
    for entry in &raw.scenes {
        if let Some(value) = entry.get("include") {
            let spec: IncludeSpec = serde_json::from_value(value.clone())
                .map_err(|error| invalid_message(format!("include 格式错误：{error}")))?;
            let path = spec.path().map_err(invalid_message)?;
            includes.push(AssetPath::from(path));
        } else {
            let unit: C = serde_json::from_value(entry.clone()).map_err(invalid_data)?;
            units.push(unit);
        }
    }

    load_context.add_labeled_asset(
        META_LABEL.to_string(),
        SceneMeta {
            id: raw.meta.id.clone(),
            name: raw.meta.name.clone(),
        },
    );

    info!(
        "{} · {}：{} 个 include，{} 条自有指令",
        C::TYPE,
        raw.meta.id,
        includes.len(),
        units.len(),
    );

    Ok(ScenePatch::load_with(
        load_context,
        MergeIntoEntity { includes, units },
    ))
}

fn invalid_data(error: serde_json::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

fn invalid_message(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

// ---------------------------------------------------------------------------
// 生成时组合
// ---------------------------------------------------------------------------

/// 已经应用过的场景（同一个实体上，菱形引用不会重复应用）。
#[derive(Component, Default)]
struct AppliedScenes(HashSet<AssetId<ScenePatch>>);

/// 把一组场景在 apply 时**立即**打到当前实体上的模板。
///
/// 它不产出组件（`EmptySceneEffect`），副作用就是"先应用父场景"。
/// 关键在顺序：场景自身的组件走 `BundleWriter`，在 `apply_with` 的最后才写入，
/// 所以**父场景先落地、自己的组件后写入并覆盖**——正是我们要的语义。
struct IncludeScenes {
    handles: Vec<Handle<ScenePatch>>,
}

impl Template for IncludeScenes {
    type Output = EmptySceneEffect;

    fn build_template(&self, context: &mut TemplateContext) -> Result<Self::Output, BevyError> {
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

// ---------------------------------------------------------------------------
// 测试：信封与 include 解析
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(value: serde_json::Value) -> SceneFile {
        serde_json::from_value(value).expect("信封应可解析")
    }

    #[test]
    fn include_and_directives_share_the_scenes_list() {
        let file = parse(json!({
            "meta": { "id": "hero", "name": "英雄" },
            "scenes": [
                { "include": { "type": "unit", "id": "mage" } },
                { "health": { "max": 200.0 } }
            ]
        }));
        assert_eq!(file.meta.id, "hero");
        assert!(file.scenes[0].get("include").is_some(), "第一条是 include");
        assert!(file.scenes[1].get("health").is_some(), "第二条是指令");
    }

    #[test]
    fn include_resolves_to_the_asset_path() {
        let spec = IncludeSpec {
            kind: "unit".into(),
            id: "base_unit".into(),
        };
        assert_eq!(
            spec.path().expect("合法领域"),
            "unit/base_unit.unit.scn.json"
        );
    }

    #[test]
    fn cross_domain_include_is_allowed() {
        // 跨领域是允许的：目标同样是 `ScenePatch`，由它自己的 loader 解释。
        let spec = IncludeSpec {
            kind: "item".into(),
            id: "sword".into(),
        };
        assert_eq!(spec.path().expect("跨领域合法"), "item/sword.item.scn.json");
    }

    #[test]
    fn unknown_domain_is_rejected() {
        let spec = IncludeSpec {
            kind: "monster".into(),
            id: "wolf".into(),
        };
        let error = spec.path().expect_err("未知领域应被拒绝");
        assert!(error.contains("未知领域"), "实际：{error}");
    }

    #[test]
    fn path_round_trips_through_asset_type() {
        for (ty, id) in [(AssetType::Unit, "hero"), (AssetType::Item, "sword")] {
            let path = AssetPath::from(ty.path(id));
            assert_eq!(AssetType::parse_path(&path), Some((ty, id.to_string())));
        }
        // 身份只看文件名里的类型标记，目录不参与（目录由 `path()` 生成，习惯上一致）。
        assert_eq!(
            AssetType::parse_path(&AssetPath::from("nope/hero.unit.scn.json")),
            Some((AssetType::Unit, "hero".to_string()))
        );
        assert_eq!(
            AssetType::parse_path(&AssetPath::from("unit/hero.json")),
            None
        );
    }
}
