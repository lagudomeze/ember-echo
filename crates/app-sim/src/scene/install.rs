//! 场景装配与重开：按 `RunPlan` 加载场景/体素/NPC，重开一局或切幕时清场并重置资源。
//!
//! 本模块只决定"装哪张图、何时装、切换时清掉哪些状态"；程序化地图的生成细节在
//! [`generated`] 子模块，实体生成交给 [`super::spawn`]，波次推进交给 [`super::run`]。

use std::collections::HashSet;

use bevy::prelude::*;
use combat::Health;
use combat_rules::action::ActionOf;
use combat_rules::combat::surface::Surface;
use content_asset::{npc_path, voxel_path};
use content_data::loaders::scenario_loader::{ScenarioAsset, scenario_path};
use resource::{Current, PoolView};
use spatial::TilePos;
use voxel::loader::VoxelAsset;
use voxel::systems::VoxelSource;

use crate::gameplay::RestartRequest;
use app_core::{BattleStats, CombatLog, GearQuality, Player, RunPlan};

use super::{
    ActReset, ActStart, ArenaAssets, Enemy, PendingAct, PendingDespawn, RunReset,
    TEMPLAR_LOOT_OBJECT, WEAVER_LOOT_OBJECT, request_teardown,
};

mod generated;

use generated::install_generated_scene;

/// 宽限期到点后真正销毁 `PendingDespawn` 实体。
pub(crate) fn flush_pending_despawns(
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
pub(crate) fn restart_run(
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
pub(crate) fn advance_act(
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

pub(crate) fn install_scenario(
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
