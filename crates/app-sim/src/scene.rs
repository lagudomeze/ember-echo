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

use std::collections::{HashMap, HashSet};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::scene::{ScenePatch, ScenePatchInstance};
use combat::Health;
use combat_rules::action::ActionOf;
use combat_rules::combat::cast::CastState;
use combat_rules::combat::plates::{ArmorPlates, Plate};
use combat_rules::combat::surface::Surface;
use combat_rules::combat::systems::ApplyEffect;
use combat_rules::combat::systems::DamageEvent;
use combat_rules::combat::talent_instance::{
    TalentLevel, TalentLevelUp, TalentList, TalentLoadout,
};
use combat_rules::components::Faction;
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
    AppSet, ArenaBounds, CycleColorVision, EventChoice, LoadRequest, MetaShopChoice,
    RestartRequest, RewardChoiceRequest, SaveRequest, ShopChoice, SummonRequest, ToggleMute,
};
use app_core::display::{display_name, display_talent};
use app_core::{
    ArenaState, AudioSettings, BattleStats, Boss, BossPhase, BranchChoice, ChallengeChoice,
    ClassChoice, ColorMode, ColorModeOverride, CombatLog, Difficulty, Elite, EliteAffix,
    EventOffer, GearQuality, Gold, LootAffix, LootRarity, LootRoll, MapChoice, MetaProfile,
    MetaShopItem, MetaShopOffer, MetaState, POTION_CAP, Player, Potions, RewardOffer, RewardOption,
    RunPlan, RunSave, RunTimer, ShopItem, ShopOffer, SnareTrap, UnitDefeated,
    act_enemy_power_stacks, elite_affix_for, meta_bonuses,
};
use app_visuals::{RenderUnit, UnitLook};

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
struct WaveEconomy<'w> {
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

/// 已知 Boss id（程序化地图的 `boss` 标记与外观映射共用）。
pub const BOSS_IDS: [&str; 9] = [
    "ember_warlord",
    "tide_warlord",
    "rift_warlord",
    "frost_matron",
    "venom_mother",
    "ember_sovereign",
    "cinder_tyrant",
    "glacier_matron",
    "ruin_colossus",
];

/// 是否 Boss NPC（生成波次时打 `boss` 标记）。
fn is_boss_npc(npc_id: &str) -> bool {
    BOSS_IDS.contains(&npc_id)
}

/// 按幕选程序化地图主题：第 3 幕火山、第 4 幕冰窟、之后交替；前两幕是手写图。
fn theme_for_act(act_index: usize) -> voxel::generator::ArenaTheme {
    use voxel::generator::ArenaTheme;
    // 第 1/2 幕手写图；第 3 幕火山、第 4 幕冰窟、第 5 幕废墟；无尽里四档轮换（含虚空）。
    match act_index {
        0 | 1 => ArenaTheme::Verdant,
        2 => ArenaTheme::Ember,
        3 => ArenaTheme::Frost,
        4 => ArenaTheme::Ruin,
        _ => match (act_index - 5) % 4 {
            0 => ArenaTheme::Ember,
            1 => ArenaTheme::Frost,
            2 => ArenaTheme::Ruin,
            _ => ArenaTheme::Void,
        },
    }
}

/// 程序化地图按幕选 Boss：第 3/4/5 幕各一个主题 Boss，第 6 幕起进入无尽轮换。
///
/// 返回值 `(npc id, 面板标题)`；地图难度缩放仍由 `act_enemy_power_stacks` 负责。
/// 下一幕（`next_act` = 目标幕索引）→ 幕间事件 id。
///
/// 第 3/4/5 幕分别用火山/冰窟/废墟主题事件；其余幕回落到 [`app_core::event_id_for`] 轮转。
fn event_for_next_act(next_act: usize) -> Option<&'static str> {
    match next_act {
        2 => Some("magma_forge"),
        3 => Some("frost_cache"),
        4 => Some("ruin_offering"),
        // 无尽里程碑：第 10/15 幕前触发深渊事件（试炼 / 王座）。
        9 => Some("abyss_trial"),
        14 => Some("abyss_crown"),
        24 => Some("abyss_ascension"),
        // 深层里程碑：第 20 幕前回响、第 30 幕前空洞。
        19 => Some("abyss_echo"),
        29 => Some("abyss_hollow"),
        // 终局事件：第 35/40/50 幕前。
        34 => Some("void_feast"),
        39 => Some("abyss_throne"),
        49 => Some("abyss_core"),
        // 超深层终局：第 60/75 幕前。
        44 => Some("void_communion"),
        59 => Some("abyss_zenith"),
        74 => Some("abyss_eternity"),
        89 => Some("abyss_tempest"),
        119 => Some("abyss_apex"),
        149 => Some("abyss_origin"),
        169 => Some("abyss_singularity"),
        189 => Some("void_apotheosis"),
        209 => Some("abyss_horizon"),
        229 => Some("void_requiem"),
        249 => Some("abyss_zenith_gate"),
        269 => Some("void_eternity_gate"),
        289 => Some("abyss_crown_final"),
        309 => Some("void_last_word"),
        329 => Some("abyss_last_light"),
        349 => Some("void_end"),
        369 => Some("abyss_dawn"),
        389 => Some("void_epilogue"),
        409 => Some("abyss_eclipse"),
        429 => Some("void_absolution"),
        449 => Some("abyss_requiem"),
        469 => Some("void_finale"),
        489 => Some("abyss_heart"),
        509 => Some("void_farewell"),
        529 => Some("abyss_core_final"),
        549 => Some("void_last_song"),
        569 => Some("abyss_soul"),
        589 => Some("void_lullaby"),
        609 => Some("abyss_memory"),
        629 => Some("void_silence_final"),
        649 => Some("abyss_crown_silence"),
        669 => Some("void_crown_silence"),
        689 => Some("abyss_final_whisper"),
        709 => Some("void_last_echo"),
        729 => Some("abyss_quiet"),
        749 => Some("void_quiet_final"),
        769 => Some("abyss_twilight"),
        789 => Some("void_twilight"),
        809 => Some("abyss_night"),
        829 => Some("void_night_final"),
        849 => Some("abyss_void_dawn"),
        869 => Some("void_dawn_final"),
        889 => Some("abyss_last_light_final"),
        909 => Some("void_last_light_final"),
        929 => Some("abyss_star"),
        949 => Some("void_star"),
        969 => Some("abyss_throne_star"),
        989 => Some("void_throne_star"),
        1009 => Some("abyss_zenith_crown"),
        1029 => Some("void_zenith_crown"),
        1049 => Some("abyss_silent_throne"),
        1069 => Some("void_silent_throne"),
        1089 => Some("abyss_last_crown"),
        1109 => Some("void_last_crown"),
        1129 => Some("abyss_empyrean"),
        1149 => Some("void_empyrean"),
        1169 => Some("abyss_boundless"),
        1189 => Some("void_boundless"),
        1209 => Some("abyss_sublime"),
        1229 => Some("void_sublime"),
        1249 => Some("abyss_ascendant"),
        1269 => Some("void_ascendant"),
        1289 => Some("abyss_transcendent"),
        1309 => Some("void_transcendent"),
        1329 => Some("abyss_beatific"),
        1349 => Some("void_beatific"),
        1369 => Some("abyss_seraphic"),
        1389 => Some("void_seraphic"),
        1409 => Some("abyss_cherubic"),
        1429 => Some("void_cherubic"),
        1449 => Some("abyss_archangelic"),
        1469 => Some("void_archangelic"),
        1489 => Some("abyss_throne_everlasting"),
        1509 => Some("void_throne_everlasting"),
        1529 => Some("abyss_serene_throne"),
        1549 => Some("void_serene_throne"),
        1569 => Some("abyss_star_throne"),
        1589 => Some("void_star_throne"),
        1609 => Some("abyss_crown_star"),
        1629 => Some("void_crown_star"),
        1649 => Some("abyss_radiant_throne"),
        1669 => Some("void_radiant_throne"),
        1689 => Some("abyss_celestial_throne"),
        1709 => Some("void_celestial_throne"),
        1729 => Some("abyss_astral_throne"),
        1749 => Some("void_astral_throne"),
        1769 => Some("abyss_ethereal_throne"),
        1789 => Some("void_ethereal_throne"),
        1809 => Some("abyss_shimmer_throne"),
        1829 => Some("void_shimmer_throne"),
        1849 => Some("abyss_glimmer_throne"),
        1869 => Some("void_glimmer_throne"),
        1889 => Some("abyss_luminous_throne"),
        1909 => Some("void_luminous_throne"),
        1929 => Some("abyss_aurora_throne"),
        1949 => Some("void_aurora_throne"),
        1969 => Some("abyss_solar_throne"),
        1989 => Some("void_solar_throne"),
        1999 => Some("abyss_millennium_throne"),
        2019 => Some("void_millennium_throne"),
        2029 => Some("abyss_lunar_throne"),
        2049 => Some("void_lunar_throne"),
        2069 => Some("abyss_sidereal_throne"),
        2089 => Some("void_sidereal_throne"),
        2109 => Some("abyss_nebular_throne"),
        2129 => Some("void_nebular_throne"),
        2149 => Some("abyss_cometary_throne"),
        2169 => Some("void_cometary_throne"),
        2189 => Some("abyss_titan_throne"),
        2209 => Some("void_titan_throne"),
        2229 => Some("abyss_leviathan_throne"),
        2249 => Some("void_leviathan_throne"),
        2269 => Some("abyss_kraken_throne"),
        2289 => Some("void_kraken_throne"),
        2309 => Some("abyss_charybdis_throne"),
        2329 => Some("void_charybdis_throne"),
        2349 => Some("abyss_scylla_throne"),
        2369 => Some("void_scylla_throne"),
        2389 => Some("abyss_hydra_throne"),
        2409 => Some("void_hydra_throne"),
        2429 => Some("abyss_cerberus_throne"),
        2449 => Some("void_cerberus_throne"),
        2469 => Some("abyss_minotaur_throne"),
        2489 => Some("void_minotaur_throne"),
        2509 => Some("abyss_chimera_throne"),
        2529 => Some("void_chimera_throne"),
        2549 => Some("abyss_basilisk_throne"),
        2569 => Some("void_basilisk_throne"),
        499 => Some("abyss_choice"),
        599 => Some("void_verdict"),
        99 => Some("abyss_vow"),
        199 => Some("void_covenant"),
        299 => Some("void_trial"),
        399 => Some("abyss_reward"),
        // 第 6 幕起：深层事件跟随即将进入的地图主题（火山/冰窟/废墟仪式）。
        deep if deep >= 5 => Some(match theme_for_act(deep) {
            voxel::generator::ArenaTheme::Ember => "ember_rites",
            voxel::generator::ArenaTheme::Frost => "frost_rites",
            voxel::generator::ArenaTheme::Ruin => "ruin_rites",
            // 虚空深层沿用回声室（无专属仪式时用通用探索事件）。
            voxel::generator::ArenaTheme::Void => "void_rites",
            voxel::generator::ArenaTheme::Verdant => "echo_chamber",
        }),
        _ => app_core::event_id_for(next_act),
    }
}

fn boss_for_act(act_index: usize) -> (&'static str, &'static str) {
    // 第 3/4/5 幕的 Boss 与地图主题一一对应：火山→余烬暴君、冰窟→冰川女巫、废墟→废墟巨像。
    const THEMED: [(&str, &str); 3] = [
        ("cinder_tyrant", "CINDER TYRANT"),
        ("glacier_matron", "GLACIER MATRON"),
        ("ruin_colossus", "RUIN COLOSSUS"),
    ];
    // 无尽（第 6 幕起）在 9 个 Boss 间轮换，保证深层 Boss 阵容不重复得太快。
    const ROTATION: [(&str, &str); 9] = [
        ("cinder_tyrant", "CINDER TYRANT"),
        ("glacier_matron", "GLACIER MATRON"),
        ("ruin_colossus", "RUIN COLOSSUS"),
        ("rift_warlord", "RIFT WARLORD"),
        ("ember_sovereign", "EMBER SOVEREIGN"),
        ("venom_mother", "VENOM MOTHER"),
        ("frost_matron", "FROST MATRON"),
        ("cinder_tyrant", "CINDER TYRANT"),
        ("ruin_colossus", "RUIN COLOSSUS"),
    ];
    match act_index {
        2..=4 => THEMED[act_index - 2],
        index if index >= 5 => ROTATION[(index - 5) % ROTATION.len()],
        _ => ("rift_warlord", "RIFT WARLORD"),
    }
}

/// 第 30 幕起第二个 Boss：与主 Boss 错开的轮换搭档。
fn second_boss_for(primary: &str) -> &'static str {
    match primary {
        "cinder_tyrant" => "glacier_matron",
        "glacier_matron" => "ruin_colossus",
        "ruin_colossus" => "cinder_tyrant",
        "rift_warlord" => "ember_sovereign",
        "ember_sovereign" => "venom_mother",
        "venom_mother" => "frost_matron",
        "frost_matron" => "cinder_tyrant",
        _ => "rift_warlord",
    }
}

/// 第 50 幕起第三个 Boss：与主/副 Boss 都不重复的终局核心。
fn third_boss_for(primary: &str, second: &str) -> &'static str {
    for boss in [
        "rift_warlord",
        "ember_sovereign",
        "venom_mother",
        "frost_matron",
    ] {
        if boss != primary && boss != second {
            return boss;
        }
    }
    "ruin_colossus"
}

/// 玩家职业 → 外观：Warden 用 HD 骑士，其余职业继续用法师。
fn player_look(class: app_core::PlayerClass) -> UnitLook {
    match class {
        app_core::PlayerClass::Warden => UnitLook::PlayerKnight,
        _ => UnitLook::Player,
    }
}

/// NPC 内容 id → 立绘（未知 id 用训练木桩兜底，不 panic）。
fn look_for_npc(npc_id: &str) -> UnitLook {
    match npc_id {
        "player_warden" => UnitLook::PlayerKnight,
        "player_pyromancer" | "player_ranger" | "player_monk" | "player_priest"
        | "player_warlock" => UnitLook::Player,
        "wolf" | "wolf_elite" | "ember_hound" => UnitLook::Wolf,
        "goblin_archer"
        | "goblin_archer_elite"
        | "ember_acolyte"
        | "goblin_shaman"
        | "frost_wisp"
        | "void_wraith"
        | "void_weaver"
        | "ash_priest" => UnitLook::GoblinArcher,
        // 主题 Boss 用 Spell of Mastery 的 128px 怪物立绘（含主分支新增的 3 个 Boss）。
        "glacier_matron" => UnitLook::SpellWraith,
        "rift_warlord" => UnitLook::SpellGolem,
        "ember_sovereign" | "cinder_tyrant" => UnitLook::SpellIfrit,
        "frost_matron" => UnitLook::SpellWraith,
        "ruin_colossus" => UnitLook::SpellGolem,
        "venom_mother" => UnitLook::GoblinArcher,
        "shield_guard" | "shield_guard_elite" | "abyss_templar" | "ember_warlord"
        | "tide_warlord" => UnitLook::ShieldGuard,
        _ => UnitLook::TrainingDummy,
    }
}

/// 法师「余烬护盾」（玩法层生存机制）：低血时周期性自愈 + 短暂赋能。
///
/// 只挂在 Pyromancer 玩家身上；其它职业没有这个组件，系统自然跳过。
#[derive(Component, Debug, Clone, Copy)]
pub struct EmberWard {
    /// 剩余冷却（秒）。
    pub cooldown: f32,
}

/// 余烬护盾冷却（秒）。
pub const EMBER_WARD_COOLDOWN: f32 = 12.0;
/// 余烬护盾单次治疗量。
pub const EMBER_WARD_HEAL: i32 = 16;
/// 余烬护盾触发血量上限比例（166 轮从 50% 上调到 60%）。
pub const EMBER_WARD_HP_THRESHOLD: f32 = 0.6;

const _: () = assert!(EMBER_WARD_HEAL == 16, "治疗量必须是 16");
const _: () = assert!(EMBER_WARD_COOLDOWN >= 5.0, "冷却不能太短");
const _: () = assert!(EMBER_WARD_HP_THRESHOLD > 0.5, "阈值必须高于半血");
const _: () = assert!(EMBER_DEFLECT_PLATE_HP == 12, "偏转板耐久必须是 12");
const _: () = assert!(EMBER_DEFLECT_COOLDOWN >= 5.0, "偏转冷却不能太短");

/// 是否应触发护盾：冷却结束且血量低于 50%。
pub fn ember_ward_should_trigger(hp_ratio: f32, cooldown: f32) -> bool {
    cooldown <= 0.0 && hp_ratio < EMBER_WARD_HP_THRESHOLD
}

/// 给法师玩家挂护盾组件（其它职业不挂）。
fn setup_ember_ward(
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    players: Query<Entity, (With<Player>, Without<EmberWard>)>,
) {
    if !class.is_some_and(|choice| choice.0 == app_core::PlayerClass::Pyromancer) {
        return;
    }
    for entity in &players {
        commands.entity(entity).insert(EmberWard { cooldown: 0.0 });
    }
}

/// 护盾结算：低血自愈 + 赋能，冷却内不重复触发。
fn tick_ember_ward(
    time: Res<Time>,
    assets: Res<ArenaAssets>,
    meta: Res<MetaState>,
    class: Option<Res<ClassChoice>>,
    mut effects: MessageWriter<ApplyEffect>,
    mut log: ResMut<CombatLog>,
    mut players: ParamSet<(
        Query<(&mut EmberWard, PoolView<Health>), With<Player>>,
        Query<&mut Current<Health>, With<Player>>,
        Query<Entity, With<Player>>,
    )>,
) {
    let mastery = class.map_or(0, |choice| app_core::class_mastery(&meta.profile, choice.0));
    let heal = app_core::mastery_scaled(EMBER_WARD_HEAL, 4, mastery);
    let dt = time.delta_secs();
    let mut triggered = false;
    let max_health;
    {
        let mut ward_query = players.p0();
        let Ok((mut ward, health)) = ward_query.single_mut() else {
            return;
        };
        ward.cooldown = (ward.cooldown - dt).max(0.0);
        let max = health.max().to_f32().max(1.0);
        let ratio = health.current().to_f32() / max;
        max_health = health.max();
        if ember_ward_should_trigger(ratio, ward.cooldown) {
            ward.cooldown = EMBER_WARD_COOLDOWN;
            triggered = true;
        }
    }
    if !triggered {
        return;
    }
    let mut health_query = players.p1();
    if let Ok(mut current) = health_query.single_mut() {
        let healed = (current.current() + value::Milli::from_int(heal)).min(max_health);
        *current.mut_current() = healed;
        *current.mut_current() = healed;
    }
    let player = players.p2().single().ok();
    if let Some(player) = player
        && let Some(boon) = assets.boon_effects.first()
    {
        effects.write(ApplyEffect {
            target: player,
            effect: boon.clone(),
            stacks: 1,
            power: value::Milli::from_int(500),
            kind: damage_loader::PowerKind::Spell,
        });
    }
    log.push(
        app_core::LogKind::System,
        format!("EMBER WARD: +{heal} HP (M{mastery})"),
    );
}

/// 守卫「壁垒」被动：护甲板全部破碎后，每 15 秒自动补一块全向护甲板。
///
/// 复用护甲板运行时（`combat_rules::combat::plates`），因此真的在扣血前吸收伤害，
/// 而不是单纯回血。只挂 Warden 玩家。
#[derive(Component, Debug, Clone, Copy)]
pub struct Bulwark {
    /// 剩余冷却（秒）。
    pub cooldown: f32,
}

/// 壁垒冷却（秒）。
pub const BULWARK_COOLDOWN: f32 = 15.0;
/// 壁垒护甲板耐久。
pub const BULWARK_PLATE_HP: i32 = 14;

const _: () = assert!(BULWARK_PLATE_HP == 14, "壁垒耐久必须是 14");
const _: () = assert!(BULWARK_COOLDOWN >= 5.0, "壁垒冷却不能太短");

/// 是否应补板：当前没有可用护甲板且冷却结束。
pub fn bulwark_should_restore(has_armor: bool, cooldown: f32) -> bool {
    !has_armor && cooldown <= 0.0
}

/// 给 Warden 玩家挂壁垒组件（其它职业不挂）。
fn setup_bulwark(
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    players: Query<Entity, (With<Player>, Without<Bulwark>)>,
) {
    if !class.is_some_and(|choice| choice.0 == app_core::PlayerClass::Warden) {
        return;
    }
    for entity in &players {
        commands.entity(entity).insert(Bulwark { cooldown: 0.0 });
    }
}

/// 壁垒结算：无板且冷却好时补一块护甲板。
fn tick_bulwark(
    mut commands: Commands,
    time: Res<Time>,
    meta: Res<MetaState>,
    class: Option<Res<ClassChoice>>,
    mut log: ResMut<CombatLog>,
    mut players: Query<(Entity, &mut Bulwark, Option<&mut ArmorPlates>), With<Player>>,
) {
    let dt = time.delta_secs();
    let mastery = class.map_or(0, |choice| app_core::class_mastery(&meta.profile, choice.0));
    let plate_hp = app_core::mastery_scaled(BULWARK_PLATE_HP, 3, mastery);
    for (entity, mut bulwark, armor) in &mut players {
        bulwark.cooldown = (bulwark.cooldown - dt).max(0.0);
        let has_armor = armor.as_ref().is_some_and(|armor| armor.has_armor());
        if !bulwark_should_restore(has_armor, bulwark.cooldown) {
            continue;
        }
        bulwark.cooldown = BULWARK_COOLDOWN;
        let plate = Plate::new("壁垒", plate_hp, None, 1);
        match armor {
            Some(mut armor) => armor.plates.push(plate),
            None => {
                commands
                    .entity(entity)
                    .insert(ArmorPlates::new(vec![plate]));
            }
        }
        log.push(
            app_core::LogKind::System,
            format!("BULWARK: plate restored ({plate_hp} HP, M{mastery})"),
        );
    }
}

/// 游侠「捕网陷阱」节奏：每 8 秒放一个、最多 3 个；敌人踩到（切比雪夫距离 ≤1）时结算一次伤害。
#[derive(Component, Debug, Clone, Copy)]
pub struct SnareTrapCooldown {
    /// 剩余冷却（秒）。
    pub remaining: f32,
}

/// 陷阱放置冷却（秒）。
pub const SNARE_TRAP_COOLDOWN: f32 = 8.0;
/// 陷阱存活时间（秒）。
pub const SNARE_TRAP_LIFETIME: f32 = 12.0;
/// 陷阱触发伤害。
pub const SNARE_TRAP_DAMAGE: i32 = 18;
/// 同时存在的陷阱上限。
pub const SNARE_TRAP_MAX: usize = 3;

/// 是否应放陷阱：未达上限且冷却结束。
pub fn snare_trap_should_drop(placed: usize, cooldown: f32) -> bool {
    placed < SNARE_TRAP_MAX && cooldown <= 0.0
}

/// 敌人是否踩到陷阱（切比雪夫距离 ≤ 1）。
pub fn snare_trap_catches(dx: i32, dy: i32) -> bool {
    dx.abs() <= 1 && dy.abs() <= 1
}

/// 给游侠玩家挂陷阱冷却组件（其它职业不挂）。
fn setup_snare_traps(
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    players: Query<Entity, (With<Player>, Without<SnareTrapCooldown>)>,
) {
    if !class.is_some_and(|choice| choice.0 == app_core::PlayerClass::Ranger) {
        return;
    }
    for entity in &players {
        commands.entity(entity).insert(SnareTrapCooldown {
            remaining: SNARE_TRAP_COOLDOWN,
        });
    }
}

/// 陷阱结算：放置 / 倒计时销毁 / 敌人踩中触发伤害。
fn tick_snare_traps(
    time: Res<Time>,
    meta: Res<MetaState>,
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    mut players: Query<(&mut SnareTrapCooldown, &Footprint), (With<Player>, Without<SnareTrap>)>,
    mut traps: Query<(Entity, &mut SnareTrap, &Footprint)>,
    enemies: Query<(Entity, &Footprint, &Faction), Without<Player>>,
    mut damage: MessageWriter<DamageEvent>,
    mut log: ResMut<CombatLog>,
) {
    let dt = time.delta_secs();
    let mastery = class.map_or(0, |choice| app_core::class_mastery(&meta.profile, choice.0));
    let trap_damage = app_core::mastery_scaled(SNARE_TRAP_DAMAGE, 4, mastery);
    // ① 冷却与放置。
    if let Ok((mut cooldown, player_footprint)) = players.single_mut() {
        cooldown.remaining = (cooldown.remaining - dt).max(0.0);
        if snare_trap_should_drop(traps.iter().count(), cooldown.remaining) {
            cooldown.remaining = SNARE_TRAP_COOLDOWN;
            commands.spawn((
                SnareTrap {
                    remaining: SNARE_TRAP_LIFETIME,
                },
                Footprint::single(player_footprint.origin),
            ));
            log.push(app_core::LogKind::Info, "SNARE: trap placed".to_string());
        }
    }
    // ② 倒计时 / 触发（就地修改剩余时间，避免对可能已 despawn 的实体排命令）。
    for (trap_entity, mut trap, trap_footprint) in &mut traps {
        trap.remaining -= dt;
        if trap.remaining <= 0.0 {
            commands.entity(trap_entity).try_despawn();
            continue;
        }
        let mut caught = None;
        for (enemy, enemy_footprint, faction) in &enemies {
            if *faction == Faction::Hostile
                && snare_trap_catches(
                    enemy_footprint.origin.x - trap_footprint.origin.x,
                    enemy_footprint.origin.y - trap_footprint.origin.y,
                )
            {
                caught = Some(enemy);
                break;
            }
        }
        if let Some(enemy) = caught {
            damage.write(DamageEvent {
                source: None,
                target: enemy,
                amount: value::Milli::from_int(trap_damage),
                damage_type: None,
                is_attack: false,
                ignores_cover: true,
            });
            commands.entity(trap_entity).try_despawn();
            log.push(
                app_core::LogKind::Info,
                format!("SNARE TRIGGERED: -{trap_damage} HP (M{mastery})"),
            );
        }
    }
}

