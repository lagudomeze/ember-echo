//! 场景：按 `data/scenes/{id}.scene.scn.json` 装地图、出生点与波次。
//!
//! 数据链（全部限时/条件判断，绝不 `unwrap` 资产）：
//!
//! ```text
//! app_core::MapChoice ──> data/scenes/{id}.scene.scn.json（ScenarioAsset）
//!     ├─ voxel 字段 ──> data/voxel/{id}.voxel.scn.json ──> VoxelSource / VoxelWorld
//!     ├─ player     ──> data/npcs/{npc}.npc.scn.json   ──> ScenePatchInstance
//!     └─ waves[]    ──> 每波敌人 NPC + 出生格
//! ```
//!
//! 生成顺序：
//! 1. Startup 只发起场景资产加载；
//! 2. 场景数据就绪 → 加载体素 + 本场景需要的 NPC（玩家 + 每波敌人）；
//! 3. `VoxelWorld` 装好后生成玩家并放第 1 波；当前波清空（或兜底超时）→ 下一波；
//!    最后一波清空 → `cleared`；玩家死 → `failed`。
//!
//! 子模块：
//! - [`tables`]：Boss/主题/事件调度/NPC 外观的纯数据表；
//! - [`class_passives`]：职业签名被动的组件、系统与条件函数；
//! - [`events`]：幕间事件、波间商店、清波奖励结算；
//! - `tests`：玩法集成测试。

use std::collections::{HashMap, HashSet};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::scene::{ScenePatch, ScenePatchInstance};
use combat::Health;
use combat_rules::action::ActionOf;
use combat_rules::combat::cast::CastState;
use combat_rules::combat::plates::ArmorPlates;
use combat_rules::combat::surface::Surface;
use combat_rules::combat::systems::ApplyEffect;
use combat_rules::combat::talent_instance::{TalentLevel, TalentList, TalentLoadout};
use combat_rules::components::Loadout;
use combat_rules::effects::{EffectInstance, EffectOf, Effects};
use combat_rules::stat_modifiers::{StatOp, insert_stat_modifier};
use content_asset::{npc_path, voxel_path};
use content_data::loaders::damage_loader;
use content_data::loaders::effect_loader::EffectAsset;
use content_data::loaders::object_loader::ObjectAsset;
use content_data::loaders::scenario_loader::{ScenarioAsset, SpawnSpec, WaveSpec, scenario_path};
use content_data::loaders::surface_loader::SurfaceAsset;
use resource::{Current, PoolView};
use spatial::{Footprint, TilePos};
use talent::TalentParts;
use voxel::loader::VoxelAsset;
use voxel::query::VoxelWorld;
use voxel::systems::{VoxelSource, install_loaded_voxels};

use crate::gameplay::{
    AppSet, ArenaBounds, CycleColorVision, LoadRequest, MetaShopChoice, RestartRequest,
    SaveRequest, SummonRequest, ToggleMute,
};
use app_core::display::display_name;
use app_core::{
    ArenaState, AudioSettings, BattleStats, Boss, BossPhase, BranchChoice, ChallengeChoice,
    ClassChoice, ColorMode, ColorModeOverride, CombatLog, Difficulty, Elite, EliteAffix,
    EventOffer, GearQuality, Gold, LootAffix, LootRarity, LootRoll, MapChoice, MetaProfile,
    MetaShopItem, MetaShopOffer, MetaState, Player, Potions, RewardOffer, RunPlan, RunSave,
    RunTimer, ShopOffer, UnitDefeated, act_enemy_power_stacks, elite_affix_for, meta_bonuses,
};
use app_visuals::{RenderUnit, UnitLook};

mod tables;

pub use tables::BOSS_IDS;
use tables::{
    boss_for_act, event_for_next_act, is_boss_npc, look_for_npc, player_look, second_boss_for,
    theme_for_act, third_boss_for,
};

mod class_passives;

pub use class_passives::{
    BLOOD_PACT_COOLDOWN, BLOOD_PACT_COST, BLOOD_PACT_HP_FLOOR, BloodPact, Bulwark,
    EMBER_DEFLECT_COOLDOWN, EMBER_DEFLECT_HP_THRESHOLD, EMBER_DEFLECT_PLATE_HP,
    EMBER_START_PLATE_HP, EMBER_WARD_COOLDOWN, EMBER_WARD_HEAL, EMBER_WARD_HP_THRESHOLD,
    EmberDeflect, EmberWard, FLURRY_CHAIN_THRESHOLD, FLURRY_COOLDOWN, FLURRY_MAX_STACKS, Flurry,
    SANCTUARY_COOLDOWN, SANCTUARY_HEAL_PERCENT, SANCTUARY_HP_THRESHOLD, SHADOW_STEP_COOLDOWN,
    SHADOW_STEP_HEAL, SHADOW_STEP_HP_THRESHOLD, SNARE_TRAP_COOLDOWN, SNARE_TRAP_DAMAGE,
    SNARE_TRAP_LIFETIME, SNARE_TRAP_MAX, Sanctuary, ShadowStep, SnareTrapCooldown,
    blood_pact_ready, bulwark_should_restore, ember_deflect_ready, ember_ward_should_trigger,
    flurry_should_stack, flurry_should_stack_with_max, sanctuary_heal_amount,
    sanctuary_should_trigger, shadow_step_should_activate, snare_trap_catches,
    snare_trap_should_drop,
};
use class_passives::{
    apply_class_mastery_bonus, setup_blood_pact, setup_bulwark, setup_ember_deflect,
    setup_ember_plate, setup_ember_ward, setup_flurry, setup_sanctuary, setup_shadow_step,
    setup_snare_traps, tick_blood_pact, tick_bulwark, tick_ember_deflect, tick_ember_ward,
    tick_flurry, tick_sanctuary, tick_shadow_step, tick_snare_traps,
};

mod events;

pub use events::pick_reward_options;
pub(crate) use events::{
    event_option_tone, resolve_event, resolve_reward_choice, resolve_shop_choice,
    scenario_display_name, shop_items_for,
};

// ---------------------------------------------------------------------------
// 场景常量
// ---------------------------------------------------------------------------

/// 当前波清空后最多等这么久（秒）就放下一波，避免卡关。
pub const WAVE_CLEAR_FALLBACK_DELAY: f32 = 25.0;
/// 进波后至少过这么久才允许"清空"判定（防止生成命令尚未生效的极早期帧误判）。
pub const WAVE_SPAWN_GRACE: f32 = 0.2;

// ---------------------------------------------------------------------------
// 资源 / 组件
// ---------------------------------------------------------------------------

/// 场景资产句柄与生成进度。
#[derive(Resource, Default)]
pub struct ArenaAssets {
    /// 场景配置句柄（Startup 按 [`MapChoice`] 加载）。
    pub scenario: Option<Handle<ScenarioAsset>>,
    /// 场景配置内容（资产就绪后拷一份，供波次生成读取）。
    pub scenario_data: Option<ScenarioAsset>,
    pub voxel: Option<Handle<VoxelAsset>>,
    /// 本场景用到的 NPC scene patch：内容 id → 句柄。
    pub npc_patches: HashMap<String, Handle<ScenePatch>>,
    /// 玩家与第 1 波是否已经生成（体素装好之后才可能为 true）。
    pub player_spawned: bool,
    /// 当前地图主题（手写图恒为 Verdant；生成图按幕轮换）。
    pub theme: voxel::generator::ArenaTheme,
    /// 奖励「赋能」用的增益效果句柄（场景装配时预加载，结算时直接用）。
    pub reward_empower: Handle<EffectAsset>,
    /// 奖励「永久成长」用的效果句柄（本局有效）。
    pub reward_might: Handle<EffectAsset>,
    /// meta「余烬传承」效果句柄（跨局解锁的起始力量/护甲）。
    pub reward_inheritance: Handle<EffectAsset>,
    /// Boss 阶段增益效果句柄（二阶段怒吼 rally）。
    pub boss_buff: Handle<EffectAsset>,
    /// 清波祝福效果句柄（生机 / 专注）。
    pub boon_effects: Vec<Handle<EffectAsset>>,
    /// Boss 掉落装备池（按幕序取用）。
    pub loot_pool: Vec<Handle<ObjectAsset>>,
    /// 深渊圣堂武士专属掉落（`templar_plate`；首次装配时加载）。
    pub elite_loot: Option<Handle<ObjectAsset>>,
    /// 虚空织法者专属掉落（`weaver_orb`；诅咒法球）。
    pub weaver_loot: Option<Handle<ObjectAsset>>,
    /// 当前幕要加载的地图 id（由 `RunPlan` 决定；切换幕时更新）。
    pub map_id: Option<String>,
    /// 当前幕下标（0 起）。
    pub act_index: usize,
}

/// 待切换到下一幕（由 `wave_progress` 写下，`advance_act` 消费）。
#[derive(Resource, Debug, Default)]
pub struct PendingAct(pub Option<usize>);

/// 调试/截图用的起始幕下标（`--act N`）；默认 0，正常游玩不受影响。
#[derive(Resource, Debug, Default, Clone, Copy)]
pub struct ActStart(pub usize);

impl ArenaAssets {
    /// 取 NPC 句柄（未加载返回 `None`）。
    pub fn npc(&self, id: &str) -> Option<Handle<ScenePatch>> {
        self.npc_patches.get(id).cloned()
    }

    /// 反查：给定的 NPC 句柄是否在本场景的 patch 表里（AI 档案只存句柄）。
    pub fn npc_patch(&self, handle: &Handle<ScenePatch>) -> Option<Handle<ScenePatch>> {
        self.npc_patches
            .values()
            .find(|candidate| candidate.id() == handle.id())
            .cloned()
    }
}

/// 场景就绪标记：玩家实体的 `Health/TalentList` 已由 NPC loader 补齐、
/// 天赋实例参数已 apply、体素已装载。
#[derive(Resource, Debug, Default)]
pub struct SceneReady {
    pub ready: bool,
}

/// 幕/ meta 相关的读写资源打包（`wave_progress` 参数超 Bevy 16 上限）。
#[derive(SystemParam)]
struct ActResources<'w> {
    plan: ResMut<'w, RunPlan>,
    endless: Option<Res<'w, app_core::EndlessMode>>,
    events: Res<'w, Assets<content_data::loaders::event_loader::EventAsset>>,
    catalog: Res<'w, EventCatalog>,
    meta: ResMut<'w, MetaState>,
    meta_shop: ResMut<'w, MetaShopOffer>,
    event: ResMut<'w, EventOffer>,
    pending_act: ResMut<'w, PendingAct>,
    potions: Res<'w, Potions>,
    gold: Res<'w, Gold>,
    consumables: Res<'w, app_core::Consumables>,
    random: ResMut<'w, combat::Random>,
}
/// 重开一局要归零的一批资源（`restart_run` 参数超 Bevy 16 上限）。
#[derive(SystemParam)]
struct RunReset<'w> {
    plan: Res<'w, RunPlan>,
    assets: ResMut<'w, ArenaAssets>,
    tracker: ResMut<'w, WaveTracker>,
    state: ResMut<'w, ArenaState>,
    reward: ResMut<'w, RewardOffer>,
    shop: ResMut<'w, ShopOffer>,
    meta_shop: ResMut<'w, MetaShopOffer>,
    event: ResMut<'w, EventOffer>,
    gold: ResMut<'w, Gold>,
    potions: ResMut<'w, Potions>,
    quality: ResMut<'w, GearQuality>,
    stats: ResMut<'w, BattleStats>,
    timer: ResMut<'w, RunTimer>,
    meta: ResMut<'w, MetaState>,
    world: ResMut<'w, VoxelWorld>,
    source: ResMut<'w, VoxelSource>,
    log: ResMut<'w, CombatLog>,
}
/// 存档文件路径（默认 `target/save/run.json`；测试可覆盖）。
/// 幕切换要重置的一批资源（`advance_act` 参数超 Bevy 16 上限）。
#[derive(SystemParam)]
struct ActReset<'w> {
    plan: Res<'w, RunPlan>,
    assets: ResMut<'w, ArenaAssets>,
    tracker: ResMut<'w, WaveTracker>,
    state: ResMut<'w, ArenaState>,
    reward: ResMut<'w, RewardOffer>,
    shop: ResMut<'w, ShopOffer>,
    gold: ResMut<'w, Gold>,
    meta: Res<'w, MetaState>,
    world: ResMut<'w, VoxelWorld>,
    source: ResMut<'w, VoxelSource>,
}

#[derive(Resource, Debug, Clone)]
pub struct SavePath(pub std::path::PathBuf);

impl Default for SavePath {
    fn default() -> Self {
        Self(std::path::PathBuf::from("target/save/run.json"))
    }
}

/// 已读取、等待场景就绪后应用的存档。
#[derive(Resource, Debug, Default)]
pub struct PendingLoad(pub Option<RunSave>);

/// 跨幕读档：第一阶段已换幕装载新场景，等待"新场景 + 第 1 波"就绪后应用数值。
#[derive(Resource, Debug, Default)]
pub struct PendingLoadScene(pub Option<RunSave>);

/// 待销毁实体：先隐藏、等 `SCENE_TEARDOWN_GRACE` 秒再真正 despawn。
///
/// 原因：单位是 `ScenePatchInstance` 装配出来的，NPC 补丁会再挂一层子场景；
/// 子树里还有排队中的补丁时直接 `despawn()`，bevy_scene 的 `spawn_queued`
/// 会往已销毁实体上挂子节点而 panic。等一小段时间（补丁早已落地）再销毁最安全。
#[derive(Component, Debug)]
pub struct PendingDespawn {
    remaining: f32,
}

/// 场景拆除宽限期（秒）：足够让所有排队中的场景补丁落地。
pub const SCENE_TEARDOWN_GRACE: f32 = 1.0;

/// 安全拆除：先隐藏，交给 `flush_pending_despawns` 过 `SCENE_TEARDOWN_GRACE` 秒再销毁。
fn request_teardown(commands: &mut Commands, entity: Entity) {
    commands.entity(entity).insert((
        PendingDespawn {
            remaining: SCENE_TEARDOWN_GRACE,
        },
        Visibility::Hidden,
    ));
}

/// 跨局 meta 档案路径（默认 `target/save/profile.json`；测试可覆盖）。
#[derive(Resource, Debug, Clone)]
pub struct ProfilePath(pub std::path::PathBuf);

impl Default for ProfilePath {
    fn default() -> Self {
        Self(std::path::PathBuf::from("target/save/profile.json"))
    }
}

/// 波次推进状态。
#[derive(Resource, Debug, Default)]
pub struct WaveTracker {
    /// 已生成的波数（1 = 第 1 波已放）。
    pub spawned_waves: usize,
    /// 当前波开始时刻（秒）。
    pub wave_started_at: Option<f32>,
    /// 已发过奖励的波数（防止同一波重复弹奖励）。
    pub rewarded_wave: usize,
    /// 已开过商店的波数（防止同一波重复弹商店）。
    pub shop_wave: usize,
    /// 已触发过幕间事件的幕（防止同幕重复）。
    pub event_act: usize,
}

/// 敌人标记（app 本地；不代表游戏权威状态，只给清理/统计用）。
#[derive(Component, Debug, Clone, Copy)]
pub struct Enemy;

// ---------------------------------------------------------------------------
// 插件
// ---------------------------------------------------------------------------

pub struct ArenaPlugin;

