//! 天赋实例：**每个角色学会的每条天赋都是一个独立实体**。
//!
//! ```text
//! 角色实体：TalentLoadout([句柄])   ← 只描述"学会了哪些"（配置输入）
//!          TalentList([实例])       ← 关系目标（运行时，由 Bevy 自动维护）
//! 实例实体：TalentOf(角色) + ScenePatchInstance(句柄)
//!          + TalentLevel / CooldownRemaining / ReactReady / TalentSource
//! ```
//!
//! 参数组件（`TalentId` / `TalentDamage` / …）由 `ScenePatchInstance` 异步 apply，
//! 因此**所有读取点都必须容忍组件缺失**：实例先存在，参数后到位。
//!
//! 冷却、等级、反应解锁是每角色独立的运行时状态；共享定义实体会让所有角色
//! 共用同一份等级/冷却，所以这里改成"句柄 → 每角色一份实例"。

use bevy::asset::{AssetId, Handle};
use bevy::prelude::*;
use bevy::scene::{ScenePatch, ScenePatchInstance};
use prototype::relationship::restore_empty;

use crate::loaders::talent_loader::{TalentId, TalentLevelsComp, TalentReact};

// ---------------------------------------------------------------------------
// 关系：实例 ←→ 角色
// ---------------------------------------------------------------------------

/// 天赋实例指向它的拥有者。
#[derive(Component, Debug, Clone, Copy)]
#[relationship(relationship_target = TalentList)]
pub struct TalentOf(pub Entity);

/// 角色身上的天赋实例列表（关系目标）。
#[derive(Component, Default, Debug, Clone)]
#[relationship_target(relationship = TalentOf)]
#[component(on_remove = restore_empty::<TalentList>)]
pub struct TalentList(Vec<Entity>);

