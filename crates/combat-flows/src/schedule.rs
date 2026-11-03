//! 固定顺序的调度：属性 → 到期收集 → 动作 → 投射物 → 状态 tick → 到期 → 清理 → 死亡 → 暂停。
//!
//! 这个顺序本身就是“完整战斗流程”的骨架。`prototype` 只提供零件，
//! 顺序必须由规则层决定；`collect_due` 与消费 `Due` 的系统之间**没有强制顺序**，
//! 一旦排错，同一帧内会漏结算或重复结算。

use bevy_ecs::prelude::*;
use bevy_ecs::schedule::{IntoScheduleConfigs, Schedule, SystemSet};
use prototype::action::{Due, SimFlow, collect_due, pause_when_slot_empty};
use prototype::derived::{Computed, NoParams};
use prototype::prelude::{Fixed, Random, Time, Virtual, expire_deadlines, fixed_clock};
use prototype::resolve::BaseStat;
use prototype::resource::Pool;

use crate::actor::{
    Accuracy, Armor, Constitution, Cunning, Dexterity, Evasion, Health, Magic, Mana, MindPower,
    MindSave, PhysicalPower, PhysicalSave, SpellPower, SpellSave, Stamina, Strength, Willpower,
    death_check, sync_combat_stats,
};
use crate::effects::{cleanup_expired_effects, tick_effects};
use crate::projectile::move_projectiles;
use crate::talent::resolve_actions;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CombatSet {
    Recompute,
    CollectDue,
    Actions,
    Projectiles,
    Effects,
    Expire,
    Cleanup,
    Death,
    Pause,
}

impl CombatSet {
    pub const ORDER: [CombatSet; 9] = [
        CombatSet::Recompute,
        CombatSet::CollectDue,
        CombatSet::Actions,
        CombatSet::Projectiles,
        CombatSet::Effects,
        CombatSet::Expire,
        CombatSet::Cleanup,
        CombatSet::Death,
        CombatSet::Pause,
    ];
}

/// 创建世界并放入全部基础资源。
pub fn build_world(seed: u64) -> World {
    let mut world = World::new();
    world.insert_resource(fixed_clock());
    world.insert_resource(Time::<Virtual>::default());
    world.insert_resource(Random::from_seed(seed));
    world.insert_resource(Due::default());
    world.insert_resource(SimFlow::default());
    world.insert_resource(NoParams);
    world
}

/// 组装固定步长的战斗调度。
pub fn build_schedule() -> Schedule {
    let mut schedule = Schedule::default();

    schedule.configure_sets(
        (
            CombatSet::Recompute,
            CombatSet::CollectDue,
            CombatSet::Actions,
            CombatSet::Projectiles,
            CombatSet::Effects,
            CombatSet::Expire,
            CombatSet::Cleanup,
            CombatSet::Death,
            CombatSet::Pause,
        )
            .chain(),
    );

    schedule.add_systems(
        (
            Strength::recompute,
            Dexterity::recompute,
            Constitution::recompute,
            Magic::recompute,
            Willpower::recompute,
            Cunning::recompute,
            Health::recompute,
            Stamina::recompute,
            Mana::recompute,
            Accuracy::recompute,
            Evasion::recompute,
            Armor::recompute,
            PhysicalPower::recompute,
            SpellPower::recompute,
            MindPower::recompute,
            PhysicalSave::recompute,
            SpellSave::recompute,
            MindSave::recompute,
            sync_combat_stats,
        )
            .chain()
            .in_set(CombatSet::Recompute),
    );

    schedule.add_systems(collect_due.in_set(CombatSet::CollectDue));
    schedule.add_systems(resolve_actions.in_set(CombatSet::Actions));
    schedule.add_systems(move_projectiles.in_set(CombatSet::Projectiles));
    schedule.add_systems(tick_effects.in_set(CombatSet::Effects));
    schedule.add_systems(expire_deadlines.in_set(CombatSet::Expire));
    schedule.add_systems(cleanup_expired_effects.in_set(CombatSet::Cleanup));
    schedule.add_systems(death_check.in_set(CombatSet::Death));
    schedule.add_systems(pause_when_slot_empty.in_set(CombatSet::Pause));

    schedule
}

/// 推进一步固定步长并跑一次调度。
///
/// `Time<Virtual>` 暂停时直接返回——模拟“暂停即状态”，而不是“暂停即排期”。
pub fn tick(world: &mut World, schedule: &mut Schedule) {
    if world.resource::<Time<Virtual>>().is_paused() {
        return;
    }
    let step = world.resource::<Time<Fixed>>().timestep();
    world.resource_mut::<Time<Fixed>>().advance_by(step);
    schedule.run(world);
}

/// 推进 `n` 步；遇到暂停就停。
pub fn tick_n(world: &mut World, schedule: &mut Schedule, n: usize) {
    for _ in 0..n {
        if world.resource::<Time<Virtual>>().is_paused() {
            break;
        }
        tick(world, schedule);
    }
}

/// 推进到绝对模拟时刻（遇到暂停就停）。
pub fn tick_until(world: &mut World, schedule: &mut Schedule, target: core::time::Duration) {
    while world.resource::<Time<Fixed>>().elapsed() < target {
        if world.resource::<Time<Virtual>>().is_paused() {
            break;
        }
        tick(world, schedule);
    }
}