impl Plugin for ArenaPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MapChoice>()
            .init_resource::<ArenaAssets>()
            .init_resource::<SceneReady>()
            .init_resource::<WaveTracker>()
            .init_resource::<RewardOffer>()
            .init_resource::<Gold>()
            .init_resource::<ShopOffer>()
            .init_resource::<SavePath>()
            .init_resource::<PendingLoad>()
            .init_resource::<PendingLoadScene>()
            .init_resource::<MetaState>()
            .init_resource::<MetaShopOffer>()
            .init_resource::<EventOffer>()
            .init_resource::<GearQuality>()
            .init_resource::<RunTimer>()
            .init_resource::<AudioSettings>()
            .init_resource::<ColorMode>()
            .init_resource::<ClassChoice>()
            .init_resource::<BranchChoice>()
            .init_resource::<BranchApplied>()
            .init_resource::<ChallengeMods>()
            .init_resource::<EventCatalog>()
            .init_resource::<app_core::ChallengeLabels>()
            .init_resource::<ChallengeLoaded>()
            .init_resource::<Potions>()
            .init_resource::<Difficulty>()
            .init_resource::<ProfilePath>()
            .init_resource::<PendingAct>()
            .init_resource::<ArenaState>()
            .init_resource::<CombatLog>()
            .add_systems(
                Update,
                (
                    (
                        restart_run,
                        advance_act,
                        install_scenario,
                        spawn_arena.after(install_loaded_voxels),
                        load_challenges,
                        load_events,
                        apply_challenges_to_player,
                        apply_challenges_to_enemies,
                        apply_class_branch,
                        apply_meta_start,
                        apply_class_mastery_bonus,
                    )
                        .chain()
                        .before(AppSet::Decide),
                    (
                        resolve_reward_choice,
                        resolve_shop_choice,
                        resolve_event,
                        wave_progress,
                        check_scene_ready,
                        apply_pending_load,
                        apply_loaded_save,
                    )
                        .chain()
                        .after(install_scenario),
                ),
            )
            .add_systems(Startup, load_meta_profile)
            .add_systems(
                Update,
                (
                    (
                        handle_save_request,
                        handle_load_request,
                        handle_toggle_mute,
                        handle_cycle_color_vision,
                        handle_volume,
                        track_bestiary,
                        scale_familiar_bond_with_talent_level,
                        setup_ember_ward,
                        tick_ember_ward,
                        setup_ember_deflect,
                        setup_ember_plate,
                        tick_ember_deflect,
                        setup_bulwark,
                        tick_bulwark,
                    ),
                    (
                        setup_snare_traps,
                        tick_snare_traps,
                        setup_blood_pact,
                        tick_blood_pact,
                        setup_sanctuary,
                        tick_sanctuary,
                        setup_flurry,
                        tick_flurry,
                        setup_shadow_step,
                        tick_shadow_step,
                        handle_export_result,
                        handle_plate_breaks,
                        flush_pending_despawns,
                        track_meta_progress,
                    ),
                ),
            )
            .add_systems(
                FixedUpdate,
                (
                    handle_summons,
                    despawn_defeated_enemies,
                    boss_phase_system,
                    act_enemy_scaling,
                    apply_elite_affixes,
                    grant_boss_loot,
                    grant_elite_loot,
                    tick_run_timer,
                )
                    .in_set(AppSet::Observe),
            );
    }
}

/// 根据档案生成 meta 商店货架（未拥有且买得起的升级，最多 3 件）。
pub fn meta_shop_items(profile: &MetaProfile) -> Vec<MetaShopItem> {
    let owned = |id: &str| profile.upgrades.iter().any(|upgrade| upgrade == id);
    let candidates = [
        MetaShopItem::EmberHeart { cost: 40 },
        MetaShopItem::WarChest { cost: 30 },
        MetaShopItem::Vigor { cost: 45 },
    ];
    candidates
        .into_iter()
        .filter(|item| !owned(item.upgrade_id()) && profile.embers >= item.cost())
        .take(3)
        .collect()
}

/// 波次推进要用到的经济资源（打包成 `SystemParam`：单系统参数有 16 个上限）。
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct WaveEconomy<'w> {
    reward: ResMut<'w, RewardOffer>,
    shop: ResMut<'w, ShopOffer>,
    gold: Res<'w, Gold>,
}

/// 挑战词条在波次系统里需要的资源（打包成 `SystemParam`：单系统参数有 16 个上限）。
#[derive(bevy::ecs::system::SystemParam)]
struct ChallengeCtx<'w> {
    world: Res<'w, VoxelWorld>,
    mods: Option<Res<'w, ChallengeMods>>,
}

/// 幕间事件资产（句柄留在资源里，避免加载完成前被 drop）。
#[derive(Resource, Debug, Default)]
pub struct EventCatalog {
    pub handles: Vec<Handle<content_data::loaders::event_loader::EventAsset>>,
    /// 是否已发起加载（只发起一次）。
    pub loading: bool,
}

/// 按 id 从事件目录里取资产（id 与文件名的约定由 loader 保证）。
pub fn event_asset<'a>(
    assets: &'a Assets<content_data::loaders::event_loader::EventAsset>,
    catalog: &EventCatalog,
    id: &str,
) -> Option<&'a content_data::loaders::event_loader::EventAsset> {
    catalog
        .handles
        .iter()
        .filter_map(|handle| assets.get(handle))
        .find(|event| event.id == id)
}

/// 词条加载状态：句柄必须留在资源里，否则资产加载完成前句柄被 drop 会取消加载。
#[derive(Resource, Debug, Default)]
pub struct ChallengeLoaded {
    pub done: bool,
    pub handles: Vec<Handle<content_data::loaders::challenge_loader::ChallengeAsset>>,
}
/// 本局挑战词条汇总（开局从 `ChallengeChoice` 加载词条资产后算一次）。
#[derive(Resource, Debug, Clone)]
pub struct ChallengeMods {
    /// 已加载的词条（HUD/日志展示）。
    pub active: Vec<content_data::loaders::challenge_loader::ChallengeAsset>,
    /// 玩家伤害倍率（多词条相乘）。
    pub player_damage_mult: f32,
    /// 玩家生命倍率。
    pub player_hp_mult: f32,
    /// 敌人生命倍率。
    pub enemy_hp_mult: f32,
    /// 敌人伤害倍率。
    pub enemy_damage_mult: f32,
    /// 每波额外敌人。
    pub extra_enemies: u8,
    /// 击杀金币倍率。
    pub gold_mult: f32,
    /// 结算余烬加成（0.25 = +25%）。
    pub ember_bonus: f32,
    /// 额外精英化概率（多词条取最大，封顶 1）。
    pub elite_chance: f32,
    /// 禁用主动药水（任一词条要求禁用药水即为真）。
    pub no_potions: bool,
}

impl Default for ChallengeMods {
    fn default() -> Self {
        Self {
            active: Vec::new(),
            player_damage_mult: 1.0,
            player_hp_mult: 1.0,
            enemy_hp_mult: 1.0,
            enemy_damage_mult: 1.0,
            extra_enemies: 0,
            gold_mult: 1.0,
            ember_bonus: 0.0,
            elite_chance: 0.0,
            no_potions: false,
        }
    }
}

impl ChallengeMods {
    /// 多词条汇总（相乘倍率、相加额外敌人与余烬加成）。
    pub fn from_active(
        active: Vec<content_data::loaders::challenge_loader::ChallengeAsset>,
    ) -> Self {
        let mut mods = Self::default();
        for challenge in &active {
            mods.player_damage_mult *= challenge.player_damage_mult;
            mods.player_hp_mult *= challenge.player_hp_mult;
            mods.enemy_hp_mult *= challenge.enemy_hp_mult;
            mods.enemy_damage_mult *= challenge.enemy_damage_mult;
            mods.extra_enemies = mods.extra_enemies.saturating_add(challenge.extra_enemies);
            mods.gold_mult *= challenge.gold_mult;
            mods.ember_bonus += challenge.ember_bonus;
            mods.elite_chance = mods.elite_chance.max(challenge.elite_chance);
            mods.no_potions |= challenge.no_potions;
        }
        mods.active = active;
        mods
    }

    /// 是否有任何词条生效。
    pub fn is_active(&self) -> bool {
        !self.active.is_empty()
    }

    /// HUD 文案：`TRIALS 2: GLASS CANNON, SWARM`。
    pub fn hud_label(&self) -> String {
        if self.active.is_empty() {
            return "TRIALS -".to_string();
        }
        let names = self
            .active
            .iter()
            .map(|challenge| challenge.name.clone())
            .collect::<Vec<_>>()
            .join(", ");
        format!("TRIALS {}: {names}", self.active.len())
    }
}

/// 分支签名天赋是否已经追加到玩家技能书（每次开局重置）。
#[derive(Resource, Debug, Default)]
pub struct BranchApplied(pub bool);

/// 宽限期到点后真正销毁 `PendingDespawn` 实体。
fn flush_pending_despawns(
    mut commands: Commands,
    time: Res<Time>,
    mut pending: Query<(Entity, &mut PendingDespawn)>,
) {
    let delta = time.delta_secs();
    for (entity, mut entry) in &mut pending {
        entry.remaining -= delta;
        if entry.remaining <= 0.0 {
            commands.entity(entity).despawn();
        }
    }
}
/// 重开一局：拆掉当前场景（敌人/行动/地表/玩家），把资源重置到初始值，
/// 下一帧由 `install_scenario` 重新装载第 1 幕并生成全新玩家。
///
/// 与 `advance_act` 的区别：玩家实体也一并销毁（技能等级/装备/祝福/词缀全部清空），
/// 并重新应用 meta 起始加成（视为新的一局）。
fn restart_run(
    mut requests: MessageReader<RestartRequest>,
    mut commands: Commands,
    mut reset: RunReset,
    enemies: Query<Entity, With<Enemy>>,
    actions: Query<Entity, With<ActionOf>>,
    surfaces: Query<Entity, With<Surface>>,
    players: Query<Entity, With<Player>>,
) {
    if requests.read().next().is_none() {
        return;
    }
    for entity in &enemies {
        request_teardown(&mut commands, entity);
    }
    for entity in &actions {
        commands.entity(entity).despawn();
    }
    for entity in &surfaces {
        commands.entity(entity).despawn();
    }
    for entity in &players {
        request_teardown(&mut commands, entity);
    }
    // 场景装配状态清空 → 下一帧 install_scenario 重新装载第 1 幕。
    reset.assets.scenario = None;
    reset.assets.scenario_data = None;
    reset.assets.voxel = None;
    reset.assets.npc_patches.clear();
    reset.assets.player_spawned = false;
    reset.assets.act_index = 0;
    reset.assets.map_id = reset.plan.acts.first().cloned();
    reset.world.clear();
    reset.source.handles.clear();
    reset.tracker.spawned_waves = 0;
    reset.tracker.wave_started_at = None;
    reset.tracker.rewarded_wave = 0;
    reset.tracker.shop_wave = 0;
    reset.tracker.event_act = 0;
    reset.state.wave = 0;
    reset.state.total_waves = 0;
    reset.state.act = 1;
    reset.state.act_count = reset.plan.acts.len() as u32;
    reset.state.cleared = false;
    reset.state.failed = false;
    reset.reward.clear();
    reset.shop.clear();
    reset.meta_shop.clear();
    reset.event.clear();
    reset.gold.0 = 0;
    reset.potions.0 = 0;
    *reset.quality = GearQuality::default();
    *reset.stats = BattleStats::default();
    reset.timer.0 = 0.0;
    // 视为新的一局：重新应用起始金币 / 传承，通关统计允许再记一次。
    reset.meta.applied = false;
    reset.meta.inheritance_pending = 0;
    reset.meta.clear_counted = false;
    reset.meta.run_finished = false;
    reset.meta.boss_killed = false;
    reset.meta.endless_cleared = false;
    reset.log.lines.clear();
    reset.log.push(
        app_core::LogKind::System,
        "NEW RUN - restarting from act 1".to_string(),
    );
}
// ---------------------------------------------------------------------------
// 幕切换：清场 → 清体素 → 装载下一幕地图；玩家实体保留（血量/金币/等级延续）
// ---------------------------------------------------------------------------

#[expect(
    clippy::too_many_arguments,
    reason = "幕切换要重置多份场景状态（敌人/行动/地表/体素/波次/奖励），显式展开便于核对"
)]
fn advance_act(
    mut pending: ResMut<PendingAct>,
    mut reset: ActReset,
    mut commands: Commands,
    enemies: Query<Entity, With<Enemy>>,
    actions: Query<Entity, With<ActionOf>>,
    surfaces: Query<Entity, With<Surface>>,
    mut healths: ParamSet<(
        Query<PoolView<Health>, With<Player>>,
        Query<&mut Current<Health>, With<Player>>,
    )>,
    mut log: ResMut<CombatLog>,
) {
    let Some(next) = pending.0.take() else {
        return;
    };
    let Some(next_map) = reset.plan.acts.get(next).cloned() else {
        return;
    };
    for entity in &enemies {
        request_teardown(&mut commands, entity);
    }
    for entity in &actions {
        commands.entity(entity).despawn();
    }
    for entity in &surfaces {
        commands.entity(entity).despawn();
    }
    // 幕间恢复：+30 HP（买了「活力刻印」再 +10），不超过上限。
    let vigor_bonus = if reset.meta.profile.upgrades.iter().any(|id| id == "vigor") {
        10
    } else {
        0
    };
    let heal = 30 + vigor_bonus;
    let max_hp = healths.p0().single().ok().map(|view| view.max());
    if let Ok(mut current) = healths.p1().single_mut() {
        let healed = match max_hp {
            Some(max_hp) => (current.current() + value::Milli::from_int(heal)).min(max_hp),
            None => current.current() + value::Milli::from_int(heal),
        };
        *current.mut_current() = healed;
    }
    // 清空装配状态，下一帧 install_scenario 重新加载新地图。
    reset.assets.scenario = None;
    reset.assets.scenario_data = None;
    reset.assets.voxel = None;
    reset.assets.npc_patches.clear();
    reset.assets.player_spawned = false;
    reset.assets.act_index = next;
    reset.assets.map_id = Some(next_map.clone());
    reset.world.clear();
    reset.source.handles.clear();
    reset.tracker.spawned_waves = 0;
    reset.tracker.wave_started_at = None;
    reset.tracker.rewarded_wave = 0;
    reset.tracker.shop_wave = 0;
    reset.state.wave = 0;
    reset.state.total_waves = 0;
    reset.state.act = (next + 1) as u32;
    reset.state.act_count = reset.plan.acts.len() as u32;
    reset.state.cleared = false;
    reset.state.failed = false;
    reset.reward.clear();
    reset.shop.clear();
    reset.gold.0 = reset.gold.0.saturating_add(15);
    log.push(
        app_core::LogKind::System,
        format!(
            "ACT {}/{} - entering {} (+15 GOLD)",
            next + 1,
            reset.plan.acts.len(),
            next_map
        ),
    );
}
// ---------------------------------------------------------------------------
// 场景装配：加载场景 → 地图 → NPC（异步，不等待、不 unwrap）
// ---------------------------------------------------------------------------

