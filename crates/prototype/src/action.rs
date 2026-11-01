//! 时间点调度 + 决策槽。
//!
//! ## 没有事件队列，也没有"暂停时间点"
//!
//! 时间点直接挂在实体上（[`Deadline`]）；实体 despawn 时时间点自动消失。
//!
//! 暂停**不是排出来的**，而是由状态推导出来的：
//! 玩家身上有一个 [`DecisionSlot`]，装"当前正在执行的 action 实体"。
//! **槽位为空 = 需要玩家决策 → 暂停**；填上 action → 继续推进。
//!
//! ```text
//! 槽位 = Some(action)   → 时间推进（action 在跑，Deadline 到点结算）
//! 槽位 = None           → Time<Virtual>::pause()，等玩家选 action
//!
//! 玩家选 action：spawn(action + Deadline) + slot = Some(action) + resume()
//! action 结束：despawn(action) + slot = None → 下一步自动暂停
//! 被威胁打断：despawn(action) + slot = None → 下一步自动暂停
//! ```
//!
//! ## 由此得到
//!
//! - **"反射/反制"不是机制**：它只是暂停时一个合法性依赖当前世界的普通动作；
//! - **暂停只有一个触发条件**：槽位空了；
//! - **敌人威胁你** = 打断你的 action（清空槽位），下一步自然暂停；
//! - 没有 `DecisionPoint`、没有原因字段、没有排期。
//!
//! 代价：只要槽位为空，时间就不会流——"玩家空闲"和"暂停"是同一件事。
//! 想让时间在玩家空闲时继续走，就得给玩家一个"等待"之类的 action 占住槽位。

use core::time::Duration;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::prelude::{Query, Res, ResMut};
use bevy_ecs::resource::Resource;
use bevy_time::{Fixed, Time, Virtual};

// ---------------------------------------------------------------------------
// 时间点
// ---------------------------------------------------------------------------

/// 到点要做的事（绝对模拟时间）。
///
/// 处理完当前时间点后，游戏层把它改写成下一个时间点，或者直接 despawn。
/// 动作进行到哪一步由游戏层自己的组件记录，本模块不关心。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Deadline(pub Duration);

impl Deadline {
    pub const fn after(now: Duration, duration: Duration) -> Self {
        Self(now.saturating_add(duration))
    }

    pub fn is_due(self, now: Duration) -> bool {
        now >= self.0
    }
}

// ---------------------------------------------------------------------------
// 决策槽
// ---------------------------------------------------------------------------

/// 决策槽：装"当前正在执行的 action 实体"。
///
/// 挂在玩家实体上（通常一个世界只有一个）。空 = 需要玩家决策。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecisionSlot(pub Option<Entity>);

impl DecisionSlot {
    pub const fn empty() -> Self {
        Self(None)
    }

    pub const fn busy(action: Entity) -> Self {
        Self(Some(action))
    }

    pub fn is_empty(self) -> bool {
        self.0.is_none()
    }

    pub fn action(self) -> Option<Entity> {
        self.0
    }
}

// ---------------------------------------------------------------------------
// 每步到期表
// ---------------------------------------------------------------------------

/// 一步内到期的 deadline（**每步重建**的临时表，不是持久队列）。
#[derive(Resource, Debug, Default)]
pub struct Due {
    /// 按 `(时间, entity)` 排序，保证同刻顺序确定。
    pub deadlines: Vec<(Duration, Entity)>,
}

impl Due {
    pub fn is_empty(&self) -> bool {
        self.deadlines.is_empty()
    }
}

// ---------------------------------------------------------------------------
// 推进状态
// ---------------------------------------------------------------------------

/// 模拟推进状态。
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SimFlow {
    #[default]
    Advancing,
    Awaiting,
}

impl SimFlow {
    pub fn is_advancing(self) -> bool {
        matches!(self, Self::Advancing)
    }
}

// ---------------------------------------------------------------------------
// 系统
// ---------------------------------------------------------------------------

/// 收集本步到期的 deadline。只扫描、不处理。
pub fn collect_due(
    now: Res<Time<Fixed>>,
    deadlines: Query<(Entity, &Deadline)>,
    mut due: ResMut<Due>,
) {
    let now = now.elapsed();

    due.deadlines.clear();
    for (entity, deadline) in &deadlines {
        if deadline.is_due(now) {
            due.deadlines.push((deadline.0, entity));
        }
    }
    due.deadlines.sort_unstable();
}

/// 决策槽为空 → 暂停（`Time<Virtual>::pause()`，`FixedUpdate` 随之停）。
pub fn pause_when_slot_empty(
    mut flow: ResMut<SimFlow>,
    mut virtual_time: ResMut<Time<Virtual>>,
    slots: Query<&DecisionSlot>,
) {
    if !flow.is_advancing() {
        return;
    }

    if slots.iter().any(|slot| slot.is_empty()) {
        virtual_time.pause();
        *flow = SimFlow::Awaiting;
    }
}

