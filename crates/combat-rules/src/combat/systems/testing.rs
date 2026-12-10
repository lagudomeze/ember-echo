//! 裸 `World + Schedule` 测试脚手架：不依赖资产系统，直接驱动规则链。

use bevy::ecs::message::message_update_system;
use bevy::prelude::*;
use bevy::time::Fixed;
use combat::time::{Due, collect_due, expire_deadlines};
use combat::{ActionTriggered, finish_action_system};
use rng::Random;

use crate::combat::cast::{CastActivated, CastFinished, CastInterrupted, CastRequest, CastStarted};
use crate::combat::interrupt::{InterruptEvent, interrupt_system};
use crate::combat::lethal_save::LethalSaved;
use crate::combat::projectile::{ProjectileImpact, projectile_system};
use crate::combat::react::{CounterEvent, ReactChoice};
use crate::combat::talent_instance::{
    TalentLevelUp, sync_react_ready_system, sync_talents, talent_level_up_system,
};
use content_data::loaders::damage_loader::DamageTypeAsset;
use content_data::loaders::effect_loader::EffectAsset;
use content_data::loaders::variant_loader::VariantAsset;

use super::{
    ApplyEffect, ContentSet, DamageApplied, DamageEvent, apply_effects_system, cast_start_system,
    cast_tick_system, cleanup_expired_effects, cleanup_expired_react_windows,
    cooldown_start_system, cooldown_tick_system, damage_interrupt_system, damage_system,
    react_choice_system, react_system, resource_regen_system, talent_effect_system,
    tick_effects_system,
};

// ---------------------------------------------------------------------------
// 无头脚手架（测试用：裸 World + Schedule，不依赖资产系统）
// ---------------------------------------------------------------------------

/// 建一个只含内容层基础资源的世界（测试/回放用）。
pub fn build_world() -> World {
    let mut world = World::new();
    world.insert_resource(combat::time::fixed_clock());
    world.insert_resource(Time::<Virtual>::default());
    world.insert_resource(Random::from_seed(0xE6E0_0001));
    world.insert_resource(Due::default());
    world.init_resource::<Assets<EffectAsset>>();
    world.init_resource::<Assets<DamageTypeAsset>>();
    world.init_resource::<Assets<VariantAsset>>();
    world.init_resource::<Assets<content_data::loaders::surface_loader::SurfaceAsset>>();
    world.init_resource::<Assets<content_data::loaders::object_loader::ObjectAsset>>();
    // 属性/池重算需要的公式参数资源（没有配置资产时走默认值）。
    crate::attributes::init_assets(&mut world);
    world.init_resource::<Assets<combat::VitalsParams>>();

    bevy::ecs::message::MessageRegistry::register_message::<CastRequest>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<CastStarted>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<CastActivated>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<CastFinished>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<CastInterrupted>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<InterruptEvent>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<ReactChoice>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<CounterEvent>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<TalentLevelUp>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<DamageEvent>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<DamageApplied>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<ApplyEffect>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<ProjectileImpact>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<ActionTriggered>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<crate::skill::Effect>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<crate::skill::trigger::OnHit>(
        &mut world,
    );
    bevy::ecs::message::MessageRegistry::register_message::<crate::skill::trigger::OnMiss>(
        &mut world,
    );
    bevy::ecs::message::MessageRegistry::register_message::<crate::skill::trigger::OnKill>(
        &mut world,
    );
    bevy::ecs::message::MessageRegistry::register_message::<crate::skill::ProcessStarted>(
        &mut world,
    );
    bevy::ecs::message::MessageRegistry::register_message::<crate::skill::ProcessFinished>(
        &mut world,
    );
    bevy::ecs::message::MessageRegistry::register_message::<LethalSaved>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<crate::combat::plates::PlateBroken>(
        &mut world,
    );
    bevy::ecs::message::MessageRegistry::register_message::<crate::skill::DisplacementApplied>(
        &mut world,
    );
    bevy::ecs::message::MessageRegistry::register_message::<crate::combat::surface::SurfaceReacted>(
        &mut world,
    );
    world
}