fn install_scenario(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    plan: Res<RunPlan>,
    start: Option<Res<ActStart>>,
    scenarios: Res<Assets<ScenarioAsset>>,
    mut voxel_assets: ResMut<Assets<VoxelAsset>>,
    mut assets: ResMut<ArenaAssets>,
    mut voxel_source: ResMut<VoxelSource>,
) {
    // 奖励「赋能」效果：提前加载，保证第一次清波奖励时资产已就绪。
    if assets.reward_empower == Handle::default() {
        assets.reward_empower = asset_server.load(content_asset::effect_path("empower"));
    }
    if assets.reward_might == Handle::default() {
        assets.reward_might = asset_server.load(content_asset::effect_path("might"));
    }
    if assets.reward_inheritance == Handle::default() {
        assets.reward_inheritance = asset_server.load(content_asset::effect_path("inheritance"));
    }
    if assets.boss_buff == Handle::default() {
        assets.boss_buff = asset_server.load(content_asset::effect_path("rally"));
    }
    if assets.boon_effects.is_empty() {
        assets.boon_effects = [app_core::BoonKind::Vigor, app_core::BoonKind::Focus]
            .into_iter()
            .map(|boon| asset_server.load(content_asset::effect_path(boon.effect_id())))
            .collect();
    }
    if assets.loot_pool.is_empty() {
        // 前 4 幕按池序掉普通装备，第 5 幕掉诅咒装备（高风险高回报的收尾）。
        // 前 4 幕普通装备、之后诅咒装备轮转（无尽里继续在 9 件池里循环）。
        const LOOT_IDS: [&str; 9] = [
            "iron_sword",
            "wooden_buckler",
            "leather_armor",
            "tower_shield",
            "blood_oath_ring",
            "ashen_crown",
            "blood_gauntlet",
            "frost_heart",
            "tower_helm",
        ];
        assets.loot_pool = LOOT_IDS
            .iter()
            .map(|id| asset_server.load(content_asset::object_path(id)))
            .collect();
    }
    if assets.elite_loot.is_none() {
        assets.elite_loot =
            Some(asset_server.load(content_asset::object_path(TEMPLAR_LOOT_OBJECT)));
    }
    if assets.weaver_loot.is_none() {
        assets.weaver_loot =
            Some(asset_server.load(content_asset::object_path(WEAVER_LOOT_OBJECT)));
    }
    // 首次装配：从 RunPlan 取本幕地图 id；`--act N` 可直接跳到某幕（截图/调试）。
    if assets.map_id.is_none() {
        if let Some(start) = start.as_deref() {
            assets.act_index = start.0;
        }
        assets.map_id = plan
            .acts
            .get(assets.act_index)
            .or_else(|| plan.acts.last())
            .cloned();
    }
    let Some(map_id) = assets.map_id.clone() else {
        return;
    };

    // 程序化地图（`--map gen` / `--map gen:<seed>`）：先于数据场景装配。
    assets.theme = voxel::generator::ArenaTheme::Verdant;
    if assets.scenario_data.is_none()
        && let Some(seed) = generated_seed(&map_id)
    {
        install_generated_scene(
            &mut commands,
            &asset_server,
            seed,
            assets.act_index,
            &mut voxel_assets,
            &mut assets,
            &mut voxel_source,
        );
        return;
    }
    // 程序化地图不走数据场景加载（场景数据已由 `install_generated_scene` 写好）。
    if generated_seed(&map_id).is_some() {
        return;
    }
    // 1) 发起场景加载。
    if assets.scenario.is_none() {
        let handle: Handle<ScenarioAsset> = asset_server.load(scenario_path(&map_id));
        assets.scenario = Some(handle);
        return;
    }
    // 2) 场景还没加载出来：下一帧再试。
    if assets.scenario_data.is_some() {
        return;
    }
    let Some(handle) = assets.scenario.clone() else {
        return;
    };
    let Some(scenario) = scenarios.get(&handle) else {
        return;
    };
    let scenario = scenario.clone();

    // 3) 加载体素地图（本场景指定的那张）。
    let voxel: Handle<VoxelAsset> = asset_server.load(voxel_path(&scenario.voxel));
    voxel_source.handles.push(voxel.clone());
    assets.voxel = Some(voxel);

    // 4) 加载本场景需要的 NPC（玩家 + 每波敌人），再交棒给生成系统。
    load_scene_npcs(&asset_server, &scenario, &mut assets);
    assets.scenario_data = Some(scenario);
}

/// 程序化地图 id：`gen`（默认 seed 1）或 `gen:<seed>`。
fn generated_seed(map_id: &str) -> Option<u64> {
    if map_id == "gen" {
        return Some(1);
    }
    map_id
        .strip_prefix("gen:")
        .and_then(|seed| seed.parse().ok())
}

/// 装配程序化洞窟场景：生成体素资产 + 从可走连通区挑出生点/怪物点。
fn install_generated_scene(
    commands: &mut Commands,
    asset_server: &AssetServer,
    seed: u64,
    act_index: usize,
    voxel_assets: &mut Assets<VoxelAsset>,
    assets: &mut ArenaAssets,
    voxel_source: &mut VoxelSource,
) {
    let theme = theme_for_act(act_index);
    assets.theme = theme;
    let arena = voxel::generator::generate_arena_themed(
        seed,
        voxel::generator::ArenaStyle::from_seed(seed),
        theme,
        26,
        18,
    );
    let player = arena.player;
    let style = arena.style;
    // 可走格按 BFS（离玩家由近到远）排序：怪物点取后段，保证分散。
    let walkable = &arena.walkable;
    let pick = |fraction: f32| {
        let index = ((walkable.len().saturating_sub(1)) as f32 * fraction) as usize;
        walkable[index.min(walkable.len().saturating_sub(1))]
    };
    let at = |pos: TilePos| [pos.x, pos.y];
    let spawn = |npc: &str, fraction: f32| SpawnSpec {
        npc: npc.to_string(),
        at: at(pick(fraction)),
        boss: is_boss_npc(npc),
    };

    // 岸边水洼：贴着液体格的可走格自动铺「water」地表（上限 16 处），
    // 让程序化地形带上元素玩法（电击命中水洼 → 带电地表 + 濡湿）。
    let water = arena.water_tiles.iter().copied().collect::<HashSet<_>>();
    let puddles = walkable
        .iter()
        .copied()
        .filter(|pos| {
            (-1..=1)
                .any(|dy| (-1..=1).any(|dx| water.contains(&TilePos::new(pos.x + dx, pos.y + dy))))
        })
        .take(16)
        .collect::<Vec<_>>();
    // 岸边地表跟随主题：草地→水、火山→火（岩浆岸边烧伤）、冰窟→冰面。
    let water_surface: Handle<SurfaceAsset> =
        asset_server.load(content_asset::surface_path(arena.liquid_surface));
    for pos in puddles {
        commands.spawn(Surface {
            asset: water_surface.clone(),
            pos,
        });
    }
    let handle = voxel_assets.add(arena.asset);
    voxel_source.handles.push(handle.clone());
    assets.voxel = Some(handle);

    // 程序化地图从第 3 幕开始（1/2 幕是手写图）：Boss 按幕换成不同主题。
    let (boss_id, boss_title) = boss_for_act(act_index);
    // 5 波递增难度：狼群 → 弓手/盾卫 → 混合，最后一波 4 个敌人。
    let scenario = ScenarioAsset {
        id: format!("gen:{seed}"),
        name: format!(
            "Procedural {} / {} (seed {seed})",
            style.label(),
            theme.label()
        ),
        voxel: "procedural".to_string(),
        player: SpawnSpec {
            npc: "player_pyromancer".to_string(),
            at: at(player),
            boss: false,
        },
        waves: vec![
            WaveSpec {
                log: "Wave 1: 2 wolves enter the dark".to_string(),
                enemies: vec![spawn("wolf", 0.50), spawn("wolf", 0.62)],
            },
            WaveSpec {
                log: "Wave 2: Goblin Archer and Shield Guard emerge".to_string(),
                enemies: {
                    let mut enemies =
                        vec![spawn("goblin_archer", 0.72), spawn("shield_guard", 0.85)];
                    // 主题变体：火山混火猎犬、冰窟混霜灵、废墟混盾卫（各有战术身份）。
                    match theme {
                        voxel::generator::ArenaTheme::Ember => {
                            enemies.push(spawn("ember_hound", 0.65));
                        }
                        voxel::generator::ArenaTheme::Frost => {
                            enemies.push(spawn("frost_wisp", 0.78));
                        }
                        voxel::generator::ArenaTheme::Ruin => {
                            enemies.push(spawn("goblin_shaman", 0.68));
                        }
                        voxel::generator::ArenaTheme::Void => {
                            enemies.push(spawn("abyss_spawn", 0.60));
                        }
                        voxel::generator::ArenaTheme::Verdant => {}
                    }
                    if act_index >= 14 {
                        // 第 15 幕起：主题波也混入深渊爬行者（高速心智压力）。
                        enemies.push(spawn("abyss_spawn", 0.55));
                    }
                    if act_index >= 23 {
                        // 第 24 幕起：主题波加入深渊圣堂武士（高护甲前排）。
                        enemies.push(spawn("abyss_templar", 0.45));
                    }
                    if act_index >= 28 {
                        // 第 29 幕起：主题波加入虚空织法者（后排持续伤害）。
                        enemies.push(spawn("void_weaver", 0.72));
                    }
                    enemies
                },
            },
            WaveSpec {
                log: "Wave 3: the pack circles - 3 wolves".to_string(),
                enemies: vec![
                    spawn("wolf", 0.90),
                    spawn("wolf", 0.95),
                    spawn("wolf", 0.99),
                ],
            },
            WaveSpec {
                log: "Wave 4: elite archers pin you down".to_string(),
                enemies: {
                    let mut enemies = vec![
                        spawn("goblin_archer_elite", 0.55),
                        spawn("ember_acolyte", 0.80),
                        spawn("shield_guard_elite", 0.93),
                    ];
                    match theme {
                        voxel::generator::ArenaTheme::Ember => {
                            enemies.push(spawn("ember_hound", 0.62));
                        }
                        voxel::generator::ArenaTheme::Frost => {
                            enemies.push(spawn("frost_wisp", 0.70));
                        }
                        voxel::generator::ArenaTheme::Ruin => {
                            enemies.push(spawn("ruin_sentinel", 0.72));
                        }
                        voxel::generator::ArenaTheme::Void => {
                            enemies.push(spawn("abyss_stalker", 0.75));
                            enemies.push(spawn("void_wraith", 0.68));
                        }
                        voxel::generator::ArenaTheme::Verdant => {}
                    }
                    if act_index >= 14 {
                        // 第 15 幕起：主题波也混入深渊爬行者（高速心智压力）。
                        enemies.push(spawn("abyss_spawn", 0.55));
                    }
                    if act_index >= 23 {
                        // 第 24 幕起：主题波加入深渊圣堂武士（高护甲前排）。
                        enemies.push(spawn("abyss_templar", 0.45));
                    }
                    if act_index >= 28 {
                        // 第 29 幕起：主题波加入虚空织法者（后排持续伤害）。
                        enemies.push(spawn("void_weaver", 0.72));
                    }
                    enemies
                },
            },
            WaveSpec {
                log: "Wave 5: final guard - elites hold the line".to_string(),
                enemies: vec![
                    spawn("shield_guard_elite", 0.60),
                    spawn("goblin_archer_elite", 0.75),
                    spawn("wolf_elite", 0.88),
                    spawn("ember_acolyte", 0.97),
                ],
            },
            WaveSpec {
                log: format!("Wave 6: the {} rises", boss_title),
                enemies: {
                    let mut enemies = vec![
                        spawn(boss_id, 0.70),
                        spawn("goblin_archer_elite", 0.50),
                        spawn("shield_guard_elite", 0.95),
                    ];
                    // 深层（第 6 幕起）Boss 带额外护卫：越深越难清场。
                    if act_index >= 5 {
                        enemies.push(spawn("ember_hound", 0.42));
                    }
                    if act_index >= 7 {
                        enemies.push(spawn("frost_wisp", 0.35));
                    }
                    if act_index >= 9 {
                        // 深渊（第 10 幕起）：Boss 波追加心智 AoE 使者。
                        enemies.push(spawn("abyss_herald", 0.30));
                    }
                    if act_index >= 14 {
                        // 深渊之下（第 15 幕起）：Boss 波再加一只高速爬行者。
                        enemies.push(spawn("abyss_spawn", 0.50));
                    }
                    if act_index >= 12 {
                        // 深渊深层：深渊猎手（近远双修）。
                        enemies.push(spawn("abyss_stalker", 0.60));
                    }
                    if act_index >= 19 {
                        // 双护卫（第 20 幕起）：再补一组猎犬 + 爬行者 + 怨灵。
                        enemies.push(spawn("ember_hound", 0.88));
                        enemies.push(spawn("void_wraith", 0.90));
                        enemies.push(spawn("abyss_spawn", 0.92));
                    }
                    if act_index >= 29 {
                        // 终局（第 30 幕起）：双 Boss（主 Boss 的轮换搭档）。
                        enemies.push(spawn(second_boss_for(boss_id), 0.97));
                    }
                    if act_index >= 33 {
                        // 第 34 幕起：Boss 波再补一名深渊圣堂武士（高护甲前排）。
                        enemies.push(spawn("abyss_templar", 0.85));
                    }
                    if act_index >= 38 {
                        // 第 39 幕起：Boss 波再补一名虚空织法者（后排诅咒）。
                        enemies.push(spawn("void_weaver", 0.62));
                    }
                    if act_index >= 49 {
                        // 核心形态（第 50 幕起）：三 Boss 同场，终局分水岭。
                        enemies.push(spawn(
                            third_boss_for(boss_id, second_boss_for(boss_id)),
                            0.99,
                        ));
                    }
                    enemies
                },
            },
        ],
    };
    load_scene_npcs(asset_server, &scenario, assets);
    assets.scenario_data = Some(scenario);
}

/// 把场景引用的 NPC 全部加入加载表（玩家 + 每波敌人，同 id 只加载一次）。
fn load_scene_npcs(asset_server: &AssetServer, scenario: &ScenarioAsset, assets: &mut ArenaAssets) {
    // 场景默认职业 + 所有可选职业都先加载（`--class` 换职业时不用等第二次加载）。
    let mut npc_ids: Vec<&str> = vec![scenario.player.npc.as_str()];
    npc_ids.extend(
        app_core::PlayerClass::ALL
            .iter()
            .map(|class| class.npc_id()),
    );
    for wave in &scenario.waves {
        for spawn in &wave.enemies {
            npc_ids.push(spawn.npc.as_str());
        }
    }
    for npc_id in npc_ids {
        assets
            .npc_patches
            .entry(npc_id.to_string())
            .or_insert_with(|| asset_server.load(npc_path(npc_id)));
    }
}
// ---------------------------------------------------------------------------
// 生成
// ---------------------------------------------------------------------------

/// 召唤落点（纯函数）：以 `origin` 为中心、切比雪夫半径 `radius` 内挑 `count` 个
/// 不在 `occupied` 且 `walkable` 的格子（由内向外固定扫描顺序，结果可复现）。
pub fn summon_tiles(
    origin: TilePos,
    radius: u8,
    count: usize,
    occupied: &HashSet<TilePos>,
    walkable: impl Fn(TilePos) -> bool,
) -> Vec<TilePos> {
    let radius = i32::from(radius);
    let mut out = Vec::new();
    'ring: for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx == 0 && dy == 0 {
                continue;
            }
            // 只在切比雪夫环上取（由内向外由半径循环保证不了，这里按距离平方排序后续再稳定）。
            let pos = TilePos::new(origin.x + dx, origin.y + dy);
            if occupied.contains(&pos) || !walkable(pos) {
                continue;
            }
            out.push(pos);
            if out.len() >= count {
                break 'ring;
            }
        }
    }
    // 稳定排序：近的先占（同距离按固定扫描顺序，不引入随机）。
    out.sort_by_key(|pos| (pos.x - origin.x).abs() + (pos.y - origin.y).abs());
    out
}
/// 生成单位实体：`ScenePatchInstance` 会在资产（含依赖）就绪后把 NPC 组件补到**根实体**上。
///
/// `Footprint` 先放好，这样在资产加载完成之前，移动/AI 已能按格行动（组件缺失时系统自然跳过）。
fn spawn_unit(
    commands: &mut Commands,
    patch: Handle<ScenePatch>,
    spawn: &SpawnSpec,
    look: UnitLook,
    enemy: bool,
) -> Entity {
    let pos = TilePos::new(spawn.at[0], spawn.at[1]);
    let mut entity = commands.spawn((
        ScenePatchInstance(patch),
        Footprint::single(pos),
        RenderUnit(look),
        // 临时名字：NPC loader 会用内容里的 Name 覆盖它。
        Name::new(spawn.npc.clone()),
    ));
    if enemy {
        entity.insert(Enemy);
    }
    if spawn.boss {
        entity.insert((Boss, BossPhase(1)));
    }
    if spawn.npc.ends_with("_elite") {
        entity.insert(Elite);
    }
    entity.id()
}

