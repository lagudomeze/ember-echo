//! `ContentPlugin`：配置化内容层的统一接线。
//!
//! 做四件事：
//! 1. 注册全部领域的资产类型 + loader（复合扩展名一一对应）；
//! 2. 注册施法管线的消息；
//! 3. 把施法/反应/打断系统挂到 `FixedUpdate`（`ContentSet` 显式顺序）；
//! 4. 调体素 / 制造领域自己的接线函数（各领域仍是独立模块）。
//!
//! 前置：宿主 App 需先加 `AssetPlugin`（`DefaultPlugins` 自带）。若要生成 NPC 场景实体，
//! 还需要 `ScenePlugin`——本插件会在检测到 `AssetPlugin` 且未加 `ScenePlugin` 时自动补上。
//!
//! 数据根目录约定为仓库根 `data/`；测试里用
//! `AssetPlugin { file_path: <仓库根>/data 绝对路径, ..default() }`。

use bevy::asset::{AssetPlugin, Assets};
use bevy::prelude::*;
use bevy::scene::ScenePlugin;
use bevy::time::Fixed;

use crate::loaders::ai_loader::{AiLoader, AiProfileAsset};
use crate::loaders::damage_loader::{DamageLoader, DamageTypeAsset};
use crate::loaders::effect_loader::{EffectAsset, EffectLoader};
use crate::loaders::npc_loader::NpcSceneLoader;
use crate::loaders::object_loader::{ObjectAsset, ObjectLoader};
use crate::loaders::talent_loader::TalentLoader;
use crate::loaders::variant_loader::{VariantAsset, VariantLoader};
use combat::time::expire_deadlines;
use combat::time::{Due, collect_due};
use combat_rules::combat::cast::{
    CastActivated, CastFinished, CastInterrupted, CastRequest, CastStarted,
};
use combat_rules::combat::interrupt::{InterruptEvent, interrupt_system};
use combat_rules::combat::projectile::{ProjectileImpact, projectile_system};
use combat_rules::combat::react::{CounterEvent, ReactChoice};
use combat_rules::combat::systems::{
    ApplyEffect, ContentSet, DamageApplied, DamageEvent, apply_effects_system, cast_start_system,
    cast_tick_system, cleanup_expired_effects, cleanup_expired_react_windows,
    cooldown_start_system, cooldown_tick_system, damage_interrupt_system, damage_system,
    react_choice_system, react_system, resource_regen_system, talent_effect_system,
    tick_effects_system,
};
use combat_rules::combat::talent_instance::{
    TalentLevelUp, sync_react_ready_system, sync_talents, talent_level_up_system,
};
use content_data::loaders::challenge_loader::{ChallengeAsset, ChallengeLoader};
use content_data::loaders::event_loader::{EventAsset, EventLoader};
use content_data::loaders::scenario_loader::{ScenarioAsset, ScenarioLoader};
use content_data::loaders::surface_loader::{SurfaceAsset, SurfaceLoader};
use crafting::loader::{RecipeAsset, RecipeLoader, WorkbenchAsset, WorkbenchLoader};
use rng::Random;
use voxel::VoxelPlugin;

/// 配置化内容层插件。
#[derive(Default)]
pub struct ContentPlugin;