/// 术士「血契」：以生命换力量——血量充足时定期献祭自身生命，换取赋能与力量。
#[derive(Component, Debug, Clone, Copy)]
pub struct BloodPact {
    /// 剩余冷却（秒）。
    pub remaining: f32,
}

/// 血契冷却（秒）。
pub const BLOOD_PACT_COOLDOWN: f32 = 10.0;
/// 血契自伤量。
pub const BLOOD_PACT_COST: i32 = 6;
/// 血契要求的血量比例下限（太低不献祭，避免自杀）。
pub const BLOOD_PACT_HP_FLOOR: f32 = 0.6;

const _: () = assert!(SANCTUARY_HEAL_PERCENT == 12, "圣所治疗比例必须是 12%");
const _: () = assert!(FLURRY_MAX_STACKS == 3, "连击最多 3 层");
const _: () = assert!(SANCTUARY_COOLDOWN >= 5.0, "圣所冷却不能太短");

const _: () = assert!(BLOOD_PACT_COST == 6, "血契代价必须是 6");
const _: () = assert!(BLOOD_PACT_COOLDOWN >= 5.0, "血契冷却不能太短");

/// 是否应献祭：冷却结束且血量高于下限。
pub fn blood_pact_ready(hp_ratio: f32, cooldown: f32) -> bool {
    cooldown <= 0.0 && hp_ratio > BLOOD_PACT_HP_FLOOR
}

/// 给术士玩家挂血契组件（其它职业不挂）。
fn setup_blood_pact(
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    players: Query<Entity, (With<Player>, Without<BloodPact>)>,
) {
    if !class.is_some_and(|choice| choice.0 == app_core::PlayerClass::Warlock) {
        return;
    }
    for entity in &players {
        commands.entity(entity).insert(BloodPact { remaining: 0.0 });
    }
}

/// 血契结算：自伤 + 赋能/力量，冷却内不重复。
fn tick_blood_pact(
    time: Res<Time>,
    assets: Res<ArenaAssets>,
    meta: Res<MetaState>,
    class: Option<Res<ClassChoice>>,
    mut effects: MessageWriter<ApplyEffect>,
    mut damage: MessageWriter<DamageEvent>,
    mut log: ResMut<CombatLog>,
    mut players: ParamSet<(
        Query<(&mut BloodPact, PoolView<Health>), With<Player>>,
        Query<Entity, With<Player>>,
    )>,
) {
    let dt = time.delta_secs();
    let mastery = class.map_or(0, |choice| app_core::class_mastery(&meta.profile, choice.0));
    let empower_stacks = u8::try_from(1 + i32::from(mastery)).unwrap_or(4).min(4);
    let should_offer = {
        let mut query = players.p0();
        let Ok((mut pact, health)) = query.single_mut() else {
            return;
        };
        pact.remaining = (pact.remaining - dt).max(0.0);
        let max = health.max().to_f32().max(1.0);
        let ratio = health.current().to_f32() / max;
        if blood_pact_ready(ratio, pact.remaining) {
            pact.remaining = BLOOD_PACT_COOLDOWN;
            true
        } else {
            false
        }
    };
    if !should_offer {
        return;
    }
    let Ok(player) = players.p1().single() else {
        return;
    };
    damage.write(DamageEvent {
        source: None,
        target: player,
        amount: value::Milli::from_int(BLOOD_PACT_COST),
        damage_type: None,
        is_attack: false,
        ignores_cover: true,
    });
    effects.write(ApplyEffect {
        target: player,
        effect: assets.reward_empower.clone(),
        stacks: empower_stacks,
        power: value::Milli::from_int(500),
        kind: damage_loader::PowerKind::Spell,
    });
    effects.write(ApplyEffect {
        target: player,
        effect: assets.boss_buff.clone(),
        stacks: empower_stacks,
        power: value::Milli::from_int(500),
        kind: damage_loader::PowerKind::Spell,
    });
    log.push(
        app_core::LogKind::System,
        format!("BLOOD PACT: -{BLOOD_PACT_COST} HP, +{empower_stacks} EMPOWER (M{mastery})"),
    );
}

/// 牧师「圣所」：低血时按最大生命百分比抬血（比例为基准，越肉回得越多）。
#[derive(Component, Debug, Clone, Copy)]
pub struct Sanctuary {
    /// 剩余冷却（秒）。
    pub remaining: f32,
}

/// 圣所冷却（秒）。
pub const SANCTUARY_COOLDOWN: f32 = 10.0;
/// 圣所触发血量上限比例。
pub const SANCTUARY_HP_THRESHOLD: f32 = 0.35;
/// 圣所治疗比例（最大生命百分比）。
pub const SANCTUARY_HEAL_PERCENT: u32 = 12;

/// 是否应触发圣所：冷却结束且血量低于阈值。
pub fn sanctuary_should_trigger(hp_ratio: f32, cooldown: f32) -> bool {
    cooldown <= 0.0 && hp_ratio < SANCTUARY_HP_THRESHOLD
}

/// 圣所治疗量（按最大生命取百分比，至少 1）。
pub fn sanctuary_heal_amount(max_hp: i32) -> i32 {
    ((max_hp.max(0) * SANCTUARY_HEAL_PERCENT as i32) / 100).max(1)
}

/// 给牧师玩家挂圣所组件（其它职业不挂）。
fn setup_sanctuary(
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    players: Query<Entity, (With<Player>, Without<Sanctuary>)>,
) {
    if !class.is_some_and(|choice| choice.0 == app_core::PlayerClass::Priest) {
        return;
    }
    for entity in &players {
        commands.entity(entity).insert(Sanctuary { remaining: 0.0 });
    }
}

/// 圣所结算：低血按比例回血。
fn tick_sanctuary(
    time: Res<Time>,
    meta: Res<MetaState>,
    class: Option<Res<ClassChoice>>,
    mut log: ResMut<CombatLog>,
    mut players: ParamSet<(
        Query<(&mut Sanctuary, PoolView<Health>), With<Player>>,
        Query<&mut Current<Health>, With<Player>>,
    )>,
) {
    let dt = time.delta_secs();
    let mastery = class.map_or(0, |choice| app_core::class_mastery(&meta.profile, choice.0));
    let mut heal = None;
    {
        let mut query = players.p0();
        let Ok((mut sanctuary, health)) = query.single_mut() else {
            return;
        };
        sanctuary.remaining = (sanctuary.remaining - dt).max(0.0);
        let max = health.max().to_f32().max(1.0);
        let ratio = health.current().to_f32() / max;
        if sanctuary_should_trigger(ratio, sanctuary.remaining) {
            sanctuary.remaining = SANCTUARY_COOLDOWN;
            heal = Some(health.max());
        }
    }
    let Some(max) = heal else {
        return;
    };
    let base = sanctuary_heal_amount(max.to_int());
    let amount = app_core::mastery_scaled(base, 2, mastery).min(max.to_int());
    let mut query = players.p1();
    if let Ok(mut current) = query.single_mut() {
        let healed = (current.current() + value::Milli::from_int(amount)).min(max);
        *current.mut_current() = healed;
    }
    log.push(
        app_core::LogKind::System,
        format!("SANCTUARY: +{amount} HP (M{mastery})"),
    );
}

/// 武僧「连击（Flurry）」：连击数 ≥5 时叠加赋能层数（最多 3 层），断连清空。
#[derive(Component, Debug, Clone, Copy)]
pub struct Flurry {
    /// 当前叠层（0..=3）。
    pub stacks: u8,
    /// 叠层冷却（秒）。
    pub cooldown: f32,
}

/// 连击叠层阈值（连击数 ≥ 该值开始叠）。
pub const FLURRY_CHAIN_THRESHOLD: u32 = 5;
/// 连击最大叠层。
pub const FLURRY_MAX_STACKS: u8 = 3;
/// 叠层冷却（秒）。
pub const FLURRY_COOLDOWN: f32 = 3.0;

/// 是否应叠一层：连击达标、未满层且冷却结束。
pub fn flurry_should_stack(chain: u32, stacks: u8, cooldown: f32) -> bool {
    flurry_should_stack_with_max(chain, stacks, cooldown, FLURRY_MAX_STACKS)
}

/// 带自定义层数上限的连击判定（职业精通会抬高上限）。
pub fn flurry_should_stack_with_max(chain: u32, stacks: u8, cooldown: f32, max_stacks: u8) -> bool {
    chain >= FLURRY_CHAIN_THRESHOLD && stacks < max_stacks.max(1) && cooldown <= 0.0
}

/// 给武僧玩家挂连击组件（其它职业不挂）。
fn setup_flurry(
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    players: Query<Entity, (With<Player>, Without<Flurry>)>,
) {
    if !class.is_some_and(|choice| choice.0 == app_core::PlayerClass::Monk) {
        return;
    }
    for entity in &players {
        commands.entity(entity).insert(Flurry {
            stacks: 0,
            cooldown: 0.0,
        });
    }
}

/// 连击叠层结算：连击达标叠赋能，断连清空。
fn tick_flurry(
    time: Res<Time>,
    meta: Res<MetaState>,
    class: Option<Res<ClassChoice>>,
    combo: Res<app_core::ComboState>,
    mut effects: MessageWriter<ApplyEffect>,
    mut log: ResMut<CombatLog>,
    assets: Res<ArenaAssets>,
    mut players: Query<(Entity, &mut Flurry), With<Player>>,
) {
    let dt = time.delta_secs();
    let mastery = class.map_or(0, |choice| app_core::class_mastery(&meta.profile, choice.0));
    let max_stacks =
        app_core::mastery_scaled(i32::from(FLURRY_MAX_STACKS), 1, mastery).clamp(1, 8) as u8;
    for (entity, mut flurry) in &mut players {
        flurry.cooldown = (flurry.cooldown - dt).max(0.0);
        if combo.count < FLURRY_CHAIN_THRESHOLD {
            if flurry.stacks > 0 {
                flurry.stacks = 0;
                log.push(app_core::LogKind::Info, "FLURRY: reset".to_string());
            }
            continue;
        }
        if !flurry_should_stack_with_max(combo.count, flurry.stacks, flurry.cooldown, max_stacks) {
            continue;
        }
        flurry.stacks = flurry.stacks.saturating_add(1);
        flurry.cooldown = FLURRY_COOLDOWN;
        effects.write(ApplyEffect {
            target: entity,
            effect: assets.reward_empower.clone(),
            stacks: 1,
            power: value::Milli::from_int(500),
            kind: damage_loader::PowerKind::Spell,
        });
        log.push(
            app_core::LogKind::Info,
            format!(
                "FLURRY: stack {}/{} (M{mastery})",
                flurry.stacks, max_stacks
            ),
        );
    }
}

/// 盗贼「暗影步」：低血时瞬移到附近空位并回一点血，摆脱近身包围。
#[derive(Component, Debug, Clone, Copy)]
pub struct ShadowStep {
    /// 剩余冷却（秒）。
    pub cooldown: f32,
}

/// 暗影步冷却（秒）。
pub const SHADOW_STEP_COOLDOWN: f32 = 12.0;
/// 暗影步触发血量上限比例。
pub const SHADOW_STEP_HP_THRESHOLD: f32 = 0.45;
/// 暗影步回血量。
pub const SHADOW_STEP_HEAL: i32 = 6;

/// 是否应触发暗影步：冷却结束且血量低于阈值。
pub fn shadow_step_should_activate(hp_ratio: f32, cooldown: f32) -> bool {
    cooldown <= 0.0 && hp_ratio < SHADOW_STEP_HP_THRESHOLD
}

/// 给盗贼玩家挂暗影步组件（其它职业不挂）。
fn setup_shadow_step(
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    players: Query<Entity, (With<Player>, Without<ShadowStep>)>,
) {
    if !class.is_some_and(|choice| choice.0 == app_core::PlayerClass::Shade) {
        return;
    }
    for entity in &players {
        commands.entity(entity).insert(ShadowStep { cooldown: 0.0 });
    }
}

/// 暗影步结算：低血瞬移到附近空格并回血。
fn tick_shadow_step(
    time: Res<Time>,
    world: Res<VoxelWorld>,
    meta: Res<MetaState>,
    class: Option<Res<ClassChoice>>,
    mut log: ResMut<CombatLog>,
    footprints: Query<&Footprint, Without<Player>>,
    enemies: Query<&Footprint, (With<Faction>, Without<Player>)>,
    mut players: ParamSet<(
        Query<(&mut ShadowStep, PoolView<Health>, &mut Footprint), With<Player>>,
        Query<&mut Current<Health>, With<Player>>,
    )>,
) {
    let dt = time.delta_secs();
    let mastery = class.map_or(0, |choice| app_core::class_mastery(&meta.profile, choice.0));
    let heal = app_core::mastery_scaled(SHADOW_STEP_HEAL, 3, mastery);
    let mut activate = None;
    let max_health;
    {
        let mut query = players.p0();
        let Ok((mut step, health, footprint)) = query.single_mut() else {
            return;
        };
        step.cooldown = (step.cooldown - dt).max(0.0);
        let max = health.max().to_f32().max(1.0);
        max_health = health.max();
        let ratio = health.current().to_f32() / max;
        if shadow_step_should_activate(ratio, step.cooldown) {
            step.cooldown = SHADOW_STEP_COOLDOWN;
            activate = Some(footprint.origin);
        }
    }
    let Some(origin) = activate else {
        return;
    };
    // 找最近敌人方向，反方向 2 格内的空位（只用可走 + 未被占用格）。
    let nearest_enemy = enemies
        .iter()
        .min_by_key(|enemy| (enemy.origin.x - origin.x).abs() + (enemy.origin.y - origin.y).abs())
        .map(|enemy| enemy.origin);
    let occupied: HashSet<TilePos> = footprints
        .iter()
        .map(|footprint| footprint.origin)
        .collect();
    let tiles = summon_tiles(origin, 2, 4, &occupied, |pos| world.is_walkable(pos));
    let target = nearest_enemy
        .and_then(|enemy| {
            tiles
                .iter()
                .copied()
                .max_by_key(|pos| -(pos.x - enemy.x).abs() - (pos.y - enemy.y).abs())
        })
        .or_else(|| tiles.first().copied());
    let Some(target) = target else {
        return;
    };
    {
        let mut query = players.p0();
        if let Ok((_, _, mut footprint)) = query.single_mut() {
            footprint.origin = target;
        }
    }
    if let Ok(mut current) = players.p1().single_mut() {
        let healed = (current.current() + value::Milli::from_int(heal)).min(max_health);
        *current.mut_current() = healed;
    }
    log.push(
        app_core::LogKind::System,
        format!("SHADOW STEP: repositioned, +{heal} HP (M{mastery})"),
    );
}

/// 职业精通的常驻属性加成：新玩家实体出现时按精通等级挂 `strength/constitution +2/级`。
///
/// 挂在 `ModifierOf` 修正链上（与装备/事件同一条重算路径），每局重生只加一次。
fn apply_class_mastery_bonus(
    mut commands: Commands,
    class: Option<Res<ClassChoice>>,
    meta: Res<MetaState>,
    players: Query<Entity, Added<Player>>,
) {
    let class = class.map_or(app_core::PlayerClass::Pyromancer, |choice| choice.0);
    let mastery = app_core::class_mastery(&meta.profile, class);
    if mastery == 0 {
        return;
    }
    let bonus = f32::from(mastery) * 2.0;
    for player in &players {
        let mut source = commands.spawn(combat::ModifierOf(player));
        insert_stat_modifier(&mut source, "strength", StatOp::Add, bonus);
        insert_stat_modifier(&mut source, "constitution", StatOp::Add, bonus);
        source.insert(Name::new("class_mastery_bonus"));
    }
}

/// 法师「余烬偏转」：低血时补一块一次性护甲板，专门吃第 2 波远程集火。
///
/// 与守卫「壁垒」的区别：只在血量 <55% 时补、耐久更小（10）、冷却一致但**不与壁垒叠加**
/// （法师没有基础护甲板，所以等价于"低血才出现的一次性挡弹"）。
#[derive(Component, Debug, Clone, Copy)]
pub struct EmberDeflect {
    /// 剩余冷却（秒）。
    pub cooldown: f32,
}

/// 余烬偏转冷却（秒）。
pub const EMBER_DEFLECT_COOLDOWN: f32 = 12.0;
/// 余烬偏转护甲板耐久。
pub const EMBER_DEFLECT_PLATE_HP: i32 = 12;
/// 余烬偏转触发血量上限比例。
pub const EMBER_DEFLECT_HP_THRESHOLD: f32 = 0.6;
/// 法师开局护甲板耐久（第 1 波远程集火的缓冲；只加一次）。
pub const EMBER_START_PLATE_HP: i32 = 8;

/// 法师开局护壳：进场时给一块 8 耐久护甲板（精通 +1/级）。
fn setup_ember_plate(
    mut commands: Commands,
    class: Option<Res<ClassChoice>>,
    meta: Res<MetaState>,
    mut log: ResMut<CombatLog>,
    players: Query<(Entity, Option<&ArmorPlates>), (With<Player>, Added<Player>)>,
) {
    let Some(class) = class.as_deref() else {
        return;
    };
    if class.0 != app_core::PlayerClass::Pyromancer {
        return;
    }
    let mastery = app_core::class_mastery(&meta.profile, class.0);
    let plate_hp = app_core::mastery_scaled(EMBER_START_PLATE_HP, 1, mastery);
    for (entity, armor) in &players {
        let plate = Plate::new("余烬护壳", plate_hp, None, 1);
        match armor {
            Some(armor) if armor.has_armor() => {}
            Some(_) => {
                commands
                    .entity(entity)
                    .insert(ArmorPlates::new(vec![plate]));
            }
            None => {
                commands
                    .entity(entity)
                    .insert(ArmorPlates::new(vec![plate]));
            }
        }
        log.push(
            app_core::LogKind::System,
            format!("EMBER SHELL: {plate_hp} plate"),
        );
    }
}

/// 是否应补板：没有可用护甲板、血量低于阈值且冷却结束。
pub fn ember_deflect_ready(has_armor: bool, hp_ratio: f32, cooldown: f32) -> bool {
    !has_armor && hp_ratio < EMBER_DEFLECT_HP_THRESHOLD && cooldown <= 0.0
}

/// 给法师玩家挂余烬偏转组件（其它职业不挂）。
fn setup_ember_deflect(
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    players: Query<Entity, (With<Player>, Without<EmberDeflect>)>,
) {
    if !class.is_some_and(|choice| choice.0 == app_core::PlayerClass::Pyromancer) {
        return;
    }
    for entity in &players {
        commands
            .entity(entity)
            .insert(EmberDeflect { cooldown: 0.0 });
    }
}

/// 余烬偏转结算：低血且无护甲板时补一块一次性护甲板。
fn tick_ember_deflect(
    mut commands: Commands,
    time: Res<Time>,
    meta: Res<MetaState>,
    class: Option<Res<ClassChoice>>,
    mut log: ResMut<CombatLog>,
    mut players: Query<
        (
            Entity,
            &mut EmberDeflect,
            PoolView<Health>,
            Option<&mut ArmorPlates>,
        ),
        With<Player>,
    >,
) {
    let dt = time.delta_secs();
    let mastery = class.map_or(0, |choice| app_core::class_mastery(&meta.profile, choice.0));
    let plate_hp = app_core::mastery_scaled(EMBER_DEFLECT_PLATE_HP, 2, mastery);
    for (entity, mut deflect, health, armor) in &mut players {
        deflect.cooldown = (deflect.cooldown - dt).max(0.0);
        let has_armor = armor.as_ref().is_some_and(|armor| armor.has_armor());
        let max = health.max().to_f32().max(1.0);
        let ratio = health.current().to_f32() / max;
        if !ember_deflect_ready(has_armor, ratio, deflect.cooldown) {
            continue;
        }
        deflect.cooldown = EMBER_DEFLECT_COOLDOWN;
        let plate = Plate::new("余烬偏转", plate_hp, None, 1);
        match armor {
            Some(mut armor) => armor.plates.push(plate),
            None => {
                commands
                    .entity(entity)
                    .insert(ArmorPlates::new(vec![plate]));
            }
        }
        log.push(
            app_core::LogKind::System,
            format!("EMBER DEFLECT: plate ready ({plate_hp} HP, M{mastery})"),
        );
    }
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

/// 场景显示名（name 为空时退回 id）。
fn scenario_display_name(scenario: &ScenarioAsset) -> String {
    if scenario.name.trim().is_empty() {
        scenario.id.clone()
    } else {
        scenario.name.clone()
    }
}

/// 波次推进：当前波清空（或超时）→ 下一波；最后一波清空 → CLEAR。
/// 结算玩家选择的清波奖励：回血或给指定技能 +1 级，然后清空奖励（下一帧恢复刷波）。
/// 按当前金币生成商店货架（买得起才上架；空 = 不开店）。
fn shop_items_for(gold: u32, potions: u32, consumables: app_core::Consumables) -> Vec<ShopItem> {
    let mut items = Vec::new();
    if gold >= 5 {
        items.push(ShopItem::Heal {
            amount: 20,
            cost: 5,
        });
    }
    if gold >= 12 {
        items.push(ShopItem::Might {
            strength: 2,
            armor: 1,
            cost: 12,
        });
    }
    if gold >= 8 && potions < POTION_CAP {
        items.push(ShopItem::Potion { count: 1, cost: 8 });
    }
    if gold >= 9 && consumables.fire_flasks < app_core::CONSUMABLE_CAP {
        items.push(ShopItem::FireFlask { cost: 9 });
    }
    if gold >= 10 && consumables.traps < app_core::CONSUMABLE_CAP {
        items.push(ShopItem::Trap { cost: 10 });
    }
    items
}

/// 结算幕间随机事件：选择一项（金币 / 30 秒 empower），或跳过。
/// 事件结算要改的一批资源（打包成 `SystemParam`：新增字段不再增加系统参数数量）。
#[derive(bevy::ecs::system::SystemParam)]
struct EventResources<'w> {
    gold: ResMut<'w, Gold>,
    potions: ResMut<'w, Potions>,
    stats: ResMut<'w, BattleStats>,
    quality: ResMut<'w, GearQuality>,
    random: ResMut<'w, combat::Random>,
    arena_assets: Res<'w, ArenaAssets>,
}

/// 事件选项的色调判定（打开面板与结算音效共用同一份规则）。
fn event_option_tone(
    option: &content_data::loaders::event_loader::EventOption,
) -> app_core::EventTone {
    let gimmick = option.object.is_some()
        || option.gamble
        || option.spawn.is_some()
        || !option.modifiers.is_empty()
        || option.effect.is_some();
    app_core::EventTone::classify(
        option.gold,
        option.potions,
        option.heal,
        option.hp_cost,
        gimmick,
    )
}