/// 幕数缩放：第 3/4/5 幕新生成的敌人附带 `empower` 层数（攻防递增）。
fn act_enemy_scaling(
    arena: Res<ArenaState>,
    difficulty: Res<Difficulty>,
    mut commands: Commands,
    pending: Query<Entity, (With<Enemy>, Without<ActScaled>)>,
) {
    let stacks = act_enemy_power_stacks(arena.act).saturating_add(difficulty.enemy_stacks_bonus());
    if stacks == 0 {
        return;
    }
    // 直接写属性修正（而不是挂计时状态）：幕数缩放在整波内恒定，
    // 不依赖效果资产加载，也不会被豁免检定挡掉。
    let bonus = 2.0 * f32::from(stacks);
    for enemy in &pending {
        let mut entity = commands.entity(enemy);
        insert_stat_modifier(&mut entity, "strength", StatOp::Add, bonus);
        insert_stat_modifier(&mut entity, "armor", StatOp::Add, bonus);
        entity.try_insert(ActScaled);
    }
}
/// 词缀的属性修正（槽位固定两项；与 `EliteAffix` 一一对应）。
fn affix_stats(affix: EliteAffix) -> [(&'static str, f32); 2] {
    match affix {
        EliteAffix::Empowered => [("strength", 2.0), ("armor", 2.0)],
        EliteAffix::Rallying => [("strength", 3.0), ("armor", 1.0)],
        EliteAffix::Vital => [("constitution", 4.0), ("armor", 1.0)],
        EliteAffix::Swift => [("dexterity", 4.0), ("strength", 1.0)],
        EliteAffix::Hardened => [("armor", 3.0), ("willpower", 2.0)],
        EliteAffix::Bloodthirsty => [("strength", 2.0), ("constitution", 2.0)],
        EliteAffix::Volatile => [("strength", 2.0), ("dexterity", 2.0)],
        EliteAffix::Warded => [("willpower", 4.0), ("armor", 2.0)],
    }
}

/// 精英词缀：新生成的精英按实体种子获得一个增益（确定性，回放一致）。
///
/// 第 6 幕起（无尽深度）精英是「深层精英」：再叠一个不同的第二词缀，威胁更高。
fn apply_elite_affixes(
    mut commands: Commands,
    pending: Query<(Entity, &Name), (With<Elite>, Without<Affixed>)>,
    arena: Res<ArenaState>,
    mut log: ResMut<CombatLog>,
) {
    let deep = arena.act >= 6;
    for (entity, name) in &pending {
        let seed = entity.to_bits() as u32;
        let affix = elite_affix_for(seed);
        let mut entity_commands = commands.entity(entity);
        for (stat, value) in affix_stats(affix) {
            insert_stat_modifier(&mut entity_commands, stat, StatOp::Add, value);
        }
        entity_commands.try_insert(Affixed);
        entity_commands.try_insert(app_core::EliteAffixVisual(affix));
        let mut label = affix.label().to_string();
        if deep {
            // 第二词缀：深层专属 8 档池，相邻种子起扫到与第一档不同的那个。
            let second = (1..=8)
                .map(|offset| app_core::elite_affix_for_deep(seed.wrapping_add(offset)))
                .find(|candidate| *candidate != affix)
                .unwrap_or(app_core::elite_affix_for_deep(seed.wrapping_add(1)));
            if second != affix {
                for (stat, value) in affix_stats(second) {
                    insert_stat_modifier(&mut entity_commands, stat, StatOp::Add, value);
                }
                entity_commands.try_insert(app_core::EliteAffixVisualSecond(second));
                label = format!("{label}+{}", second.label());
            }
        }
        log.push(
            app_core::LogKind::System,
            format!("AFFIX: {} gains {}", display_name(name.as_str()), label),
        );
    }
}
/// 已应用幕数缩放的敌人（避免 `Added<Enemy>` 因资产未就绪而漏标）。
#[derive(Component, Debug, Clone, Copy)]
struct ActScaled;

/// 已应用精英词缀的敌人。
#[derive(Component)]
struct Affixed;

/// 召唤请求 → 在施法者周围生成 NPC（AI 档案 `summons` 行为 / Boss 阶段援军共用）。
fn handle_summons(
    mut requests: MessageReader<SummonRequest>,
    assets: Res<ArenaAssets>,
    world: Res<VoxelWorld>,
    footprints: Query<&Footprint>,
    mut commands: Commands,
    mut log: ResMut<CombatLog>,
) {
    if requests.is_empty() {
        return;
    }
    let mut occupied: HashSet<TilePos> = footprints
        .iter()
        .map(|footprint| footprint.origin)
        .collect();
    for request in requests.read() {
        let origin = footprints
            .get(request.caster)
            .ok()
            .map(|footprint| footprint.origin)
            .unwrap_or(TilePos::new(0, 0));
        let Some(patch) = assets.npc_patch(&request.npc) else {
            continue;
        };
        let tiles = summon_tiles(
            origin,
            request.radius,
            usize::from(request.count),
            &occupied,
            |pos| world.is_walkable(pos),
        );
        let mut spawned = 0;
        for pos in tiles {
            occupied.insert(pos);
            let spawn = SpawnSpec {
                npc: request.npc_id.clone(),
                at: [pos.x, pos.y],
                boss: false,
            };
            spawn_unit(
                &mut commands,
                patch.clone(),
                &spawn,
                look_for_npc(&request.npc_id),
                true,
            );
            spawned += 1;
        }
        if spawned > 0 {
            log.push(
                app_core::LogKind::System,
                format!("SUMMON: +{spawned} {}", request.npc_id),
            );
        }
    }
}

/// Boss 阶段机制：血量跌破 66% / 33% 时触发一次（召唤援军 / 狂暴）。
fn boss_phase_system(
    mut commands: Commands,
    assets: Res<ArenaAssets>,
    world: Res<VoxelWorld>,
    difficulty: Res<Difficulty>,
    mut bosses: Query<(Entity, PoolView<Health>, &mut BossPhase), With<Boss>>,
    footprints: Query<&Footprint>,
    mut effects: MessageWriter<ApplyEffect>,
    mut sfx: MessageWriter<crate::gameplay::BossPhaseChanged>,
    mut log: ResMut<CombatLog>,
    mut converged_act: Local<Option<usize>>,
    mut apotheosis_act: Local<Option<usize>>,
    mut apotheosis_sfx: MessageWriter<app_core::TriadApotheosis>,
) {
    // 三 Boss 联动需要在可变遍历中拿到全体 Boss：先收集实体（不可变借用到此结束）。
    let boss_entities: Vec<Entity> = bosses.iter().map(|(entity, _, _)| entity).collect();
    for (entity, health, mut phase) in &mut bosses {
        let max = health.max().to_f32().max(1.0);
        let percent = health.current().to_f32() / max;
        let want = if percent <= 0.33 {
            3
        } else if percent <= 0.66 {
            2
        } else {
            1
        };
        if want <= phase.0 {
            continue;
        }
        phase.0 = want;
        sfx.write(crate::gameplay::BossPhaseChanged { phase: want });
        let origin = footprints
            .get(entity)
            .ok()
            .map(|footprint| footprint.origin)
            .unwrap_or(TilePos::new(0, 0));
        match want {
            2 => {
                effects.write(ApplyEffect {
                    target: entity,
                    effect: assets.boss_buff.clone(),
                    stacks: 1,
                    power: value::Milli::from_int(500),
                    kind: damage_loader::PowerKind::Spell,
                });
                // 在 Boss 周围 2 格内找最多 2 个空位召唤弓手精英。
                let occupied: HashSet<TilePos> = footprints
                    .iter()
                    .map(|footprint| footprint.origin)
                    .collect();
                let mut summoned = 0;
                'ring: for dy in -2..=2 {
                    for dx in -2..=2 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let pos = TilePos::new(origin.x + dx, origin.y + dy);
                        if occupied.contains(&pos) || !world.is_walkable(pos) {
                            continue;
                        }
                        let Some(patch) = assets.npc("goblin_archer_elite") else {
                            break 'ring;
                        };
                        let spawn = SpawnSpec {
                            npc: "goblin_archer_elite".to_string(),
                            at: [pos.x, pos.y],
                            boss: false,
                        };
                        spawn_unit(&mut commands, patch, &spawn, UnitLook::GoblinArcher, true);
                        summoned += 1;
                        if summoned >= 2 + difficulty.boss_summon_extra() {
                            break 'ring;
                        }
                    }
                }
                log.push(
                    app_core::LogKind::System,
                    format!("BOSS PHASE 2 - the warlord calls for aid! (+{summoned} archers)"),
                );
            }
            3 => {
                effects.write(ApplyEffect {
                    target: entity,
                    effect: assets.reward_empower.clone(),
                    stacks: 1,
                    power: value::Milli::from_int(500),
                    kind: damage_loader::PowerKind::Spell,
                });
                log.push(
                    app_core::LogKind::System,
                    "BOSS PHASE 3 - ENRAGED!".to_string(),
                );
                // 三 Boss 联动（第 50 幕起）：任一 Boss 进入阶段 3 → 全队压迫 +2 层。
                if assets.act_index >= 49 {
                    for &ally in &boss_entities {
                        effects.write(ApplyEffect {
                            target: ally,
                            effect: assets.boss_buff.clone(),
                            stacks: 2,
                            power: value::Milli::from_int(500),
                            kind: damage_loader::PowerKind::Spell,
                        });
                    }
                    log.push(
                        app_core::LogKind::System,
                        "TRIAD LINK - ALL BOSSES SURGE".to_string(),
                    );
                }
            }
            _ => {}
        }
    }

    // 三王共鸣（第 50 幕起·第二段）：三个 Boss 全部进入阶段 3 时，全队 +3 层压迫并召唤怨灵。
    // 每幕只触发一次（`converged_act` 记住幕次）。
    if assets.act_index >= 49 && *converged_act != Some(assets.act_index) {
        let phases: Vec<u8> = bosses.iter().map(|(_, _, phase)| phase.0).collect();
        if triad_all_enraged(&phases) {
            *converged_act = Some(assets.act_index);
            for &ally in &boss_entities {
                effects.write(ApplyEffect {
                    target: ally,
                    effect: assets.boss_buff.clone(),
                    stacks: 3,
                    power: value::Milli::from_int(500),
                    kind: damage_loader::PowerKind::Spell,
                });
            }
            let origin = boss_entities
                .first()
                .and_then(|entity| footprints.get(*entity).ok())
                .map(|footprint| footprint.origin)
                .unwrap_or(TilePos::new(0, 0));
            let occupied: HashSet<TilePos> = footprints
                .iter()
                .map(|footprint| footprint.origin)
                .collect();
            let mut summoned = 0;
            'converge: for dy in -3i32..=3 {
                for dx in -3i32..=3 {
                    if dx.abs() + dy.abs() != 3 {
                        continue;
                    }
                    let pos = TilePos::new(origin.x + dx, origin.y + dy);
                    if occupied.contains(&pos) || !world.is_walkable(pos) {
                        continue;
                    }
                    let Some(patch) = assets.npc("void_wraith") else {
                        break 'converge;
                    };
                    let spawn = SpawnSpec {
                        npc: "void_wraith".to_string(),
                        at: [pos.x, pos.y],
                        boss: false,
                    };
                    spawn_unit(&mut commands, patch, &spawn, UnitLook::GoblinArcher, true);
                    summoned += 1;
                    if summoned >= 3 {
                        break 'converge;
                    }
                }
            }
            log.push(
                app_core::LogKind::System,
                format!("TRIAD CONVERGENCE - FINAL FORM (+{summoned} wraiths)"),
            );
        }
    }

    // 三王共鸣后的终极技（第三段）：共鸣已发生且任一 Boss 血量 <20% 时，
    // 全体 +5 层压迫并再召唤 2 只怨灵，每幕一次。
    if assets.act_index >= 49
        && *apotheosis_act != Some(assets.act_index)
        && converged_act.is_some()
    {
        let min_hp_ratio = bosses
            .iter()
            .map(|(_, health, _)| {
                let max = health.max().to_f32().max(1.0);
                health.current().to_f32() / max
            })
            .fold(1.0_f32, f32::min);
        if triad_apotheosis_ready(converged_act.is_some(), min_hp_ratio) {
            *apotheosis_act = Some(assets.act_index);
            apotheosis_sfx.write(app_core::TriadApotheosis);
            for &ally in &boss_entities {
                effects.write(ApplyEffect {
                    target: ally,
                    effect: assets.boss_buff.clone(),
                    stacks: 5,
                    power: value::Milli::from_int(500),
                    kind: damage_loader::PowerKind::Spell,
                });
            }
            let origin = boss_entities
                .first()
                .and_then(|entity| footprints.get(*entity).ok())
                .map(|footprint| footprint.origin)
                .unwrap_or(TilePos::new(0, 0));
            let occupied: HashSet<TilePos> = footprints
                .iter()
                .map(|footprint| footprint.origin)
                .collect();
            let mut summoned = 0;
            'apotheosis: for dy in -3i32..=3 {
                for dx in -3i32..=3 {
                    if dx.abs() + dy.abs() != 2 {
                        continue;
                    }
                    let pos = TilePos::new(origin.x + dx, origin.y + dy);
                    if occupied.contains(&pos) || !world.is_walkable(pos) {
                        continue;
                    }
                    let Some(patch) = assets.npc("void_wraith") else {
                        break 'apotheosis;
                    };
                    let spawn = SpawnSpec {
                        npc: "void_wraith".to_string(),
                        at: [pos.x, pos.y],
                        boss: false,
                    };
                    spawn_unit(&mut commands, patch, &spawn, UnitLook::GoblinArcher, true);
                    summoned += 1;
                    if summoned >= 2 {
                        break 'apotheosis;
                    }
                }
            }
            log.push(
                app_core::LogKind::System,
                format!("TRIAD APOTHEOSIS - THE END APPROACHES (+{summoned} wraiths)"),
            );
        }
    }
}

/// 三王共鸣判定：至少 3 个 Boss 且全部进入阶段 3。
fn triad_all_enraged(phases: &[u8]) -> bool {
    phases.len() >= 3 && phases.iter().all(|phase| *phase >= 3)
}

/// 终极技判定：共鸣已发生，且（任一）Boss 血量低于 20%。
fn triad_apotheosis_ready(converged: bool, min_hp_ratio: f32) -> bool {
    converged && min_hp_ratio < 0.2
}
/// 压力测试用：在玩家周围空地生成 `count` 个敌人（狼），返回实际生成数。
///
/// 只给 `--stress` 用；正常游玩不会调用。生成失败（资产未加载/找不到空地）返回 0。
pub fn spawn_stress_enemies(
    commands: &mut Commands,
    assets: &ArenaAssets,
    world: &VoxelWorld,
    players: &[TilePos],
    count: u32,
) -> usize {
    let Some(patch) = assets.npc("wolf") else {
        return 0;
    };
    let center = players.first().copied().unwrap_or(TilePos::new(0, 0));
    // 地图包围盒（体素已有格子范围），避免刷到地图外。
    let mut min = TilePos::new(i32::MAX, i32::MAX);
    let mut max = TilePos::new(i32::MIN, i32::MIN);
    for (pos, _) in world.cells() {
        min = TilePos::new(min.x.min(pos.x), min.y.min(pos.y));
        max = TilePos::new(max.x.max(pos.x), max.y.max(pos.y));
    }
    let occupied: HashSet<TilePos> = players.iter().copied().collect();
    // 半径逐圈放大，直到凑够数量或扫完地图。
    let mut spawned = 0;
    let mut radius = 2u8;
    while spawned < count as usize && radius <= 12 {
        let want = count as usize - spawned;
        let tiles = summon_tiles(center, radius, want, &occupied, |pos| {
            pos.x >= min.x
                && pos.y >= min.y
                && pos.x <= max.x
                && pos.y <= max.y
                && world.is_walkable(pos)
        });
        for pos in tiles {
            let spawn = SpawnSpec {
                npc: "wolf".to_string(),
                at: [pos.x, pos.y],
                boss: false,
            };
            spawn_unit(commands, patch.clone(), &spawn, UnitLook::Wolf, true);
            spawned += 1;
        }
        radius += 2;
    }
    spawned
}

