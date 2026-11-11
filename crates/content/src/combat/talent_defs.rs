//! 天赋定义实体注册表：`Handle<ScenePatch>` → 共享定义实体。
//!
//! 数据型资产（`TalentAsset`）改成实体后，天赋参数挂在**一个共享实体**上，
//! 施法者只持句柄。生产路径：
//!
//! ```text
//! AssetEvent<ScenePatch>::LoadedWithDependencies（路径以 talents/ 开头）
//!   → spawn(ScenePatchInstance(handle)) → ScenePlugin 应用 resolved 场景
//!   → Talents::get(handle) 读到参数组件
//! ```
//!
//! 两个必须处理的现实：
//! 1. 定义实体是**异步就绪**的：注册表先有映射、组件后到位。`Talents::get` 通过
//!    `TalentParts` 的必填 `TalentId` 过滤掉"还没 apply 完"的实体，读取方看到 `None`
//!    就跳过本次施法（不能 panic）。
//! 2. `AssetEvent<ScenePatch>` 混着 NPC 场景，必须按 `talents/` 路径过滤，
//!    且排除 `talents/fragments/*` 片段，否则会给每个 NPC/片段建一份天赋定义实体。

use std::collections::HashMap;
use std::path::Path;

use bevy::asset::uuid::Uuid;
use bevy::asset::{AssetEvent, AssetId, AssetServer, Handle};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::scene::{ScenePatch, ScenePatchInstance};

use crate::loaders::talent_loader::{TalentId, TalentParts, TalentPartsItem};

/// 天赋定义实体注册表（`Handle<ScenePatch>` → 实体）。
#[derive(Resource, Default)]
pub struct TalentDefs {
    map: HashMap<AssetId<ScenePatch>, Entity>,
}

impl TalentDefs {
    /// 句柄对应的定义实体（可能尚未 apply 完组件，读取方仍应走 [`Talents`]）。
    pub fn entity(&self, handle: &Handle<ScenePatch>) -> Option<Entity> {
        self.map.get(&handle.id()).copied()
    }

    /// 已登记的天赋数量（测试/诊断用）。
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// 天赋读取视图：句柄 → 定义实体的参数组件。
///
/// 系统里把 `assets: Res<Assets<TalentAsset>>` 换成 `talents: Talents`，
/// `assets.get(&h)` 换成 `talents.get(&h)` 即可。定义实体未就绪时返回 `None`。
#[derive(SystemParam)]
pub struct Talents<'w, 's> {
    defs: Res<'w, TalentDefs>,
    parts: Query<'w, 's, TalentParts>,
}

impl Talents<'_, '_> {
    /// 读取一次天赋参数快照；定义实体不存在/组件未 apply 完时返回 `None`。
    pub fn get(&self, handle: &Handle<ScenePatch>) -> Option<TalentPartsItem<'_, '_>> {
        let entity = *self.defs.map.get(&handle.id())?;
        // 没有 `TalentId` 时查询不匹配：正是"组件还没 apply"的窗口期。
        self.parts.get(entity).ok()
    }
}

/// 跟踪天赋 `ScenePatch` 加载：给每个顶层天赋生成一个共享定义实体。
///
/// 只认 `talents/` 顶层（NPC 也用 `ScenePatch`，片段则不是完整定义，不能一视同仁）。
pub fn track_talent_defs(
    mut commands: Commands,
    mut events: MessageReader<AssetEvent<ScenePatch>>,
    assets: Res<AssetServer>,
    mut defs: ResMut<TalentDefs>,
) {
    for event in events.read() {
        match *event {
            AssetEvent::LoadedWithDependencies { id } => {
                let Some(path) = assets.get_path(id) else {
                    continue;
                };
                // 只认 `talents/` 顶层（NPC 也用 `ScenePatch`，不能一视同仁）；
                // `talents/fragments/*` 是 include 片段，不是完整天赋，注册了也没有施法者能引用。
                if path.path().parent() != Some(Path::new("talents")) {
                    continue;
                }
                // 重新加载会再次发同一个事件：已有定义实体就复用。
                if defs.map.contains_key(&id) {
                    continue;
                }
                let Some(handle) = assets.get_id_handle::<ScenePatch>(id) else {
                    continue;
                };
                let entity = commands.spawn(ScenePatchInstance(handle)).id();
                defs.map.insert(id, entity);
            }
            AssetEvent::Removed { id } => {
                if let Some(entity) = defs.map.remove(&id) {
                    commands.entity(entity).try_despawn();
                }
            }
            _ => {}
        }
    }
}

/// 在裸 `World` 里直接生成天赋定义实体（测试 / 无头工具用，绕过资产系统）。
///
/// `id` 同时决定合成句柄的 UUID，因此同一 id 重复生成会覆盖注册表映射。
/// 需要追加可选组件（如 `TalentProjectile` / `TalentReact`）时用
/// [`spawn_talent_entity`] 拿回实体再 `insert`。
pub fn spawn_talent<B: Bundle>(
    world: &mut World,
    id: impl Into<String>,
    bundle: B,
) -> Handle<ScenePatch> {
    spawn_talent_entity(world, id, bundle).0
}

/// 同 [`spawn_talent`]，但同时返回定义实体（便于继续插入可选组件）。
pub fn spawn_talent_entity<B: Bundle>(
    world: &mut World,
    id: impl Into<String>,
    bundle: B,
) -> (Handle<ScenePatch>, Entity) {
    if !world.contains_resource::<TalentDefs>() {
        world.init_resource::<TalentDefs>();
    }
    let id = id.into();
    let handle = synthetic_handle(&id);
    let entity = world.spawn((TalentId(id), bundle)).id();
    world
        .resource_mut::<TalentDefs>()
        .map
        .insert(handle.id(), entity);
    (handle, entity)
}

/// 由 id 派生稳定 UUID 句柄（不依赖 `Assets<ScenePatch>`；测试可重复构造同一句柄）。
fn synthetic_handle(id: &str) -> Handle<ScenePatch> {
    // FNV-1a：短字符串足够，且不同测试进程间稳定。
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in id.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let uuid = Uuid::from_u128(u128::from(hash) | (u128::from(id.len() as u64) << 64));
    Handle::Uuid(uuid, std::marker::PhantomData)
}