/// 组装内容层调度。
pub fn build_schedule() -> Schedule {
    let mut schedule = Schedule::default();
    schedule.configure_sets(
        (
            ContentSet::Equipment,
            ContentSet::Recompute,
            ContentSet::Vitals,
            ContentSet::TalentRuntime,
            ContentSet::CastStart,
            // `collect_due` 放在 `CastStart` 之后：本步新建的 `Deadline::at(now)`
            // （零时长技能）能在同一步被收集，行为与"起手即结算"一致。
            ContentSet::Due,
            ContentSet::React,
            ContentSet::CastTick,
            ContentSet::TalentEffect,
            ContentSet::Projectile,
            ContentSet::Settle,
            ContentSet::Status,
            ContentSet::Damage,
            ContentSet::Trigger,
            ContentSet::ReactChoice,
            ContentSet::Interrupt,
            ContentSet::Cooldown,
            ContentSet::Messages,
        )
            .chain(),
    );

    schedule.add_systems(
        (crate::equipment::sync_equipment, sync_talents).in_set(ContentSet::Equipment),
    );
    schedule.add_systems(collect_due.in_set(ContentSet::Due));
    schedule.add_systems(crate::attributes::recompute_systems().in_set(ContentSet::Recompute));
    schedule.add_systems(crate::vitals::systems().in_set(ContentSet::Vitals));
    schedule.add_systems(
        (talent_level_up_system, sync_react_ready_system)
            .chain()
            .in_set(ContentSet::TalentRuntime),
    );
    schedule.add_systems(cast_start_system.in_set(ContentSet::CastStart));
    schedule.add_systems(react_system.in_set(ContentSet::React));
    schedule.add_systems(
        (finish_action_system, cast_tick_system)
            .chain()
            .in_set(ContentSet::CastTick),
    );
    schedule.add_systems(talent_effect_system.in_set(ContentSet::TalentEffect));
    schedule.add_systems(projectile_system.in_set(ContentSet::Projectile));
    schedule.add_systems(
        (
            crate::skill::settle_effects,
            crate::combat::surface::surface_hazard_system,
        )
            .chain()
            .in_set(ContentSet::Settle),
    );
    schedule.add_systems(
        (
            apply_effects_system,
            expire_deadlines,
            tick_effects_system,
            cleanup_expired_effects,
            crate::effects::sync_effect_modifiers,
            crate::effects::sync_control_effects,
        )
            .chain()
            .in_set(ContentSet::Status),
    );
    schedule.add_systems(
        (damage_system, damage_interrupt_system)
            .chain()
            .in_set(ContentSet::Damage),
    );
    schedule.add_systems(
        (
            crate::skill::trigger::emit_combat_events,
            crate::skill::trigger::fire_triggers,
            crate::combat::surface::surface_reaction_system,
        )
            .chain()
            .in_set(ContentSet::Trigger),
    );
    schedule.add_systems(
        (cleanup_expired_react_windows, react_choice_system)
            .chain()
            .in_set(ContentSet::ReactChoice),
    );
    schedule.add_systems(interrupt_system.in_set(ContentSet::Interrupt));
    schedule.add_systems(
        (
            resource_regen_system,
            cooldown_start_system,
            cooldown_tick_system,
        )
            .chain()
            .in_set(ContentSet::Cooldown),
    );
    schedule.add_systems(message_update_system.in_set(ContentSet::Messages));

    schedule
}

/// 推进一步固定步长并跑一次调度。
pub fn step(world: &mut World, schedule: &mut Schedule) {
    let timestep = world.resource::<Time<Fixed>>().timestep();
    world.resource_mut::<Time<Fixed>>().advance_by(timestep);
    schedule.run(world);
}

/// 推进 `n` 步。
pub fn step_n(world: &mut World, schedule: &mut Schedule, n: usize) {
    for _ in 0..n {
        step(world, schedule);
    }
}