/// 精英狩猎词条：某只普通敌人是否升为精英（确定性哈希，同 seed 同结果）。
fn should_spawn_elite(wave_index: usize, index: usize, at_x: i32, elite_chance: f32) -> bool {
    if elite_chance <= 0.0 {
        return false;
    }
    let roll = (wave_index as u32)
        .wrapping_mul(7_919)
        .wrapping_add((index as u32).wrapping_mul(104_729))
        .wrapping_add(at_x.unsigned_abs())
        % 100;
    roll < (elite_chance * 100.0).round() as u32
}
/// 生成一波敌人（`wave_index` 0 起）。
fn spawn_wave(
    commands: &mut Commands,
    assets: &ArenaAssets,
    world: &VoxelWorld,
    extra: u8,
    wave_index: usize,
    elite_chance: f32,
) -> usize {
    let Some(scenario) = assets.scenario_data.as_ref() else {
        return 0;
    };
    let Some(wave) = scenario.wave(wave_index) else {
        return 0;
    };
    let mut spawned = 0;
    for (index, spawn) in wave.enemies.iter().enumerate() {
        let Some(patch) = assets.npc(&spawn.npc) else {
            continue;
        };
        let look = look_for_npc(&spawn.npc);
        let entity = spawn_unit(commands, patch, spawn, look, true);
        // 挑战词条「精英狩猎」：按确定性哈希把部分普通敌人升为精英（Boss 不参与）。
        if !spawn.boss && should_spawn_elite(wave_index, index, spawn.at[0], elite_chance) {
            commands.entity(entity).insert(Elite);
        }
        spawned += 1;
    }
    // 挑战词条「虫群」：每波额外刷 `extra` 只狼（找波次中心附近的空可走格）。
    if extra > 0
        && let Some(patch) = assets.npc("wolf")
    {
        let center = wave
            .enemies
            .first()
            .map(|spawn| TilePos::new(spawn.at[0], spawn.at[1]))
            .unwrap_or(TilePos::new(0, 0));
        // 已占用格：本波所有预设敌人位置（避免叠在同格）。
        let occupied: HashSet<TilePos> = wave
            .enemies
            .iter()
            .map(|spawn| TilePos::new(spawn.at[0], spawn.at[1]))
            .collect();
        // 地图包围盒（体素里已有的格子范围），避免刷到地图外。
        let mut min = TilePos::new(i32::MAX, i32::MAX);
        let mut max = TilePos::new(i32::MIN, i32::MIN);
        for (pos, _) in world.cells() {
            min = TilePos::new(min.x.min(pos.x), min.y.min(pos.y));
            max = TilePos::new(max.x.max(pos.x), max.y.max(pos.y));
        }
        let tiles = summon_tiles(center, 4, usize::from(extra), &occupied, |pos| {
            pos.x >= min.x
                && pos.y >= min.y
                && pos.x <= max.x
                && pos.y <= max.y
                && world.is_walkable(pos)
        });
        for pos in tiles {
            let spawn = SpawnSpec {
                npc: "wolf".to_string(),
                at: [pos.x, pos.y],
                boss: false,
            };
            spawn_unit(commands, patch.clone(), &spawn, UnitLook::Wolf, true);
            spawned += 1;
        }
    }
    spawned
}

/// 体素装好后生成玩家 + 第 1 波，并按体素包围盒写入 `ArenaBounds`。
fn spawn_arena(
    mut commands: Commands,
    mut assets: ResMut<ArenaAssets>,
    plan: Res<RunPlan>,
    world: Res<VoxelWorld>,
    mut state: ResMut<ArenaState>,
    mut tracker: ResMut<WaveTracker>,
    mut players: Query<(Entity, &mut Footprint), (With<Player>, Without<PendingDespawn>)>,
    pending: Query<Entity, (With<Player>, With<PendingDespawn>)>,
    choice: Option<Res<ClassChoice>>,
    challenges: Option<Res<ChallengeMods>>,
    mut log: ResMut<CombatLog>,
    time: Res<Time>,
) {
    if assets.player_spawned || world.is_empty() {
        return;
    }
    let Some(scenario) = assets.scenario_data.clone() else {
        return;
    };
    // 职业决定用哪个玩家 NPC 数据（场景里的 player.npc 只是默认值）。
    let class = choice.map_or(app_core::PlayerClass::Pyromancer, |choice| choice.0);
    let player_npc = class.npc_id().to_string();
    let Some(player_patch) = assets.npc(&player_npc) else {
        return;
    };

    // 可移动边界 = 已装载体素格子的包围盒（数据驱动，不硬编码地图尺寸）。
    let mut min = TilePos::new(i32::MAX, i32::MAX);
    let mut max = TilePos::new(i32::MIN, i32::MIN);
    for (pos, _) in world.cells() {
        min.x = min.x.min(pos.x);
        min.y = min.y.min(pos.y);
        max.x = max.x.max(pos.x);
        max.y = max.y.max(pos.y);
    }
    commands.insert_resource(ArenaBounds { min, max });

    // 玩家也走 NPC 场景 loader（M1 过渡）；关键组件由 loader 补齐。
    // 幕切换时玩家实体已存在：只把它传送到新地图出生点（不重复生成，避免两个 Player）。
    let player_at = TilePos::new(scenario.player.at[0], scenario.player.at[1]);
    // 重开时旧玩家先进入宽限期（`PendingDespawn`）：等它真正销毁后再生成新玩家，
    // 否则会同时存在两个 `Player`，`single()` 全部失败。
    if let Some(player) = pending.iter().next() {
        // 把旧玩家留在原地（已隐藏），等 flush_pending_despawns 销毁后本系统再继续。
        commands.entity(player).insert(Visibility::Hidden);
        return;
    }
    if let Ok((player, mut footprint)) = players.single_mut() {
        footprint.origin = player_at;
        commands.entity(player).remove::<CastState>();
    } else {
        let player = spawn_unit(
            &mut commands,
            player_patch,
            &scenario.player,
            player_look(class),
            false,
        );
        commands.entity(player).insert(Player);
    }
    let extra_enemies = challenges.as_deref().map_or(0, |mods| mods.extra_enemies);
    let elite_chance = challenges.as_deref().map_or(0.0, |mods| mods.elite_chance);
    spawn_wave(
        &mut commands,
        &assets,
        &world,
        extra_enemies,
        0,
        elite_chance,
    );

    assets.player_spawned = true;
    tracker.spawned_waves = 1;
    state.total_waves = scenario.wave_count() as u32;
    state.act = (assets.act_index + 1) as u32;
    state.theme = assets.theme.label().to_string();
    state.act_count = plan.acts.len() as u32;
    tracker.wave_started_at = Some(time.elapsed_secs());
    state.wave = 1;

    if let Some(wave) = scenario.wave(0)
        && !wave.log.is_empty()
    {
        log.push(app_core::LogKind::System, wave.log.clone());
    }
}

/// 启动时读取跨局 meta 档案（不存在 = 全 0 的新档案）。
fn load_meta_profile(
    path: Res<ProfilePath>,
    mut meta: ResMut<MetaState>,
    mut audio: ResMut<AudioSettings>,
    mut color: ResMut<ColorMode>,
    color_override: Option<Res<ColorModeOverride>>,
    mut log: ResMut<CombatLog>,
) {
    if meta.loaded {
        return;
    }
    match std::fs::read_to_string(&path.0) {
        Ok(text) => match serde_json::from_str::<MetaProfile>(&text) {
            Ok(profile) => {
                audio.muted = profile.sfx_muted;
                // `--colorblind` 优先于档案记忆值（命令行显式指定）。
                color.0 = color_override
                    .as_deref()
                    .map_or(profile.color_vision, |over| over.0);
                meta.profile = profile;
            }
            Err(error) => {
                log.push(
                    app_core::LogKind::Info,
                    format!("META: profile parse failed: {error}"),
                );
            }
        },
        Err(_) => {
            // 首次运行：没有档案是正常状态，不打扰玩家。
        }
    }
    meta.loaded = true;
}

/// 新局起始：按 meta 解锁给起始金币 / 余烬传承，并把 runs_started +1 落盘。
#[expect(
    clippy::too_many_arguments,
    reason = "起始加成 + 延迟传承一体：要同时读档案/金币/资产/玩家，显式展开便于核对"
)]
fn apply_meta_start(
    path: Res<ProfilePath>,
    mut meta: ResMut<MetaState>,
    mut gold: ResMut<Gold>,
    assets: Res<ArenaAssets>,
    effect_assets: Res<Assets<EffectAsset>>,
    arena: Res<ArenaState>,
    players: Query<Entity, (With<Player>, With<Effects>)>,
    mut difficulty: ResMut<Difficulty>,
    mut effects: MessageWriter<ApplyEffect>,
    mut log: ResMut<CombatLog>,
) {
    if !meta.loaded || arena.cleared || arena.failed {
        return;
    }
    // ① 本局第一帧：应用起始金币并计数（只做一次）。
    if !meta.applied {
        if !difficulty.unlocked(&meta.profile) {
            *difficulty = Difficulty::Normal;
            log.push(
                app_core::LogKind::Info,
                "HARD locked - clear a run first (using NORMAL)".to_string(),
            );
        }
        let bonuses = meta_bonuses(&meta.profile);
        meta.profile.runs_started = meta.profile.runs_started.saturating_add(1);
        gold.0 = gold.0.saturating_add(bonuses.start_gold);
        meta.inheritance_pending = bonuses.inheritance;
        meta.applied = true;
        meta.dirty = true;
        if let Err(error) = write_meta_profile(&path.0, &meta.profile) {
            log.push(
                app_core::LogKind::Info,
                format!("META: save failed: {error}"),
            );
        }
    }
    // ② 余烬传承：等资产与玩家 `Effects` 组件就绪后补写 ApplyEffect（避免丢消息）。
    if meta.inheritance_pending == 0 || effect_assets.get(&assets.reward_inheritance).is_none() {
        return;
    }
    let Ok(player) = players.single() else {
        return;
    };
    effects.write(ApplyEffect {
        target: player,
        effect: assets.reward_inheritance.clone(),
        stacks: meta.inheritance_pending.min(u32::from(u8::MAX)) as u8,
        power: value::Milli::from_int(500),
        kind: damage_loader::PowerKind::Spell,
    });
    meta.inheritance_pending = 0;
}

/// 跨局进度追踪：最深幕/波、通关计数；有变化就落盘。
#[expect(
    clippy::too_many_arguments,
    reason = "跨局进度要同时看战局/战斗统计/掉落品质/难度与击杀消息，显式展开便于核对"
)]
fn track_meta_progress(
    season: Option<Res<app_core::SeasonRun>>,
    path: Res<ProfilePath>,
    mut meta: ResMut<MetaState>,
    players: Query<PoolView<Health>, With<Player>>,
    endless: Option<Res<app_core::EndlessMode>>,
    class_choice: Option<Res<ClassChoice>>,
    challenge_choice: Option<Res<ChallengeChoice>>,
    challenges: Option<Res<ChallengeMods>>,
    daily: Option<Res<app_core::DailyRun>>,
    arena: Res<ArenaState>,
    mut stats: ResMut<BattleStats>,
    quality: Res<GearQuality>,
    difficulty: Res<Difficulty>,
    mut unlocked_sfx: MessageWriter<crate::gameplay::AchievementUnlocked>,
    mut defeated: MessageReader<UnitDefeated>,
    mut log: ResMut<CombatLog>,
) {
    if !meta.loaded {
        return;
    }
    // 通关瞬间记录血量百分比（UNTOUCHED 成就用；只记第一次）。
    if arena.cleared
        && stats.clear_hp_percent == 0
        && let Ok(view) = players.single()
    {
        let max = view.max().to_f32().max(1.0);
        let percent = (view.current().to_f32() / max * 100.0).round() as u32;
        stats.clear_hp_percent = percent.min(100);
    }
    // 成就：每次击杀/阶段推进都评估一遍，新解锁的写入档案并写日志。
    let mut boss_kills_now = 0u32;
    for event in defeated.read() {
        if !event.hostile {
            continue;
        }
        if event.boss {
            meta.boss_killed = true;
            boss_kills_now += 1;
            stats.boss_kills_run = stats.boss_kills_run.saturating_add(1);
        }
        if event.elite {
            stats.elites_killed = stats.elites_killed.saturating_add(1);
        }
        if event.name == "Abyss Spawn" {
            stats.abyss_spawns_killed = stats.abyss_spawns_killed.saturating_add(1);
        }
    }
    if boss_kills_now > 0 {
        meta.profile.boss_kills = meta.profile.boss_kills.saturating_add(boss_kills_now);
        meta.dirty = true;
    }
    let gear_slots = [quality.weapon, quality.armor, quality.accessory]
        .into_iter()
        .flatten()
        .count() as u32;
    let unlocked = app_core::evaluate_achievements(app_core::AchievementInput {
        best_act: arena.act,
        best_chain: stats.best_chain,
        nine_lives: stats.nine_lives,
        perfects: stats.perfects,
        gold_earned: stats.gold_earned,
        boss_killed: meta.boss_killed,
        gear_slots,
        cleared: arena.cleared,
        hard: *difficulty == Difficulty::Hard,
        endless: endless.as_deref().is_some_and(|mode| mode.0),
        challenges: challenge_choice
            .as_deref()
            .map_or(0, |choice| choice.0.len() as u32),
        boss_kills: meta.profile.boss_kills,
        shields_broken: stats.shields_broken,
        events_resolved: stats.events_resolved,
        consumables_used: stats.consumables_used,
        curses_equipped: stats.curses_equipped,
        curse_tier: app_core::curse_tier(stats.curses_equipped),
        daily: daily.is_some(),
        season: season.is_some(),
        relics: u32::try_from(meta.profile.relics.len()).unwrap_or(0),
        max_hit: stats.max_hit,
        daily_streak: meta.profile.daily_streak,
        clear_hp_percent: stats.clear_hp_percent,
        ember_cleared: meta
            .profile
            .cleared_themes
            .iter()
            .any(|theme| theme == "EMBER"),
        frost_cleared: meta
            .profile
            .cleared_themes
            .iter()
            .any(|theme| theme == "FROST"),
        ruin_cleared: meta
            .profile
            .cleared_themes
            .iter()
            .any(|theme| theme == "RUIN"),
        elite_hunt_cleared: arena.cleared
            && challenge_choice
                .as_deref()
                .is_some_and(|choice| choice.0.iter().any(|id| id == "elite_hunt")),
        multi_trial_cleared: arena.cleared
            && challenge_choice
                .as_deref()
                .is_some_and(|choice| choice.0.len() >= 2),
        abyss_clear: arena.cleared && *difficulty == Difficulty::Abyss,
        triple_trial_cleared: arena.cleared
            && challenge_choice
                .as_deref()
                .is_some_and(|choice| choice.0.len() >= 3),
        elites_killed: stats.elites_killed,
        abyss_spawns_killed: stats.abyss_spawns_killed,
        bosses_killed: stats.boss_kills_run,
        abyss_difficulty: *difficulty == Difficulty::Abyss,
        crits: stats.crits,
        chain_covenant: app_core::has_event_flag(&meta.profile, "covenant"),
        chain_reward: app_core::has_event_flag(&meta.profile, "reward"),
        chain_verdict: app_core::has_event_flag(&meta.profile, "verdict"),
        chain_trinity: app_core::has_event_flag(&meta.profile, "covenant")
            && app_core::has_event_flag(&meta.profile, "reward")
            && app_core::has_event_flag(&meta.profile, "verdict"),
        mastery_max: app_core::PlayerClass::ALL
            .iter()
            .map(|class| app_core::class_mastery(&meta.profile, *class))
            .max()
            .unwrap_or(0),
    });
    for achievement in unlocked {
        if meta
            .profile
            .achievements
            .iter()
            .any(|id| id == achievement.id())
        {
            continue;
        }
        meta.profile.achievements.push(achievement.id().to_string());
        meta.dirty = true;
        unlocked_sfx.write(crate::gameplay::AchievementUnlocked {
            label: achievement.label().to_string(),
        });
        log.push(
            app_core::LogKind::System,
            format!("ACHIEVEMENT: {}", achievement.label()),
        );
    }
    // 走廊结束（通关或阵亡）时写入本地历史前 5（每局一次）。
    if (arena.cleared || arena.failed) && !meta.history_recorded && arena.act > 0 {
        let record = app_core::RunRecord {
            act: arena.act,
            wave: arena.wave,
            kills: stats.kills,
            cleared: arena.cleared,
            score: app_core::RunRecord::score_for(arena.act, arena.wave, stats.kills),
            class: class_choice
                .as_deref()
                .map_or_else(String::new, |choice| choice.0.id().to_string()),
            theme: theme_for_act(arena.act.saturating_sub(1) as usize)
                .label()
                .to_string(),
            trials: challenge_choice
                .as_deref()
                .map_or(0, |choice| choice.0.len() as u32),
        };
        app_core::record_run(&mut meta.profile, record);
        meta.history_recorded = true;
        meta.dirty = true;
    }
    if arena.act > meta.profile.best_act {
        meta.profile.best_act = arena.act;
        meta.dirty = true;
    }
    if arena.wave > meta.profile.best_wave {
        meta.profile.best_wave = arena.wave;
        meta.dirty = true;
    }
    if arena.cleared && !meta.clear_counted {
        // 记录通关主题（成就 & 档案展示；同一主题只记一次）。
        let cleared_theme = theme_for_act(arena.act.saturating_sub(1) as usize)
            .label()
            .to_string();
        if !meta.profile.cleared_themes.contains(&cleared_theme) {
            meta.profile.cleared_themes.push(cleared_theme);
            meta.dirty = true;
        }
        meta.profile.runs_cleared = meta.profile.runs_cleared.saturating_add(1);
        meta.clear_counted = true;
        meta.dirty = true;
        log.push(
            app_core::LogKind::System,
            format!(
                "META: clear #{} (runs {})",
                meta.profile.runs_cleared, meta.profile.runs_started
            ),
        );
    }
    // 一局结束（通关或阵亡）：金币收入折算成余烬，并只结算一次。
    if (arena.cleared || arena.failed) && !meta.run_finished {
        let base = app_core::embers_earned(meta.profile.gold_earned);
        // 挑战词条：结算余烬加成（多条相加）。
        let bonus = challenges.as_deref().map_or(0.0, |mods| mods.ember_bonus);
        // 诅咒等级：每级 +10% 结算余烬。
        let curse_mult =
            app_core::curse_tier_ember_multiplier(app_core::curse_tier(stats.curses_equipped));
        let earned = ((base as f32) * (1.0 + bonus) * curse_mult).round() as u32;
        meta.profile.embers = meta.profile.embers.saturating_add(earned);
        meta.run_finished = true;
        meta.dirty = true;
        log.push(
            app_core::LogKind::System,
            format!("META: +{earned} embers (total {})", meta.profile.embers),
        );
    }
    if !meta.dirty {
        return;
    }
    if let Err(error) = write_meta_profile(&path.0, &meta.profile) {
        log.push(
            app_core::LogKind::Info,
            format!("META: save failed: {error}"),
        );
        return;
    }
    meta.dirty = false;
}

