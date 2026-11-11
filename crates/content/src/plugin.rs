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

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use bevy::scene::ScenePlugin;
use bevy::time::Fixed;

use crate::combat::cast::{CastActivated, CastFinished, CastInterrupted, CastRequest, CastStarted};
use crate::combat::interrupt::{InterruptEvent, interrupt_system};
use crate::combat::projectile::{ProjectileImpact, projectile_system};
use crate::combat::react::{CounterEvent, ReactChoice};
use crate::combat::systems::{
    ApplyEffect, ContentSet, DamageApplied, DamageEvent, apply_effects_system, cast_start_system,
    cast_tick_system, cleanup_expired_effects, cooldown_start_system, cooldown_tick_system,
    damage_interrupt_system, damage_system, expire_react_windows, react_choice_system,
    react_system, resource_regen_system, talent_effect_system, tick_effects_system,
};
use crate::combat::talent_book::{TalentLevelUp, sync_react_ready_system, talent_level_up_system};
use crate::combat::talent_defs::{TalentDefs, track_talent_defs};
use crate::crafting::loader::{RecipeAsset, RecipeLoader, WorkbenchAsset, WorkbenchLoader};
use crate::loaders::ai_loader::{AiLoader, AiProfileAsset};
use crate::loaders::damage_loader::{DamageLoader, DamageTypeAsset};
use crate::loaders::effect_loader::{EffectAsset, EffectLoader};
use crate::loaders::npc_loader::NpcSceneLoader;
use crate::loaders::object_loader::{ObjectAsset, ObjectLoader};
use crate::loaders::talent_loader::TalentLoader;
use crate::loaders::variant_loader::{VariantAsset, VariantLoader};
use crate::voxel::loader::{VoxelAsset, VoxelLoader};
use prototype::action::{Due, collect_due};
use prototype::random::Random;
use prototype::time::expire_deadlines;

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
            .init_asset::<VoxelAsset>()
            .register_asset_loader(VoxelLoader)
            .init_asset::<RecipeAsset>()
            .register_asset_loader(RecipeLoader)
            .init_asset::<WorkbenchAsset>()
            .register_asset_loader(WorkbenchLoader)
            .register_asset_loader(NpcSceneLoader);

        // 天赋定义实体注册表：资源总是存在（读取系统据此跳过未就绪天赋），
        // 但只有装了 `ScenePlugin` 才能 spawn `ScenePatchInstance`。
        app.init_resource::<TalentDefs>();
        if app.is_plugin_added::<ScenePlugin>() {
            app.add_systems(Update, track_talent_defs);
        }

        // `collect_due` 每步重建到期表；没有这张表施法与效果 tick 都不会推进。
        if !app.world().contains_resource::<Due>() {
            app.insert_resource(Due::default());
        }
        // 派生链（`Computed::recompute`）需要 `NoParams` 资源。
        crate::attributes::ensure_params(app.world_mut());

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
            .add_message::<ProjectileImpact>();

        // 4. 固定步长系统链（顺序显式；`Messages` 清理由 App 的 First 调度负责）。
        app.configure_sets(
            FixedUpdate,
            (
                ContentSet::Equipment,
                ContentSet::Recompute,
                ContentSet::Vitals,
                ContentSet::TalentBook,
                ContentSet::CastStart,
                ContentSet::Due,
                ContentSet::React,
                ContentSet::CastTick,
                ContentSet::TalentEffect,
                ContentSet::Projectile,
                ContentSet::Status,
                ContentSet::Damage,
                ContentSet::ReactChoice,
                ContentSet::Interrupt,
                ContentSet::Cooldown,
            )
                .chain(),
        );
        app.add_systems(
            FixedUpdate,
            (
                crate::equipment::sync_equipment.in_set(ContentSet::Equipment),
                collect_due.in_set(ContentSet::Due),
                crate::attributes::recompute_systems().in_set(ContentSet::Recompute),
                crate::vitals::systems().in_set(ContentSet::Vitals),
                (sync_react_ready_system, talent_level_up_system)
                    .chain()
                    .in_set(ContentSet::TalentBook),
                cast_start_system.in_set(ContentSet::CastStart),
                react_system.in_set(ContentSet::React),
                cast_tick_system.in_set(ContentSet::CastTick),
                talent_effect_system.in_set(ContentSet::TalentEffect),
                projectile_system.in_set(ContentSet::Projectile),
                (
                    apply_effects_system,
                    expire_deadlines,
                    tick_effects_system,
                    cleanup_expired_effects,
                )
                    .chain()
                    .in_set(ContentSet::Status),
                (damage_system, damage_interrupt_system)
                    .chain()
                    .in_set(ContentSet::Damage),
                (expire_react_windows, react_choice_system)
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

        // 5. 领域自己的接线：体素（资产 → VoxelWorld + 受击）与制造（消息 + 系统链）。
        crate::voxel::systems::register_voxel_systems(app);
        crate::crafting::systems::add_crafting_messages(app);
        crate::crafting::systems::add_crafting_systems_to_fixed_update(app);
    }
}
