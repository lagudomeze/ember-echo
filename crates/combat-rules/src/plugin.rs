//! `CombatRulesPlugin`：战斗规则运行时的装配点。
//!
//! 只做四件事：
//! 1. 初始化规则系统直接读取的运行时资源（公式参数、`Due`/`Time<Fixed>`/`Random`、资产存储）；
//! 2. 注册跨领域消息（施法/伤害/效果/触发/地表反应）；
//! 3. 声明 [`ContentSet`] 的固定步长顺序；
//! 4. 把规则系统链挂到 `FixedUpdate`。
//!
//! 内容 loader 的**注册**、资产路径与场景装配**不在这里**：那是内容组合根的职责
//! （loader 实现在 [`crate::npc_loader`]）。

use bevy::asset::Assets;
use bevy::prelude::*;
use bevy::time::Fixed;
use combat::time::{Due, collect_due, expire_deadlines, fixed_clock};
use combat::{ActionTriggered, finish_action_system};
use rng::Random;

use crate::combat::cast::{CastActivated, CastFinished, CastInterrupted, CastRequest, CastStarted};
use crate::combat::interrupt::{InterruptEvent, interrupt_system};
use crate::combat::projectile::{ProjectileImpact, projectile_system};
use crate::combat::react::{CounterEvent, ReactChoice};
use crate::combat::systems::{
    ApplyEffect, ContentSet, DamageApplied, DamageEvent, apply_effects_system, cast_start_system,
    cast_tick_system, cleanup_expired_effects, cleanup_expired_react_windows,
    cooldown_start_system, cooldown_tick_system, damage_interrupt_system, damage_system,
    react_choice_system, react_system, resource_regen_system, talent_effect_system,
    tick_effects_system,
};
use crate::combat::talent_instance::{
    TalentLevelUp, sync_react_ready_system, sync_talents, talent_level_up_system,
};

/// 战斗规则运行时插件：装上它就有了完整的固定步长战斗管线。
///
/// 前置：所属 crate 的系统直接读 `Assets<...>`；本插件初始化这些空存储，
/// loader/资产路径仍由内容层提供。
#[derive(Default)]
pub struct CombatRulesPlugin;

impl Plugin for CombatRulesPlugin {
    fn build(&self, app: &mut App) {
        // 规则系统直接读这些存储；由插件初始化，宿主不必了解内部依赖。
        app.init_resource::<Assets<recompute::NoParams>>()
            .init_resource::<Assets<combat::DerivedParams>>()
            .init_resource::<Assets<combat::VitalsParams>>()
            .init_resource::<Assets<content_data::loaders::damage_loader::DamageTypeAsset>>()
            .init_resource::<Assets<content_data::loaders::effect_loader::EffectAsset>>()
            .init_resource::<Assets<content_data::loaders::object_loader::ObjectAsset>>()
            .init_resource::<Assets<content_data::loaders::surface_loader::SurfaceAsset>>()
            .init_resource::<Assets<content_data::loaders::variant_loader::VariantAsset>>()
            .init_resource::<Due>();

        // 默认 60Hz；宿主没配固定步长时补一个（不覆盖宿主配置）。
        if !app.world().contains_resource::<Time<Fixed>>() {
            app.insert_resource(fixed_clock());
        }
        // 伤害管线需要随机源（命中/暴击）；宿主可自行插入/重播种覆盖。
        if !app.world().contains_resource::<Random>() {
            app.insert_resource(Random::from_seed(0xE6E0_0001));
        }

        // 施法管线消息（只观测/交接，不承载因果）。
        app.add_message::<CastRequest>()
            .add_message::<CastStarted>()
            .add_message::<CastActivated>()
            .add_message::<CastFinished>()
            .add_message::<CastInterrupted>()
            .add_message::<InterruptEvent>()
            .add_message::<ReactChoice>()
            .add_message::<CounterEvent>()
            .add_message::<TalentLevelUp>()
            .add_message::<DamageEvent>()
            .add_message::<DamageApplied>()
            .add_message::<ApplyEffect>()
            .add_message::<ProjectileImpact>()
            .add_message::<ActionTriggered>()
            .add_message::<crate::skill::Effect>()
            .add_message::<crate::skill::ProcessStarted>()
            .add_message::<crate::skill::ProcessFinished>()
            .add_message::<crate::skill::trigger::OnHit>()
            .add_message::<crate::skill::trigger::OnMiss>()
            .add_message::<crate::skill::trigger::OnKill>()
            .add_message::<crate::combat::lethal_save::LethalSaved>()
            .add_message::<crate::combat::plates::PlateBroken>()
            .add_message::<crate::skill::DisplacementApplied>()
            .add_message::<crate::combat::surface::SurfaceReacted>();

        // 固定步长系统链（顺序显式；`Messages` 清理由 App 的 First 调度负责）。
        app.configure_sets(
            FixedUpdate,
            (
                ContentSet::Equipment,
                ContentSet::Recompute,
                ContentSet::Vitals,
                ContentSet::TalentRuntime,
                ContentSet::CastStart,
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
            )
                .chain(),
        );
        app.add_systems(
            FixedUpdate,
            (
                (crate::equipment::sync_equipment, sync_talents).in_set(ContentSet::Equipment),
                collect_due.in_set(ContentSet::Due),
                crate::attributes::recompute_systems().in_set(ContentSet::Recompute),
                crate::vitals::systems().in_set(ContentSet::Vitals),
                (talent_level_up_system, sync_react_ready_system)
                    .chain()
                    .in_set(ContentSet::TalentRuntime),
                cast_start_system.in_set(ContentSet::CastStart),
                react_system.in_set(ContentSet::React),
                (finish_action_system, cast_tick_system)
                    .chain()
                    .in_set(ContentSet::CastTick),
                talent_effect_system.in_set(ContentSet::TalentEffect),
                projectile_system.in_set(ContentSet::Projectile),
                (
                    crate::skill::settle_effects,
                    crate::combat::surface::surface_hazard_system,
                )
                    .chain()
                    .in_set(ContentSet::Settle),
                (
                    apply_effects_system,
                    expire_deadlines,
                    tick_effects_system,
                    cleanup_expired_effects,
                    crate::combat::surface::cleanup_expired_surfaces,
                    crate::effects::sync_effect_modifiers,
                    crate::effects::sync_control_effects,
                )
                    .chain()
                    .in_set(ContentSet::Status),
                (damage_system, damage_interrupt_system)
                    .chain()
                    .in_set(ContentSet::Damage),
                (
                    crate::skill::trigger::emit_combat_events,
                    crate::skill::trigger::fire_triggers,
                    crate::combat::surface::surface_reaction_system,
                )
                    .chain()
                    .in_set(ContentSet::Trigger),
                (cleanup_expired_react_windows, react_choice_system)
                    .chain()
                    .in_set(ContentSet::ReactChoice),
                interrupt_system.in_set(ContentSet::Interrupt),
                (
                    resource_regen_system,
                    cooldown_start_system,
                    cooldown_tick_system,
                )
                    .chain()
                    .in_set(ContentSet::Cooldown),
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 插件 smoke test：空世界连跑两帧不 panic（缺资源/查询冲突只在首帧暴露）。
    #[test]
    fn plugin_runs_two_updates() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.add_plugins(CombatRulesPlugin);
        app.update();
        app.update();
    }
}