/// 原子写：先写同目录临时文件再 rename，避免断电/崩溃留下半截文件。
///
/// `rename` 在同一文件系统内是原子的（Windows 上 `std::fs::rename` 覆盖已存在文件也成立），
/// 所以读取方看到的要么是旧整份、要么是新整份。
fn atomic_write(path: &std::path::Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, content).map_err(|error| error.to_string())?;
    std::fs::rename(&tmp, path).map_err(|error| {
        let _ = std::fs::remove_file(&tmp);
        error.to_string()
    })
}
/// meta 档案序列化到磁盘（自动建父目录）。
fn write_meta_profile(path: &std::path::Path, profile: &MetaProfile) -> Result<(), String> {
    let json = serde_json::to_string_pretty(profile).map_err(|error| error.to_string())?;
    atomic_write(path, &json)
}
/// 写存档：只允许波间安全点（无敌人、无奖励/商店待选、未结算）。
#[expect(
    clippy::too_many_arguments,
    reason = "存档要汇总地图/波次/金币/血量/技能等级，显式展开便于核对字段来源"
)]
fn handle_save_request(
    mut requests: MessageReader<SaveRequest>,
    path: Res<SavePath>,
    assets: Res<ArenaAssets>,
    plan: Res<RunPlan>,
    ready: Res<SceneReady>,
    arena: Res<ArenaState>,
    tracker: Res<WaveTracker>,
    gold: Res<Gold>,
    reward: Res<RewardOffer>,
    shop: Res<ShopOffer>,
    players: Query<(&Current<Health>, &TalentList), With<Player>>,
    levels: Query<&TalentLevel>,
    mut log: ResMut<CombatLog>,
) {
    for _ in requests.read() {
        if !ready.ready || arena.cleared || arena.failed {
            log.push(app_core::LogKind::Info, "SAVE: unavailable".to_string());
            continue;
        }
        // 商店/奖励面板期间不存（避免把"待选择"状态写进存档）。
        if reward.is_active() || shop.is_active() {
            log.push(
                app_core::LogKind::Info,
                "SAVE: finish reward/shop first".to_string(),
            );
            continue;
        }
        let Ok((health, list)) = players.single() else {
            continue;
        };
        let save = RunSave {
            map_id: assets
                .map_id
                .clone()
                .unwrap_or_else(|| plan.acts.first().cloned().unwrap_or_default()),
            act: arena.act.max(1),
            wave: (tracker.spawned_waves as u32).max(1),
            gold: gold.0,
            player_hp: health.current().to_int(),
            talent_levels: list
                .collection()
                .iter()
                .map(|instance| levels.get(*instance).map_or(1, |level| level.0))
                .collect(),
        };
        let result = write_save(&path.0, &save);
        match result {
            Ok(()) => log.push(
                app_core::LogKind::System,
                format!("SAVED: wave {} cleared, gold {}", save.wave, save.gold),
            ),
            Err(error) => log.push(app_core::LogKind::Info, format!("SAVE failed: {error}")),
        }
    }
}

/// 读存档到内存；场景就绪后由 [`apply_pending_load`] 应用。
fn handle_load_request(
    mut requests: MessageReader<LoadRequest>,
    path: Res<SavePath>,
    mut pending: ResMut<PendingLoad>,
    mut log: ResMut<CombatLog>,
) {
    for _ in requests.read() {
        match read_save(&path.0) {
            Ok(save) => {
                // 跨幕/跨图读档会在 apply_pending_load 里先切场景再应用数值。
                pending.0 = Some(save);
                log.push(app_core::LogKind::System, "LOAD: applying...".to_string());
            }
            Err(error) => log.push(app_core::LogKind::Info, format!("LOAD failed: {error}")),
        }
    }
}

/// 应用已读取的存档：判断是否需要换幕，并把存档登记给 `apply_loaded_save` 应用数值。
fn apply_pending_load(
    mut pending: ResMut<PendingLoad>,
    mut pending_scene: ResMut<PendingLoadScene>,
    mut pending_act: ResMut<PendingAct>,
    ready: Res<SceneReady>,
    assets: Res<ArenaAssets>,
    arena: Res<ArenaState>,
    mut log: ResMut<CombatLog>,
) {
    if !ready.ready {
        return;
    }
    let Some(save) = pending.0.take() else {
        return;
    };
    // 同一幕：登记给第二段应用即可。
    if Some(save.map_id.clone()) == assets.map_id && save.act == arena.act {
        pending_scene.0 = Some(save);
        return;
    }
    // 跨幕/跨图：交给 advance_act 走标准换幕流程（清场/清体素/换地图），
    // 新场景就绪后由 apply_loaded_save 覆盖金币/血量/技能等级/波次。
    let next = save.act.saturating_sub(1) as usize;
    log.push(
        app_core::LogKind::System,
        format!("LOAD: switching to act {} ({})", save.act, save.map_id),
    );
    pending_act.0 = Some(next);
    pending_scene.0 = Some(save);
}
/// 读档第二段：目标幕的场景与第 1 波就绪后，把存档数值（金币/血量/技能等级/波次）应用上去。
#[expect(
    clippy::too_many_arguments,
    reason = "数值应用要同时改金币/血量/技能等级/波次并重生成敌人，显式展开便于核对"
)]
fn apply_loaded_save(
    mut pending_scene: ResMut<PendingLoadScene>,
    ready: Res<SceneReady>,
    assets: Res<ArenaAssets>,
    mut gold: ResMut<Gold>,
    mut arena: ResMut<ArenaState>,
    mut tracker: ResMut<WaveTracker>,
    mut reward: ResMut<RewardOffer>,
    mut shop: ResMut<ShopOffer>,
    time: Res<Time>,
    mut commands: Commands,
    mut players: ParamSet<(
        Query<PoolView<Health>, With<Player>>,
        Query<(&TalentList, &mut Current<Health>), With<Player>>,
    )>,
    mut levels: Query<&mut TalentLevel>,
    enemies: Query<Entity, With<Enemy>>,
    challenge: ChallengeCtx,
    mut log: ResMut<CombatLog>,
) {
    if !ready.ready || arena.wave == 0 {
        return;
    }
    let Some(save) = pending_scene.0.clone() else {
        return;
    };
    // 等目标场景真正装载完成（程序化地图也走这里）。
    let Some(scenario) = assets.scenario_data.as_ref() else {
        return;
    };
    if scenario.id != save.map_id {
        return;
    }
    pending_scene.0 = None;
    // 清掉当前波已生成的敌人，重开存档的那一波（延迟销毁，避开场景补丁队列）。
    for entity in &enemies {
        request_teardown(&mut commands, entity);
    }
    arena.act = save.act.max(1);
    gold.0 = save.gold;
    let max_hp = players.p0().single().ok().map(|view| view.max());
    if let Ok((list, mut health)) = players.p1().single_mut() {
        let hp = match max_hp {
            Some(max_hp) => value::Milli::from_int(save.player_hp).min(max_hp),
            None => value::Milli::from_int(save.player_hp),
        };
        *health.mut_current() = hp;
        for (index, instance) in list.collection().iter().enumerate() {
            let Some(level) = save.talent_levels.get(index).copied() else {
                continue;
            };
            if let Ok(mut current) = levels.get_mut(*instance) {
                current.0 = level.max(1);
            }
        }
    }
    let wave_index = save.wave.saturating_sub(1) as usize;
    tracker.spawned_waves = (wave_index + 1).min(scenario.wave_count());
    tracker.rewarded_wave = wave_index;
    tracker.shop_wave = wave_index;
    tracker.wave_started_at = Some(time.elapsed_secs());
    arena.wave = (wave_index + 1) as u32;
    arena.total_waves = scenario.wave_count() as u32;
    arena.cleared = false;
    arena.failed = false;
    reward.clear();
    shop.clear();
    spawn_wave(
        &mut commands,
        &assets,
        &challenge.world,
        challenge.mods.as_ref().map_or(0, |mods| mods.extra_enemies),
        wave_index,
        challenge
            .mods
            .as_ref()
            .map_or(0.0, |mods| mods.elite_chance),
    );
    log.push(
        app_core::LogKind::System,
        format!(
            "LOADED: act {} wave {} (gold {})",
            arena.act, tracker.spawned_waves, save.gold
        ),
    );
}

/// 存档序列化到磁盘（自动建父目录；原子写）。
fn write_save(path: &std::path::Path, save: &RunSave) -> Result<(), String> {
    let json = serde_json::to_string_pretty(save).map_err(|error| error.to_string())?;
    atomic_write(path, &json)
}