impl Plugin for ContentPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<AssetPlugin>() {
            warn!(
                "ContentPlugin 需要 AssetPlugin（通常在 DefaultPlugins 里）；\
                 资产 loader 注册可能失败。"
            );
            return;
        }

        // NPC 场景实体需要 ScenePlugin（ScenePatch / ScenePatchInstance / resolve 系统）。
        if !app.is_plugin_added::<ScenePlugin>() {
            warn!(
                "ContentPlugin 已注册 NPC 场景 loader，但宿主未加 ScenePlugin；\
                 需要生成 NPC 实体时请把 ScenePlugin 加在 ContentPlugin 之前。"
            );
        }

        // 体素是独立领域 crate：资产类型 + loader + 系统都由它自己的 Plugin 装配。
        app.add_plugins(VoxelPlugin);

        // 1. 资产类型 + loader（一个领域一个 loader，互不抢扩展名）。
        // 天赋 loader 产出 `ScenePatch`（类型由 ScenePlugin 初始化），定义实体在加载后生成。
        app.register_asset_loader(TalentLoader)
            .init_asset::<VariantAsset>()
            .register_asset_loader(VariantLoader)
            .init_asset::<EffectAsset>()
            .register_asset_loader(EffectLoader)
            .init_asset::<DamageTypeAsset>()
            .register_asset_loader(DamageLoader)
            .init_asset::<ObjectAsset>()
            .register_asset_loader(ObjectLoader)
            .init_asset::<AiProfileAsset>()
            .register_asset_loader(AiLoader)
            // 场景配置（地图 + 出生点 + 波次）：纯数据，由 app-sim 的 ArenaPlugin 消费。
            .init_asset::<ChallengeAsset>()
            .register_asset_loader(ChallengeLoader)
            .init_asset::<EventAsset>()
            .register_asset_loader(EventLoader)
            .init_asset::<ScenarioAsset>()
            .register_asset_loader(ScenarioLoader)
            .init_asset::<SurfaceAsset>()
            .register_asset_loader(SurfaceLoader)
            .init_asset::<RecipeAsset>()
            .register_asset_loader(RecipeLoader)
            .init_asset::<WorkbenchAsset>()
            .register_asset_loader(WorkbenchLoader)
            .register_asset_loader(NpcSceneLoader);

        // 属性/池重算需要的公式参数资源：没有配置资产时走 `Default`（与旧公式一致）。
        app.init_resource::<Assets<recompute::NoParams>>()
            .init_resource::<Assets<combat::DerivedParams>>()
            .init_resource::<Assets<combat::VitalsParams>>();

        // 天赋实例由 `TalentLoadout` 增量同步生成；参数组件由 `ScenePatchInstance`
        // 异步 apply，因此读取方必须容忍组件缺失。
        // `collect_due` 每步重建到期表；没有这张表施法与效果 tick 都不会推进。
        if !app.world().contains_resource::<Due>() {
            app.insert_resource(Due::default());
        }

        // 2. 默认 60Hz；宿主没配固定步长时补一个（不覆盖宿主配置）。
        if !app.world().contains_resource::<Time<Fixed>>() {
            app.insert_resource(Time::<Fixed>::from_hz(60.0));
        }
        // 伤害管线需要随机源（命中/暴击）；宿主可自行插入/重播种覆盖。
        if !app.world().contains_resource::<Random>() {
            app.insert_resource(Random::from_seed(0xE6E0_0001));
        }

        // 3. 施法管线消息（只观测/交接，不承载因果）。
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
            .add_message::<combat_rules::skill::Effect>()
            .add_message::<combat_rules::skill::ProcessStarted>()
            .add_message::<combat_rules::skill::ProcessFinished>()
            .add_message::<combat_rules::skill::trigger::OnHit>()
            .add_message::<combat_rules::skill::trigger::OnMiss>()
            .add_message::<combat_rules::skill::trigger::OnKill>()
            .add_message::<combat_rules::combat::lethal_save::LethalSaved>()
            .add_message::<combat_rules::combat::plates::PlateBroken>()
            .add_message::<combat_rules::skill::DisplacementApplied>()
            .add_message::<combat_rules::combat::surface::SurfaceReacted>();

        // 4. 固定步长系统链（顺序显式；`Messages` 清理由 App 的 First 调度负责）。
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
                (combat_rules::equipment::sync_equipment, sync_talents)
                    .in_set(ContentSet::Equipment),
                collect_due.in_set(ContentSet::Due),
                combat_rules::attributes::recompute_systems().in_set(ContentSet::Recompute),
                combat_rules::vitals::systems().in_set(ContentSet::Vitals),
                (talent_level_up_system, sync_react_ready_system)
                    .chain()
                    .in_set(ContentSet::TalentRuntime),
                cast_start_system.in_set(ContentSet::CastStart),
                react_system.in_set(ContentSet::React),
                cast_tick_system.in_set(ContentSet::CastTick),
                talent_effect_system.in_set(ContentSet::TalentEffect),
                projectile_system.in_set(ContentSet::Projectile),
                (
                    combat_rules::skill::settle_effects,
                    combat_rules::combat::surface::surface_hazard_system,
                )
                    .chain()
                    .in_set(ContentSet::Settle),
                (
                    apply_effects_system,
                    expire_deadlines,
                    tick_effects_system,
                    cleanup_expired_effects,
                    combat_rules::combat::surface::cleanup_expired_surfaces,
                    combat_rules::effects::sync_effect_modifiers,
                    combat_rules::effects::sync_control_effects,
                )
                    .chain()
                    .in_set(ContentSet::Status),
                (damage_system, damage_interrupt_system)
                    .chain()
                    .in_set(ContentSet::Damage),
                (
                    combat_rules::skill::trigger::emit_combat_events,
                    combat_rules::skill::trigger::fire_triggers,
                    combat_rules::combat::surface::surface_reaction_system,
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

        // 5. 领域自己的接线：制造（消息 + 系统链）。体素由 VoxelPlugin 自己装配。
        crafting::systems::add_crafting_messages(app);
        crafting::systems::add_crafting_systems_to_fixed_update(app);
    }
}