impl TalentList {
    pub fn collection(&self) -> &[Entity] {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

// ---------------------------------------------------------------------------
// 输入：学会的句柄（不保存任何运行时状态）
// ---------------------------------------------------------------------------

/// 角色学会的天赋句柄列表。顺序即技能栏/输入槽位顺序。
///
/// 只存"输入"，配置参数与等级/冷却都在实例实体上；`sync_talents` 负责把
/// 这份列表增量地对账成 `TalentList`。
#[derive(Component, Debug, Clone, Default)]
pub struct TalentLoadout(pub Vec<Handle<ScenePatch>>);

impl TalentLoadout {
    pub fn new(handles: impl IntoIterator<Item = Handle<ScenePatch>>) -> Self {
        Self(handles.into_iter().collect())
    }

    pub fn all(&self) -> impl Iterator<Item = &Handle<ScenePatch>> {
        self.0.iter()
    }

    /// 学会一条技能（已会则不变），返回其索引。
    pub fn learn(&mut self, handle: Handle<ScenePatch>) -> usize {
        if let Some(index) = self
            .0
            .iter()
            .position(|existing| existing.id() == handle.id())
        {
            return index;
        }
        self.0.push(handle);
        self.0.len() - 1
    }
}

// ---------------------------------------------------------------------------
// 实例上的运行时组件
// ---------------------------------------------------------------------------

/// 技能等级（1..=max_level）。配置只给成长曲线，等级是存档数据。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct TalentLevel(pub u8);

impl Default for TalentLevel {
    fn default() -> Self {
        Self(1)
    }
}

/// 剩余冷却（秒）。
#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct CooldownRemaining(pub f32);

/// `TalentLevel >= TalentReact.unlock_level` 的缓存；由 [`sync_react_ready_system`] 维护。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReactReady(pub bool);

/// 实例对应的资产句柄。
///
/// 场景 apply 是异步的，`TalentId` 要到组件落地后才可读；增量同步与 UI 图标
/// 都需要**立刻**知道"这个实例是哪条天赋"，所以 spawn 时同步写一份句柄。
#[derive(Component, Debug, Clone)]
pub struct TalentSource(pub Handle<ScenePatch>);

// ---------------------------------------------------------------------------
// 同步
// ---------------------------------------------------------------------------

/// `TalentLoadout` 变化 → 增量对账 `TalentList`。
///
/// - 缺的实例 spawn（`ScenePatchInstance` 负责异步把参数组件补上）；
/// - 多余的实例 despawn；
/// - **保留的实例原样不动**：重建会丢等级/冷却/反应解锁。
pub fn sync_talents(
    mut commands: Commands,
    actors: Query<(Entity, &TalentLoadout, Option<&TalentList>), Changed<TalentLoadout>>,
    sources: Query<&TalentSource>,
) {
    for (actor, loadout, current) in &actors {
        // 现有实例先标记为"待淘汰"，命中 loadout 的再移出。
        let mut stale: Vec<Entity> = current
            .map(|list| list.collection().to_vec())
            .unwrap_or_default();

        let mut seen: Vec<AssetId<ScenePatch>> = Vec::new();
        for handle in &loadout.0 {
            let id = handle.id();
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            // 用 spawn 时同步写入的 `TalentSource` 比对，不依赖异步的 `TalentId`。
            if let Some(index) = stale
                .iter()
                .position(|&entity| sources.get(entity).is_ok_and(|source| source.0.id() == id))
            {
                stale.swap_remove(index);
                continue;
            }
            commands.spawn((
                ScenePatchInstance(handle.clone()),
                TalentSource(handle.clone()),
                TalentOf(actor),
                TalentLevel::default(),
                CooldownRemaining(0.0),
                ReactReady(false),
            ));
        }
        for entity in stale {
            commands.entity(entity).try_despawn();
        }
    }
}

/// 升级一条技能：只写实例的 `TalentLevel`，**不重载资产**。
#[derive(Message, Debug, Clone)]
pub struct TalentLevelUp {
    pub actor: Entity,
    /// 天赋实例实体。
    pub talent: Entity,
    /// 升几级（默认界面一次 1 级）。
    pub levels: u8,
}

/// 升级系统：等级夹到 `TalentLevelsComp::max_level`。
///
/// 参数组件可能还没 apply 完：没有 max_level 就跳过本次（保守，不把等级写坏）。
pub fn talent_level_up_system(
    mut upgrades: MessageReader<TalentLevelUp>,
    owners: Query<&TalentOf>,
    levels: Query<Option<&TalentLevelsComp>>,
    mut talent_levels: Query<&mut TalentLevel>,
) {
    for upgrade in upgrades.read() {
        let Ok(owner) = owners.get(upgrade.talent) else {
            continue;
        };
        if owner.0 != upgrade.actor {
            continue;
        }
        let Ok(Some(levels)) = levels.get(upgrade.talent) else {
            continue;
        };
        let Ok(mut level) = talent_levels.get_mut(upgrade.talent) else {
            continue;
        };
        let next = level
            .0
            .saturating_add(upgrade.levels)
            .min(levels.0.max_level);
        if level.0 != next {
            level.0 = next;
        }
    }
}

/// `sync_react_ready_system` 的变更过滤：等级或反应参数变化才重算。
type ReactInputChanged = Or<(
    Changed<TalentLevel>,
    Added<TalentReact>,
    Changed<TalentReact>,
)>;

/// 重算反应解锁缓存：`TalentLevel` 或 `TalentReact` 变化时才做，值没变不写。
///
/// 不在每次施法时判断等级：`react_system` 只读布尔。
pub fn sync_react_ready_system(
    mut instances: Query<(&TalentLevel, Option<&TalentReact>, &mut ReactReady), ReactInputChanged>,
) {
    for (level, react, mut ready) in &mut instances {
        let expected = react.is_some_and(|react| level.0 >= react.0.unlock_level);
        if ready.0 != expected {
            ready.0 = expected;
        }
    }
}

// ---------------------------------------------------------------------------
// 测试辅助
// ---------------------------------------------------------------------------

/// 由 id 派生稳定 UUID 句柄（不依赖 `Assets<ScenePatch>`；测试可重复构造同一句柄）。
pub fn synthetic_talent_handle(id: &str) -> Handle<ScenePatch> {
    // FNV-1a：短字符串足够，且不同测试进程间稳定。
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in id.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let uuid =
        bevy::asset::uuid::Uuid::from_u128(u128::from(hash) | (u128::from(id.len() as u64) << 64));
    Handle::Uuid(uuid, std::marker::PhantomData)
}

/// 在裸 `World` 里给角色挂一个天赋实例（测试 / 无头工具用，绕过资产系统）。
///
/// 参数组件由调用方通过 `bundle` 直接给；关系目标 `TalentList` 由 Bevy 自动维护，
/// 这里 `flush` 一次让后续断言能立刻读到。
pub fn spawn_talent_instance<B: Bundle>(
    world: &mut World,
    actor: Entity,
    id: impl Into<String>,
    bundle: B,
) -> Entity {
    let id = id.into();
    let handle = synthetic_talent_handle(&id);
    let entity = world
        .spawn((
            TalentId(id),
            TalentSource(handle),
            TalentOf(actor),
            TalentLevel::default(),
            CooldownRemaining(0.0),
            ReactReady(false),
            bundle,
        ))
        .id();
    world.flush();
    entity
}