/// 从磁盘读取存档。
fn read_save(path: &std::path::Path) -> Result<RunSave, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    serde_json::from_str(&text).map_err(|error| error.to_string())
}
#[expect(
    clippy::too_many_arguments,
    reason = "波次推进 + 波次奖励在一个系统里完成，避免两个系统对同一状态做跨帧协调"
)]
fn wave_progress(
    mut commands: Commands,
    assets: Res<ArenaAssets>,
    mut state: ResMut<ArenaState>,
    mut tracker: ResMut<WaveTracker>,
    enemies: Query<Entity, With<Enemy>>,
    time: Res<Time>,
    talents: Query<TalentParts>,
    levels: Query<&TalentLevel>,
    players: Query<(Entity, &TalentList), With<Player>>,
    mut economy: WaveEconomy,
    challenge: ChallengeCtx,
    mut meta_choices: MessageReader<MetaShopChoice>,
    path: Res<ProfilePath>,
    mut act: ActResources,
    mut abyss: MessageWriter<crate::gameplay::AbyssMilestone>,
    mut log: ResMut<CombatLog>,
) {
    // 幕间 meta 商店结算（放在最前：等玩家买/跳过后才允许 advance_act 进入下一幕）。
    if act.meta_shop.is_active() {
        if let Some(choice) = meta_choices.read().last() {
            let next_act = act.meta_shop.next_act;
            match choice.buy {
                Some(index) => {
                    if let Some(item) = act.meta_shop.items.get(index).copied() {
                        let cost = item.cost();
                        if act.meta.profile.embers >= cost {
                            act.meta.profile.embers -= cost;
                            act.meta
                                .profile
                                .upgrades
                                .push(item.upgrade_id().to_string());
                            act.meta.dirty = true;
                            log.push(
                                app_core::LogKind::System,
                                format!(
                                    "META: bought {} (embers {})",
                                    item.upgrade_id(),
                                    act.meta.profile.embers
                                ),
                            );
                        } else {
                            log.push(
                                app_core::LogKind::Info,
                                "META SHOP: not enough embers".to_string(),
                            );
                        }
                    }
                }
                None => {
                    log.push(app_core::LogKind::System, "META SHOP: continue".to_string());
                }
            }
            act.meta_shop.clear();
            act.pending_act.0 = Some(next_act);
            if let Err(error) = write_meta_profile(&path.0, &act.meta.profile) {
                log.push(
                    app_core::LogKind::Info,
                    format!("META: save failed: {error}"),
                );
            }
        }
        return;
    }

    if !assets.player_spawned || state.failed || state.cleared {
        return;
    }
    let Some(scenario) = assets.scenario_data.as_ref() else {
        return;
    };
    let now = time.elapsed_secs();
    let elapsed = tracker.wave_started_at.map_or(0.0, |started| now - started);
    let alive = enemies.iter().count();

    // 至少过 WAVE_SPAWN_GRACE 才允许"清空"判定；超时兜底防止卡关。
    if elapsed < WAVE_SPAWN_GRACE {
        return;
    }
    if alive > 0 && elapsed < WAVE_CLEAR_FALLBACK_DELAY {
        return;
    }

    // 正在选奖励：先不刷下一波（resolve_reward_choice 结算后清空）。
    if economy.reward.is_active() {
        return;
    }
    // 正在逛商店：先不刷下一波（resolve_shop_choice 结算后清空）。
    if economy.shop.is_active() {
        return;
    }
    // 正在逛跨局 meta 商店：先不进入下一幕（resolve_meta_shop 结算后清空）。
    if act.meta_shop.is_active() {
        return;
    }
    // 正在幕间随机事件：先不进入下一幕（resolve_event 结算后清空）。
    if act.event.is_active() {
        return;
    }

    if tracker.spawned_waves < scenario.wave_count() {
        // 清完一波：弹出二选一奖励（回血 / 指定技能升级），玩家按键后再刷下一波。
        if tracker.spawned_waves >= 1 && tracker.rewarded_wave < tracker.spawned_waves {
            let mut upgrade = None;
            if let Ok((_, list)) = players.single() {
                let count = list.collection().len();
                for offset in 0..count {
                    let index = (tracker.spawned_waves + offset) % count;
                    let Some(&instance) = list.collection().get(index) else {
                        continue;
                    };
                    let level = levels.get(instance).map_or(1, |level| level.0);
                    let Ok(parts) = talents.get(instance) else {
                        continue;
                    };
                    if level < parts.max_level() {
                        upgrade = Some(instance);
                        break;
                    }
                }
            }
            let options = pick_reward_options(&mut act.random, upgrade);
            economy.reward.options = options;
            economy.reward.cleared_wave = tracker.spawned_waves as u32;
            tracker.rewarded_wave = tracker.spawned_waves;
            log.push(
                app_core::LogKind::System,
                "WAVE CLEAR - choose reward: [1] HEAL, [2] UPGRADE, [3] EMPOWER, [4] GROWTH"
                    .to_string(),
            );
            return;
        }

        // 清完一波且奖励已领：按金币开波间商店（买得起才有）。
        if tracker.spawned_waves >= 1 && tracker.shop_wave < tracker.spawned_waves {
            let items = shop_items_for(economy.gold.0, act.potions.0, *act.consumables);
            if !items.is_empty() {
                economy.shop.items = items;
                economy.shop.cleared_wave = tracker.spawned_waves as u32;
                tracker.shop_wave = tracker.spawned_waves;
                log.push(
                    app_core::LogKind::System,
                    format!(
                        "SHOP - GOLD {}  [1]/[2] buy, SPACE continue",
                        economy.gold.0
                    ),
                );
                return;
            }
        }

        // 还有下一波：生成并推进计数。
        let next = tracker.spawned_waves;
        spawn_wave(
            &mut commands,
            &assets,
            &challenge.world,
            challenge.mods.as_ref().map_or(0, |mods| mods.extra_enemies),
            next,
            challenge
                .mods
                .as_ref()
                .map_or(0.0, |mods| mods.elite_chance),
        );
        tracker.spawned_waves += 1;
        tracker.wave_started_at = Some(now);
        state.wave = tracker.spawned_waves as u32;
        if let Some(wave) = scenario.wave(next)
            && !wave.log.is_empty()
        {
            log.push(app_core::LogKind::System, wave.log.clone());
        }
        return;
    }

    // 无尽模式：打穿原始幕数后继续生成下一幕（死亡才结算）。
    if let Some(endless) = act.endless.as_deref().copied().filter(|mode| mode.0)
        && assets.act_index + 1 >= act.plan.acts.len()
    {
        // 首次打穿原始幕数：计一次通关（无尽里 `arena.cleared` 永远不会置位）。
        if !act.meta.endless_cleared {
            act.meta.endless_cleared = true;
            act.meta.profile.runs_cleared = act.meta.profile.runs_cleared.saturating_add(1);
            act.meta.dirty = true;
            log.push(
                app_core::LogKind::System,
                format!(
                    "ENDLESS: base run cleared (runs {}) - keep going!",
                    act.meta.profile.runs_cleared
                ),
            );
        }
        let next = assets.act_index + 1;
        // 每幕多生成一张递增难度的程序化地图。
        act.plan.acts.push(endless.extra_act_map(next));
        act.pending_act.0 = Some(next);
        state.act_count = act.plan.acts.len() as u32;
        log.push(
            app_core::LogKind::System,
            format!(
                "ENDLESS ACT {} - the rift deepens (rewards +{}%)",
                next + 1,
                ((app_core::depth_reward_multiplier(next as u32 + 1) - 1.0) * 100.0).round() as u32
            ),
        );
        if matches!(
            next + 1,
            10 | 15
                | 20
                | 25
                | 30
                | 35
                | 40
                | 45
                | 50
                | 60
                | 70
                | 75
                | 90
                | 100
                | 120
                | 150
                | 170
                | 190
                | 200
        ) {
            abyss.write(crate::gameplay::AbyssMilestone {
                act: (next + 1) as u32,
            });
            log.push(
                app_core::LogKind::Crit,
                format!("ABYSS MILESTONE: act {} - enemies surge!", next + 1),
            );
        }
        return;
    }

    // 本幕最后一波清空：还有下一幕 → 先触发幕间事件，再开 meta 商店；否则整局通关。
    if assets.act_index + 1 < act.plan.acts.len() {
        let next_act = assets.act_index + 1;
        if tracker.event_act <= assets.act_index
            && let Some(id) = event_for_next_act(next_act)
            && let Some(event) = event_asset(&act.events, &act.catalog, id)
        {
            tracker.event_act = assets.act_index + 1;
            act.event.event_id = Some(event.id.clone());
            act.event.title = event.title.clone();
            act.event.body = event.body.clone();
            act.event.options = event
                .options
                .iter()
                .map(|option| (option.label.clone(), option.detail.clone()))
                .collect();
            act.event.tones = event.options.iter().map(event_option_tone).collect();
            act.event.locked = event
                .options
                .iter()
                .map(|option| {
                    let gold_need = option.gold < 0 && act.gold.0 < option.gold.unsigned_abs();
                    let potion_need =
                        option.potions < 0 && act.potions.0 < option.potions.unsigned_abs();
                    let missing_flag = option
                        .requires
                        .as_deref()
                        .is_some_and(|flag| !app_core::has_event_flag(&act.meta.profile, flag));
                    if missing_flag {
                        "LOCKED".to_string()
                    } else if gold_need {
                        format!("NEED {}G", option.gold.unsigned_abs())
                    } else if potion_need {
                        format!("NEED {} POT", option.potions.unsigned_abs())
                    } else {
                        String::new()
                    }
                })
                .collect();
            act.event.icons = event
                .options
                .iter()
                .map(|option| {
                    app_core::event_option_icon(
                        option.gold,
                        option.potions,
                        option.heal,
                        option.hp_cost,
                        option.object.is_some(),
                        option.spawn.is_some() || option.gamble,
                    )
                })
                .collect();
            act.event.previews = event
                .options
                .iter()
                .map(|option| {
                    app_core::event_option_preview(
                        option.gold,
                        option.potions,
                        option.heal,
                        option.hp_cost,
                        option.object.is_some(),
                        option.spawn.is_some() || option.gamble,
                        option.modifiers.len(),
                    )
                })
                .collect();
            act.event.active = true;
            log.push(
                app_core::LogKind::System,
                format!("EVENT - {}  [1]/[2] choose, SPACE skip", event.title),
            );
            return;
        }
        let items = meta_shop_items(&act.meta.profile);
        if !items.is_empty() {
            act.meta_shop.items = items;
            act.meta_shop.next_act = assets.act_index + 1;
            act.meta_shop.active = true;
            log.push(
                app_core::LogKind::System,
                format!(
                    "META SHOP - EMBERS {}  [1-3] buy, SPACE continue",
                    act.meta.profile.embers
                ),
            );
            return;
        }
        act.pending_act.0 = Some(assets.act_index + 1);
        log.push(
            app_core::LogKind::System,
            format!("ACT CLEAR! {} secured", scenario_display_name(scenario)),
        );
        return;
    }
    state.cleared = true;
    log.push(
        app_core::LogKind::System,
        format!("CLEAR! {} is safe", scenario_display_name(scenario)),
    );
}

/// 场景就绪：玩家已有非空 `TalentList`，且所有实例的参数组件都已 apply。
fn check_scene_ready(
    assets: Res<ArenaAssets>,
    world: Res<VoxelWorld>,
    players: Query<(PoolView<Health>, &TalentList), With<Player>>,
    talents: Query<TalentParts>,
    mut ready: ResMut<SceneReady>,
) {
    if ready.ready || !assets.player_spawned || world.is_empty() {
        return;
    }
    let player_loaded = players.iter().any(|(_, list)| {
        !list.is_empty()
            && list
                .collection()
                .iter()
                .all(|&instance| talents.get(instance).is_ok())
    });
    if player_loaded {
        ready.ready = true;
    }
}

/// 余烬契约随「召唤余烬精灵」天赋等级加层：等级 → 契约层数（1..=5）。
///
/// 效果数据每层 +1 力量/+1 护甲，所以契约强度 = 天赋等级，升级天赋会即时反映到属性上。
/// 只在层数变化时写 `EffectInstance`（改变会触发属性重算）。
fn scale_familiar_bond_with_talent_level(
    players: Query<(Entity, &TalentList), With<Player>>,
    talents: Query<(&talent::TalentId, &TalentLevel)>,
    mut bonds: Query<(&mut EffectInstance, &EffectOf)>,
    assets: Res<Assets<EffectAsset>>,
) {
    let Ok((player, list)) = players.single() else {
        return;
    };
    let level = list
        .collection()
        .iter()
        .filter_map(|instance| talents.get(*instance).ok())
        .find(|(id, _)| id.0 == "summon_familiar")
        .map_or(0, |(_, level)| level.0.clamp(1, 5));
    if level == 0 {
        return;
    }
    for (mut instance, host) in &mut bonds {
        if host.0 != player {
            continue;
        }
        let is_familiar_bond = assets
            .get(&instance.effect)
            .is_some_and(|asset| asset.id == "familiar_bond");
        if is_familiar_bond && instance.stacks != level {
            instance.stacks = level;
        }
    }
}

/// 图鉴：场景就绪后把本波次里的敌人 id 记进 meta 档案（每个 id 只记一次）。
///
/// 用场景数据的 npc 列表而不是击杀事件：见过/交过手就解锁，Boss 也覆盖。
fn track_bestiary(
    assets: Res<ArenaAssets>,
    mut meta: ResMut<MetaState>,
    mut log: ResMut<CombatLog>,
) {
    if !meta.loaded {
        return;
    }
    let Some(scenario) = assets.scenario_data.as_ref() else {
        return;
    };
    let mut seen: Vec<String> = Vec::new();
    for wave in &scenario.waves {
        for spawn in &wave.enemies {
            seen.push(spawn.npc.clone());
        }
    }
    let act = assets.act_index as u32 + 1;
    let added = app_core::record_bestiary(&mut meta.profile, &seen, act);
    if added > 0 {
        meta.dirty = true;
        log.push(
            app_core::LogKind::Info,
            format!(
                "BESTIARY: +{added} ({})",
                app_core::bestiary_progress(&meta.profile)
            ),
        );
    }
}
// ---------------------------------------------------------------------------
// 死亡清理
// ---------------------------------------------------------------------------

/// 待检查阵亡的敌人：实体 + 生命池 + 显示名。
type DefeatedEnemies<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        PoolView<Health>,
        Option<&'static Name>,
        Has<Boss>,
        Has<Elite>,
    ),
    With<Enemy>,
>;

/// 敌人 HP 归零 → 写日志并 despawn（玩家死亡由 gameplay 的 `handle_player_death` 处理）。
fn despawn_defeated_enemies(
    mut commands: Commands,
    enemies: DefeatedEnemies,
    footprints: Query<&Footprint>,
    mut log: ResMut<CombatLog>,
    mut defeated: MessageWriter<UnitDefeated>,
) {
    for (entity, health, name, is_boss, is_elite) in &enemies {
        if !health.is_empty() {
            continue;
        }
        let raw_name = name.map_or_else(|| "Enemy".to_string(), |name| name.as_str().to_string());
        let name = display_name(&raw_name);
        log.push(app_core::LogKind::Kill, format!("{name} defeated"));
        // despawn 之前广播：渲染层要位置播死亡爆散，HUD 要播"击倒"提示。
        if let Ok(footprint) = footprints.get(entity) {
            defeated.write(UnitDefeated {
                unit: entity,
                pos: footprint.origin,
                hostile: true,
                boss: is_boss,
                elite: is_elite,
                name,
                npc: raw_name,
            });
        }
        commands.entity(entity).despawn();
    }
}

/// 掷一次掉落稀有度 + 词缀（纯函数，吃上层共享随机流）。
///
/// 稀有度权重：普通 60% / 稀有 30% / 史诗 10%；词缀从 4 种里等概率取。
pub fn roll_loot(random: &mut combat::Random) -> LootRoll {
    roll_loot_with_bonus(random, 0)
}

/// 带深度加成的掉落掷点（`bonus` = 加到掷点上的百分点点数；越高越好）。
pub fn roll_loot_with_bonus(random: &mut combat::Random, bonus: u32) -> LootRoll {
    let roll = random.choose_index(100) + bonus as usize;
    let rarity = match roll {
        0..=59 => LootRarity::Common,
        60..=89 => LootRarity::Rare,
        _ => LootRarity::Epic,
    };
    let affix = LootAffix::ALL[random.choose_index(LootAffix::ALL.len())];
    LootRoll { rarity, affix }
}
/// 切换静音：写 `AudioSettings` 并同步到 meta 档案（跨局记住）。
fn handle_toggle_mute(
    mut requests: MessageReader<ToggleMute>,
    mut audio: ResMut<AudioSettings>,
    mut meta: ResMut<MetaState>,
    path: Res<ProfilePath>,
    mut log: ResMut<CombatLog>,
) {
    if requests.read().next().is_none() {
        return;
    }
    let next = audio.toggled();
    *audio = next;
    meta.profile.sfx_muted = next.muted;
    meta.dirty = true;
    log.push(app_core::LogKind::Info, next.label());
    if let Err(error) = write_meta_profile(&path.0, &meta.profile) {
        log.push(
            app_core::LogKind::Info,
            format!("META: save failed: {error}"),
        );
    }
}
/// 音量调整：写 `AudioSettings` 并同步到 meta 档案（跨局记住）。
fn handle_volume(
    mut up: MessageReader<crate::gameplay::VolumeUp>,
    mut down: MessageReader<crate::gameplay::VolumeDown>,
    mut audio: ResMut<AudioSettings>,
    mut meta: ResMut<MetaState>,
    path: Res<ProfilePath>,
    mut log: ResMut<CombatLog>,
) {
    let up_count = up.read().count();
    let down_count = down.read().count();
    if up_count == 0 && down_count == 0 {
        return;
    }
    for _ in 0..up_count {
        *audio = audio.volume_up();
    }
    for _ in 0..down_count {
        *audio = audio.volume_down();
    }
    meta.profile.sfx_volume = audio.volume;
    meta.dirty = true;
    log.push(app_core::LogKind::Info, audio.label());
    if let Err(error) = write_meta_profile(&path.0, &meta.profile) {
        log.push(
            app_core::LogKind::Info,
            format!("META: save failed: {error}"),
        );
    }
}

/// 导出当前战绩卡到 `target/last_result.txt`（`K` 键）。
fn handle_export_result(
    mut requests: MessageReader<crate::gameplay::ExportResult>,
    arena: Res<ArenaState>,
    stats: Res<BattleStats>,
    difficulty: Res<Difficulty>,
    challenges: Option<Res<ChallengeChoice>>,
    class: Option<Res<ClassChoice>>,
    branch: Option<Res<BranchChoice>>,
    timer: Res<RunTimer>,
    meta: Res<MetaState>,
    mut log: ResMut<CombatLog>,
) {
    if requests.read().next().is_none() {
        return;
    }
    let trials = challenges
        .as_deref()
        .map_or(0, |choice| choice.0.len() as u32);
    let class = class.map_or(app_core::PlayerClass::Pyromancer, |choice| choice.0);
    let branch = branch.map_or(BranchChoice(0), |choice| *choice);
    let class_label = app_core::class_branch_label(class, branch).to_lowercase();
    let text = app_core::result_export_text(
        &arena,
        &stats,
        difficulty.id(),
        &arena.theme,
        trials,
        &class_label,
        timer.0.max(0.0).round() as u32,
        &meta.profile,
    );
    match std::fs::write("target/last_result.txt", &text) {
        Ok(()) => log.push(
            app_core::LogKind::System,
            "EXPORT: target/last_result.txt".to_string(),
        ),
        Err(error) => log.push(
            app_core::LogKind::Info,
            format!("EXPORT: write failed: {error}"),
        ),
    }
    match copy_to_clipboard(&text) {
        Ok(()) => log.push(
            app_core::LogKind::System,
            "EXPORT: copied to clipboard".to_string(),
        ),
        Err(error) => log.push(
            app_core::LogKind::Info,
            format!("EXPORT: clipboard unavailable ({error})"),
        ),
    }
}

/// 把文本写进系统剪贴板（尽力而为：Windows 用 `clip`，其它平台返回不支持）。
fn copy_to_clipboard(text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    if cfg!(target_os = "windows") {
        let mut child = Command::new("clip")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| error.to_string())?;
        if let Some(stdin) = child.stdin.as_mut() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|error| error.to_string())?;
        }
        let status = child.wait().map_err(|error| error.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("clip exited {status}"))
        }
    } else {
        Err("unsupported platform".to_string())
    }
}

