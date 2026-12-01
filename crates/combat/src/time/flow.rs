//! 到期表与决策槽：把"时间在走"与"该暂停"用数据推导出来。
//!
//! ## 没有事件队列，也没有"暂停时间点"
//!
//! 暂停不是排出来的，而是由状态推导：玩家身上有一个 [`DecisionSlot`]，
//! 装"当前正在执行的 action 实体"。**槽位为空 = 需要玩家决策 → 暂停**；
//! 填上 action → 继续推进。
//!
//! ```text
//! 槽位 = Some(action)   → 时间推进（action 在跑，Deadline 到点结算）
//! 槽位 = None           → Time<Virtual>::pause()，等玩家选 action
//! ```
//!
//! ## 到期表
//!
//! [`Due`] 是**每步重建**的临时表（不是持久队列）：[`collect_due`] 扫一遍带
//! [`Deadline`](super::Deadline) 的实体，把本步到期的按 `(时刻, entity)` 排好序，
//! 消费系统只读这张表。消费端不需要维护队列，也不会有"collector 先跑"的隐性依赖。

use core::time::Duration;

use bevy_ecs::prelude::*;
use bevy_ecs::resource::Resource;
use bevy_time::{Fixed, Time, Virtual};

use super::Deadline;

/// 决策槽：装"当前正在执行的 action 实体"。
///
/// 挂在玩家实体上（通常一个世界只有一个）。空 = 需要玩家决策。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecisionSlot(pub Option<Entity>);

impl DecisionSlot {
    /// 空槽（需要决策）。
    pub const fn empty() -> Self {
        Self(None)
    }

    /// 槽位正被某个 action 占用。
    pub const fn busy(action: Entity) -> Self {
        Self(Some(action))
    }

    /// 是否空槽。
    pub fn is_empty(self) -> bool {
        self.0.is_none()
    }

    /// 槽位里的 action。
    pub fn action(self) -> Option<Entity> {
        self.0
    }
}

/// 一步内到期的 deadline（**每步重建**的临时表，不是持久队列）。
#[derive(Resource, Debug, Default)]
pub struct Due {
    /// 按 `(时间, entity)` 排序，保证同刻顺序确定。
    pub deadlines: Vec<(Duration, Entity)>,
}

impl Due {
    /// 本步没有到期。
    pub fn is_empty(&self) -> bool {
        self.deadlines.is_empty()
    }
}

/// 模拟推进状态。
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SimFlow {
    /// 正在推进。
    #[default]
    Advancing,
    /// 已暂停，等决策。
    Awaiting,
}

impl SimFlow {
    /// 是否正在推进。
    pub fn is_advancing(self) -> bool {
        matches!(self, Self::Advancing)
    }
}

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
            due.deadlines.push((deadline.at, entity));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> World {
        let mut world = World::new();
        world.insert_resource(crate::time::fixed_clock());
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

        let later = world.spawn(Deadline::at(Duration::from_millis(100))).id();
        let sooner = world.spawn(Deadline::at(Duration::from_millis(20))).id();
        let far = world.spawn(Deadline::at(Duration::from_secs(10))).id();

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

        let entity = world.spawn(Deadline::at(Duration::from_millis(10))).id();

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
        world
            .get_mut::<DecisionSlot>(slot)
            .expect("槽位实体刚 spawn")
            .0 = None;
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
            .expect("刚 spawn 了一个决策槽");
        let action = world.spawn(Deadline::at(Duration::from_secs(1))).id();
        world
            .get_mut::<DecisionSlot>(slot)
            .expect("槽位实体刚查到")
            .0 = Some(action);
        resume_world(&mut world);

        step(&mut world, &mut schedule);
        assert!(!world.resource::<Time<Virtual>>().is_paused());
        assert!(world.resource::<SimFlow>().is_advancing());
    }
}
