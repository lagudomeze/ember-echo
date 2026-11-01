//! # game —— 规则层
//!
//! 目前只有两件事：
//!
//! 1. **具体规则**（[`rules`]）：语义类型（命中/闪避/强度/豁免）、规则常量、
//!    每种效果的基准时长；
//! 2. **系统顺序**（[`SimSet`]）：十一个系统集按固定顺序串联，
//!    在 `FixedUpdate` 里**每一步跑一遍**。
//!
//! 机制（值、随机、时间、对抗公式、缓存）全部在 `prototype`。

pub mod rules;

use bevy_ecs::prelude::World;
use bevy_ecs::schedule::{IntoScheduleConfigs, Schedule, SystemSet};
use prototype::prelude::{
    Due, Random, SimFlow, Time, Virtual, collect_due, expire_deadlines, fixed_clock,
    pause_when_slot_empty,
};

/// 十一个固定顺序的系统集。
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimSet {
    Recompute,
    Input,
    Actions,
    Resolve,
    Lifetime,
    Environment,
    Projectile,
    Ai,
    Reaction,
    Death,
    Freeze,
}

impl SimSet {
    /// 按执行顺序排列的全部系统集。
    pub const ORDER: [SimSet; 11] = [
        SimSet::Recompute,
        SimSet::Input,
        SimSet::Actions,
        SimSet::Resolve,
        SimSet::Lifetime,
        SimSet::Environment,
        SimSet::Projectile,
        SimSet::Ai,
        SimSet::Reaction,
        SimSet::Death,
        SimSet::Freeze,
    ];
}

/// 创建一个空了的世界，并放入全部基础资源。
pub fn build_world(seed: u64) -> World {
    let mut world = World::new();
    world.insert_resource(fixed_clock());
    world.insert_resource(Time::<Virtual>::default());
    world.insert_resource(Random::from_seed(seed));
    world.insert_resource(Due::default());
    world.insert_resource(SimFlow::default());
    world
}

/// 组装逻辑调度（在 `FixedUpdate` 里每步执行）。
///
/// 目前只挂载 `prototype` 提供的通用系统，其余系统集留给后续按规则填充。
pub fn build_schedule() -> Schedule {
    let mut schedule = Schedule::default();

    schedule.configure_sets(
        (
            SimSet::Recompute,
            SimSet::Input,
            SimSet::Actions,
            SimSet::Resolve,
            SimSet::Lifetime,
            SimSet::Environment,
            SimSet::Projectile,
            SimSet::Ai,
            SimSet::Reaction,
            SimSet::Death,
            SimSet::Freeze,
        )
            .chain(),
    );

    schedule.add_systems(collect_due.in_set(SimSet::Actions));
    schedule.add_systems(expire_deadlines.in_set(SimSet::Lifetime));
    schedule.add_systems(pause_when_slot_empty.in_set(SimSet::Freeze));

    schedule
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::time::Duration;
    use bevy_ecs::prelude::Mut;
    use prototype::prelude::{Expired, ExpiresAt, Fixed, Time};

    /// 推进一步固定步长，然后跑一次调度。
    fn step(world: &mut World, schedule: &mut Schedule) {
        let step = world.resource::<Time<Fixed>>().timestep();
        world.resource_mut::<Time<Fixed>>().advance_by(step);
        schedule.run(world);
    }

    #[test]
    fn deadlines_expire_in_fixed_steps() {
        let mut world = build_world(3);

        let long = world
            .spawn(ExpiresAt::after(Duration::ZERO, Duration::from_secs(5)))
            .id();
        let short = world
            .spawn(ExpiresAt::after(Duration::ZERO, Duration::from_millis(20)))
            .id();

        let mut schedule = build_schedule();

        step(&mut world, &mut schedule); // 16.6ms
        assert!(world.get::<Expired>(short).is_none(), "16.6ms 还没到期");

        step(&mut world, &mut schedule); // 33.3ms
        assert!(world.get::<ExpiresAt>(short).is_none());
        assert!(world.get::<Expired>(short).is_some());
        assert!(world.get::<ExpiresAt>(long).is_some());
    }

    #[test]
    fn empty_slot_pauses_until_resume() {
        use prototype::prelude::{Deadline, DecisionSlot, Due, SimFlow, resume};

        let mut world = build_world(1);
        let player = world.spawn(DecisionSlot::empty()).id();
        let mut schedule = build_schedule();

        step(&mut world, &mut schedule); // 槽位空 → 暂停

        assert!(world.resource::<Time<Virtual>>().is_paused());
        assert_eq!(*world.resource::<SimFlow>(), SimFlow::Awaiting);

        // 玩家选了 action：填槽位 + resume
        let action = world
            .spawn(Deadline::after(Duration::ZERO, Duration::from_millis(10)))
            .id();
        world.get_mut::<DecisionSlot>(player).unwrap().0 = Some(action);
        world.resource_scope(|world, mut flow: Mut<SimFlow>| {
            let mut virtual_time = world.resource_mut::<Time<Virtual>>();
            resume(&mut flow, &mut virtual_time);
        });

        // 下一步继续推进，deadline 到期被收集
        step(&mut world, &mut schedule);
        assert!(!world.resource::<Time<Virtual>>().is_paused());

        let due = world.resource::<Due>();
        assert_eq!(due.deadlines.len(), 1);
        assert_eq!(due.deadlines[0].1, action);
    }

    #[test]
    fn world_has_base_resources() {
        let world = build_world(7);
        assert!(world.contains_resource::<Time<Fixed>>());
        assert!(world.contains_resource::<Random>());
    }
}