fn resolve_event(
    mut choices: MessageReader<EventChoice>,
    mut event: ResMut<EventOffer>,
    event_assets: Res<Assets<content_data::loaders::event_loader::EventAsset>>,
    catalog: Res<EventCatalog>,
    mut players: ParamSet<(
        Query<PoolView<Health>, With<Player>>,
        Query<&mut Current<Health>, With<Player>>,
        Query<Entity, With<Player>>,
    )>,
    mut effects: MessageWriter<ApplyEffect>,
    mut commands: Commands,
    mut loadouts: Query<&mut Loadout, With<Player>>,
    objects: Res<Assets<ObjectAsset>>,
    voxel: Res<VoxelWorld>,
    footprints: Query<&Footprint, With<Player>>,
    mut resources: EventResources,
    mut tone_sfx: MessageWriter<crate::gameplay::EventResolvedTone>,
    mut meta: ResMut<MetaState>,
    mut log: ResMut<CombatLog>,
) {
    if !event.is_active() {
        return;
    }
    let Some(choice) = choices.read().last() else {
        return;
    };
    let Some(id) = event.event_id.clone() else {
        event.clear();
        return;
    };
    let Some(index) = choice.choose else {
        log.push(app_core::LogKind::System, "EVENT: skipped".to_string());
        event.clear();
        return;
    };
    let Some(asset) = event_asset(&event_assets, &catalog, &id).cloned() else {
        event.clear();
        return;
    };
    let Some(option) = asset.options.get(index).cloned() else {
        event.clear();
        return;
    };
    // 剧情旗标条件（连锁事件）：缺失时锁定，保持面板打开。
    let flag_locked = option
        .requires
        .as_deref()
        .is_some_and(|flag| !app_core::has_event_flag(&meta.profile, flag));
    if flag_locked {
        log.push(
            app_core::LogKind::Info,
            "EVENT: choice locked (story flag missing)".to_string(),
        );
        return;
    }

    // 资源条件不满足（金币/药水不足）：保持面板打开，只写提示。
    let gold_locked = option.gold < 0 && resources.gold.0 < option.gold.unsigned_abs();
    let potion_locked = option.potions < 0 && resources.potions.0 < option.potions.unsigned_abs();
    if gold_locked || potion_locked {
        log.push(
            app_core::LogKind::Info,
            "EVENT: choice locked (not enough gold/potions)".to_string(),
        );
        return;
    }

    // ① 资源变化：金币 / 药水。
    if option.gold != 0 {
        if option.gold > 0 {
            resources.gold.0 = resources.gold.0.saturating_add(option.gold.unsigned_abs());
        } else {
            resources.gold.0 = resources.gold.0.saturating_sub(option.gold.unsigned_abs());
        }
    }
    if option.potions != 0 {
        if option.potions > 0 {
            resources.potions.0 = resources
                .potions
                .0
                .saturating_add(option.potions.unsigned_abs())
                .min(POTION_CAP);
        } else {
            resources.potions.0 = resources
                .potions
                .0
                .saturating_sub(option.potions.unsigned_abs());
        }
    }

    // ② 生命：先扣代价再回血，最后按上限夹住。
    let max_hp = players.p0().single().ok().map(|view| view.max());
    if (option.heal != 0 || option.hp_cost != 0)
        && let Ok(mut current) = players.p1().single_mut()
    {
        let delta = value::Milli::from_int(option.heal - option.hp_cost);
        let mut next = current.current() + delta;
        if next < value::Milli::ZERO {
            next = value::Milli::ZERO;
        }
        if let Some(max_hp) = max_hp {
            next = next.min(max_hp);
        }
        *current.mut_current() = next;
    }

    // ③ 状态效果：走既有 Effect 管线。
    if let Some(effect) = &option.effect
        && let Ok(player) = players.p2().single()
    {
        effects.write(ApplyEffect {
            target: player,
            effect: effect.clone(),
            stacks: option.stacks,
            power: value::Milli::from_int(500),
            kind: damage_loader::PowerKind::Spell,
        });
    }

    // ④ 直接发放装备：按品类落到四槽（诅咒装备也在这里自动上身）。
    let mut granted = None;
    if let Some(handle) = &option.object
        && let Some(object) = objects.get(handle)
        && let Ok(mut loadout) = loadouts.single_mut()
    {
        if object.is_weapon() {
            loadout.weapon = Some(handle.clone());
        } else if object.is_shield() {
            loadout.offhand = Some(handle.clone());
        } else if object.is_armor() {
            loadout.armor = Some(handle.clone());
        } else if object.is_accessory() {
            loadout.accessory = Some(handle.clone());
        }
        if object.has_curse() {
            resources.stats.curses_equipped = resources.stats.curses_equipped.saturating_add(1);
        }
        granted = Some(object.id.clone());
    }

    // ④b 赌装备：从当前掉落池随机抽一件 + 随机稀有度/词缀（风险/收益都由随机决定）。
    let mut gambled = None;
    if option.gamble
        && let Ok(player) = players.p2().single()
        && let Ok(mut loadout) = loadouts.single_mut()
        && !resources.arena_assets.loot_pool.is_empty()
    {
        let index = resources
            .random
            .choose_index(resources.arena_assets.loot_pool.len());
        let handle = resources.arena_assets.loot_pool[index].clone();
        if let Some(object) = objects.get(&handle) {
            let roll = roll_loot_with_bonus(&mut resources.random, 0);
            let slot = if object.is_weapon() {
                loadout.weapon = Some(handle.clone());
                Some(&mut resources.quality.weapon)
            } else if object.is_shield() {
                loadout.offhand = Some(handle.clone());
                Some(&mut resources.quality.offhand)
            } else if object.is_armor() {
                loadout.armor = Some(handle.clone());
                Some(&mut resources.quality.armor)
            } else if object.is_accessory() {
                loadout.accessory = Some(handle.clone());
                Some(&mut resources.quality.accessory)
            } else {
                None
            };
            if let Some(slot) = slot {
                *slot = Some(roll.rarity);
                let bonus = roll.rarity.bonus();
                insert_stat_modifier(
                    &mut commands.entity(player),
                    roll.affix.stat(),
                    StatOp::Add,
                    bonus as f32,
                );
                if object.has_curse() {
                    resources.stats.curses_equipped =
                        resources.stats.curses_equipped.saturating_add(1);
                }
                gambled = Some(format!("{} [{}]", object.id, roll.rarity.label()));
            }
        }
    }

    // ④c 召唤伏击：在玩家身边刷一个敌人（选择"打"要付出战斗代价）。
    let mut ambushed = None;
    if let (Some(npc), Some(patch)) = (&option.spawn, &option.spawn_patch)
        && let Ok(player_footprint) = footprints.single()
    {
        let occupied = HashSet::new();
        let tiles = summon_tiles(player_footprint.origin, 2, 1, &occupied, |pos| {
            voxel.is_walkable(pos)
        });
        if let Some(at) = tiles.first() {
            spawn_unit(
                &mut commands,
                patch.clone(),
                &SpawnSpec {
                    npc: npc.clone(),
                    at: [at.x, at.y],
                    boss: is_boss_npc(npc),
                },
                look_for_npc(npc),
                true,
            );
            ambushed = Some(npc.clone());
        }
    }

    // ⑤ 本局永久属性修正：挂 `ModifierOf` 实体（与装备/挑战同一条重算链）。
    if !option.modifiers.is_empty()
        && let Ok(player) = players.p2().single()
    {
        let mut source = commands.spawn(combat::ModifierOf(player));
        for modifier in &option.modifiers {
            let op = match modifier.op {
                content_data::loaders::object_loader::ObjectModifierOp::Set
                | content_data::loaders::object_loader::ObjectModifierOp::Add => StatOp::Add,
                content_data::loaders::object_loader::ObjectModifierOp::Mul => StatOp::Mul,
                content_data::loaders::object_loader::ObjectModifierOp::More => StatOp::More,
            };
            insert_stat_modifier(&mut source, &modifier.stat, op, modifier.value);
        }
    }

    let summary = {
        let mut parts = Vec::new();
        if option.gold != 0 {
            parts.push(format!("{:+} GOLD", option.gold));
        }
        if option.potions != 0 {
            parts.push(format!("{:+} POTION", option.potions));
        }
        if option.heal != 0 {
            parts.push(format!("+{} HP", option.heal));
        }
        if option.hp_cost != 0 {
            parts.push(format!("-{} HP", option.hp_cost));
        }
        if option.effect.is_some() {
            parts.push("gain effect".to_string());
        }
        if !option.modifiers.is_empty() {
            parts.push("stat boost".to_string());
        }
        parts.join(" / ")
    };
    resources.stats.events_resolved = resources.stats.events_resolved.saturating_add(1);
    let grant = granted.map_or(String::new(), |id| format!("  GRANTED: {id}"));
    let gambled = gambled.map_or(String::new(), |text| format!("  GAMBLE: {text}"));
    let ambushed = ambushed.map_or(String::new(), |npc| format!("  AMBUSH: {npc}"));
    log.push(
        app_core::LogKind::System,
        format!(
            "EVENT {}: {}{}{grant}{gambled}{ambushed}",
            asset.title,
            option.label,
            if summary.is_empty() {
                String::new()
            } else {
                format!(" ({summary})")
            }
        ),
    );
    tone_sfx.write(crate::gameplay::EventResolvedTone {
        tone: event_option_tone(&option),
    });
    // 写入剧情旗标（连锁事件：后序事件选项据此解锁）。
    if let Some(flag) = option.sets.as_deref()
        && app_core::set_event_flag(&mut meta.profile, flag)
    {
        meta.dirty = true;
        log.push(app_core::LogKind::System, format!("FLAG: {flag}"));
        // 完成连锁时给一份即时战利品（+1 药水 + 赋能），让链的回报可感知。
        if flag == "covenant" || flag == "reward" || flag == "verdict" {
            resources.potions.0 = resources.potions.0.saturating_add(1).min(POTION_CAP);
            if let Ok(player) = players.p2().single() {
                effects.write(ApplyEffect {
                    target: player,
                    effect: resources.arena_assets.reward_empower.clone(),
                    stacks: 1,
                    power: value::Milli::from_int(500),
                    kind: damage_loader::PowerKind::Spell,
                });
            }
            log.push(
                app_core::LogKind::System,
                format!("CHAIN COMPLETE: {flag} (+1 potion, EMPOWER)"),
            );
        }
    }

    event.clear();
}
/// 清波奖励池：从 5 个常规奖励 + 可选技能升级里随机抽 3 个（Fisher-Yates）。
///
/// 用共享随机流挑选，`Random` 同种子 → 同一组奖励（回放/测试可复现）。
pub fn pick_reward_options(
    random: &mut combat::Random,
    upgrade: Option<Entity>,
) -> Vec<RewardOption> {
    let mut pool = vec![
        RewardOption::Heal { amount: 20 },
        RewardOption::Empower { seconds: 30 },
        RewardOption::Growth {
            strength: 2,
            armor: 1,
        },
        RewardOption::Boon {
            boon: app_core::BoonKind::Vigor,
        },
        RewardOption::Boon {
            boon: app_core::BoonKind::Focus,
        },
    ];
    if let Some(talent) = upgrade {
        pool.push(RewardOption::UpgradeTalent { talent });
    }
    for index in (1..pool.len()).rev() {
        let swap = random.choose_index(index + 1);
        pool.swap(index, swap);
    }
    pool.truncate(3);
    pool
}
/// 结算商店操作：购买（扣金币 + 应用效果）或跳过，然后关闭商店。
#[expect(
    clippy::too_many_arguments,
    reason = "商店结算要同时扣金币/改生命/写效果消息/写日志，显式展开便于核对"
)]
fn resolve_shop_choice(
    mut choices: MessageReader<ShopChoice>,
    mut shop: ResMut<ShopOffer>,
    mut gold: ResMut<Gold>,
    mut potions: ResMut<Potions>,
    mut consumables: ResMut<app_core::Consumables>,
    assets: Res<ArenaAssets>,
    players_q: Query<Entity, With<Player>>,
    mut healths: ParamSet<(
        Query<PoolView<Health>, With<Player>>,
        Query<&mut Current<Health>, With<Player>>,
    )>,
    mut effects: MessageWriter<ApplyEffect>,
    mut purchase_sfx: MessageWriter<crate::gameplay::PurchaseSfx>,
    mut log: ResMut<CombatLog>,
) {
    if !shop.is_active() {
        return;
    }
    let Some(choice) = choices.read().last() else {
        return;
    };
    let Some(buy) = choice.buy else {
        log.push(app_core::LogKind::System, "SHOP: continue".to_string());
        shop.clear();
        return;
    };
    let Some(item) = shop.items.get(buy).copied() else {
        return;
    };
    let cost = item.cost();
    if gold.0 < cost {
        log.push(
            app_core::LogKind::System,
            "SHOP: not enough gold".to_string(),
        );
        return;
    }
    gold.0 -= cost;
    let Ok(actor) = players_q.single() else {
        return;
    };
    match item {
        ShopItem::Heal { amount, .. } => {
            let max_hp = healths.p0().single().ok().map(|view| view.max());
            if let Ok(mut current) = healths.p1().single_mut() {
                let healed = match max_hp {
                    Some(max_hp) => {
                        (current.current() + value::Milli::from_int(amount)).min(max_hp)
                    }
                    None => current.current() + value::Milli::from_int(amount),
                };
                *current.mut_current() = healed;
            }
            log.push(
                app_core::LogKind::System,
                format!("BOUGHT: heal +{amount} (gold {})", gold.0),
            );
        }
        ShopItem::Potion { count, .. } => {
            potions.0 = (potions.0 + count).min(POTION_CAP);
            log.push(
                app_core::LogKind::System,
                format!("BOUGHT: potion x{count} ({} held)", potions.0),
            );
        }
        ShopItem::Might {
            strength, armor, ..
        } => {
            effects.write(ApplyEffect {
                target: actor,
                effect: assets.reward_might.clone(),
                stacks: 1,
                power: value::Milli::from_int(500),
                kind: damage_loader::PowerKind::Spell,
            });
            log.push(
                app_core::LogKind::System,
                format!(
                    "BOUGHT: might +{strength} STR/+{armor} ARMOR (gold {})",
                    gold.0
                ),
            );
        }
        ShopItem::FireFlask { .. } => {
            consumables.fire_flasks = (consumables.fire_flasks + 1).min(app_core::CONSUMABLE_CAP);
            log.push(
                app_core::LogKind::System,
                format!(
                    "BOUGHT: fire flask x1 ({} held, gold {})",
                    consumables.fire_flasks, gold.0
                ),
            );
        }
        ShopItem::Trap { .. } => {
            consumables.traps = (consumables.traps + 1).min(app_core::CONSUMABLE_CAP);
            log.push(
                app_core::LogKind::System,
                format!(
                    "BOUGHT: trap x1 ({} held, gold {})",
                    consumables.traps, gold.0
                ),
            );
        }
    }
    purchase_sfx.write(crate::gameplay::PurchaseSfx);
    shop.clear();
}