/// 挑战词条：开局按 `ChallengeChoice` 加载资产并汇总成 [`ChallengeMods`]。
fn load_challenges(
    asset_server: Res<AssetServer>,
    assets: Res<Assets<content_data::loaders::challenge_loader::ChallengeAsset>>,
    choice: Option<Res<ChallengeChoice>>,
    mut loaded: ResMut<ChallengeLoaded>,
    mut mods: ResMut<ChallengeMods>,
    mut labels: ResMut<app_core::ChallengeLabels>,
    mut log: ResMut<CombatLog>,
) {
    if loaded.done {
        return;
    }
    let Some(choice) = choice else {
        loaded.done = true;
        return;
    };
    if choice.is_empty() {
        loaded.done = true;
        return;
    }
    if loaded.handles.is_empty() {
        loaded.handles = choice
            .0
            .iter()
            .map(|id| {
                asset_server.load::<content_data::loaders::challenge_loader::ChallengeAsset>(
                    content_asset::challenge_path(id),
                )
            })
            .collect();
    }
    let mut active = Vec::new();
    for handle in &loaded.handles {
        match assets.get(handle) {
            Some(challenge) => active.push(challenge.clone()),
            None => {
                // 资产还没加载完：下一帧再试（不置位）。
                return;
            }
        }
    }
    *mods = ChallengeMods::from_active(active);
    loaded.done = true;
    // HUD 默认字体没有中文字形：标签用大写 id，日志也只用 id（中文留在数据文件里）。
    labels.0 = mods
        .active
        .iter()
        .map(|challenge| challenge.id.to_ascii_uppercase())
        .collect();
    let label = mods.hud_label();
    log.push(app_core::LogKind::System, format!("CHALLENGE: {label}"));
    for challenge in &mods.active {
        log.push(
            app_core::LogKind::Info,
            format!("TRIAL: {}", challenge.id.to_ascii_uppercase()),
        );
    }
}

/// 幕间事件目录：开局把 [`app_core::EVENT_IDS`] 的资产全部发起加载，句柄留在资源里。
fn load_events(asset_server: Res<AssetServer>, mut catalog: ResMut<EventCatalog>) {
    if catalog.loading {
        return;
    }
    catalog.loading = true;
    catalog.handles = app_core::EVENT_IDS
        .iter()
        .map(|id| {
            asset_server.load::<content_data::loaders::event_loader::EventAsset>(
                content_asset::event_path(id),
            )
        })
        .collect();
}

/// 挑战词条对玩家的数值修正（伤害/生命倍率 → 属性修正）。
fn apply_challenges_to_player(
    mods: Res<ChallengeMods>,
    mut players: Query<
        Entity,
        (
            With<Player>,
            With<combat::Modifiers>,
            Without<ChallengeApplied>,
        ),
    >,
    mut commands: Commands,
) {
    if !mods.is_active() {
        return;
    }
    for player in &mut players {
        // 属性修正必须挂在 `ModifierOf` 实体上（重算链只收集装备/修正关系组）。
        let mut source = commands.spawn(combat::ModifierOf(player));
        if (mods.player_hp_mult - 1.0).abs() > f32::EPSILON {
            insert_stat_modifier(
                &mut source,
                "constitution",
                StatOp::More,
                mods.player_hp_mult - 1.0,
            );
        }
        if (mods.player_damage_mult - 1.0).abs() > f32::EPSILON {
            let more = mods.player_damage_mult - 1.0;
            for stat in ["physical_power", "spell_power", "mind_power"] {
                insert_stat_modifier(&mut source, stat, StatOp::More, more);
            }
        }
        commands.entity(player).try_insert(ChallengeApplied);
    }
}

/// 挑战词条对敌人的数值修正（生命/伤害倍率 → 属性修正）。
fn apply_challenges_to_enemies(
    mods: Res<ChallengeMods>,
    pending: Query<
        Entity,
        (
            With<Enemy>,
            With<combat::Modifiers>,
            Without<ChallengeApplied>,
        ),
    >,
    mut commands: Commands,
) {
    if !mods.is_active() {
        return;
    }
    for enemy in &pending {
        let mut source = commands.spawn(combat::ModifierOf(enemy));
        if (mods.enemy_hp_mult - 1.0).abs() > f32::EPSILON {
            insert_stat_modifier(
                &mut source,
                "constitution",
                StatOp::More,
                mods.enemy_hp_mult - 1.0,
            );
        }
        if (mods.enemy_damage_mult - 1.0).abs() > f32::EPSILON {
            insert_stat_modifier(
                &mut source,
                "strength",
                StatOp::More,
                mods.enemy_damage_mult - 1.0,
            );
        }
        commands.entity(enemy).try_insert(ChallengeApplied);
    }
}

/// 已应用挑战词条修正的单位。
#[derive(Component, Debug, Clone, Copy)]
struct ChallengeApplied;

/// 职业分支：玩家装配完成后，把所选分支的签名天赋追加到技能书末尾。
///
/// 追加到 `TalentLoadout` 后由 `sync_talents` 增量对账成实例（重复 id 自动跳过）。
fn apply_class_branch(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    class: Option<Res<ClassChoice>>,
    branch: Option<Res<BranchChoice>>,
    mut applied: ResMut<BranchApplied>,
    mut players: Query<(Entity, &mut TalentLoadout), With<Player>>,
    mut log: ResMut<CombatLog>,
) {
    if applied.0 {
        return;
    }
    let class = class.map_or(app_core::PlayerClass::Pyromancer, |choice| choice.0);
    let branch = branch.map_or(BranchChoice(0), |choice| *choice);
    let info = branch.resolve(class);
    if info.talents.is_empty() {
        applied.0 = true;
        return;
    }
    let Ok((player, mut loadout)) = players.single_mut() else {
        return;
    };
    for talent in info.talents {
        let handle = asset_server.load(content_asset::talent_path(talent));
        if loadout
            .0
            .iter()
            .any(|existing| existing.id() == handle.id())
        {
            continue;
        }
        loadout.0.push(handle);
    }
    // `TalentLoadout` 是普通字段，重复 insert 触发 `Changed` → `sync_talents` 建实例。
    commands.entity(player).insert(loadout.clone());
    applied.0 = true;
    log.push(
        app_core::LogKind::System,
        format!("BRANCH: {} / {}", class.label(), info.label),
    );
}
/// 切换色觉模式：写 `ColorMode` 并同步到 meta 档案（跨局记住）。
fn handle_cycle_color_vision(
    mut requests: MessageReader<CycleColorVision>,
    mut mode: ResMut<ColorMode>,
    mut meta: ResMut<MetaState>,
    path: Res<ProfilePath>,
    mut log: ResMut<CombatLog>,
) {
    if requests.read().next().is_none() {
        return;
    }
    let next = mode.0.next();
    mode.0 = next;
    meta.profile.color_vision = next;
    meta.dirty = true;
    log.push(app_core::LogKind::Info, format!("COLOR: {}", next.label()));
    if let Err(error) = write_meta_profile(&path.0, &meta.profile) {
        log.push(
            app_core::LogKind::Info,
            format!("META: save failed: {error}"),
        );
    }
}
/// 护甲板破碎 → 战斗日志 + 额外金币 + Boss 提前暴怒。
///
/// 破板联动（2026-12-05）：
/// 1. 数据里的 `break_gold` 直接进玩家金币（奖励"打部位"）；
/// 2. Boss 的板子全破 → 立刻进入阶段 2（复用阶段系统的增益+召唤），
///    形成"剥甲 = 加速进入狂暴"的取舍：不打甲可以慢磨血，打甲更快但更危险。
fn handle_plate_breaks(
    mut broken: MessageReader<combat_rules::combat::plates::PlateBroken>,
    plates: Query<&ArmorPlates>,
    mut bosses: Query<&mut BossPhase, With<Boss>>,
    names: Query<&Name>,
    mut gold: ResMut<Gold>,
    mut sfx: MessageWriter<crate::gameplay::BossPhaseChanged>,
    mut log: ResMut<CombatLog>,
) {
    for event in broken.read() {
        let owner = names
            .get(event.unit)
            .map(|name| display_name(name.as_str()))
            .unwrap_or_else(|_| format!("{:?}", event.unit));
        let part = display_name(&event.name);
        // 找这块板子的金币奖励（按名字匹配，破碎后板子已标记 broken 但仍在列表里）。
        let reward = plates
            .get(event.unit)
            .ok()
            .and_then(|armor| {
                armor
                    .plates
                    .iter()
                    .find(|plate| plate.name == event.name)
                    .map(|plate| plate.break_gold)
            })
            .unwrap_or(0);
        if reward > 0 {
            let reward = u32::try_from(reward).unwrap_or(0);
            gold.0 = gold.0.saturating_add(reward);
            log.push(
                app_core::LogKind::Kill,
                format!("{owner} ARMOR BREAK: {part}  +{reward} GOLD"),
            );
        } else {
            log.push(
                app_core::LogKind::Interrupt,
                format!("{owner} ARMOR BREAK: {part}"),
            );
        }
        // Boss 甲壳全破 → 提前进入阶段 2。
        let all_broken = plates.get(event.unit).is_ok_and(|armor| armor.all_broken());
        if all_broken
            && let Ok(mut phase) = bosses.get_mut(event.unit)
            && phase.0 < 2
        {
            phase.0 = 2;
            sfx.write(crate::gameplay::BossPhaseChanged { phase: 2 });
            log.push(
                app_core::LogKind::Crit,
                format!("{owner} ARMOR BROKEN  RAGES!"),
            );
        }
    }
}
/// 本局计时：只在"进行中"（未通关/未阵亡）累计固定步长时间。
fn tick_run_timer(time: Res<Time<Fixed>>, arena: Res<ArenaState>, mut timer: ResMut<RunTimer>) {
    if arena.cleared || arena.failed {
        return;
    }
    timer.advance(time.delta_secs());
}

/// 圣堂武士专属掉落对象 id。
pub const TEMPLAR_LOOT_OBJECT: &str = "templar_plate";
/// 圣堂武士击败时的保底金币（副手已满时换算成金币）。
pub const TEMPLAR_LOOT_GOLD: u32 = 30;
/// 虚空织法者专属掉落对象 id。
pub const WEAVER_LOOT_OBJECT: &str = "weaver_orb";
/// 织法者击败时的保底金币（饰品槽已占时换算成金币）。
pub const WEAVER_LOOT_GOLD: u32 = 40;

/// 精英专属掉落：圣堂武士 → `templar_plate`（副手），虚空织法者 → `weaver_orb`（饰品）。
fn grant_elite_loot(
    mut defeated: MessageReader<UnitDefeated>,
    mut players: Query<&mut Loadout, With<Player>>,
    mut meta: ResMut<MetaState>,
    assets: Res<ArenaAssets>,
    objects: Res<Assets<ObjectAsset>>,
    mut gold: ResMut<Gold>,
    mut log: ResMut<CombatLog>,
) {
    for event in defeated.read() {
        if !event.elite {
            continue;
        }
        let (handle, slot_is_offhand) = match event.npc.as_str() {
            "abyss_templar" => (assets.elite_loot.as_ref(), true),
            "void_weaver" => (assets.weaver_loot.as_ref(), false),
            _ => continue,
        };
        let Some(handle) = handle else {
            continue;
        };
        let Some(object) = objects.get(handle) else {
            continue;
        };
        // 首次获得即记入档案（即使槽位已满折算金币，也算"见过"）。
        if app_core::record_relic(&mut meta.profile, object.id.as_str()) {
            meta.dirty = true;
            log.push(
                app_core::LogKind::System,
                format!("RELIC UNLOCKED: {}", object.id),
            );
        }
        let Ok(mut loadout) = players.single_mut() else {
            continue;
        };
        let occupied_gold = if slot_is_offhand {
            (
                loadout.offhand.is_some(),
                TEMPLAR_LOOT_GOLD,
                "TEMPLAR RELIC",
            )
        } else {
            (
                loadout.accessory.is_some(),
                WEAVER_LOOT_GOLD,
                "WEAVER RELIC",
            )
        };
        if slot_is_offhand && loadout.offhand.as_ref() == Some(handle) {
            continue;
        }
        if !slot_is_offhand && loadout.accessory.as_ref() == Some(handle) {
            continue;
        }
        if occupied_gold.0 {
            gold.0 = gold.0.saturating_add(occupied_gold.1);
            log.push(
                app_core::LogKind::Kill,
                format!("{}: +{}G (slot occupied)", occupied_gold.2, occupied_gold.1),
            );
            continue;
        }
        if slot_is_offhand {
            loadout.offhand = Some(handle.clone());
        } else {
            loadout.accessory = Some(handle.clone());
        }
        log.push(
            app_core::LogKind::Kill,
            format!("{}: equipped {} [EPIC]", occupied_gold.2, object.id),
        );
    }
}

/// Boss 击杀掉落：按当前幕从装备池取一件，按大类装进玩家对应槽位。
#[expect(
    clippy::too_many_arguments,
    reason = "掉落要同时读击杀消息/装备资产/玩家 Loadout/随机流与品质资源，显式展开便于核对"
)]
fn grant_boss_loot(
    mut commands: Commands,
    mut defeated: MessageReader<UnitDefeated>,
    mut players: Query<(Entity, &mut Loadout), With<Player>>,
    assets: Res<ArenaAssets>,
    objects: Res<Assets<ObjectAsset>>,
    arena: Res<ArenaState>,
    mut random: ResMut<combat::Random>,
    mut quality: ResMut<GearQuality>,
    mut stats: ResMut<BattleStats>,
    mut log: ResMut<CombatLog>,
) {
    // 诅咒等级：每级 +2 掉落稀有度掷点（与深度加成相加）。
    // 注意：本系统后面会因装备诅咒装 +1，所以先按"击杀时已装备"的数量取加成。
    let curse_bonus = app_core::curse_tier_loot_bonus(app_core::curse_tier(stats.curses_equipped));
    for event in defeated.read() {
        if !event.boss {
            continue;
        }
        if assets.loot_pool.is_empty() {
            continue;
        }
        let index = (arena.act.saturating_sub(1) as usize) % assets.loot_pool.len();
        let handle = assets.loot_pool[index].clone();
        let Some(object) = objects.get(&handle) else {
            log.push(
                app_core::LogKind::Info,
                "LOOT: equipment asset not loaded".to_string(),
            );
            continue;
        };
        let roll = roll_loot_with_bonus(
            &mut random,
            app_core::depth_loot_bonus(arena.act) + curse_bonus,
        );
        let Ok((player, mut loadout)) = players.single_mut() else {
            continue;
        };
        let slot = if object.is_weapon() {
            loadout.weapon = Some(handle.clone());
            &mut quality.weapon
        } else if object.is_shield() {
            loadout.offhand = Some(handle.clone());
            &mut quality.offhand
        } else if object.is_armor() {
            loadout.armor = Some(handle.clone());
            &mut quality.armor
        } else if object.is_accessory() {
            loadout.accessory = Some(handle.clone());
            &mut quality.accessory
        } else {
            continue;
        };
        // 品质只升不降：同一槽位反复掉落时保留最好的一次。
        *slot = Some(slot.map_or(roll.rarity, |old| old.max(roll.rarity)));
        // 词缀写成玩家身上的永久属性修正（本局有效）。
        let bonus = roll.rarity.bonus();
        let mut entity = commands.entity(player);
        insert_stat_modifier(&mut entity, roll.affix.stat(), StatOp::Add, bonus as f32);
        if object.has_curse() {
            stats.curses_equipped = stats.curses_equipped.saturating_add(1);
        }
        let curse = object
            .curse
            .as_ref()
            .map_or(String::new(), |curse| format!("  CURSED: {}", curse.name));
        log.push(
            app_core::LogKind::Kill,
            format!(
                "LOOT: equipped {} [{}] +{} {}{curse}",
                object.id,
                roll.rarity.label(),
                bonus,
                roll.affix.label()
            ),
        );
    }
}
// ---------------------------------------------------------------------------
// 测试：波次状态机（headless 600 帧打不完 4 只怪，这里直接操控 Health 验证状态迁移）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests;
