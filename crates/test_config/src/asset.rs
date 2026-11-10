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

use std::any::TypeId;
use std::collections::HashSet;
use std::io;
use std::sync::Arc;

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetId, AssetPath, AsyncReadExt, LoadContext};
use bevy::ecs::bundle::BundleScratch;
use bevy::log::{error, info};
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::scene::{
    ResolveContext, ResolveSceneError, ResolvedScene, ResolvedSceneRoot, Scene, SceneDependencies,
    ScenePatch,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;

// ---------------------------------------------------------------------------
// 领域
// ---------------------------------------------------------------------------

/// 领域 = 一组 `*.{type}.scn.json` 文件 + 一个 loader。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum AssetType {
    Unit,
    Item,
}

impl AssetType {
    /// `include.type` 的合法取值。
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        match text {
            "unit" => Ok(Self::Unit),
            "item" => Ok(Self::Item),
            other => Err(format!("未知领域 `{other}`，可用：unit / item")),
        }
    }

    pub(crate) const fn dir(self) -> &'static str {
        match self {
            Self::Unit => "units",
            Self::Item => "items",
        }
    }

    pub(crate) const fn suffix(self) -> &'static str {
        match self {
            Self::Unit => "unit.scn.json",
            Self::Item => "item.scn.json",
        }
    }

    /// 场景资产路径：`{dir}/{id}.{suffix}`。
    pub(crate) fn path(self, id: &str) -> String {
        format!("{}/{}.{}", self.dir(), id, self.suffix())
    }

    /// 展示信息路径：同一个文件上的标记子资产。
    pub(crate) fn meta_path(self, id: &str) -> AssetPath<'static> {
        AssetPath::from(self.path(id)).with_label(META_LABEL)
    }

    /// 从资产路径反推 `(领域, id)` —— 路径本身就是身份。
    pub(crate) fn parse_path(path: &AssetPath<'_>) -> Option<(Self, String)> {
        let text = path.path().to_str()?;
        [Self::Unit, Self::Item].into_iter().find_map(|ty| {
            let rest = text.strip_prefix(&format!("{}/", ty.dir()))?;
            let id = rest.strip_suffix(&format!(".{}", ty.suffix()))?;
            Some((ty, id.to_string()))
        })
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
        Ok(AssetType::parse(&self.kind)?.path(&self.id))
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
pub(crate) trait SceneDomain: Sized + Scene + DeserializeOwned {
    const TYPE: AssetType;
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
        C::TYPE.dir(),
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

/// 生成实体时挂上它：这个实体要展开的根场景。
///
/// include 图存在 `ScenePatch::dependencies` 里，所以不需要额外的清单资产。
#[derive(Component, Debug, Clone)]
pub(crate) struct SceneLayers(pub(crate) Handle<ScenePatch>);

/// 已经处理完的标记（避免每帧重复计算）。
#[derive(Component)]
pub(crate) struct SceneLayersApplied;

/// 按"依赖在前、自己最后"的顺序把场景叠到同一个实体上。
///
/// 每个场景是独立的一次 `apply`（内部 `entity.insert(bundle)`），
/// 所以同名组件是**覆盖**而非重复 panic——这正是"后声明赢"的语义。
pub(crate) fn apply_scene_layers(
    mut commands: Commands,
    patches: Res<Assets<ScenePatch>>,
    pending: Query<(Entity, &SceneLayers), Without<SceneLayersApplied>>,
) {
    for (entity, layers) in &pending {
        let mut order = Vec::new();
        let mut visiting = HashSet::new();
        let mut done = HashSet::new();
        match resolve_order(&patches, &layers.0, &mut visiting, &mut done, &mut order) {
            Ok(()) => {}
            Err(OrderError::NotReady) => continue,
            Err(OrderError::Cycle(chain)) => {
                error!("include 成环：{chain}");
                commands.entity(entity).insert(SceneLayersApplied);
                continue;
            }
        }
        if !order.iter().all(|handle| {
            patches
                .get(handle)
                .is_some_and(|patch| patch.resolved.is_some())
        }) {
            continue;
        }

        commands.entity(entity).insert(SceneLayersApplied);
        commands.queue(move |world: &mut World| {
            let resolved: Vec<Arc<ResolvedSceneRoot>> = {
                let patches = world.resource::<Assets<ScenePatch>>();
                order
                    .iter()
                    .filter_map(|handle| {
                        patches.get(handle).and_then(|patch| patch.resolved.clone())
                    })
                    .collect()
            };
            let Ok(mut entity) = world.get_entity_mut(entity) else {
                return;
            };
            let mut scratch = BundleScratch::default();
            for (index, scene) in resolved.iter().enumerate() {
                if let Err(error) = scene.apply(&mut entity, &mut scratch) {
                    error!("第 {index} 层场景应用失败：{error}");
                    return;
                }
            }
        });
    }
}

enum OrderError {
    NotReady,
    Cycle(String),
}

/// 深度优先后序：先排被 include 的场景，再排自己。
///
/// include 图来自 [`ScenePatch::dependencies`]——只取 `ScenePatch` 类型的依赖，
/// 这样领域组件自己登记的句柄（效果、天赋等）不会被误当成场景。
///
/// `done` 保证**同一个片段只应用一次**——菱形引用（A、B 都 include C）不会重复
/// 生成 C 里的相关实体。
fn resolve_order(
    patches: &Assets<ScenePatch>,
    handle: &Handle<ScenePatch>,
    visiting: &mut HashSet<AssetId<ScenePatch>>,
    done: &mut HashSet<AssetId<ScenePatch>>,
    order: &mut Vec<Handle<ScenePatch>>,
) -> Result<(), OrderError> {
    let id = handle.id();
    if done.contains(&id) {
        return Ok(());
    }
    if !visiting.insert(id) {
        return Err(OrderError::Cycle(format!("{:?}", handle.path())));
    }
    let Some(patch) = patches.get(handle) else {
        visiting.remove(&id);
        return Err(OrderError::NotReady);
    };
    for dependency in &patch.dependencies {
        if dependency.type_id() != TypeId::of::<ScenePatch>() {
            continue;
        }
        let child: Handle<ScenePatch> = dependency.clone().typed_unchecked::<ScenePatch>();
        resolve_order(patches, &child, visiting, done, order)?;
    }
    visiting.remove(&id);
    done.insert(id);
    order.push(handle.clone());
    Ok(())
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
            "units/base_unit.unit.scn.json"
        );
    }

    #[test]
    fn cross_domain_include_is_allowed() {
        // 跨领域是允许的：目标同样是 `ScenePatch`，由它自己的 loader 解释。
        let spec = IncludeSpec {
            kind: "item".into(),
            id: "sword".into(),
        };
        assert_eq!(
            spec.path().expect("跨领域合法"),
            "items/sword.item.scn.json"
        );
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
        assert_eq!(
            AssetType::parse_path(&AssetPath::from("nope/hero.unit.scn.json")),
            None
        );
    }
}