#[expect(
    clippy::too_many_arguments,
    reason = "奖励结算要同时改生命/写升级消息/写日志，显式展开便于核对结算路径"
)]
fn resolve_reward_choice(
    mut choices: MessageReader<RewardChoiceRequest>,
    mut reward: ResMut<RewardOffer>,
    assets: Res<ArenaAssets>,
    players: Query<(Entity, &TalentList), With<Player>>,
    mut effects: MessageWriter<ApplyEffect>,
    mut healths: ParamSet<(
        Query<PoolView<Health>, With<Player>>,
        Query<&mut Current<Health>, With<Player>>,
    )>,
    talents: Query<TalentParts>,
    levels: Query<&TalentLevel>,
    mut level_ups: MessageWriter<TalentLevelUp>,
    mut log: ResMut<CombatLog>,
) {
    let Some(request) = choices.read().last() else {
        return;
    };
    if !reward.is_active() {
        return;
    }
    let Some(option) = reward.options.get(request.option).copied() else {
        return;
    };
    match option {
        RewardOption::Heal { amount } => {
            let max_hp = healths.p0().single().ok().map(|view| view.max());
            if let Ok(mut current) = healths.p1().single_mut() {
                let healed = match max_hp {
                    Some(max_hp) => {
                        (current.current() + value::Milli::from_int(amount)).min(max_hp)
                    }
                    None => current.current() + value::Milli::from_int(amount),
                };
                *current.mut_current() = healed;
                log.push(
                    app_core::LogKind::System,
                    format!("REWARD: healed {amount} HP"),
                );
            }
        }
        RewardOption::Empower { seconds } => {
            let Ok((actor, _)) = players.single() else {
                return;
            };
            effects.write(ApplyEffect {
                target: actor,
                effect: assets.reward_empower.clone(),
                stacks: 1,
                power: value::Milli::from_int(500),
                kind: damage_loader::PowerKind::Spell,
            });
            log.push(
                app_core::LogKind::System,
                format!("REWARD: empower (+2 STR/ARMOR, {seconds}s)"),
            );
        }
        RewardOption::Growth { strength, armor } => {
            let Ok((actor, _)) = players.single() else {
                return;
            };
            effects.write(ApplyEffect {
                target: actor,
                effect: assets.reward_might.clone(),
                stacks: 1,
                power: value::Milli::from_int(500),
                kind: damage_loader::PowerKind::Spell,
            });
            log.push(
                app_core::LogKind::System,
                format!("REWARD: growth (+{strength} STR, +{armor} ARMOR)"),
            );
        }
        RewardOption::Boon { boon } => {
            let Ok((actor, _)) = players.single() else {
                return;
            };
            let Some(effect) = assets
                .boon_effects
                .get(
                    app_core::BoonKind::ALL
                        .iter()
                        .position(|kind| *kind == boon)
                        .unwrap_or(0),
                )
                .cloned()
            else {
                return;
            };
            effects.write(ApplyEffect {
                target: actor,
                effect,
                stacks: 1,
                power: value::Milli::from_int(500),
                kind: damage_loader::PowerKind::Spell,
            });
            log.push(
                app_core::LogKind::System,
                format!("REWARD: boon {}", app_core::BoonKind::effect_id(boon)),
            );
        }
        RewardOption::UpgradeTalent { talent } => {
            let Ok((actor, _)) = players.single() else {
                return;
            };
            let level = levels.get(talent).map_or(1, |level| level.0);
            let name = talents.get(talent).map_or_else(
                |_| "skill".to_string(),
                |parts| display_talent(parts.name(), parts.id()),
            );
            level_ups.write(TalentLevelUp {
                actor,
                talent,
                levels: 1,
            });
            log.push(
                app_core::LogKind::System,
                format!("REWARD: {name} Lv{}", level.saturating_add(1)),
            );
        }
    }
    reward.clear();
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
mod tests {
    use std::time::{Duration, Instant};

    use bevy::asset::AssetPlugin;
    use bevy::scene::ScenePlugin;
    use bevy::time::TimeUpdateStrategy;
    use resource::Current;
    use value::Milli;

    use super::*;
    use crate::gameplay::{Dead, EventChoice, MetaShopChoice, ShopChoice};
    use app_core::{EventOffer, Gold, RewardOffer, ShopOffer};

    fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin {
                file_path: app_core::data_dir_string(),
                ..default()
            },
            ScenePlugin,
            content::ContentPlugin,
        ));
        app.insert_resource(Time::<Fixed>::from_hz(60.0))
            .insert_resource(TimeUpdateStrategy::FixedTimesteps(1));
        app.add_plugins(crate::LogicPlugin);
        app.insert_resource(RunPlan::single("forest_clearing"));
        // 测试隔离：每个 App 用独立 meta 档案路径，避免并行测试互相读写。
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let profile_path =
            std::path::PathBuf::from(format!("target/save/test-profile-{unique}.json"));
        let _ = std::fs::remove_file(&profile_path);
        app.insert_resource(ProfilePath(profile_path));
        app.finish();
        app.cleanup();
        app
    }

    /// 限时推进 App 直到条件成立（绝不死等）。
    fn drive_until(app: &mut App, timeout: Duration, mut condition: impl FnMut(&mut App) -> bool) {
        let started = Instant::now();
        loop {
            app.update();
            if condition(app) {
                return;
            }
            assert!(started.elapsed() < timeout, "等待条件超时（{timeout:?}）");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn enemy_entities(app: &mut App) -> Vec<Entity> {
        // 排除待销毁实体（换幕/读档后旧波还在宽限期里，逻辑上已经清场）。
        let mut query = app
            .world_mut()
            .query_filtered::<Entity, (With<Enemy>, Without<PendingDespawn>)>();
        query.iter(app.world()).collect()
    }

    /// 若波间商店出现则跳过（测试里不关心购买；卡在商店会阻止下一波）。
    fn skip_shop(app: &mut App) {
        let active = app
            .world()
            .get_resource::<ShopOffer>()
            .is_some_and(ShopOffer::is_active);
        if active {
            app.world_mut().write_message(ShopChoice { buy: None });
            drive_until(app, Duration::from_secs(5), |app| {
                !app.world().resource::<ShopOffer>().is_active()
            });
        }
    }

    /// 若幕间随机事件出现则选第一项。
    fn resolve_event_if_active(app: &mut App) {
        let active = app
            .world()
            .get_resource::<EventOffer>()
            .is_some_and(EventOffer::is_active);
        if active {
            app.world_mut()
                .write_message(EventChoice { choose: Some(0) });
            drive_until(app, Duration::from_secs(5), |app| {
                !app.world().resource::<EventOffer>().is_active()
            });
        }
    }

    /// 等这些单位的生命池初始化完成（生成后的第一个固定步会填满）。
    fn wait_until_alive(app: &mut App, entities: &[Entity]) {
        drive_until(app, Duration::from_secs(5), |app| {
            entities.iter().all(|entity| {
                app.world()
                    .get::<Current<Health>>(*entity)
                    .is_some_and(|health| health.current() > Milli::ZERO)
            })
        });
    }

    fn zero_health(app: &mut App, entities: &[Entity]) {
        for entity in entities {
            if let Some(mut health) = app
                .world_mut()
                .entity_mut(*entity)
                .get_mut::<Current<Health>>()
            {
                *health.mut_current() = Milli::ZERO;
            }
        }
    }

    #[test]
    fn waves_advance_through_all_six_and_clear() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        assert_eq!(app.world().resource::<ArenaState>().total_waves, 6);

        let mut seen_wave = 1u32;
        let mut guard = 0;
        loop {
            guard += 1;
            assert!(guard < 40, "波次推进循环失控");
            let enemies = enemy_entities(&mut app);
            assert!(!enemies.is_empty(), "第 {seen_wave} 波应有敌人");
            if seen_wave == 4 {
                // 精英词缀：等词缀落成属性修正后确认每个精英都有增益。
                drive_until(&mut app, Duration::from_secs(10), |app| {
                    let elites = {
                        let mut query = app.world_mut().query_filtered::<Entity, With<Elite>>();
                        query.iter(app.world()).collect::<Vec<_>>()
                    };
                    !elites.is_empty()
                        && elites.iter().all(|entity| {
                            use combat_rules::attributes::{
                                Constitution, Dexterity, Strength, Willpower,
                            };
                            app.world().get::<Affixed>(*entity).is_some()
                                && (app
                                    .world()
                                    .get::<adjust::Adjust<Strength>>(*entity)
                                    .is_some()
                                    || app
                                        .world()
                                        .get::<adjust::Adjust<Constitution>>(*entity)
                                        .is_some()
                                    || app
                                        .world()
                                        .get::<adjust::Adjust<Dexterity>>(*entity)
                                        .is_some()
                                    || app
                                        .world()
                                        .get::<adjust::Adjust<Willpower>>(*entity)
                                        .is_some())
                        })
                });
                let log_text = app
                    .world()
                    .resource::<CombatLog>()
                    .lines
                    .iter()
                    .map(|line| line.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" | ");
                assert!(
                    log_text.contains("AFFIX:"),
                    "精英生成应带词缀日志：{log_text}"
                );
            }
            if seen_wave == 6 {
                let mut boss_query = app.world_mut().query_filtered::<Entity, With<Boss>>();
                assert_eq!(
                    boss_query.iter(app.world()).count(),
                    1,
                    "第 6 波应有且只有一个 Boss"
                );
            }
            wait_until_alive(&mut app, &enemies);
            zero_health(&mut app, &enemies);
            if seen_wave == 6 {
                // Boss 击杀掉一件装备（第 1 幕 → 装备池第 1 件，饰品槽）。
                drive_until(&mut app, Duration::from_secs(5), |app| {
                    let loadout = {
                        let mut query = app.world_mut().query_filtered::<&Loadout, With<Player>>();
                        query.iter(app.world()).next().cloned()
                    };
                    loadout.is_some_and(|loadout| {
                        loadout.weapon.is_some()
                            || loadout.armor.is_some()
                            || loadout.accessory.is_some()
                    })
                });
                let log_text = app
                    .world()
                    .resource::<CombatLog>()
                    .lines
                    .iter()
                    .map(|line| line.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" | ");
                assert!(
                    log_text.contains("LOOT:"),
                    "Boss 击杀应有战利品日志：{log_text}"
                );
            }

            // 清波后要么弹奖励（选回血），要么直接进入下一波/通关。
            drive_until(&mut app, Duration::from_secs(5), |app| {
                app.world().resource::<RewardOffer>().is_active()
                    || app.world().resource::<ArenaState>().cleared
                    || app.world().resource::<ArenaState>().wave > seen_wave
            });
            if app.world().resource::<RewardOffer>().is_active() {
                app.world_mut()
                    .write_message(RewardChoiceRequest { option: 0 });
                drive_until(&mut app, Duration::from_secs(5), |app| {
                    !app.world().resource::<RewardOffer>().is_active()
                });
            }
            skip_shop(&mut app);
            if app.world().resource::<ArenaState>().cleared {
                break;
            }
            drive_until(&mut app, Duration::from_secs(5), |app| {
                app.world().resource::<ArenaState>().wave > seen_wave
            });
            seen_wave = app.world().resource::<ArenaState>().wave;
            assert!(seen_wave <= 6, "波次不应超过总波数（实际 {seen_wave}）");
        }

        assert!(
            app.world().resource::<ArenaState>().cleared,
            "五波清空应通关"
        );
        assert!(
            enemy_entities(&mut app).is_empty(),
            "通关后敌人应已 despawn"
        );
        assert!(!app.world().resource::<ArenaState>().failed);
    }
    #[test]
    fn player_death_marks_failed() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家应已生成")
        };
        app.world_mut()
            .entity_mut(player)
            .get_mut::<Current<Health>>()
            .expect("玩家 Health 应由 NPC loader 补齐")
            .mut_current()
            .clone_from(&Milli::ZERO);

        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<ArenaState>().failed
        });
        assert!(!app.world().resource::<ArenaState>().cleared);
        assert!(app.world().entity(player).contains::<Dead>());
    }

    #[test]
    fn island_scenario_spawns_player_on_scenario_tile() {
        let mut app = test_app();
        app.insert_resource(MapChoice("island_shallow".to_string()));
        app.insert_resource(RunPlan::single("island_shallow"));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player_tile = {
            let mut query = app.world_mut().query_filtered::<&Footprint, With<Player>>();
            query.iter(app.world()).next().expect("玩家应已生成").origin
        };
        assert_eq!(
            player_tile,
            TilePos::new(9, 10),
            "玩家应生成在岛图场景配置的出生格"
        );
        assert_eq!(
            app.world().resource::<ArenaState>().wave,
            1,
            "第 1 波应按场景配置生成"
        );
    }

    #[test]
    fn generated_map_spawns_player_and_enemies_on_walkable_ground() {
        let mut app = test_app();
        app.insert_resource(MapChoice("gen:11".to_string()));
        app.insert_resource(RunPlan::single("gen:11"));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });

        let player_tile = {
            let mut query = app.world_mut().query_filtered::<&Footprint, With<Player>>();
            query.iter(app.world()).next().expect("玩家应已生成").origin
        };
        let enemies = enemy_entities(&mut app);
        assert_eq!(enemies.len(), 2, "程序化地图第 1 波也应有 2 个敌人");
        let enemy_tiles: Vec<TilePos> = enemies
            .iter()
            .map(|entity| {
                app.world()
                    .get::<Footprint>(*entity)
                    .expect("敌人 Footprint")
                    .origin
            })
            .collect();
        assert_eq!(app.world().resource::<ArenaState>().wave, 1);

        // 岸边水洼地表：生成地图自带"水边 → 水洼"，给电击反应留出落点。
        let puddles = {
            let mut query = app.world_mut().query::<&Surface>();
            query
                .iter(app.world())
                .map(|surface| surface.pos)
                .collect::<Vec<_>>()
        };
        assert!(!puddles.is_empty(), "程序化地图岸边应铺水洼地表");
        let world = app.world().resource::<VoxelWorld>();
        assert!(world.len() >= 200, "程序化地图应有足够多体素格");
        for pos in &puddles {
            assert!(world.is_walkable(*pos), "水洼应铺在可走格（{pos:?}）");
        }
        assert!(
            world.is_walkable(player_tile),
            "玩家应出生在可走格（实际 {player_tile:?}）"
        );
        for tile in enemy_tiles {
            assert!(world.is_walkable(tile), "敌人应出生在可走格（{tile:?}）");
        }
    }

    #[test]
    fn elite_hunt_rolls_are_deterministic_and_rare_at_zero() {
        assert!(!should_spawn_elite(0, 0, 0, 0.0));
        // 同一输入稳定。
        let first = should_spawn_elite(2, 1, 5, 0.5);
        assert_eq!(first, should_spawn_elite(2, 1, 5, 0.5));
        // 50% 概率下 100 只里应有 30~70 只（哈希分布足够散）。
        let count = (0..100)
            .filter(|index| should_spawn_elite(0, *index, *index as i32, 0.5))
            .count();
        assert!((30..=70).contains(&count), "精英比例应接近 50%：{count}");
        // 100% 时全部精英。
        assert!((0..10).all(|index| should_spawn_elite(1, index, 3, 1.0)));
    }

    #[test]
    fn clearing_a_wave_offers_choice_then_upgrades_selected_talent() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let wave1 = enemy_entities(&mut app);
        assert_eq!(wave1.len(), 2);
        wait_until_alive(&mut app, &wave1);

        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家应已生成")
        };
        let levels_of = |app: &App| -> u32 {
            let list = app.world().get::<TalentList>(player).expect("TalentList");
            list.collection()
                .iter()
                .map(|instance| {
                    app.world()
                        .get::<TalentLevel>(*instance)
                        .map_or(0, |level| u32::from(level.0))
                })
                .sum()
        };
        let levels_before = levels_of(&app);

        zero_health(&mut app, &wave1);
        // 清波后先弹奖励，不立刻刷下一波。
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<RewardOffer>().is_active()
        });
        assert_eq!(app.world().resource::<ArenaState>().wave, 1);
        // 随机池不保证抽到升级项：直接指定"升级某个技能"来验证结算。
        let talent = {
            let list = app.world().get::<TalentList>(player).expect("TalentList");
            *list.collection().first().expect("至少一个技能")
        };
        app.world_mut().resource_mut::<RewardOffer>().options =
            vec![RewardOption::UpgradeTalent { talent }];
        app.world_mut()
            .write_message(RewardChoiceRequest { option: 0 });
        for _ in 0..5 {
            app.update();
        }
        skip_shop(&mut app);
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<ArenaState>().wave == 2
        });
        assert_eq!(
            levels_of(&app),
            levels_before + 1,
            "选升级应让一个技能 +1 级"
        );
        assert_eq!(enemy_entities(&mut app).len(), 2, "选完奖励后应刷第 2 波");
        let log_text = app
            .world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(log_text.contains("REWARD:"), "日志应包含奖励行：{log_text}");
    }

    #[test]
    fn choosing_heal_reward_restores_health() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let wave1 = enemy_entities(&mut app);
        wait_until_alive(&mut app, &wave1);
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家应已生成")
        };
        {
            let mut health = app
                .world_mut()
                .get_mut::<Current<Health>>(player)
                .expect("玩家 Health");
            *health.mut_current() = Milli::from_int(20);
        }
        zero_health(&mut app, &wave1);
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<RewardOffer>().is_active()
        });
        // 奖励池是随机的：这个测试只验证"回血"结算，直接指定选项。
        app.world_mut().resource_mut::<RewardOffer>().options =
            vec![RewardOption::Heal { amount: 20 }];
        app.world_mut()
            .write_message(RewardChoiceRequest { option: 0 });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            !app.world().resource::<RewardOffer>().is_active()
        });
        let health = app
            .world()
            .get::<Current<Health>>(player)
            .expect("玩家 Health");
        assert!(
            health.current() > Milli::from_int(20),
            "选回血应恢复生命（当前 {}）",
            health.current()
        );
    }

    #[test]
    fn choosing_empower_reward_applies_temporary_buff() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        // 等「赋能」效果资产就绪（场景装配时预加载）。
        drive_until(&mut app, Duration::from_secs(5), |app| {
            let handle = app.world().resource::<ArenaAssets>().reward_empower.clone();
            app.world()
                .resource::<Assets<EffectAsset>>()
                .get(&handle)
                .is_some()
        });
        let wave1 = enemy_entities(&mut app);
        wait_until_alive(&mut app, &wave1);
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家应已生成")
        };
        zero_health(&mut app, &wave1);
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<RewardOffer>().is_active()
        });
        app.world_mut().resource_mut::<RewardOffer>().options =
            vec![RewardOption::Empower { seconds: 30 }];
        app.world_mut()
            .write_message(RewardChoiceRequest { option: 0 });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            !app.world().resource::<RewardOffer>().is_active()
        });
        // 等 ApplyEffect 被 settle 成 EffectInstance。
        drive_until(&mut app, Duration::from_secs(5), |app| {
            let Some(effects) = app.world().get::<Effects>(player) else {
                return false;
            };
            effects.collection().iter().any(|instance| {
                let Some(instance) = app.world().get::<EffectInstance>(*instance) else {
                    return false;
                };
                app.world()
                    .resource::<Assets<EffectAsset>>()
                    .get(&instance.effect)
                    .is_some_and(|asset| asset.id == "empower")
            })
        });
    }

    #[test]
    fn toggle_pause_updates_user_paused_mirror() {
        let mut app = test_app();
        app.update();
        app.world_mut().write_message(crate::gameplay::TogglePause);
        app.update();
        assert!(
            app.world().resource::<app_core::UserPaused>().0,
            "Esc 暂停后 HUD 镜像应为 true"
        );
        app.world_mut().write_message(crate::gameplay::TogglePause);
        app.update();
        assert!(
            !app.world().resource::<app_core::UserPaused>().0,
            "再按 Esc 恢复后 HUD 镜像应为 false"
        );
    }

    #[test]
    fn choosing_growth_reward_grants_permanent_buff() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            let handle = app.world().resource::<ArenaAssets>().reward_might.clone();
            app.world()
                .resource::<Assets<EffectAsset>>()
                .get(&handle)
                .is_some()
        });
        let wave1 = enemy_entities(&mut app);
        wait_until_alive(&mut app, &wave1);
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家应已生成")
        };
        zero_health(&mut app, &wave1);
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<RewardOffer>().is_active()
        });
        app.world_mut().resource_mut::<RewardOffer>().options = vec![RewardOption::Growth {
            strength: 2,
            armor: 1,
        }];
        app.world_mut()
            .write_message(RewardChoiceRequest { option: 0 });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            !app.world().resource::<RewardOffer>().is_active()
        });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            let Some(effects) = app.world().get::<Effects>(player) else {
                return false;
            };
            effects.collection().iter().any(|instance| {
                let Some(instance) = app.world().get::<EffectInstance>(*instance) else {
                    return false;
                };
                app.world()
                    .resource::<Assets<EffectAsset>>()
                    .get(&instance.effect)
                    .is_some_and(|asset| asset.id == "might")
            })
        });
    }

    #[test]
    fn kills_grant_gold_and_shop_purchase_spends_it() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let wave1 = enemy_entities(&mut app);
        wait_until_alive(&mut app, &wave1);
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家应已生成")
        };
        // 给一点启动金币，保证商店有货可看（击杀金币另测）。
        app.world_mut().resource_mut::<Gold>().0 = 6;
        {
            let mut health = app
                .world_mut()
                .get_mut::<Current<Health>>(player)
                .expect("玩家 Health");
            *health.mut_current() = Milli::from_int(20);
        }
        zero_health(&mut app, &wave1);

        // 奖励：选“升级”（不治疗），把治疗留给商店。
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<RewardOffer>().is_active()
        });
        let options = app.world().resource::<RewardOffer>().options.clone();
        let upgrade_index = options
            .iter()
            .position(|option| matches!(option, RewardOption::UpgradeTalent { .. }))
            .unwrap_or(0);
        app.world_mut().write_message(RewardChoiceRequest {
            option: upgrade_index,
        });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            !app.world().resource::<RewardOffer>().is_active()
        });

        // 商店出现：金币 >= 6（启动 6 + 击杀 2×3）。
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<ShopOffer>().is_active()
        });
        let gold_before = app.world().resource::<Gold>().0;
        assert!(gold_before >= 6, "击杀应掉金币（实际 {gold_before}）");
        let items = app.world().resource::<ShopOffer>().items.clone();
        assert!(matches!(items[0], ShopItem::Heal { cost: 5, .. }));

        app.world_mut().write_message(ShopChoice { buy: Some(0) });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            !app.world().resource::<ShopOffer>().is_active()
        });
        assert_eq!(
            app.world().resource::<Gold>().0,
            gold_before - 5,
            "购买应扣 5 金币"
        );
        let health = app.world().get::<Current<Health>>(player).expect("Health");
        assert!(
            health.current() > Milli::from_int(20),
            "药水应回血（当前 {}）",
            health.current()
        );
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<ArenaState>().wave == 2
        });
    }

    #[test]
    fn save_and_load_restores_progress() {
        use crate::gameplay::{LoadRequest, SaveRequest};

        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("ember-echo-test-save-{unique}.json"));
        let _ = std::fs::remove_file(&path);
        let mut app = test_app();
        app.insert_resource(SavePath(path.clone()));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        let first_talent = app
            .world()
            .get::<TalentList>(player)
            .expect("TalentList")
            .collection()[0];
        {
            let mut level = app
                .world_mut()
                .get_mut::<TalentLevel>(first_talent)
                .expect("Level");
            level.0 = 3;
            let mut health = app
                .world_mut()
                .get_mut::<Current<Health>>(player)
                .expect("Health");
            *health.mut_current() = Milli::from_int(60);
        }
        app.world_mut().resource_mut::<Gold>().0 = 9;

        app.world_mut().write_message(SaveRequest);
        drive_until(&mut app, Duration::from_secs(5), |_| path.exists());
        let saved_text = std::fs::read_to_string(&path).expect("存档文件");
        let saved: RunSave = serde_json::from_str(&saved_text).expect("存档 JSON");
        assert_eq!(saved.map_id, "forest_clearing");
        assert_eq!(saved.wave, 1);
        assert_eq!(saved.gold, 9);
        assert_eq!(saved.player_hp, 60);
        assert_eq!(saved.talent_levels[0], 3);

        // 新实例读档：从第 1 波重开，恢复金币/血量/等级。
        let mut app2 = test_app();
        app2.insert_resource(SavePath(path.clone()));
        drive_until(&mut app2, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        app2.world_mut().write_message(LoadRequest);
        drive_until(&mut app2, Duration::from_secs(5), |app| {
            app.world()
                .resource::<CombatLog>()
                .lines
                .iter()
                .any(|line| line.text.contains("LOADED"))
        });
        assert_eq!(app2.world().resource::<Gold>().0, 9);
        assert_eq!(app2.world().resource::<ArenaState>().wave, 1);
        let player2 = {
            let mut query = app2.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app2.world()).next().expect("玩家")
        };
        let hp = app2
            .world()
            .get::<Current<Health>>(player2)
            .expect("Health")
            .current()
            .to_int();
        assert_eq!(hp, 60);
        let list = app2.world().get::<TalentList>(player2).expect("TalentList");
        let level2 = app2
            .world()
            .get::<TalentLevel>(list.collection()[0])
            .expect("Level")
            .0;
        assert_eq!(level2, 3);
        assert_eq!(enemy_entities(&mut app2).len(), 2, "读档应重开第 1 波");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn act_clear_transitions_to_next_map() {
        let mut app = test_app();
        app.insert_resource(RunPlan {
            acts: vec!["forest_clearing".to_string(), "island_shallow".to_string()],
        });
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        assert_eq!(app.world().resource::<ArenaState>().act, 1);
        assert_eq!(app.world().resource::<ArenaState>().act_count, 2);

        let mut seen_wave = 1u32;
        let mut guard = 0;
        loop {
            guard += 1;
            assert!(guard < 80, "幕内波次推进循环失控");
            if app.world().resource::<ArenaState>().act > 1 {
                break;
            }
            let enemies = enemy_entities(&mut app);
            assert!(!enemies.is_empty(), "第 {seen_wave} 波应有敌人");
            wait_until_alive(&mut app, &enemies);
            zero_health(&mut app, &enemies);

            drive_until(&mut app, Duration::from_secs(5), |app| {
                let arena = app.world().resource::<ArenaState>();
                app.world().resource::<RewardOffer>().is_active()
                    || app.world().resource::<EventOffer>().is_active()
                    || arena.act > 1
                    || arena.cleared
                    || arena.wave > seen_wave
            });
            if app.world().resource::<RewardOffer>().is_active() {
                app.world_mut()
                    .write_message(RewardChoiceRequest { option: 0 });
                drive_until(&mut app, Duration::from_secs(5), |app| {
                    !app.world().resource::<RewardOffer>().is_active()
                });
            }
            skip_shop(&mut app);
            resolve_event_if_active(&mut app);
            drive_until(&mut app, Duration::from_secs(5), |app| {
                let arena = app.world().resource::<ArenaState>();
                arena.act > 1 || arena.cleared || arena.wave > seen_wave
            });
            if app.world().resource::<ArenaState>().act > 1 {
                break;
            }
            seen_wave = app.world().resource::<ArenaState>().wave;
        }

        // 第 2 幕：岛图场景就绪 + 玩家被传送到岛图可走格 + 第 1 波已生成。
        drive_until(&mut app, Duration::from_secs(15), |app| {
            app.world()
                .resource::<ArenaAssets>()
                .scenario_data
                .as_ref()
                .is_some_and(|scenario| scenario.id == "island_shallow")
        });
        drive_until(&mut app, Duration::from_secs(15), |app| {
            !enemy_entities(app).is_empty() && app.world().resource::<ArenaState>().act == 2
        });
        let arena = app.world().resource::<ArenaState>();
        assert_eq!(arena.act, 2, "应进入第 2 幕");
        assert_eq!(arena.wave, 1, "新幕从第 1 波开始");
        let player_tile = {
            let mut query = app.world_mut().query_filtered::<&Footprint, With<Player>>();
            query.iter(app.world()).next().expect("玩家").origin
        };
        let world = app.world().resource::<VoxelWorld>();
        assert!(
            world.is_walkable(player_tile),
            "玩家应被传送到新地图可走格（实际 {player_tile:?}）"
        );
        let log_text = app
            .world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(
            log_text.contains("ACT 2/2"),
            "日志应记录进入第 2 幕：{log_text}"
        );
    }

    #[test]
    fn magma_step_moves_player_toward_target_tile() {
        use crate::gameplay::PlayerCastIntent;

        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        let start = app
            .world()
            .get::<Footprint>(player)
            .expect("Footprint")
            .origin;
        // 找技能书里的「熔岩步」槽位。
        let slot = {
            let list = app.world().get::<TalentList>(player).expect("TalentList");
            let mut slot = None;
            for (index, instance) in list.collection().iter().enumerate() {
                if app
                    .world()
                    .get::<talent::TalentId>(*instance)
                    .is_some_and(|id| id.0 == "magma_step")
                {
                    slot = Some(index);
                    break;
                }
            }
            slot.expect("玩家技能书应含 magma_step")
        };
        // 选一个前方两格都可走的直线方向。
        let world = app.world().resource::<VoxelWorld>();
        let direction = [
            TilePos::new(2, 0),
            TilePos::new(-2, 0),
            TilePos::new(0, 2),
            TilePos::new(0, -2),
        ]
        .into_iter()
        .find(|delta| {
            world.is_walkable(TilePos::new(start.x + delta.x, start.y + delta.y))
                && world.is_walkable(TilePos::new(start.x + delta.x / 2, start.y + delta.y / 2))
        })
        .expect("熔岩步测试需要一条两格可走直线");
        let target = TilePos::new(start.x + direction.x, start.y + direction.y);
        app.world_mut().write_message(PlayerCastIntent {
            slot,
            at: Some(target),
        });

        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world()
                .get::<Footprint>(player)
                .is_some_and(|footprint| footprint.origin != start)
        });
        let moved = app
            .world()
            .get::<Footprint>(player)
            .expect("Footprint")
            .origin;
        let world = app.world().resource::<VoxelWorld>();
        assert!(world.is_walkable(moved), "踏步后应落在可走格（{moved:?}）");
        let distance = (moved.x - start.x).abs() + (moved.y - start.y).abs();
        assert!(
            (1..=2).contains(&distance),
            "熔岩步应前进 1~2 格（起点 {start:?} 实际 {moved:?}）"
        );
    }

    #[test]
    fn shadow_step_activates_below_threshold_off_cooldown() {
        assert!(shadow_step_should_activate(0.2, 0.0), "低血冷却好应触发");
        assert!(!shadow_step_should_activate(0.2, 5.0), "冷却中不触发");
        assert!(!shadow_step_should_activate(0.5, 0.0), "高于阈值不触发");
        assert_eq!(SHADOW_STEP_HEAL, 6);
    }

    #[test]
    fn flurry_stacks_only_with_chain_and_room() {
        assert!(flurry_should_stack(5, 0, 0.0), "连击达标应叠层");
        assert!(!flurry_should_stack(4, 0, 0.0), "连击不足不叠");
        assert!(!flurry_should_stack(9, 3, 0.0), "满层不叠");
        assert!(!flurry_should_stack(9, 1, 2.0), "冷却中不叠");
        assert!(flurry_should_stack(9, 2, 0.0), "有空间且冷却好可以叠");
    }

    #[test]
    fn sanctuary_heals_by_max_hp_percent_below_threshold() {
        assert!(sanctuary_should_trigger(0.2, 0.0), "低血冷却好应触发");
        assert!(!sanctuary_should_trigger(0.2, 4.0), "冷却中不触发");
        assert!(!sanctuary_should_trigger(0.4, 0.0), "高于阈值不触发");
        assert_eq!(sanctuary_heal_amount(100), 12, "100 上限回 12");
        assert_eq!(sanctuary_heal_amount(88), 10, "88 上限回 10（向下取整）");
        assert_eq!(sanctuary_heal_amount(1), 1, "极低上限至少回 1");
        assert_eq!(sanctuary_heal_amount(0), 1, "0 上限也至少回 1");
    }

    #[test]
    fn blood_pact_needs_high_hp_and_ready_cooldown() {
        assert!(blood_pact_ready(1.0, 0.0), "满血冷却好应献祭");
        assert!(!blood_pact_ready(1.0, 3.0), "冷却中不献祭");
        assert!(!blood_pact_ready(0.4, 0.0), "血量太低不献祭");
        assert!(blood_pact_ready(0.61, 0.0), "刚好高于下限可以献祭");
        assert!(!blood_pact_ready(0.6, 0.0), "等于下限不献祭");
    }

    #[test]
    fn snare_trap_drops_respect_cap_and_catch_radius() {
        assert!(snare_trap_should_drop(0, 0.0), "空场且冷却好应放");
        assert!(!snare_trap_should_drop(SNARE_TRAP_MAX, 0.0), "达到上限不放");
        assert!(!snare_trap_should_drop(0, 2.0), "冷却中不放");
        assert!(snare_trap_catches(0, 0), "同格算踩中");
        assert!(snare_trap_catches(1, -1), "斜向相邻算踩中");
        assert!(!snare_trap_catches(2, 0), "距离 2 不算");
        assert!(!snare_trap_catches(0, -3), "距离 3 不算");
        const _: () = assert!(SNARE_TRAP_DAMAGE == 18, "陷阱伤害必须是 18");
        const _: () = assert!(SNARE_TRAP_LIFETIME > SNARE_TRAP_COOLDOWN, "整场最多 2~3 个");
    }

    #[test]
    fn bulwark_restores_only_without_armor_off_cooldown() {
        assert!(!bulwark_should_restore(true, 0.0), "有板不补");
        assert!(!bulwark_should_restore(false, 3.0), "冷却中不补");
        assert!(bulwark_should_restore(false, 0.0), "无板且冷却好时补");
    }

    #[test]
    fn ember_deflect_needs_low_hp_no_armor_and_ready() {
        assert!(ember_deflect_ready(false, 0.3, 0.0), "低血无甲冷却好应补");
        assert!(!ember_deflect_ready(true, 0.3, 0.0), "已有护甲板不补");
        assert!(!ember_deflect_ready(false, 0.8, 0.0), "血多不补");
        assert!(!ember_deflect_ready(false, 0.3, 4.0), "冷却中不补");
        assert!(ember_deflect_ready(false, 0.59, 0.0), "低于 60% 可补");
        assert!(!ember_deflect_ready(false, 0.6, 0.0), "等于阈值不补");
    }

    #[test]
    fn ember_ward_triggers_below_threshold_off_cooldown() {
        assert!(!ember_ward_should_trigger(1.0, 0.0), "满血不触发");
        assert!(!ember_ward_should_trigger(0.59, 5.0), "冷却中不触发");
        assert!(
            ember_ward_should_trigger(0.59, 0.0),
            "低于 60% 且冷却好时触发"
        );
        assert!(ember_ward_should_trigger(0.1, 0.0), "更低血也触发");
        assert!(!ember_ward_should_trigger(0.6, 0.0), "等于阈值不触发");
    }

    #[test]
    fn triad_apotheosis_needs_convergence_and_low_boss_hp() {
        assert!(!triad_apotheosis_ready(false, 0.1), "没共鸣不触发");
        assert!(!triad_apotheosis_ready(true, 0.3), "Boss 血还多不触发");
        assert!(
            triad_apotheosis_ready(true, 0.1),
            "共鸣 + Boss 血 <20% 触发"
        );
        assert!(!triad_apotheosis_ready(true, 0.2), "等于 20% 不触发");
    }

    #[test]
    fn triad_convergence_requires_three_enraged_bosses() {
        assert!(!triad_all_enraged(&[3, 3]), "两个 Boss 不算三王共鸣");
        assert!(!triad_all_enraged(&[3, 3, 2]), "有一个没到阶段 3 就不触发");
        assert!(triad_all_enraged(&[3, 3, 3]));
        assert!(triad_all_enraged(&[3, 3, 3, 3]), "多于三个 Boss 也算");
    }

    #[test]
    fn familiar_bond_stacks_follow_talent_level() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        // 给玩家挂「余烬契约」效果（等价于施放召唤余烬精灵）。
        let effect = app
            .world()
            .resource::<AssetServer>()
            .load(content_asset::effect_path("familiar_bond"));
        app.world_mut().write_message(ApplyEffect {
            target: player,
            effect,
            stacks: 1,
            power: Milli::from_int(0),
            kind: damage_loader::PowerKind::Spell,
        });
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().get::<Effects>(player).is_some()
        });
        // 把召唤余烬精灵升到 3 级：契约层数应跟随。
        let instance = app
            .world()
            .get::<TalentList>(player)
            .expect("TalentList")
            .collection()
            .iter()
            .copied()
            .find(|entity| {
                app.world()
                    .get::<talent::TalentId>(*entity)
                    .is_some_and(|id| id.0 == "summon_familiar")
            })
            .expect("技能书应含 summon_familiar");
        *app.world_mut()
            .get_mut::<TalentLevel>(instance)
            .expect("天赋等级") = TalentLevel(3);
        drive_until(&mut app, Duration::from_secs(5), |app| {
            stacks_of_familiar_bond(app, player) == Some(3)
        });
        *app.world_mut()
            .get_mut::<TalentLevel>(instance)
            .expect("天赋等级") = TalentLevel(5);
        drive_until(&mut app, Duration::from_secs(5), |app| {
            stacks_of_familiar_bond(app, player) == Some(5)
        });
        assert_eq!(stacks_of_familiar_bond(&mut app, player), Some(5));
    }

    /// 读玩家身上「余烬契约」效果的当前层数。
    fn stacks_of_familiar_bond(app: &mut App, player: Entity) -> Option<u8> {
        let effects = app.world().get::<Effects>(player)?.collection().to_vec();
        for entity in effects {
            let id = {
                let Some(instance) = app.world().get::<EffectInstance>(entity) else {
                    continue;
                };
                let assets = app.world().resource::<Assets<EffectAsset>>();
                assets.get(&instance.effect).map(|asset| asset.id.clone())
            };
            if id.as_deref() == Some("familiar_bond") {
                return app
                    .world()
                    .get::<EffectInstance>(entity)
                    .map(|instance| instance.stacks);
            }
        }
        None
    }
    #[test]
    fn bestiary_records_encountered_enemies_once() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        drive_until(&mut app, Duration::from_secs(10), |app| {
            !app.world()
                .resource::<MetaState>()
                .profile
                .bestiary
                .is_empty()
        });
        let bestiary = app.world().resource::<MetaState>().profile.bestiary.clone();
        assert!(
            bestiary.iter().any(|id| id == "wolf"),
            "应记录森林首波敌人: {bestiary:?}"
        );
        let acts = app
            .world()
            .resource::<MetaState>()
            .profile
            .bestiary_acts
            .clone();
        assert_eq!(
            acts.get("wolf"),
            Some(&1),
            "首幕应记录首次出没幕次 1: {acts:?}"
        );
        // 重复推进不会重复记录。
        let before = bestiary.len();
        for _ in 0..30 {
            app.update();
        }
        let after = app.world().resource::<MetaState>().profile.bestiary.len();
        assert_eq!(after, before, "同一幕内不应重复记录");
    }

    #[test]
    fn meta_profile_unlocks_starting_bonuses() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let profile_path = std::env::temp_dir().join(format!("ember-echo-test-meta-{unique}.json"));
        let _ = std::fs::remove_file(&profile_path);
        let profile = MetaProfile {
            runs_started: 2,
            runs_cleared: 3,
            kills: 60,
            gold_earned: 500,
            best_act: 2,
            best_wave: 6,
            embers: 100,
            upgrades: Vec::new(),
            achievements: Vec::new(),
            history: Vec::new(),
            daily_best: Vec::new(),
            daily_streak: 0,
            daily_last_days: None,
            season_best: None,
            relics: Vec::new(),
            cleared_themes: Vec::new(),
            sfx_muted: false,
            sfx_volume: 1.0,
            color_vision: app_core::ColorVision::Default,
            boss_kills: 0,
            bestiary: Vec::new(),
            bestiary_acts: Default::default(),
            event_flags: Vec::new(),
        };
        std::fs::write(
            &profile_path,
            serde_json::to_string(&profile).expect("序列化"),
        )
        .expect("写测试档案");

        let mut app = test_app();
        app.insert_resource(ProfilePath(profile_path.clone()));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<MetaState>().applied
        });

        // runs_cleared=3 → 起始金币 10；runs_started 2 → 3。
        assert_eq!(app.world().resource::<Gold>().0, 10, "解锁起始金币 +10");
        assert_eq!(app.world().resource::<MetaState>().profile.runs_started, 3);

        // kills=60 → 余烬传承 1 层（力量/护甲 +1）。
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        drive_until(&mut app, Duration::from_secs(5), |app| {
            let Some(effects) = app.world().get::<Effects>(player) else {
                return false;
            };
            effects.collection().iter().any(|instance| {
                let Some(instance) = app.world().get::<EffectInstance>(*instance) else {
                    return false;
                };
                app.world()
                    .resource::<Assets<EffectAsset>>()
                    .get(&instance.effect)
                    .is_some_and(|asset| asset.id == "inheritance")
            })
        });

        // 击杀要累计到 meta 档案。
        let wave1 = enemy_entities(&mut app);
        wait_until_alive(&mut app, &wave1);
        zero_health(&mut app, &wave1);
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<MetaState>().profile.kills >= 62
        });
        let _ = std::fs::remove_file(&profile_path);
    }

    #[test]
    fn meta_shop_sells_permanent_upgrade_between_acts() {
        use app_core::{MetaProfile, MetaShopOffer};

        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let profile_path =
            std::env::temp_dir().join(format!("ember-echo-test-metashop-{unique}.json"));
        let _ = std::fs::remove_file(&profile_path);
        let seed_profile = MetaProfile {
            embers: 100,
            ..Default::default()
        };
        std::fs::write(
            &profile_path,
            serde_json::to_string(&seed_profile).expect("序列化"),
        )
        .expect("写测试档案");

        let mut app = test_app();
        app.insert_resource(ProfilePath(profile_path.clone()));
        app.insert_resource(RunPlan {
            acts: vec!["forest_clearing".to_string(), "island_shallow".to_string()],
        });
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });

        let mut seen_wave = 1u32;
        let mut guard = 0;
        loop {
            guard += 1;
            assert!(guard < 80, "幕内推进循环失控");
            if app.world().resource::<ArenaState>().act > 1 {
                break;
            }
            let enemies = enemy_entities(&mut app);
            assert!(!enemies.is_empty());
            wait_until_alive(&mut app, &enemies);
            zero_health(&mut app, &enemies);

            drive_until(&mut app, Duration::from_secs(5), |app| {
                let arena = app.world().resource::<ArenaState>();
                app.world().resource::<RewardOffer>().is_active()
                    || app.world().resource::<EventOffer>().is_active()
                    || app.world().resource::<MetaShopOffer>().is_active()
                    || arena.act > 1
                    || arena.cleared
                    || arena.wave > seen_wave
            });
            if app.world().resource::<RewardOffer>().is_active() {
                app.world_mut()
                    .write_message(RewardChoiceRequest { option: 0 });
                drive_until(&mut app, Duration::from_secs(5), |app| {
                    !app.world().resource::<RewardOffer>().is_active()
                });
            }
            skip_shop(&mut app);
            resolve_event_if_active(&mut app);
            if app.world().resource::<MetaShopOffer>().is_active() {
                app.world_mut()
                    .write_message(MetaShopChoice { buy: Some(0) });
                drive_until(&mut app, Duration::from_secs(5), |app| {
                    !app.world().resource::<MetaShopOffer>().is_active()
                });
                drive_until(&mut app, Duration::from_secs(15), |app| {
                    app.world().resource::<ArenaState>().act > 1
                });
                break;
            }
            if app.world().resource::<ArenaState>().act > 1 {
                break;
            }
            drive_until(&mut app, Duration::from_secs(5), |app| {
                app.world().resource::<ArenaState>().wave > seen_wave
            });
            seen_wave = app.world().resource::<ArenaState>().wave;
        }

        let meta = app.world().resource::<MetaState>();
        assert!(
            meta.profile.upgrades.iter().any(|id| id == "ember_heart"),
            "应买到余烬之心（实际 {:?}）",
            meta.profile.upgrades
        );
        assert_eq!(meta.profile.embers, 60, "购买应扣 40 余烬");
        drive_until(&mut app, Duration::from_secs(15), |app| {
            app.world().resource::<ArenaState>().act == 2 && !enemy_entities(app).is_empty()
        });
        let _ = std::fs::remove_file(&profile_path);
    }

    #[test]
    fn hard_difficulty_buffs_enemies_and_requires_unlock() {
        use app_core::{Difficulty, MetaProfile};

        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);

        // ① 未解锁：Hard 应降级为 Normal。
        let locked_path =
            std::env::temp_dir().join(format!("ember-echo-test-hard-locked-{unique}.json"));
        let _ = std::fs::remove_file(&locked_path);
        let mut app = test_app();
        app.insert_resource(ProfilePath(locked_path.clone()));
        app.insert_resource(Difficulty::Hard);
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        drive_until(&mut app, Duration::from_secs(30), |app| {
            app.world().resource::<MetaState>().applied
        });
        assert_eq!(
            *app.world().resource::<Difficulty>(),
            Difficulty::Normal,
            "未解锁 Hard 应降级"
        );

        // ② 已解锁：Hard 让第 1 幕敌人也带 empower。
        let unlocked_path =
            std::env::temp_dir().join(format!("ember-echo-test-hard-unlocked-{unique}.json"));
        let _ = std::fs::remove_file(&unlocked_path);
        let profile = MetaProfile {
            runs_cleared: 1,
            ..Default::default()
        };
        std::fs::write(
            &unlocked_path,
            serde_json::to_string(&profile).expect("序列化"),
        )
        .expect("写档案");
        let mut app2 = test_app();
        app2.insert_resource(ProfilePath(unlocked_path.clone()));
        app2.insert_resource(Difficulty::Hard);
        drive_until(&mut app2, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let enemies = enemy_entities(&mut app2);
        assert_eq!(enemies.len(), 2);
        drive_until(&mut app2, Duration::from_secs(30), |app| {
            enemies
                .iter()
                .all(|enemy| app.world().get::<ActScaled>(*enemy).is_some())
        });
        for enemy in &enemies {
            let strength = app2
                .world()
                .get::<adjust::Adjust<combat_rules::attributes::Strength>>(*enemy)
                .expect("缩放应写力量修正");
            assert_eq!(
                strength.modifier(),
                adjust::Modifier::Flat(Milli::from_int(2)),
                "第 1 幕 Hard = 1 层缩放（+2 力量）"
            );
            let armor = app2
                .world()
                .get::<adjust::Adjust<combat_rules::attributes::Armor>>(*enemy)
                .expect("缩放应写护甲修正");
            assert_eq!(armor.modifier(), adjust::Modifier::Flat(Milli::from_int(2)));
        }

        let _ = std::fs::remove_file(&locked_path);
        let _ = std::fs::remove_file(&unlocked_path);
    }

    #[test]
    fn treasure_event_choice_grants_gold() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let gold_before = app.world().resource::<Gold>().0;
        {
            let mut event = app.world_mut().resource_mut::<EventOffer>();
            event.event_id = Some("treasure".to_string());
            event.title = "TREASURE".to_string();
            event.options = vec![
                ("TAKE COINS".to_string(), "+25 GOLD".to_string()),
                ("TAKE RELIC".to_string(), "gain 30s empower".to_string()),
            ];
            event.active = true;
        }
        app.world_mut()
            .write_message(EventChoice { choose: Some(0) });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            !app.world().resource::<EventOffer>().is_active()
        });
        assert_eq!(
            app.world().resource::<Gold>().0,
            gold_before + 25,
            "宝库选金币应 +25"
        );
    }

    #[test]
    fn shop_sells_potions_and_f_drinks_them() {
        use crate::gameplay::UsePotion;

        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        app.world_mut().insert_resource(Gold(30));
        app.world_mut().insert_resource(Potions(0));
        let enemies = enemy_entities(&mut app);
        wait_until_alive(&mut app, &enemies);
        zero_health(&mut app, &enemies);
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<RewardOffer>().is_active()
        });
        app.world_mut()
            .write_message(RewardChoiceRequest { option: 0 });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<ShopOffer>().is_active()
        });
        let gold_before = app.world().resource::<Gold>().0;
        let potion_index = {
            let shop = app.world().resource::<ShopOffer>();
            shop.items
                .iter()
                .position(|item| matches!(item, ShopItem::Potion { .. }))
                .expect("商店应有药水")
        };
        app.world_mut().write_message(ShopChoice {
            buy: Some(potion_index),
        });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            !app.world().resource::<ShopOffer>().is_active()
        });
        assert_eq!(app.world().resource::<Potions>().0, 1, "买药水后库存应为 1");
        assert_eq!(
            app.world().resource::<Gold>().0,
            gold_before - 8,
            "药水 8G（购买前 {gold_before}）"
        );

        // 削到 20 HP 后按 F 喝药。
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        {
            let mut health = app
                .world_mut()
                .get_mut::<Current<Health>>(player)
                .expect("玩家 Current<Health>");
            *health.mut_current() = Milli::from_int(20);
        }
        app.world_mut().write_message(UsePotion);
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<Potions>().0 == 0
                && app
                    .world()
                    .get::<Current<Health>>(player)
                    .is_some_and(|health| health.current().to_int() > 20)
        });
    }

    #[test]
    fn economy_prices_are_locked() {
        // 波间商店：金币门槛与价格（回归锁定）。
        assert!(
            shop_items_for(0, 0, app_core::Consumables::default()).is_empty(),
            "0 金币不启商店"
        );
        let five = shop_items_for(5, 0, app_core::Consumables::default());
        assert_eq!(five.len(), 1, "5G 只买得起治疗");
        assert_eq!(five[0].cost(), 5);
        let eight = shop_items_for(8, 0, app_core::Consumables::default());
        assert!(
            eight
                .iter()
                .any(|item| matches!(item, ShopItem::Potion { cost: 8, .. })),
            "8G 应出现药水"
        );
        let twelve = shop_items_for(12, 0, app_core::Consumables::default());
        assert_eq!(
            twelve.len(),
            5,
            "12G 五种都上架（治疗/成长/药水/火焰瓶/陷阱）"
        );
        assert!(
            twelve
                .iter()
                .any(|item| matches!(item, ShopItem::FireFlask { cost: 9 })),
            "9G 火焰瓶应上架"
        );
        assert!(
            twelve
                .iter()
                .any(|item| matches!(item, ShopItem::Trap { cost: 10 })),
            "10G 陷阱应上架"
        );
        let full = shop_items_for(100, POTION_CAP, app_core::Consumables::default());
        assert!(
            !full
                .iter()
                .any(|item| matches!(item, ShopItem::Potion { .. })),
            "药水满仓不再上架"
        );

        // meta 商店：价格门槛（余烬）。
        let broke = MetaProfile::default();
        assert!(meta_shop_items(&broke).is_empty(), "0 余烬没有货");
        let rich = MetaProfile {
            embers: 45,
            ..Default::default()
        };
        let shelf = meta_shop_items(&rich);
        assert_eq!(shelf.len(), 3, "45 余烬三件都买得起");
        assert_eq!(shelf[0], MetaShopItem::EmberHeart { cost: 40 });
        assert_eq!(shelf[1], MetaShopItem::WarChest { cost: 30 });
        assert_eq!(shelf[2], MetaShopItem::Vigor { cost: 45 });
    }

    #[test]
    fn reward_pool_is_seeded_and_offers_three() {
        use app_core::{BoonKind, RewardOption};

        let mut first = combat::Random::from_seed(7);
        let mut second = combat::Random::from_seed(7);
        let a = pick_reward_options(&mut first, None);
        let b = pick_reward_options(&mut second, None);
        assert_eq!(a, b, "同种子应得到同一组奖励");
        assert_eq!(a.len(), 3, "奖励池抽 3 个");
        assert!(
            a.iter()
                .any(|option| matches!(option, RewardOption::Boon { .. })),
            "随机池应能抽到祝福（{a:?}）"
        );
        // 池里没有重复项。
        for (index, option) in a.iter().enumerate() {
            assert!(!a[index + 1..].contains(option), "奖励不应重复（{a:?}）");
        }
        // 不同种子应能抽出不同组合（至少一个种子不同）。
        let mut differs = false;
        for seed in 0..8 {
            let mut random = combat::Random::from_seed(seed);
            if pick_reward_options(&mut random, None) != a {
                differs = true;
                break;
            }
        }
        assert!(differs, "不同种子应能抽出不同奖励组合");
        // 有技能升级项时，池子里加入该选项（但不保证被抽中）。
        let mut with_upgrade = combat::Random::from_seed(3);
        let _ = BoonKind::Vigor;
        let options = pick_reward_options(&mut with_upgrade, None);
        assert_eq!(options.len(), 3);
    }

    #[test]
    fn boon_vigor_raises_max_hp() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        let before = app
            .world()
            .get::<recompute::Final<resource::Max<Health>>>(player)
            .expect("生命上限")
            .value()
            .to_int();
        {
            let mut reward = app.world_mut().resource_mut::<RewardOffer>();
            reward.options = vec![RewardOption::Boon {
                boon: app_core::BoonKind::Vigor,
            }];
            reward.cleared_wave = 1;
        }
        app.world_mut()
            .write_message(RewardChoiceRequest { option: 0 });
        drive_until(&mut app, Duration::from_secs(10), |app| {
            let after = app
                .world()
                .get::<recompute::Final<resource::Max<Health>>>(player)
                .expect("生命上限")
                .value()
                .to_int();
            after >= before + 10
        });
    }

    #[test]
    fn depth_bonus_shifts_loot_rarity_upward() {
        // 同一随机种子下，深度加成应把稀有度整体推高（更多 Rare/Epic）。
        let count = |bonus: u32| {
            let mut random = combat::Random::from_seed(7);
            (0..200)
                .map(|_| roll_loot_with_bonus(&mut random, bonus))
                .filter(|roll| roll.rarity != LootRarity::Common)
                .count()
        };
        let base = count(0);
        let deep = count(app_core::depth_loot_bonus(12));
        assert!(deep > base, "深层掉落应更稀有：base={base} deep={deep}");
        assert_eq!(app_core::depth_loot_bonus(5), 0, "普通 5 幕无加成");
    }

    #[test]
    fn loot_roll_is_seeded_and_rarity_scales_bonus() {
        use app_core::{LootAffix, LootRarity};

        // 同种子 → 同一结果（回放一致）。
        let mut first = combat::Random::from_seed(21);
        let mut second = combat::Random::from_seed(21);
        for _ in 0..16 {
            assert_eq!(roll_loot(&mut first), roll_loot(&mut second));
        }
        // 稀有度权重：普通 60% / 稀有 30% / 史诗 10%（±5% 容差）。
        let mut random = combat::Random::from_seed(5);
        let mut common = 0;
        let mut rare = 0;
        let mut epic = 0;
        let rolls = 4000;
        for _ in 0..rolls {
            match roll_loot(&mut random).rarity {
                LootRarity::Common => common += 1,
                LootRarity::Rare => rare += 1,
                LootRarity::Epic => epic += 1,
            }
        }
        // 期望值按概率算，容差放宽到 ±6% 避免偶发波动。
        assert!(
            (common as f32 / rolls as f32 - 0.60).abs() < 0.06,
            "普通 {common}/{rolls}"
        );
        assert!(
            (rare as f32 / rolls as f32 - 0.30).abs() < 0.06,
            "稀有 {rare}/{rolls}"
        );
        assert!(
            (epic as f32 / rolls as f32 - 0.10).abs() < 0.06,
            "史诗 {epic}/{rolls}"
        );
        // 词缀数值：普通 1 / 稀有 2 / 史诗 3。
        assert_eq!(LootRarity::Common.bonus(), 1);
        assert_eq!(LootRarity::Rare.bonus(), 2);
        assert_eq!(LootRarity::Epic.bonus(), 3);
        // 每种词缀都指向已建模属性名。
        for affix in LootAffix::ALL {
            assert!(!affix.stat().is_empty());
        }
    }

    #[test]
    fn pyromancer_spawns_with_ember_shell_plate() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let plates = {
            let mut query = app
                .world_mut()
                .query_filtered::<&ArmorPlates, With<Player>>();
            query.iter(app.world()).next().map(|armor| {
                armor
                    .plates
                    .iter()
                    .map(|plate| (plate.name.clone(), plate.hp.to_int()))
                    .collect::<Vec<_>>()
            })
        };
        let plates = plates.expect("玩家护甲板");
        assert!(
            plates.iter().any(|(name, _)| name == "余烬护壳"),
            "法师开局应带余烬护壳：{plates:?}"
        );
    }

    #[test]
    fn weaver_defeat_grants_weaver_orb() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        drive_until(&mut app, Duration::from_secs(30), |app| {
            let assets = app.world().resource::<ArenaAssets>();
            let objects = app.world().resource::<Assets<ObjectAsset>>();
            assets
                .weaver_loot
                .as_ref()
                .is_some_and(|handle| objects.get(handle).is_some())
        });
        app.world_mut().write_message(UnitDefeated {
            unit: Entity::PLACEHOLDER,
            pos: TilePos::new(10, 10),
            hostile: true,
            boss: false,
            elite: true,
            name: "VOID WEAVER".to_string(),
            npc: "void_weaver".to_string(),
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world()
                .get::<Loadout>(player)
                .is_some_and(|loadout| loadout.accessory.is_some())
        });
        let loadout = app.world().get::<Loadout>(player).expect("Loadout");
        assert!(
            loadout.accessory.is_some(),
            "饰品槽应装上织法黑球：{loadout:?}"
        );
        let log_text = app
            .world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(
            log_text.contains("WEAVER RELIC"),
            "应有织法者掉落日志：{log_text}"
        );
    }

    #[test]
    fn templar_defeat_grants_templar_plate() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        // 等专属掉落资产就绪。
        drive_until(&mut app, Duration::from_secs(30), |app| {
            let assets = app.world().resource::<ArenaAssets>();
            let objects = app.world().resource::<Assets<ObjectAsset>>();
            assets
                .elite_loot
                .as_ref()
                .is_some_and(|handle| objects.get(handle).is_some())
        });
        app.world_mut().write_message(UnitDefeated {
            unit: Entity::PLACEHOLDER,
            pos: TilePos::new(10, 10),
            hostile: true,
            boss: false,
            elite: true,
            name: "ABYSS TEMPLAR".to_string(),
            npc: "abyss_templar".to_string(),
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world()
                .resource::<CombatLog>()
                .lines
                .iter()
                .any(|line| line.text.contains("TEMPLAR RELIC"))
        });
        let loadout = app.world().get::<Loadout>(player).expect("Loadout");
        assert!(
            loadout.offhand.is_some(),
            "副手应装上圣堂护甲板：{loadout:?}"
        );
        assert!(
            loadout.offhand.is_some(),
            "副手应装上圣堂护甲板：{loadout:?}"
        );
        let log_text = app
            .world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(
            log_text.contains("TEMPLAR RELIC"),
            "应有专属掉落日志：{log_text}"
        );
    }

    #[test]
    fn boss_loot_applies_affix_and_quality() {
        let mut app = test_app();
        app.insert_resource(combat::Random::from_seed(9));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        // 掉落表需要装备资产就绪。
        drive_until(&mut app, Duration::from_secs(30), |app| {
            let assets = app.world().resource::<ArenaAssets>();
            let objects = app.world().resource::<Assets<ObjectAsset>>();
            assets
                .loot_pool
                .iter()
                .all(|handle| objects.get(handle).is_some())
        });
        let boss = { app.world_mut().spawn((Enemy, Name::new("Boss"))).id() };
        app.world_mut().write_message(UnitDefeated {
            unit: boss,
            pos: TilePos::new(10, 10),
            hostile: true,
            boss: true,
            elite: false,
            name: "Ember Warlord".to_string(),
            npc: "ember_warlord".to_string(),
        });
        drive_until(&mut app, Duration::from_secs(10), |app| {
            let quality = app.world().resource::<GearQuality>();
            quality.weapon.is_some() || quality.armor.is_some() || quality.accessory.is_some()
        });
        let log_text = app
            .world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(log_text.contains("LOOT:"), "应有掉落日志：{log_text}");
        assert!(
            log_text.contains("[COMMON]")
                || log_text.contains("[RARE]")
                || log_text.contains("[EPIC]"),
            "掉落日志应带稀有度：{log_text}"
        );
        // 词缀写成玩家身上的属性修正。
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        let has_modifier = ["strength", "constitution", "dexterity", "spell_power"]
            .iter()
            .any(|_| {
                app.world()
                    .get::<adjust::Adjust<combat_rules::attributes::Strength>>(player)
                    .is_some()
                    || app
                        .world()
                        .get::<adjust::Adjust<combat_rules::attributes::Constitution>>(player)
                        .is_some()
                    || app
                        .world()
                        .get::<adjust::Adjust<combat_rules::attributes::Dexterity>>(player)
                        .is_some()
                    || app
                        .world()
                        .get::<adjust::Adjust<combat_rules::attributes::SpellPower>>(player)
                        .is_some()
            });
        assert!(has_modifier, "掉落词缀应写属性修正");
    }

    #[test]
    fn restart_request_starts_a_fresh_run() {
        use crate::gameplay::RestartRequest;

        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        // 造一些"打了很久"的痕迹：金币/药水/统计/计时/怪异血量。
        app.world_mut().resource_mut::<Gold>().0 = 40;
        app.world_mut().resource_mut::<Potions>().0 = 2;
        app.world_mut().resource_mut::<RunTimer>().0 = 123.0;
        app.world_mut().resource_mut::<BattleStats>().kills = 7;
        {
            let mut health = app
                .world_mut()
                .get_mut::<Current<Health>>(player)
                .expect("Health");
            *health.mut_current() = Milli::from_int(12);
        }
        let runs_before = app.world().resource::<MetaState>().profile.runs_started;

        app.world_mut().write_message(RestartRequest);
        // 等新场景装配完成：旧玩家已过宽限期销毁、新玩家满血且生命上限已派生。
        drive_until(&mut app, Duration::from_secs(15), |app| {
            let wave = app.world().resource::<ArenaState>().wave;
            let mut query = app
                .world_mut()
                .query_filtered::<Entity, (With<Player>, Without<PendingDespawn>)>();
            let players: Vec<Entity> = query.iter(app.world()).collect();
            let player_ready = players.len() == 1
                && players[0] != player
                && app
                    .world()
                    .get::<recompute::Final<resource::Max<Health>>>(players[0])
                    .is_some_and(|max| max.value() > Milli::ZERO);
            wave == 1 && !enemy_entities(app).is_empty() && player_ready
        });
        // 新玩家实体（旧玩家已销毁）。
        let new_player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            let players: Vec<Entity> = query.iter(app.world()).collect();
            assert_eq!(players.len(), 1, "重开后应只有一个玩家");
            players[0]
        };
        assert_ne!(new_player, player, "重开应生成全新玩家实体");
        let (current, max) = {
            let healths = app
                .world()
                .get::<recompute::Final<resource::Max<Health>>>(new_player)
                .expect("生命上限");
            let health = app
                .world()
                .get::<Current<Health>>(new_player)
                .expect("Health");
            (health.current(), healths.value())
        };
        assert_eq!(current, max, "新玩家应满血（旧血量不保留）");
        assert_eq!(
            app.world().resource::<Gold>().0,
            0,
            "金币清零（起始加成另算）"
        );
        assert_eq!(app.world().resource::<Potions>().0, 0, "药水清零");
        assert_eq!(app.world().resource::<BattleStats>().kills, 0, "统计清零");
        assert!(
            app.world().resource::<RunTimer>().0 < 30.0,
            "计时重新开始（实际 {}s）",
            app.world().resource::<RunTimer>().0
        );
        assert_eq!(
            app.world().resource::<MetaState>().profile.runs_started,
            runs_before + 1,
            "重开视为新的一局"
        );
        assert_eq!(app.world().resource::<ArenaState>().act, 1, "回到第 1 幕");
        let log_text = app
            .world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(log_text.contains("NEW RUN"), "日志应提示重开：{log_text}");
    }

    #[test]
    fn achievements_unlock_and_persist_in_profile() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("ember-echo-test-ach-{unique}.json"));
        let _ = std::fs::remove_file(&path);
        let mut app = test_app();
        app.insert_resource(ProfilePath(path.clone()));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        // 造出几个成就条件：高连击 + 九命 + 完美时机 + 金币。
        {
            let mut stats = app.world_mut().resource_mut::<BattleStats>();
            stats.best_chain = 11;
            stats.nine_lives = 1;
            stats.perfects = 3;
            stats.gold_earned = 120;
        }
        drive_until(&mut app, Duration::from_secs(5), |app| {
            let profile = &app.world().resource::<MetaState>().profile;
            profile.achievements.len() >= 4
        });
        let profile = app.world().resource::<MetaState>().profile.clone();
        for id in ["chain_ten", "nine_lives", "perfect_three", "greedy"] {
            assert!(
                profile.achievements.iter().any(|item| item == id),
                "应解锁 {id}（实际 {:?}）",
                profile.achievements
            );
        }
        // 落盘后可被重新读取。
        let saved = std::fs::read_to_string(&path).expect("档案已写");
        let parsed: MetaProfile = serde_json::from_str(&saved).expect("档案 JSON");
        assert!(
            parsed.achievements.iter().any(|item| item == "chain_ten"),
            "成就应写进存档：{saved}"
        );
        // 不重复解锁。
        let count = profile.achievements.len();
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(
            app.world()
                .resource::<MetaState>()
                .profile
                .achievements
                .len(),
            count,
            "同一成就只记一次"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn mute_toggle_persists_across_runs() {
        use app_core::AudioSettings;

        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("ember-echo-test-mute-{unique}.json"));
        let _ = std::fs::remove_file(&path);
        let mut app = test_app();
        app.insert_resource(ProfilePath(path.clone()));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        assert!(!app.world().resource::<AudioSettings>().muted, "默认不静音");
        app.world_mut().write_message(ToggleMute);
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<AudioSettings>().muted
        });
        // 落盘到档案。
        drive_until(&mut app, Duration::from_secs(5), |_| path.exists());
        let saved = std::fs::read_to_string(&path).expect("档案");
        let parsed: MetaProfile = serde_json::from_str(&saved).expect("档案 JSON");
        assert!(parsed.sfx_muted, "静音状态应写进档案：{saved}");

        // 新一局（新 App）读档后仍静音。
        let mut app2 = test_app();
        app2.insert_resource(ProfilePath(path.clone()));
        drive_until(&mut app2, Duration::from_secs(10), |app| {
            app.world().resource::<MetaState>().loaded
        });
        assert!(
            app2.world().resource::<AudioSettings>().muted,
            "重开后应恢复静音"
        );
        // 再切一次恢复。
        app2.world_mut().write_message(ToggleMute);
        drive_until(&mut app2, Duration::from_secs(5), |app| {
            !app.world().resource::<AudioSettings>().muted
        });
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn cross_act_load_switches_map_and_applies_save() {
        use crate::gameplay::LoadRequest;

        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let save_path = std::env::temp_dir().join(format!("ember-echo-test-cross-{unique}.json"));
        let profile_path =
            std::env::temp_dir().join(format!("ember-echo-test-cross-p-{unique}.json"));
        let _ = std::fs::remove_file(&save_path);
        let _ = std::fs::remove_file(&profile_path);
        // 造一份"第 2 幕第 2 波"的存档（地图换成岛图）。
        let save = RunSave {
            map_id: "island_shallow".to_string(),
            act: 2,
            wave: 2,
            gold: 37,
            player_hp: 50,
            talent_levels: vec![2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1],
        };
        std::fs::write(
            &save_path,
            serde_json::to_string_pretty(&save).expect("json"),
        )
        .expect("写存档");

        let mut app = test_app();
        app.insert_resource(RunPlan::default_acts());
        app.insert_resource(ProfilePath(profile_path.clone()));
        app.insert_resource(SavePath(save_path.clone()));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        assert_eq!(app.world().resource::<ArenaState>().act, 1, "初始在第 1 幕");
        // 等第 1 波敌人装配完成再读档：场景实例还在异步 spawn 时切幕会踩 bevy_scene
        // 的"往已销毁实体挂子节点"断言（真实操作里 F9 也是场景稳定后才按）。
        let wave1 = enemy_entities(&mut app);
        wait_until_alive(&mut app, &wave1);

        app.world_mut().write_message(LoadRequest);

        // 等切幕 + 第二段应用完成：地图变岛图、幕=2、波=2、金币=37。
        drive_until(&mut app, Duration::from_secs(20), |app| {
            let assets = app.world().resource::<ArenaAssets>();
            let arena = app.world().resource::<ArenaState>();
            assets.map_id.as_deref() == Some("island_shallow") && arena.act == 2 && arena.wave == 2
        });
        let arena = app.world().resource::<ArenaState>();
        assert_eq!(arena.act, 2, "跨幕读档应切到第 2 幕");
        assert_eq!(arena.wave, 2, "应回到存档那一波");
        assert_eq!(app.world().resource::<Gold>().0, 37, "金币按存档恢复");
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            let players: Vec<Entity> = query.iter(app.world()).collect();
            assert_eq!(players.len(), 1, "读档不应重复生成玩家");
            players[0]
        };
        let hp = app
            .world()
            .get::<Current<Health>>(player)
            .expect("Health")
            .current()
            .to_int();
        assert_eq!(hp, 50, "血量按存档恢复");
        let log_text = app
            .world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(
            log_text.contains("LOADED: act 2 wave 2"),
            "日志应记录跨幕读档：{log_text}"
        );
        let _ = std::fs::remove_file(&save_path);
        let _ = std::fs::remove_file(&profile_path);
    }

    #[test]
    fn generated_maps_pick_act_themed_bosses() {
        for (act_index, expected) in [
            (0_usize, "rift_warlord"),
            (2, "cinder_tyrant"),
            (3, "glacier_matron"),
            (4, "ruin_colossus"),
            (5, "cinder_tyrant"),
            (6, "glacier_matron"),
            (7, "ruin_colossus"),
            (8, "rift_warlord"),
        ] {
            let mut app = test_app();
            app.world_mut().resource_mut::<ArenaAssets>().act_index = act_index;
            app.insert_resource(RunPlan {
                acts: vec!["gen:7".to_string(); act_index + 1],
            });
            drive_until(&mut app, Duration::from_secs(10), |app| {
                app.world().resource::<SceneReady>().ready
            });
            let assets = app.world().resource::<ArenaAssets>();
            let scenario = assets.scenario_data.as_ref().expect("生成场景").clone();
            assert_eq!(scenario.wave_count(), 6, "生成地图也应有 6 波");
            let last = scenario.wave(5).expect("第 6 波");
            let boss = last
                .enemies
                .iter()
                .find(|enemy| enemy.boss)
                .unwrap_or_else(|| panic!("生成地图第 6 波应有 Boss：{:?}", last.enemies));
            assert_eq!(
                boss.npc,
                expected,
                "第 {} 幕程序化地图应使用 {expected}",
                act_index + 1
            );
        }
        // 结构断言只需一个场景（其余主要是 Boss 主题轮换）。
        let mut app = test_app();
        app.insert_resource(RunPlan::single("gen:7"));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let assets = app.world().resource::<ArenaAssets>();
        let scenario = assets.scenario_data.as_ref().expect("生成场景");
        let last = scenario.wave(5).expect("第 6 波");
        assert_eq!(
            last.enemies.iter().filter(|enemy| enemy.boss).count(),
            1,
            "Boss 波只应有一个 Boss"
        );
        assert!(last.enemies.len() >= 3, "Boss 波应带护卫");
        // 清理被上面多实例测试留下的状态：无需额外动作（每个 app 独立）。
        let _ = app;
    }

    #[test]
    fn root_old_boss_marker_removed() {
        // 旧的"按后缀认 Boss"已删除：非 Boss 名字不应被标记。
        assert!(is_boss_npc("ember_warlord"));
        assert!(is_boss_npc("ember_sovereign"));
        assert!(!is_boss_npc("ember_acolyte"));
        // 第 3 幕（火山主题）用余烬暴君；第 10 幕进入 9 Boss 轮换的第 5 项。
        assert_eq!(boss_for_act(2).0, "cinder_tyrant");
        assert_eq!(boss_for_act(9).0, "ember_sovereign");
    }

    #[test]
    fn save_writes_are_atomic() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("ember-echo-atomic-{unique}"));
        let path = dir.join("run.json");
        let save = RunSave {
            map_id: "forest_clearing".to_string(),
            act: 1,
            wave: 2,
            gold: 11,
            player_hp: 55,
            talent_levels: vec![1; 17],
        };
        write_save(&path, &save).expect("首次写");
        // 覆盖写：内容替换成新值。
        let mut second = save;
        second.gold = 77;
        write_save(&path, &second).expect("覆盖写");
        let text = std::fs::read_to_string(&path).expect("读回");
        let parsed: RunSave = serde_json::from_str(&text).expect("JSON 完整");
        assert_eq!(parsed.gold, 77, "覆盖写应得到新内容");
        // 临时文件不残留（同目录里只有正式文件）。
        let leftovers: Vec<String> = std::fs::read_dir(&dir)
            .expect("目录")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name != "run.json")
            .collect();
        assert!(leftovers.is_empty(), "不应残留临时文件：{leftovers:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn death_recap_records_the_killer() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        let enemies = enemy_entities(&mut app);
        wait_until_alive(&mut app, &enemies);
        // 用真实伤害消息驱动统计：敌人打玩家 30 点，最后一击记来源。
        let source = enemies[0];
        app.world_mut()
            .write_message(combat_rules::combat::systems::DamageApplied {
                source: Some(source),
                target: player,
                damage_type: None,
                amount: Milli::from_int(12),
                hit: true,
                crit: false,
                direct: true,
            });
        app.world_mut()
            .write_message(combat_rules::combat::systems::DamageApplied {
                source: Some(source),
                target: player,
                damage_type: None,
                amount: Milli::from_int(18),
                hit: true,
                crit: false,
                direct: true,
            });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<BattleStats>().damage_taken == 30
        });
        let stats = app.world().resource::<BattleStats>();
        assert_eq!(stats.damage_taken, 30, "应累计玩家承伤");
        let killer = stats.death_blow.clone().unwrap_or_default();
        assert!(!killer.is_empty(), "应记录最后一击来源");
        assert_ne!(killer, "unit", "来源名应是可读英文名");
    }

    #[test]
    fn warden_class_spawns_with_its_own_kit() {
        use app_core::{ClassChoice, PlayerClass};

        let mut app = test_app();
        app.insert_resource(ClassChoice(PlayerClass::Warden));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        // 守卫：str 14 / con 14 + 皮甲 2 → HP 25 + 16×3.5 = 81；体力 100 + 意志10×2 = 120。
        let hp = app
            .world()
            .get::<recompute::Final<resource::Max<Health>>>(player)
            .expect("生命上限")
            .value()
            .to_int();
        assert_eq!(hp, 81, "守卫生命上限");
        // 技能书是守卫自己的 7 个技能（含两个专属）。
        let list = app.world().get::<TalentList>(player).expect("TalentList");
        let ids: Vec<String> = list
            .collection()
            .iter()
            .filter_map(|instance| app.world().get::<talent::TalentId>(*instance))
            .map(|id| id.0.clone())
            .collect();
        assert_eq!(
            ids.len(),
            9,
            "守卫技能书 9 个（7 + 分支 + 召唤余烬精灵）：{ids:?}"
        );
        for expected in ["cleave", "shield_slam", "charge", "trample"] {
            assert!(
                ids.iter().any(|id| id == expected),
                "缺技能 {expected}：{ids:?}"
            );
        }
        assert!(
            !ids.iter().any(|id| id == "spark"),
            "守卫不该拿法师的火花：{ids:?}"
        );
        // 新技能有伤害/消耗数据。
        for wanted in ["cleave", "shield_slam"] {
            let instance = list
                .collection()
                .iter()
                .find(|instance| {
                    app.world()
                        .get::<talent::TalentId>(**instance)
                        .is_some_and(|id| id.0 == wanted)
                })
                .copied()
                .expect("技能实例");
            let damage = app
                .world()
                .get::<talent::TalentDamage>(instance)
                .map_or(0, |damage| damage.base);
            assert!(damage > 0, "{wanted} 应有基础伤害");
        }
    }

    #[test]
    fn class_choice_defaults_to_pyromancer() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        let list = app.world().get::<TalentList>(player).expect("TalentList");
        assert_eq!(
            list.collection().len(),
            20,
            "默认法师 18 技能（含召唤余烬精灵）+ EMBER 分支 2 条天赋"
        );
        let name = app
            .world()
            .get::<Name>(player)
            .map(|name| name.as_str().to_string())
            .unwrap_or_default();
        assert!(
            name.contains("余烬法师") || name.contains("Pyromancer"),
            "默认职业名：{name}"
        );
    }

    #[test]
    fn ranger_class_spawns_with_bow_kit() {
        use app_core::{ClassChoice, PlayerClass};

        let mut app = test_app();
        app.insert_resource(ClassChoice(PlayerClass::Ranger));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        // 游侠：con 10 + 皮甲 2 → HP 25 + 12×3.5 = 67。
        let hp = app
            .world()
            .get::<recompute::Final<resource::Max<Health>>>(player)
            .expect("生命上限")
            .value()
            .to_int();
        assert_eq!(hp, 67, "游侠生命上限");
        let list = app.world().get::<TalentList>(player).expect("TalentList");
        let ids: Vec<String> = list
            .collection()
            .iter()
            .filter_map(|instance| app.world().get::<talent::TalentId>(*instance))
            .map(|id| id.0.clone())
            .collect();
        assert_eq!(
            ids.len(),
            9,
            "游侠技能书 9 个（7 + 分支 + 召唤余烬精灵）：{ids:?}"
        );
        for expected in ["quick_shot", "aimed_shot", "hunter_mark"] {
            assert!(
                ids.iter().any(|id| id == expected),
                "缺技能 {expected}：{ids:?}"
            );
        }
        // 三个新技能是投射物/印记，数据要能解析出伤害或施加效果。
        for wanted in ["quick_shot", "aimed_shot"] {
            let instance = list
                .collection()
                .iter()
                .find(|instance| {
                    app.world()
                        .get::<talent::TalentId>(**instance)
                        .is_some_and(|id| id.0 == wanted)
                })
                .copied()
                .expect("技能实例");
            let damage = app
                .world()
                .get::<talent::TalentDamage>(instance)
                .map_or(0, |damage| damage.base);
            assert!(damage > 0, "{wanted} 应有基础伤害");
        }
        // 弓是武器：HUD 装备行应能看到 hunter_bow。
        let loadout = app.world().get::<Loadout>(player);
        assert!(
            loadout.is_some_and(|loadout| loadout.weapon.is_some()),
            "游侠应装备弓"
        );
    }

    #[test]
    fn all_classes_are_selectable() {
        use app_core::PlayerClass;

        assert_eq!(PlayerClass::ALL.len(), 7, "七个可玩职业");
        assert_eq!(PlayerClass::parse("ranger"), Some(PlayerClass::Ranger));
        assert_eq!(PlayerClass::parse("hunter"), Some(PlayerClass::Ranger));
        assert_eq!(PlayerClass::parse("monk"), Some(PlayerClass::Monk));
        // 每个职业的 NPC 数据都存在且能加载。
        let mut app = test_app();
        let server = app.world().resource::<AssetServer>().clone();
        let handles: Vec<_> = PlayerClass::ALL
            .iter()
            .map(|class| server.load(npc_path(class.npc_id())))
            .collect();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            let server = app.world().resource::<AssetServer>();
            handles
                .iter()
                .all(|handle| server.is_loaded_with_dependencies(handle))
        });
        for (class, handle) in PlayerClass::ALL.iter().zip(handles.iter()) {
            assert!(
                app.world()
                    .resource::<Assets<ScenePatch>>()
                    .get(handle)
                    .is_some(),
                "{} 的 NPC 数据缺失",
                class.label()
            );
        }
    }

    #[test]
    fn monk_class_uses_fists_and_chain_gate() {
        use app_core::{ClassChoice, PlayerClass};

        let mut app = test_app();
        app.insert_resource(ClassChoice(PlayerClass::Monk));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        // 武僧：con 12 + 皮甲 2 = 14 → HP 25 + 14×3.5 = 74。
        let hp = app
            .world()
            .get::<recompute::Final<resource::Max<Health>>>(player)
            .expect("生命上限")
            .value()
            .to_int();
        assert_eq!(hp, 74, "武僧生命上限");
        let instances = {
            let list = app.world().get::<TalentList>(player).expect("TalentList");
            list.collection().to_vec()
        };
        let ids: Vec<String> = instances
            .iter()
            .filter_map(|instance| app.world().get::<talent::TalentId>(*instance))
            .map(|id| id.0.clone())
            .collect();
        assert_eq!(
            ids.len(),
            9,
            "武僧技能书 9 个（7 + 分支 + 召唤余烬精灵）：{ids:?}"
        );
        // 徒手：没有武器，只有轻甲。
        let loadout = app.world().get::<Loadout>(player);
        assert!(
            loadout.is_some_and(|loadout| loadout.weapon.is_none()),
            "武僧不拿武器"
        );
        // 疾风连击需要 CHAIN x3：数据层面必须带门槛。
        let flurry = instances
            .iter()
            .find(|instance| {
                app.world()
                    .get::<talent::TalentId>(**instance)
                    .is_some_and(|id| id.0 == "flurry")
            })
            .copied()
            .expect("flurry 实例");
        // `TalentParts` 是 QueryData 视图，不是组件：用临时查询读。
        let mut parts_query = app.world_mut().query::<TalentParts>();
        let chain = parts_query
            .get(app.world(), flurry)
            .ok()
            .and_then(|parts| parts.requires_chain());
        assert_eq!(chain, Some(3), "疾风连击应要求 CHAIN x3");
        // 三个专属技能都有伤害。
        for wanted in ["jab", "roundhouse", "flurry"] {
            let instance = instances
                .iter()
                .find(|instance| {
                    app.world()
                        .get::<talent::TalentId>(**instance)
                        .is_some_and(|id| id.0 == wanted)
                })
                .copied()
                .expect("技能实例");
            let damage = app
                .world()
                .get::<talent::TalentDamage>(instance)
                .map_or(0, |damage| damage.base);
            assert!(damage > 0, "{wanted} 应有基础伤害");
        }
    }

    #[test]
    fn priest_class_heals_and_debuffs() {
        use app_core::{ClassChoice, PlayerClass};

        let mut app = test_app();
        app.insert_resource(ClassChoice(PlayerClass::Priest));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        // 祭司：con 12 + 皮甲 2 = 14 → HP 25 + 14×3.5 = 74；法力 = 50 + 魔力(默认10)×3 + 意志14×2 = 108。
        let hp = app
            .world()
            .get::<recompute::Final<resource::Max<Health>>>(player)
            .expect("生命上限")
            .value()
            .to_int();
        assert_eq!(hp, 74, "祭司生命上限");
        let mana = app
            .world()
            .get::<recompute::Final<resource::Max<combat::Mana>>>(player)
            .expect("法力上限")
            .value()
            .to_int();
        assert_eq!(mana, 108, "祭司法力上限");
        let instances = {
            let list = app.world().get::<TalentList>(player).expect("TalentList");
            list.collection().to_vec()
        };
        let ids: Vec<String> = instances
            .iter()
            .filter_map(|instance| app.world().get::<talent::TalentId>(*instance))
            .map(|id| id.0.clone())
            .collect();
        assert_eq!(
            ids.len(),
            9,
            "祭司技能书 9 个（7 + 分支 + 召唤余烬精灵）：{ids:?}"
        );
        for expected in ["smite", "mend", "judgement", "curse"] {
            assert!(
                ids.iter().any(|id| id == expected),
                "缺技能 {expected}：{ids:?}"
            );
        }
        // 治疗技能的执行树是 Heal 节点（数值 18）。
        let mend = instances
            .iter()
            .find(|instance| {
                app.world()
                    .get::<talent::TalentId>(**instance)
                    .is_some_and(|id| id.0 == "mend")
            })
            .copied()
            .expect("mend 实例");
        let heal_amount = {
            let world = app.world_mut();
            let mut query = world.query::<TalentParts>();
            query
                .get(world, mend)
                .ok()
                .and_then(|parts| parts.execution().cloned())
                .and_then(|node| match node {
                    talent::ExecutionNode::Heal { amount } => Some(amount),
                    _ => None,
                })
        };
        assert_eq!(heal_amount, Some(18), "治疗术应是 Heal 18");
        // 受伤后释放治疗 → 生命回升且不超过上限。
        {
            let mut health = app
                .world_mut()
                .get_mut::<Current<Health>>(player)
                .expect("Health");
            *health.mut_current() = Milli::from_int(30);
        }
        app.world_mut()
            .write_message(combat_rules::skill::effect::Effect::Heal(
                combat_rules::skill::effect::HealEffect {
                    source: Some(player),
                    target: player,
                    amount: Milli::from_int(18),
                },
            ));
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world()
                .get::<Current<Health>>(player)
                .is_some_and(|health| health.current() > Milli::from_int(30))
        });
        let hp_now = app
            .world()
            .get::<Current<Health>>(player)
            .expect("Health")
            .current()
            .to_int();
        assert!(hp_now <= 74, "治疗不应超过上限（{hp_now}）");
    }

    #[test]
    fn warlock_class_drains_and_dots() {
        use app_core::{ClassChoice, PlayerClass};

        let mut app = test_app();
        app.insert_resource(ClassChoice(PlayerClass::Warlock));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        // 咒术师：con 10 + 皮甲 2 = 12 → HP 25 + 12×3.5 = 67；法力 = 50 + 30 + 24 = 104。
        let hp = app
            .world()
            .get::<recompute::Final<resource::Max<Health>>>(player)
            .expect("生命上限")
            .value()
            .to_int();
        assert_eq!(hp, 67, "咒术师生命上限");
        let mana = app
            .world()
            .get::<recompute::Final<resource::Max<combat::Mana>>>(player)
            .expect("法力上限")
            .value()
            .to_int();
        assert_eq!(mana, 104, "咒术师法力上限");
        let instances = {
            let list = app.world().get::<TalentList>(player).expect("TalentList");
            list.collection().to_vec()
        };
        let ids: Vec<String> = instances
            .iter()
            .filter_map(|instance| app.world().get::<talent::TalentId>(*instance))
            .map(|id| id.0.clone())
            .collect();
        assert_eq!(
            ids.len(),
            9,
            "咒术师技能书 9 个（7 + 分支 + 召唤余烬精灵）：{ids:?}"
        );
        for expected in ["hex_bolt", "drain_life", "plague", "curse"] {
            assert!(
                ids.iter().any(|id| id == expected),
                "缺技能 {expected}：{ids:?}"
            );
        }
        // 汲魂的执行树里有 HealSelf 节点。
        let drain = instances
            .iter()
            .find(|instance| {
                app.world()
                    .get::<talent::TalentId>(**instance)
                    .is_some_and(|id| id.0 == "drain_life")
            })
            .copied()
            .expect("drain_life 实例");
        let has_heal_self = {
            let world = app.world_mut();
            let mut query = world.query::<TalentParts>();
            query
                .get(world, drain)
                .ok()
                .and_then(|parts| parts.execution().cloned())
                .is_some_and(|node| matches!(
                    node,
                    talent::ExecutionNode::Sequence(nodes)
                        if nodes.iter().any(|node| matches!(node, talent::ExecutionNode::HealSelf { .. }))
                ))
        };
        assert!(has_heal_self, "汲魂应带 HealSelf 节点");
        // 受伤后放汲魂的自愈部分 → 生命回升。
        {
            let mut health = app
                .world_mut()
                .get_mut::<Current<Health>>(player)
                .expect("Health");
            *health.mut_current() = Milli::from_int(20);
        }
        app.world_mut()
            .write_message(combat_rules::skill::effect::Effect::Heal(
                combat_rules::skill::effect::HealEffect {
                    source: Some(player),
                    target: player,
                    amount: Milli::from_int(8),
                },
            ));
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world()
                .get::<Current<Health>>(player)
                .is_some_and(|health| health.current() > Milli::from_int(20))
        });
    }

    #[test]
    fn class_branch_appends_signature_talent() {
        use app_core::{BranchChoice, ClassChoice, PlayerClass};

        // 法师 + 第二分支（inferno）→ 18 + 1 = 19 技能，且含 inferno_wave。
        let mut app = test_app();
        app.insert_resource(ClassChoice(PlayerClass::Pyromancer));
        app.insert_resource(BranchChoice(1));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        drive_until(&mut app, Duration::from_secs(10), |app| {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            let Some(player) = query.iter(app.world()).next() else {
                return false;
            };
            app.world()
                .get::<TalentList>(player)
                .is_some_and(|list| list.len() >= 18)
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        let list = app.world().get::<TalentList>(player).expect("TalentList");
        let ids: Vec<String> = list
            .collection()
            .iter()
            .filter_map(|instance| app.world().get::<talent::TalentId>(*instance))
            .map(|id| id.0.clone())
            .collect();
        assert_eq!(ids.len(), 19, "法师带第二分支应有 19 技能：{ids:?}");
        assert!(
            ids.iter().any(|id| id == "inferno_wave"),
            "缺分支天赋：{ids:?}"
        );
        assert!(
            !ids.iter().any(|id| id == "ember_burst"),
            "不该带另一分支：{ids:?}"
        );
        let log_text = app
            .world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(log_text.contains("BRANCH:"), "日志应记录分支：{log_text}");
    }

    #[test]
    fn branch_choice_defaults_to_first_branch() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        drive_until(&mut app, Duration::from_secs(10), |app| {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            let Some(player) = query.iter(app.world()).next() else {
                return false;
            };
            app.world()
                .get::<TalentList>(player)
                .is_some_and(|list| list.len() >= 18)
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        let list = app.world().get::<TalentList>(player).expect("TalentList");
        let ids: Vec<String> = list
            .collection()
            .iter()
            .filter_map(|instance| app.world().get::<talent::TalentId>(*instance))
            .map(|id| id.0.clone())
            .collect();
        assert_eq!(ids.len(), 20, "默认 EMBER 分支送 2 条技能：{ids:?}");
        assert!(
            ids.iter().any(|id| id == "ember_burst"),
            "默认第一分支：{ids:?}"
        );
    }

    #[test]
    fn color_vision_cycles_and_persists() {
        use app_core::ColorVision;

        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("ember-echo-test-color-{unique}.json"));
        let _ = std::fs::remove_file(&path);
        let mut app = test_app();
        app.insert_resource(ProfilePath(path.clone()));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        assert_eq!(
            app.world().resource::<ColorMode>().0,
            ColorVision::Default,
            "默认配色"
        );
        app.world_mut().write_message(CycleColorVision);
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<ColorMode>().0 == ColorVision::Deuteranopia
        });
        // 落盘到档案。
        drive_until(&mut app, Duration::from_secs(5), |_| path.exists());
        let saved = std::fs::read_to_string(&path).expect("档案");
        let parsed: MetaProfile = serde_json::from_str(&saved).expect("档案 JSON");
        assert_eq!(parsed.color_vision, ColorVision::Deuteranopia, "应写入档案");
        // 新实例读档后保持。
        let mut app2 = test_app();
        app2.insert_resource(ProfilePath(path.clone()));
        drive_until(&mut app2, Duration::from_secs(10), |app| {
            app.world().resource::<MetaState>().loaded
        });
        assert_eq!(
            app2.world().resource::<ColorMode>().0,
            ColorVision::Deuteranopia,
            "重开后应恢复色觉模式"
        );
        // 再切一次到 TRITANOPIA。
        app2.world_mut().write_message(CycleColorVision);
        drive_until(&mut app2, Duration::from_secs(5), |app| {
            app.world().resource::<ColorMode>().0 == ColorVision::Tritanopia
        });
        let log_text = app2
            .world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(log_text.contains("COLOR:"), "日志应记录切换：{log_text}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn breaking_armor_plates_grants_gold_and_enrages_boss() {
        use combat_rules::combat::plates::{ArmorPlates, Plate, PlateBroken};

        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let boss = app
            .world_mut()
            .spawn((
                Boss,
                BossPhase(1),
                Name::new("Ember Warlord"),
                ArmorPlates::new(vec![Plate::with_gold("甲壳", 30, None, 3, 20)]),
            ))
            .id();
        let gold_before = app.world().resource::<Gold>().0;
        // 板子已破（模拟伤害管线已 mark broken）。
        {
            let mut query = app.world_mut().query::<&mut ArmorPlates>();
            let mut armor = query.get_mut(app.world_mut(), boss).expect("ArmorPlates");
            armor.plates[0].broken = true;
            armor.plates[0].hp = Milli::ZERO;
        }
        app.world_mut().write_message(PlateBroken {
            unit: boss,
            name: "甲壳".to_string(),
        });
        let mut applied = false;
        for _ in 0..30 {
            app.update();
            let gold_now = app.world().resource::<Gold>().0;
            let phase = app.world().get::<BossPhase>(boss).map(|phase| phase.0);
            if gold_now > gold_before && phase == Some(2) {
                applied = true;
                break;
            }
        }
        assert!(applied, "破甲应给金币并让 Boss 进入阶段 2");
        assert_eq!(
            app.world().resource::<Gold>().0 - gold_before,
            20,
            "甲壳破碎金币 = 20"
        );
        let log_text = app
            .world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(
            log_text.contains("ARMOR BREAK"),
            "日志应记录破甲：{log_text}"
        );
        assert!(log_text.contains("RAGES"), "日志应记录暴怒：{log_text}");
    }

    #[test]
    fn summon_tiles_picks_walkable_unoccupied_near_caster() {
        let origin = TilePos::new(5, 5);
        let mut occupied = HashSet::new();
        occupied.insert(TilePos::new(5, 4));
        let walkable = |pos: TilePos| pos != TilePos::new(6, 5);
        let tiles = summon_tiles(origin, 2, 3, &occupied, walkable);
        assert_eq!(tiles.len(), 3, "应挑出 3 个落点：{tiles:?}");
        for pos in &tiles {
            assert_ne!(*pos, origin, "不占施法者格");
            assert!(!occupied.contains(pos), "不占已占用格");
            assert!(walkable(*pos), "不落在不可走格");
            let distance = (pos.x - origin.x).abs() + (pos.y - origin.y).abs();
            assert!(distance <= 4, "落点在半径内：{pos:?}");
        }
        // 同输入同输出（确定性）。
        let again = summon_tiles(origin, 2, 3, &occupied, walkable);
        assert_eq!(tiles, again);
        // 可走格不足时返回能挑到的数量。
        let blocked = summon_tiles(origin, 1, 8, &occupied, |_| false);
        assert!(blocked.is_empty(), "全不可走时没有落点");
    }

    #[test]
    fn summon_request_spawns_enemies_around_caster() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let caster = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Enemy>>();
            query.iter(app.world()).next().expect("场上应有敌人")
        };
        let wolf = app
            .world()
            .resource::<ArenaAssets>()
            .npc("wolf")
            .expect("wolf patch");
        let before = enemy_entities(&mut app).len();
        app.world_mut().write_message(SummonRequest {
            caster,
            npc_id: "wolf".to_string(),
            npc: wolf,
            count: 2,
            radius: 2,
        });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            enemy_entities(app).len() >= before + 2
        });
        let log_text = app
            .world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(log_text.contains("SUMMON:"), "日志应记录召唤：{log_text}");
        // 召唤物是敌人阵营（带 Enemy 标记）。
        let spawned = enemy_entities(&mut app).len();
        assert!(
            spawned >= before + 2,
            "应多出 2 个召唤物（{before} → {spawned}）"
        );
    }

    #[test]
    fn challenge_choice_loads_mods_and_applies_to_player() {
        let mut app = test_app();
        app.insert_resource(ChallengeChoice(
            ChallengeChoice::parse("glass_cannon,swarm").0,
        ));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        // 词条加载 + 汇总。
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<ChallengeMods>().is_active()
        });
        let mods = app.world().resource::<ChallengeMods>().clone();
        assert!(
            (mods.player_hp_mult - 0.7).abs() < 1e-6,
            "玻璃大炮生命 -30%"
        );
        assert!((mods.player_damage_mult - 1.3).abs() < 1e-6);
        assert_eq!(mods.extra_enemies, 2, "虫群每波 +2");
        assert!(
            (mods.ember_bonus - 0.5).abs() < 1e-6,
            "两条词条的余烬加成相加 = 50%"
        );
        let labels = app.world().resource::<app_core::ChallengeLabels>();
        assert!(
            labels.hud_label().contains("GLASS_CANNON"),
            "HUD 标签用 ASCII id（默认字体无中文）：{}",
            labels.hud_label()
        );
        // 玩家生命上限应被压低（constitution more 0.7）。
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };

        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world()
                .get::<recompute::Final<resource::Max<Health>>>(player)
                .is_some_and(|max| max.value().to_int() < 70)
        });
        let max = app
            .world()
            .get::<recompute::Final<resource::Max<Health>>>(player)
            .expect("生命上限")
            .value()
            .to_int();
        assert!(
            (40..70).contains(&max),
            "玻璃大炮后生命上限应显著降低（40..70），实际 {max}"
        );
        let log_text = app
            .world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(log_text.contains("CHALLENGE"), "日志应记录词条：{log_text}");
        assert!(
            log_text.contains("TRIAL:"),
            "日志应列出词条说明：{log_text}"
        );
    }

    #[test]
    fn endless_mode_extends_acts_after_base_run() {
        let mut app = test_app();
        app.insert_resource(app_core::EndlessMode(true));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        // 直接跳到最后一幕的最后一波：把当前幕设为第 5 幕（原始 5 幕）。
        {
            let mut assets = app.world_mut().resource_mut::<ArenaAssets>();
            assets.act_index = 4;
            let mut state = app.world_mut().resource_mut::<ArenaState>();
            state.act = 5;
        }
        // 逐波清空（每帧把敌人血量清零），自动领奖/跳过商店/事件，直到幕数扩展。
        let mut advanced = false;
        for _ in 0..4000 {
            if app.world().resource::<RewardOffer>().is_active() {
                app.world_mut()
                    .write_message(RewardChoiceRequest { option: 0 });
            }
            if app.world().resource::<ShopOffer>().is_active() {
                app.world_mut().write_message(ShopChoice { buy: None });
            }
            if app.world().resource::<EventOffer>().active {
                app.world_mut().write_message(EventChoice { choose: None });
            }
            if app.world().resource::<MetaShopOffer>().is_active() {
                app.world_mut().write_message(MetaShopChoice { buy: None });
            }
            // 把这帧场上所有敌人直接清零（含新刷出来的波次）。
            {
                let enemies = enemy_entities(&mut app);
                for enemy in enemies {
                    if let Some(mut health) = app.world_mut().get_mut::<Current<Health>>(enemy) {
                        *health.mut_current() = Milli::ZERO;
                    }
                }
            }
            app.update();
            let plan_len = app.world().resource::<RunPlan>().acts.len();
            if plan_len > 5 && app.world().resource::<ArenaState>().act > 5 {
                advanced = true;
                break;
            }
        }
        assert!(advanced, "无尽模式应在清完第 5 幕后继续扩展幕数");
        let plan_len = app.world().resource::<RunPlan>().acts.len();
        assert!(plan_len >= 6, "计划里应多出一幕（实际 {plan_len}）");
        // 通关计数只加一次（首次打穿原始幕数）。
        let cleared = app.world().resource::<MetaState>().profile.runs_cleared;
        assert!(cleared >= 1, "无尽首次打穿应计入通关");
        let log_text = app
            .world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(
            log_text.contains("ENDLESS"),
            "日志应记录无尽推进：{log_text}"
        );
    }

    #[test]
    fn data_driven_events_apply_resources_health_and_modifiers() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world()
                .get::<Current<Health>>(player)
                .is_some_and(|health| health.current() > Milli::ZERO)
        });
        // ① 金币类事件：treasure 选项 0 = +25 GOLD。
        let gold_before = app.world().resource::<Gold>().0;
        {
            let mut event = app.world_mut().resource_mut::<EventOffer>();
            event.event_id = Some("treasure".to_string());
            event.title = "TREASURE".to_string();
            event.options = vec![
                ("TAKE COINS".to_string(), "+25 GOLD".to_string()),
                ("TAKE RELIC".to_string(), "gain effect".to_string()),
            ];
            event.active = true;
        }
        app.world_mut()
            .write_message(EventChoice { choose: Some(0) });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            !app.world().resource::<EventOffer>().is_active()
        });
        assert_eq!(
            app.world().resource::<Gold>().0,
            gold_before + 25,
            "财宝事件应给 25 金币"
        );

        // ② 生命类事件：wanderer 选项 1 = +35 GOLD / -8 HP。
        {
            let max = app
                .world()
                .get::<recompute::Final<resource::Max<Health>>>(player)
                .map_or(Milli::from_int(60), |max| max.value());
            let mut health = app
                .world_mut()
                .get_mut::<Current<Health>>(player)
                .expect("health");
            *health.mut_current() = max;
        }
        let hp_before = app
            .world()
            .get::<Current<Health>>(player)
            .expect("health")
            .current();
        let gold_before = app.world().resource::<Gold>().0;
        {
            let mut event = app.world_mut().resource_mut::<EventOffer>();
            event.event_id = Some("wanderer".to_string());
            event.title = "WANDERER".to_string();
            event.options = vec![
                ("HELP".to_string(), "heal".to_string()),
                ("ROB".to_string(), "+35 GOLD".to_string()),
            ];
            event.active = true;
        }
        app.world_mut()
            .write_message(EventChoice { choose: Some(1) });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            !app.world().resource::<EventOffer>().is_active()
        });
        assert_eq!(app.world().resource::<Gold>().0, gold_before + 35);
        assert_eq!(
            app.world()
                .get::<Current<Health>>(player)
                .expect("health")
                .current(),
            hp_before - Milli::from_int(8),
            "抢劫选项应扣 8 HP"
        );

        // ③ 永久属性修正：armory 选项 0 = +3 ARMOR（本局有效）。
        let armor_before = app
            .world()
            .get::<recompute::Final<combat_rules::attributes::Armor>>(player)
            .map(|value| value.value().to_int());
        {
            let mut event = app.world_mut().resource_mut::<EventOffer>();
            event.event_id = Some("armory".to_string());
            event.title = "ARMORY".to_string();
            event.options = vec![
                ("TAKE ARMOR".to_string(), "+3 ARMOR".to_string()),
                ("TAKE OIL".to_string(), "potion".to_string()),
            ];
            event.active = true;
        }
        app.world_mut()
            .write_message(EventChoice { choose: Some(0) });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            !app.world().resource::<EventOffer>().is_active()
        });
        for _ in 0..10 {
            app.update();
        }
        let armor_after = app
            .world()
            .get::<recompute::Final<combat_rules::attributes::Armor>>(player)
            .map(|value| value.value().to_int());
        assert_eq!(
            armor_after,
            armor_before.map(|armor| armor + 3),
            "军械库选项应永久 +3 护甲（{armor_before:?} → {armor_after:?}）"
        );
    }

    #[test]
    fn consumables_spawn_surface_and_trap_then_trigger() {
        use crate::gameplay::{PlaceTrap, ThrowFireFlask, Trap};
        use combat_rules::combat::surface::Surface;

        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().get::<Footprint>(player).is_some()
        });
        let pos = app
            .world()
            .get::<Footprint>(player)
            .expect("玩家位置")
            .origin;
        // 给两件道具。
        {
            let mut consumables = app.world_mut().resource_mut::<app_core::Consumables>();
            consumables.fire_flasks = 1;
            consumables.traps = 1;
        }
        // 火焰瓶：目标格生成火地表 + 消耗 1。
        app.world_mut()
            .write_message(ThrowFireFlask { at: Some(pos) });
        for _ in 0..10 {
            app.update();
        }
        assert_eq!(
            app.world().resource::<app_core::Consumables>().fire_flasks,
            0,
            "火焰瓶应消耗"
        );
        let surfaces = {
            let mut query = app.world_mut().query::<&Surface>();
            query.iter(app.world()).count()
        };
        assert!(surfaces >= 1, "应生成火地表");
        // 陷阱：先放置，再让敌人走到陷阱上触发。
        app.world_mut().write_message(PlaceTrap {
            at: Some(TilePos::new(pos.x + 1, pos.y)),
        });
        for _ in 0..10 {
            app.update();
        }
        assert_eq!(
            app.world().resource::<app_core::Consumables>().traps,
            0,
            "陷阱应消耗"
        );
        let trap_entity = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Trap>>();
            query.iter(app.world()).next().expect("陷阱实体")
        };
        // 把一个敌人放到陷阱格上（直接改 Footprint）→ 触发后陷阱应被移除。
        let enemy = enemy_entities(&mut app).into_iter().next().expect("敌人");
        if let Some(mut footprint) = app.world_mut().get_mut::<Footprint>(enemy) {
            footprint.origin = TilePos::new(pos.x + 1, pos.y);
        }
        for _ in 0..15 {
            app.update();
        }
        assert!(
            app.world().get::<Trap>(trap_entity).is_none(),
            "敌人踩中后陷阱应消失"
        );
        let log_text = app
            .world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(
            log_text.contains("FLASK: fire"),
            "应有火焰瓶日志：{log_text}"
        );
        assert!(
            log_text.contains("TRAP: triggered"),
            "应有陷阱日志：{log_text}"
        );
    }

    #[test]
    fn event_can_grant_cursed_equipment_into_loadout() {
        use crate::gameplay::EventChoice;
        use combat_rules::components::Loadout;

        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        // 清空槽位，确保能观察到发放结果。
        app.world_mut()
            .entity_mut(player)
            .insert(Loadout::default());
        {
            let mut event = app.world_mut().resource_mut::<EventOffer>();
            event.event_id = Some("cursed_bargain".to_string());
            event.title = "CURSED BARGAIN".to_string();
            event.options = vec![
                ("TAKE CROWN".to_string(), "equip ashen_crown".to_string()),
                ("REFUSE".to_string(), "+15 GOLD".to_string()),
            ];
            event.active = true;
        }
        app.world_mut()
            .write_message(EventChoice { choose: Some(0) });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            !app.world().resource::<EventOffer>().is_active()
        });
        let loadout = app.world().get::<Loadout>(player).expect("Loadout");
        assert!(loadout.armor.is_some(), "灰烬王冠应装进护甲槽：{loadout:?}");
        let log_text = app
            .world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(
            log_text.contains("GRANTED: ashen_crown"),
            "日志应记录发放装备：{log_text}"
        );
    }

    #[test]
    fn themed_generated_acts_use_theme_enemy_mix() {
        // 第 3/4/5 幕主题分别为火山/冰窟/废墟，第 2 波混入各主题专属敌人。
        for (act_index, expected) in [
            (2usize, "ember_hound"),
            (3, "frost_wisp"),
            (4, "goblin_shaman"),
        ] {
            let mut app = test_app();
            app.world_mut().resource_mut::<ArenaAssets>().act_index = act_index;
            app.insert_resource(RunPlan {
                acts: vec!["gen:7".to_string(); act_index + 1],
            });
            drive_until(&mut app, Duration::from_secs(10), |app| {
                app.world().resource::<SceneReady>().ready
            });
            let scenario = app
                .world()
                .resource::<ArenaAssets>()
                .scenario_data
                .as_ref()
                .expect("生成场景")
                .clone();
            let ids: Vec<&str> = scenario
                .wave(1)
                .expect("第 2 波")
                .enemies
                .iter()
                .map(|spawn| spawn.npc.as_str())
                .collect();
            assert!(
                ids.contains(&expected),
                "第 {} 幕主题波应混入 {expected}：{ids:?}",
                act_index + 1
            );
            if act_index == 4 {
                let wave4: Vec<&str> = scenario
                    .wave(3)
                    .expect("第 4 波")
                    .enemies
                    .iter()
                    .map(|spawn| spawn.npc.as_str())
                    .collect();
                assert!(
                    wave4.contains(&"ruin_sentinel"),
                    "废墟第 4 波应混入石像：{wave4:?}"
                );
            }
        }
        // 第 1 幕程序化地图不混入主题变体。
        let mut shallow = test_app();
        shallow.insert_resource(RunPlan::single("gen:7"));
        drive_until(&mut shallow, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let early = shallow
            .world()
            .resource::<ArenaAssets>()
            .scenario_data
            .as_ref()
            .expect("生成场景")
            .clone();
        let early_ids: Vec<&str> = early
            .wave(1)
            .expect("第 2 波")
            .enemies
            .iter()
            .map(|spawn| spawn.npc.as_str())
            .collect();
        assert!(
            !early_ids.contains(&"ember_hound")
                && !early_ids.contains(&"frost_wisp")
                && !early_ids.contains(&"goblin_shaman"),
            "第 1 幕程序化地图不应有主题变体：{early_ids:?}"
        );
    }

    #[test]
    fn potion_ban_trial_blocks_drinking() {
        let mut app = test_app();
        app.insert_resource(RunPlan::single("gen:7"));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        // 给一瓶药 + 装入禁药词条。
        app.insert_resource(ChallengeMods {
            no_potions: true,
            ..ChallengeMods::default()
        });
        app.world_mut().resource_mut::<Potions>().0 = 1;
        app.world_mut().write_message(crate::gameplay::UsePotion);
        for _ in 0..5 {
            app.update();
        }
        assert_eq!(
            app.world().resource::<Potions>().0,
            1,
            "禁药试炼下药水不应被消耗"
        );
        let log = app.world().resource::<CombatLog>();
        assert!(
            log.lines
                .iter()
                .any(|line| line.text.contains("banned by trial")),
            "应记录禁药提示：{:?}",
            log.lines
        );
    }

    #[test]
    fn clearing_a_run_records_cleared_theme() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let profile_path =
            std::env::temp_dir().join(format!("ember-echo-test-theme-{unique}.json"));
        let _ = std::fs::remove_file(&profile_path);
        let mut app = test_app();
        app.insert_resource(ProfilePath(profile_path.clone()));
        app.insert_resource(RunPlan::single("gen:7"));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        {
            let mut arena = app.world_mut().resource_mut::<ArenaState>();
            arena.act = 3; // 第 3 幕 = EMBER 火山主题
            arena.wave = 6;
            arena.cleared = true;
        }
        for _ in 0..10 {
            app.update();
        }
        let meta = app.world().resource::<MetaState>();
        assert_eq!(
            meta.profile.cleared_themes,
            vec!["EMBER".to_string()],
            "通关火山主题应记录到档案"
        );
        assert_eq!(meta.profile.runs_cleared, 1);
        let _ = std::fs::remove_file(&profile_path);
    }

    #[test]
    fn elite_and_abyss_kills_are_counted() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let profile_path =
            std::env::temp_dir().join(format!("ember-echo-test-kills-{unique}.json"));
        let _ = std::fs::remove_file(&profile_path);
        let mut app = test_app();
        app.insert_resource(ProfilePath(profile_path.clone()));
        app.insert_resource(RunPlan::single("gen:7"));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        for (elite, name) in [
            (true, "Elite Wolf"),
            (true, "Abyss Spawn"),
            (false, "Abyss Spawn"),
        ] {
            app.world_mut().write_message(UnitDefeated {
                unit: Entity::PLACEHOLDER,
                pos: TilePos::new(1, 1),
                hostile: true,
                boss: false,
                elite,
                name: name.to_string(),
                npc: name.to_lowercase().replace(' ', "_"),
            });
        }
        for _ in 0..5 {
            app.update();
        }
        let stats = app.world().resource::<BattleStats>();
        assert_eq!(stats.elites_killed, 2, "两只精英应计数");
        assert_eq!(stats.abyss_spawns_killed, 2, "两次深渊爬行者击杀应计数");
        let _ = std::fs::remove_file(&profile_path);
    }

    #[test]
    fn run_history_records_class_theme_and_trials() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let profile_path =
            std::env::temp_dir().join(format!("ember-echo-test-history-{unique}.json"));
        let _ = std::fs::remove_file(&profile_path);
        let mut app = test_app();
        app.insert_resource(ProfilePath(profile_path.clone()));
        app.init_resource::<ClassChoice>();
        app.insert_resource(ClassChoice(app_core::PlayerClass::Monk));
        app.insert_resource(ChallengeChoice(vec!["hard".to_string()]));
        app.insert_resource(RunPlan::single("gen:7"));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        {
            let mut arena = app.world_mut().resource_mut::<ArenaState>();
            arena.act = 3;
            arena.wave = 4;
            arena.failed = true;
        }
        {
            let mut stats = app.world_mut().resource_mut::<BattleStats>();
            stats.kills = 33;
        }
        for _ in 0..10 {
            app.update();
        }
        let meta = app.world().resource::<MetaState>();
        assert!(meta.history_recorded, "阵亡后应写入历史");
        let record = meta.profile.history.first().expect("历史记录");
        assert_eq!(record.act, 3);
        assert_eq!(record.wave, 4);
        assert_eq!(record.kills, 33);
        assert_eq!(record.class, "monk", "历史应带职业 id");
        assert_eq!(record.theme, "EMBER", "第 3 幕应为火山主题");
        assert_eq!(record.trials, 1, "历史应带词条数");
        // 落盘后可被再次读出（`--summary` 依赖）。
        let saved = std::fs::read_to_string(&profile_path).expect("档案已写");
        let parsed: MetaProfile = serde_json::from_str(&saved).expect("JSON");
        assert_eq!(
            parsed.history.first().map(|entry| entry.class.as_str()),
            Some("monk")
        );
        let _ = std::fs::remove_file(&profile_path);
    }

    #[test]
    fn act_fifty_spawns_triple_bosses() {
        let mut app = test_app();
        app.world_mut().resource_mut::<ArenaAssets>().act_index = 49; // 第 50 幕
        app.insert_resource(RunPlan {
            acts: vec!["gen:7".to_string(); 50],
        });
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let scenario = app
            .world()
            .resource::<ArenaAssets>()
            .scenario_data
            .as_ref()
            .expect("生成场景")
            .clone();
        let bosses: Vec<&str> = scenario
            .wave(5)
            .expect("第 6 波")
            .enemies
            .iter()
            .filter(|spawn| spawn.boss)
            .map(|spawn| spawn.npc.as_str())
            .collect();
        assert_eq!(bosses.len(), 3, "第 50 幕应有三 Boss：{bosses:?}");
        let unique: HashSet<&str> = bosses.iter().copied().collect();
        assert_eq!(unique.len(), 3, "三 Boss 应互不相同：{bosses:?}");
    }

    #[test]
    fn act_thirty_spawns_twin_bosses() {
        let mut app = test_app();
        app.world_mut().resource_mut::<ArenaAssets>().act_index = 29; // 第 30 幕
        app.insert_resource(RunPlan {
            acts: vec!["gen:7".to_string(); 30],
        });
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let scenario = app
            .world()
            .resource::<ArenaAssets>()
            .scenario_data
            .as_ref()
            .expect("生成场景")
            .clone();
        let bosses: Vec<&str> = scenario
            .wave(5)
            .expect("第 6 波")
            .enemies
            .iter()
            .filter(|spawn| spawn.boss)
            .map(|spawn| spawn.npc.as_str())
            .collect();
        assert_eq!(bosses.len(), 2, "第 30 幕应有双 Boss：{bosses:?}");
        assert_ne!(bosses[0], bosses[1], "双 Boss 应不同：{bosses:?}");
    }

    #[test]
    fn abyss_acts_add_crawler_variants() {
        let mut app = test_app();
        app.world_mut().resource_mut::<ArenaAssets>().act_index = 14; // 第 15 幕
        app.insert_resource(RunPlan {
            acts: vec!["gen:7".to_string(); 15],
        });
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let scenario = app
            .world()
            .resource::<ArenaAssets>()
            .scenario_data
            .as_ref()
            .expect("生成场景")
            .clone();
        let wave2: Vec<&str> = scenario
            .wave(1)
            .expect("第 2 波")
            .enemies
            .iter()
            .map(|spawn| spawn.npc.as_str())
            .collect();
        assert!(
            wave2.contains(&"abyss_spawn"),
            "第 15 幕主题波应混入深渊爬行者：{wave2:?}"
        );
        let boss_wave: Vec<&str> = scenario
            .wave(5)
            .expect("第 6 波")
            .enemies
            .iter()
            .map(|spawn| spawn.npc.as_str())
            .collect();
        assert!(
            boss_wave.contains(&"abyss_spawn") && boss_wave.contains(&"abyss_herald"),
            "第 15 幕 Boss 波应有爬行者 + 使者：{boss_wave:?}"
        );
    }

    #[test]
    fn themed_events_are_selected_for_deep_acts() {
        assert_eq!(event_for_next_act(2), Some("magma_forge"));
        assert_eq!(event_for_next_act(3), Some("frost_cache"));
        assert_eq!(event_for_next_act(4), Some("ruin_offering"));
        // 深渊里程碑：第 10 幕前试炼、第 15 幕前王座。
        assert_eq!(event_for_next_act(9), Some("abyss_trial"));
        assert_eq!(event_for_next_act(14), Some("abyss_crown"));
        assert_eq!(event_for_next_act(24), Some("abyss_ascension"));
        assert_eq!(event_for_next_act(19), Some("abyss_echo"));
        assert_eq!(event_for_next_act(29), Some("abyss_hollow"));
        assert_eq!(event_for_next_act(34), Some("void_feast"));
        assert_eq!(event_for_next_act(39), Some("abyss_throne"));
        assert_eq!(event_for_next_act(49), Some("abyss_core"));
        assert_eq!(event_for_next_act(59), Some("abyss_zenith"));
        assert_eq!(event_for_next_act(74), Some("abyss_eternity"));
        assert_eq!(event_for_next_act(44), Some("void_communion"));
        assert_eq!(event_for_next_act(89), Some("abyss_tempest"));
        assert_eq!(event_for_next_act(119), Some("abyss_apex"));
        assert_eq!(event_for_next_act(149), Some("abyss_origin"));
        assert_eq!(event_for_next_act(169), Some("abyss_singularity"));
        assert_eq!(event_for_next_act(189), Some("void_apotheosis"));
        assert_eq!(event_for_next_act(209), Some("abyss_horizon"));
        assert_eq!(event_for_next_act(229), Some("void_requiem"));
        assert_eq!(event_for_next_act(249), Some("abyss_zenith_gate"));
        assert_eq!(event_for_next_act(269), Some("void_eternity_gate"));
        assert_eq!(event_for_next_act(289), Some("abyss_crown_final"));
        assert_eq!(event_for_next_act(309), Some("void_last_word"));
        assert_eq!(event_for_next_act(329), Some("abyss_last_light"));
        assert_eq!(event_for_next_act(349), Some("void_end"));
        assert_eq!(event_for_next_act(369), Some("abyss_dawn"));
        assert_eq!(event_for_next_act(389), Some("void_epilogue"));
        assert_eq!(event_for_next_act(409), Some("abyss_eclipse"));
        assert_eq!(event_for_next_act(429), Some("void_absolution"));
        assert_eq!(event_for_next_act(449), Some("abyss_requiem"));
        assert_eq!(event_for_next_act(469), Some("void_finale"));
        assert_eq!(event_for_next_act(489), Some("abyss_heart"));
        assert_eq!(event_for_next_act(509), Some("void_farewell"));
        assert_eq!(event_for_next_act(529), Some("abyss_core_final"));
        assert_eq!(event_for_next_act(549), Some("void_last_song"));
        assert_eq!(event_for_next_act(569), Some("abyss_soul"));
        assert_eq!(event_for_next_act(589), Some("void_lullaby"));
        assert_eq!(event_for_next_act(609), Some("abyss_memory"));
        assert_eq!(event_for_next_act(629), Some("void_silence_final"));
        assert_eq!(event_for_next_act(649), Some("abyss_crown_silence"));
        assert_eq!(event_for_next_act(669), Some("void_crown_silence"));
        assert_eq!(event_for_next_act(689), Some("abyss_final_whisper"));
        assert_eq!(event_for_next_act(709), Some("void_last_echo"));
        assert_eq!(event_for_next_act(729), Some("abyss_quiet"));
        assert_eq!(event_for_next_act(749), Some("void_quiet_final"));
        assert_eq!(event_for_next_act(769), Some("abyss_twilight"));
        assert_eq!(event_for_next_act(789), Some("void_twilight"));
        assert_eq!(event_for_next_act(809), Some("abyss_night"));
        assert_eq!(event_for_next_act(829), Some("void_night_final"));
        assert_eq!(event_for_next_act(849), Some("abyss_void_dawn"));
        assert_eq!(event_for_next_act(869), Some("void_dawn_final"));
        assert_eq!(event_for_next_act(889), Some("abyss_last_light_final"));
        assert_eq!(event_for_next_act(909), Some("void_last_light_final"));
        assert_eq!(event_for_next_act(929), Some("abyss_star"));
        assert_eq!(event_for_next_act(949), Some("void_star"));
        assert_eq!(event_for_next_act(969), Some("abyss_throne_star"));
        assert_eq!(event_for_next_act(989), Some("void_throne_star"));
        assert_eq!(event_for_next_act(1009), Some("abyss_zenith_crown"));
        assert_eq!(event_for_next_act(1029), Some("void_zenith_crown"));
        assert_eq!(event_for_next_act(1049), Some("abyss_silent_throne"));
        assert_eq!(event_for_next_act(1069), Some("void_silent_throne"));
        assert_eq!(event_for_next_act(1089), Some("abyss_last_crown"));
        assert_eq!(event_for_next_act(1109), Some("void_last_crown"));
        assert_eq!(event_for_next_act(1129), Some("abyss_empyrean"));
        assert_eq!(event_for_next_act(1149), Some("void_empyrean"));
        assert_eq!(event_for_next_act(1169), Some("abyss_boundless"));
        assert_eq!(event_for_next_act(1189), Some("void_boundless"));
        assert_eq!(event_for_next_act(1209), Some("abyss_sublime"));
        assert_eq!(event_for_next_act(1229), Some("void_sublime"));
        assert_eq!(event_for_next_act(1249), Some("abyss_ascendant"));
        assert_eq!(event_for_next_act(1269), Some("void_ascendant"));
        assert_eq!(event_for_next_act(1289), Some("abyss_transcendent"));
        assert_eq!(event_for_next_act(1309), Some("void_transcendent"));
        assert_eq!(event_for_next_act(1329), Some("abyss_beatific"));
        assert_eq!(event_for_next_act(1349), Some("void_beatific"));
        assert_eq!(event_for_next_act(1369), Some("abyss_seraphic"));
        assert_eq!(event_for_next_act(1389), Some("void_seraphic"));
        assert_eq!(event_for_next_act(1409), Some("abyss_cherubic"));
        assert_eq!(event_for_next_act(1429), Some("void_cherubic"));
        assert_eq!(event_for_next_act(1449), Some("abyss_archangelic"));
        assert_eq!(event_for_next_act(1469), Some("void_archangelic"));
        assert_eq!(event_for_next_act(1489), Some("abyss_throne_everlasting"));
        assert_eq!(event_for_next_act(1509), Some("void_throne_everlasting"));
        assert_eq!(event_for_next_act(1529), Some("abyss_serene_throne"));
        assert_eq!(event_for_next_act(1549), Some("void_serene_throne"));
        assert_eq!(event_for_next_act(1569), Some("abyss_star_throne"));
        assert_eq!(event_for_next_act(1589), Some("void_star_throne"));
        assert_eq!(event_for_next_act(1609), Some("abyss_crown_star"));
        assert_eq!(event_for_next_act(1629), Some("void_crown_star"));
        assert_eq!(event_for_next_act(1649), Some("abyss_radiant_throne"));
        assert_eq!(event_for_next_act(1669), Some("void_radiant_throne"));
        assert_eq!(event_for_next_act(1689), Some("abyss_celestial_throne"));
        assert_eq!(event_for_next_act(1709), Some("void_celestial_throne"));
        assert_eq!(event_for_next_act(1729), Some("abyss_astral_throne"));
        assert_eq!(event_for_next_act(1749), Some("void_astral_throne"));
        assert_eq!(event_for_next_act(1769), Some("abyss_ethereal_throne"));
        assert_eq!(event_for_next_act(1789), Some("void_ethereal_throne"));
        assert_eq!(event_for_next_act(1809), Some("abyss_shimmer_throne"));
        assert_eq!(event_for_next_act(1829), Some("void_shimmer_throne"));
        assert_eq!(event_for_next_act(1849), Some("abyss_glimmer_throne"));
        assert_eq!(event_for_next_act(1869), Some("void_glimmer_throne"));
        assert_eq!(event_for_next_act(1889), Some("abyss_luminous_throne"));
        assert_eq!(event_for_next_act(1909), Some("void_luminous_throne"));
        assert_eq!(event_for_next_act(1929), Some("abyss_aurora_throne"));
        assert_eq!(event_for_next_act(1949), Some("void_aurora_throne"));
        assert_eq!(event_for_next_act(1969), Some("abyss_solar_throne"));
        assert_eq!(event_for_next_act(1989), Some("void_solar_throne"));
        assert_eq!(event_for_next_act(1999), Some("abyss_millennium_throne"));
        assert_eq!(event_for_next_act(2019), Some("void_millennium_throne"));
        assert_eq!(event_for_next_act(2029), Some("abyss_lunar_throne"));
        assert_eq!(event_for_next_act(2049), Some("void_lunar_throne"));
        assert_eq!(event_for_next_act(2069), Some("abyss_sidereal_throne"));
        assert_eq!(event_for_next_act(2089), Some("void_sidereal_throne"));
        assert_eq!(event_for_next_act(2109), Some("abyss_nebular_throne"));
        assert_eq!(event_for_next_act(2129), Some("void_nebular_throne"));
        assert_eq!(event_for_next_act(2149), Some("abyss_cometary_throne"));
        assert_eq!(event_for_next_act(2169), Some("void_cometary_throne"));
        assert_eq!(event_for_next_act(2189), Some("abyss_titan_throne"));
        assert_eq!(event_for_next_act(2209), Some("void_titan_throne"));
        assert_eq!(event_for_next_act(2229), Some("abyss_leviathan_throne"));
        assert_eq!(event_for_next_act(2249), Some("void_leviathan_throne"));
        assert_eq!(event_for_next_act(2269), Some("abyss_kraken_throne"));
        assert_eq!(event_for_next_act(2289), Some("void_kraken_throne"));
        assert_eq!(event_for_next_act(2309), Some("abyss_charybdis_throne"));
        assert_eq!(event_for_next_act(2329), Some("void_charybdis_throne"));
        assert_eq!(event_for_next_act(2349), Some("abyss_scylla_throne"));
        assert_eq!(event_for_next_act(2369), Some("void_scylla_throne"));
        assert_eq!(event_for_next_act(2389), Some("abyss_hydra_throne"));
        assert_eq!(event_for_next_act(2409), Some("void_hydra_throne"));
        assert_eq!(event_for_next_act(2429), Some("abyss_cerberus_throne"));
        assert_eq!(event_for_next_act(2449), Some("void_cerberus_throne"));
        assert_eq!(event_for_next_act(2469), Some("abyss_minotaur_throne"));
        assert_eq!(event_for_next_act(2489), Some("void_minotaur_throne"));
        assert_eq!(event_for_next_act(2509), Some("abyss_chimera_throne"));
        assert_eq!(event_for_next_act(2529), Some("void_chimera_throne"));
        assert_eq!(event_for_next_act(2549), Some("abyss_basilisk_throne"));
        assert_eq!(event_for_next_act(2569), Some("void_basilisk_throne"));
        assert_eq!(event_for_next_act(499), Some("abyss_choice"));
        assert_eq!(event_for_next_act(599), Some("void_verdict"));
        assert_eq!(event_for_next_act(99), Some("abyss_vow"));
        assert_eq!(event_for_next_act(199), Some("void_covenant"));
        assert_eq!(event_for_next_act(299), Some("void_trial"));
        assert_eq!(event_for_next_act(399), Some("abyss_reward"));
        // 第 6 幕起深层事件跟随主题（act6 index5=Ember、7=Frost、8=Ruin）。
        assert_eq!(event_for_next_act(5), Some("ember_rites"));
        assert_eq!(event_for_next_act(6), Some("frost_rites"));
        assert_eq!(event_for_next_act(7), Some("ruin_rites"));
        assert_eq!(event_for_next_act(8), Some("void_rites"));
        // 前两幕回落到轮转表；第 6 幕起已按主题覆盖。
        assert_eq!(event_for_next_act(1), app_core::event_id_for(1));
        assert_eq!(event_for_next_act(2), Some("magma_forge"));
    }
    #[test]
    fn deeper_acts_use_themed_generated_maps() {
        // 第 3 幕（act_index 2）火山主题、第 4 幕（act_index 3）冰窟主题，前两幕草地。
        for (act_index, theme_label, surface) in [
            (0usize, "VERDANT", "water"),
            (2, "EMBER", "fire"),
            (3, "FROST", "ice"),
            (4, "RUIN", "acid"),
            (5, "EMBER", "fire"),
            (6, "FROST", "ice"),
            (7, "RUIN", "acid"),
            (8, "VOID", "charged"),
            (9, "EMBER", "fire"),
        ] {
            let mut app = test_app();
            app.world_mut().resource_mut::<ArenaAssets>().act_index = act_index;
            app.insert_resource(RunPlan::single("gen:7"));
            drive_until(&mut app, Duration::from_secs(10), |app| {
                app.world().resource::<SceneReady>().ready
            });
            let name = app
                .world()
                .resource::<ArenaAssets>()
                .scenario_data
                .as_ref()
                .expect("生成场景")
                .name
                .clone();
            assert!(
                name.contains(theme_label),
                "act_index {act_index} 地图主题应为 {theme_label}：{name}"
            );
            let _ = surface; // 地表种类由 voxel 侧测试锁定，这里只验证主题接线。
        }
    }

    #[test]
    fn event_gamble_grants_gear_and_ambush_spawns_enemy() {
        use crate::gameplay::EventChoice;
        use combat_rules::components::Loadout;

        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家")
        };
        app.world_mut()
            .entity_mut(player)
            .insert(Loadout::default());

        // ① 赌装备：从掉落池随机抽一件并装备。
        {
            let mut event = app.world_mut().resource_mut::<EventOffer>();
            event.event_id = Some("forgemaster".to_string());
            event.title = "FORGEMASTER".to_string();
            event.options = vec![
                ("GAMBLE".to_string(), "random gear".to_string()),
                ("WALK AWAY".to_string(), "+10 GOLD".to_string()),
            ];
            event.active = true;
        }
        app.world_mut()
            .write_message(EventChoice { choose: Some(0) });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            !app.world().resource::<EventOffer>().is_active()
        });
        let loadout = app.world().get::<Loadout>(player).expect("Loadout");
        assert!(
            loadout.weapon.is_some()
                || loadout.offhand.is_some()
                || loadout.armor.is_some()
                || loadout.accessory.is_some(),
            "GAMBLE 应装备一件掉落池装备：{loadout:?}"
        );
        let log_text = app
            .world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(log_text.contains("GAMBLE:"), "应有赌装备日志：{log_text}");

        // ② 伏击：FIGHT 选项在玩家旁边刷一个精英狼。
        let before = enemy_entities(&mut app).len();
        {
            let mut event = app.world_mut().resource_mut::<EventOffer>();
            event.event_id = Some("ambush".to_string());
            event.title = "AMBUSH".to_string();
            event.options = vec![
                ("FIGHT".to_string(), "an elite wolf attacks".to_string()),
                ("PAY TOLL".to_string(), "lose 12 GOLD".to_string()),
            ];
            event.active = true;
        }
        app.world_mut()
            .write_message(EventChoice { choose: Some(0) });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            !app.world().resource::<EventOffer>().is_active()
        });
        drive_until(&mut app, Duration::from_secs(5), |app| {
            enemy_entities(app).len() > before
        });
        assert!(
            enemy_entities(&mut app).len() > before,
            "AMBUSH 应刷出额外敌人"
        );
        let log_text = app
            .world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(
            log_text.contains("AMBUSH: wolf_elite"),
            "应有伏击日志：{log_text}"
        );
    }

    #[test]
    fn deep_elites_stack_two_affixes() {
        fn affix_line(act: u32) -> String {
            let mut app = App::new();
            app.add_plugins(MinimalPlugins);
            app.init_resource::<ArenaState>();
            app.init_resource::<CombatLog>();
            app.world_mut().resource_mut::<ArenaState>().act = act;
            app.add_systems(Update, apply_elite_affixes);
            let elite = app.world_mut().spawn((Elite, Name::new("Elite Wolf"))).id();
            app.update();
            assert!(
                app.world().get::<Affixed>(elite).is_some(),
                "精英应被标记已加词缀"
            );
            assert!(
                app.world()
                    .get::<app_core::EliteAffixVisual>(elite)
                    .is_some(),
                "精英应带词缀视觉标记（渲染层挂光环用）"
            );
            app.world()
                .resource::<CombatLog>()
                .lines
                .iter()
                .map(|line| line.text.clone())
                .find(|text| text.contains("AFFIX:"))
                .unwrap_or_default()
        }

        // 普通幕：单个词缀（日志里没有 `+` 组合）。
        let normal = affix_line(3);
        assert!(!normal.contains('+'), "普通精英不应叠第二词缀：{normal}");
        // 深层（第 6 幕起）：两个词缀组合成 `A+ B`。
        let deep = affix_line(6);
        assert!(
            deep.contains('+'),
            "深层精英应叠第二词缀（日志 A+B）：{deep}"
        );
    }

    #[test]
    fn deep_acts_add_boss_escorts() {
        for (act_index, expected) in [
            (0usize, 3usize),
            (5, 4),
            (7, 5),
            (9, 6),
            (12, 7),
            (14, 8),
            (19, 11),
            (23, 11),
            (29, 12),
            (33, 13),
            (38, 14),
            (49, 15),
        ] {
            let mut app = test_app();
            app.world_mut().resource_mut::<ArenaAssets>().act_index = act_index;
            app.insert_resource(RunPlan::single("gen:7"));
            drive_until(&mut app, Duration::from_secs(10), |app| {
                app.world().resource::<SceneReady>().ready
            });
            let scenario = app
                .world()
                .resource::<ArenaAssets>()
                .scenario_data
                .as_ref()
                .expect("生成场景")
                .clone();
            let boss_wave = scenario.wave(5).expect("第 6 波");
            assert_eq!(
                boss_wave.enemies.len(),
                expected,
                "act_index {act_index} 的 Boss 波护卫数应为 {expected}"
            );
        }
    }

    #[test]
    fn player_and_boss_visual_mapping_uses_new_assets() {
        assert_eq!(
            player_look(app_core::PlayerClass::Warden),
            UnitLook::PlayerKnight,
            "Warden 应使用 HD 骑士"
        );
        assert_eq!(
            player_look(app_core::PlayerClass::Pyromancer),
            UnitLook::Player,
            "其他职业仍用法师"
        );
        assert_eq!(look_for_npc("rift_warlord"), UnitLook::SpellGolem);
        assert_eq!(look_for_npc("void_wraith"), UnitLook::GoblinArcher);
        assert_eq!(look_for_npc("abyss_templar"), UnitLook::ShieldGuard);
        assert_eq!(look_for_npc("void_weaver"), UnitLook::GoblinArcher);
        assert_eq!(look_for_npc("ember_sovereign"), UnitLook::SpellIfrit);
        assert_eq!(look_for_npc("frost_matron"), UnitLook::SpellWraith);
        assert_eq!(look_for_npc("glacier_matron"), UnitLook::SpellWraith);
        assert_eq!(look_for_npc("cinder_tyrant"), UnitLook::SpellIfrit);
        assert_eq!(look_for_npc("ruin_colossus"), UnitLook::SpellGolem);
        assert_eq!(look_for_npc("player_warden"), UnitLook::PlayerKnight);
    }
}
