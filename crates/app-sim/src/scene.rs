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
//! - [`install`]：场景/体素/NPC 装配、重开与切幕；
//! - [`meta`]：跨局档案与单局存档的读写/应用；
//! - [`run`]：波次状态机、击败掉落、局内偏好与挑战；
//! - [`spawn`]：单位/波次/Boss 生成、精英词缀与召唤；
//! - `tests`：玩法集成测试。

use std::collections::HashMap;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::scene::ScenePatch;
use content_data::loaders::effect_loader::EffectAsset;
use content_data::loaders::object_loader::ObjectAsset;
use content_data::loaders::scenario_loader::ScenarioAsset;
use voxel::loader::VoxelAsset;
use voxel::query::VoxelWorld;
use voxel::systems::{VoxelSource, install_loaded_voxels};

use crate::gameplay::AppSet;

mod spawn;

pub use spawn::spawn_stress_enemies;
pub(crate) use spawn::{
    act_enemy_scaling, apply_elite_affixes, boss_phase_system, handle_summons, spawn_arena,
    spawn_unit, spawn_wave,
};

use app_core::{
    ArenaState, AudioSettings, BattleStats, BranchChoice, ClassChoice, ColorMode, CombatLog,
    Difficulty, EventOffer, GearQuality, Gold, MapChoice, MetaProfile, MetaShopItem, MetaShopOffer,
    MetaState, Potions, RewardOffer, RunPlan, RunSave, RunTimer, ShopOffer,
};

mod meta;

pub(crate) use meta::{
    apply_loaded_save, apply_meta_start, apply_pending_load, handle_load_request,
    handle_save_request, load_meta_profile, track_meta_progress, write_meta_profile,
};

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

mod install;

pub use install::summon_tiles;
pub(crate) use install::{advance_act, flush_pending_despawns, install_scenario, restart_run};

mod run;

pub(crate) use run::{
    apply_challenges_to_enemies, apply_challenges_to_player, apply_class_branch, check_scene_ready,
    despawn_defeated_enemies, grant_boss_loot, grant_elite_loot, handle_cycle_color_vision,
    handle_export_result, handle_plate_breaks, handle_toggle_mute, handle_volume, load_challenges,
    scale_familiar_bond_with_talent_level, tick_run_timer, track_bestiary, wave_progress,
};
pub use run::{roll_loot, roll_loot_with_bonus};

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
pub(crate) struct ActResources<'w> {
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
pub(crate) struct RunReset<'w> {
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
pub(crate) struct ActReset<'w> {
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
pub(crate) struct ChallengeCtx<'w> {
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

/// 圣堂武士专属掉落对象 id。
pub const TEMPLAR_LOOT_OBJECT: &str = "templar_plate";
/// 圣堂武士击败时的保底金币（副手已满时换算成金币）。
pub const TEMPLAR_LOOT_GOLD: u32 = 30;
/// 虚空织法者专属掉落对象 id。
pub const WEAVER_LOOT_OBJECT: &str = "weaver_orb";
/// 织法者击败时的保底金币（饰品槽已占时换算成金币）。
pub const WEAVER_LOOT_GOLD: u32 = 40;

// ---------------------------------------------------------------------------
// 测试：波次状态机（headless 600 帧打不完 4 只怪，这里直接操控 Health 验证状态迁移）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests;