/// 玩家做出选择（或 action 开始执行）后调用：恢复推进。
pub fn resume(flow: &mut SimFlow, virtual_time: &mut Time<Virtual>) {
    *flow = SimFlow::Advancing;
    virtual_time.unpause();
}

/// 给 `run_if` 用：只在推进状态跑游戏逻辑。
pub fn is_advancing(flow: Res<SimFlow>) -> bool {
    flow.is_advancing()
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::fixed_clock;
    use bevy_ecs::prelude::*;
    use bevy_ecs::schedule::Schedule;

    fn world() -> World {
        let mut world = World::new();
        world.insert_resource(fixed_clock());
        world.insert_resource(Time::<Virtual>::default());
        world.insert_resource(Due::default());
        world.insert_resource(SimFlow::default());
        world
    }

    fn schedule() -> Schedule {
        let mut schedule = Schedule::default();
        schedule.add_systems((collect_due, pause_when_slot_empty).chain());
        schedule
    }

    fn step(world: &mut World, schedule: &mut Schedule) {
        let step = world.resource::<Time<Fixed>>().timestep();
        world.resource_mut::<Time<Fixed>>().advance_by(step);
        schedule.run(world);
    }

    fn resume_world(world: &mut World) {
        world.resource_scope(|world, mut flow: Mut<SimFlow>| {
            let mut virtual_time = world.resource_mut::<Time<Virtual>>();
            resume(&mut flow, &mut virtual_time);
        });
    }

    #[test]
    fn collects_only_due_deadlines_in_order() {
        let mut world = world();
        // 槽位填着 action，避免暂停干扰
        let action = world.spawn_empty().id();
        world.spawn(DecisionSlot::busy(action));

        let later = world.spawn(Deadline(Duration::from_millis(100))).id();
        let sooner = world.spawn(Deadline(Duration::from_millis(20))).id();
        let far = world.spawn(Deadline(Duration::from_secs(10))).id();

        let mut schedule = schedule();

        step(&mut world, &mut schedule); // ≈16.67ms：都没到
        assert!(world.resource::<Due>().is_empty());

        step(&mut world, &mut schedule); // ≈33.3ms：20ms 的到期
        assert_eq!(
            world.resource::<Due>().deadlines,
            vec![(Duration::from_millis(20), sooner)]
        );

        for _ in 0..5 {
            step(&mut world, &mut schedule); // ≈116ms
        }
        let due = world.resource::<Due>();
        assert!(due.deadlines.iter().any(|(_, e)| *e == later));
        assert!(!due.deadlines.iter().any(|(_, e)| *e == far));
    }

    #[test]
    fn despawned_entity_disappears_without_cleanup() {
        let mut world = world();
        let action = world.spawn_empty().id();
        world.spawn(DecisionSlot::busy(action));

        let entity = world.spawn(Deadline(Duration::from_millis(10))).id();

        let mut schedule = schedule();
        step(&mut world, &mut schedule);
        assert_eq!(world.resource::<Due>().deadlines.len(), 1);

        world.despawn(entity);
        step(&mut world, &mut schedule);
        assert!(world.resource::<Due>().is_empty());
    }

    #[test]
    fn empty_slot_pauses_immediately() {
        let mut world = world();
        world.spawn(DecisionSlot::empty());

        let mut schedule = schedule();
        step(&mut world, &mut schedule);

        assert!(world.resource::<Time<Virtual>>().is_paused());
        assert_eq!(*world.resource::<SimFlow>(), SimFlow::Awaiting);
    }

    #[test]
    fn busy_slot_does_not_pause() {
        let mut world = world();
        let action = world.spawn_empty().id();
        let slot = world.spawn(DecisionSlot::busy(action)).id();

        let mut schedule = schedule();
        step(&mut world, &mut schedule);

        assert!(!world.resource::<Time<Virtual>>().is_paused());
        assert!(world.resource::<SimFlow>().is_advancing());

        // 选择新 action：清空槽位 → 下一步暂停
        world.despawn(action);
        world.get_mut::<DecisionSlot>(slot).unwrap().0 = None;
        step(&mut world, &mut schedule);
        assert!(world.resource::<Time<Virtual>>().is_paused());
    }

    #[test]
    fn resume_continues_after_filling_slot() {
        let mut world = world();
        world.spawn(DecisionSlot::empty());

        let mut schedule = schedule();
        step(&mut world, &mut schedule); // 暂停
        assert!(world.resource::<Time<Virtual>>().is_paused());

        // 玩家选了 action：槽位填上 + resume
        let slot = world
            .query_filtered::<Entity, With<DecisionSlot>>()
            .single(&world)
            .unwrap();
        let action = world.spawn(Deadline(Duration::from_secs(1))).id();
        world.get_mut::<DecisionSlot>(slot).unwrap().0 = Some(action);
        resume_world(&mut world);

        step(&mut world, &mut schedule);
        assert!(!world.resource::<Time<Virtual>>().is_paused());
        assert!(world.resource::<SimFlow>().is_advancing());
    }
}

