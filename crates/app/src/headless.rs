//! 无头 smoke：不建窗口，固定 60Hz 步长跑 N 帧，用脚本驱动战斗并打印统计。
//!
//! 硬验收命令：`cargo run --offline -p app -- --headless --frames 600`
//! - 退出码 0 = 场景加载成功且跑完 N 帧；
//! - 场景/体素/NPC 资产没加载出来 → 打印诊断后非 0 退出。
//!
//! 脚本 driver 只写**与窗口输入相同的意图消息**（`MoveRequest` / `PlayerCastIntent` /
//! `SelectNearest` / `ReactChoice`），因此 headless 走的是真实玩法管线，不是旁路。
//! 无渲染 / Gizmos / UI 依赖。

use std::collections::HashSet;

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use bevy::scene::ScenePlugin;
use bevy::time::{Fixed, TimeUpdateStrategy};
use combat::Health;
use combat::time::DecisionSlot;
use combat_rules::combat::cast::{CastInterrupted, CastStarted};
use combat_rules::combat::react::{ReactChoice, ReactWindow};
use combat_rules::combat::systems::DamageApplied;
use content_bootstrap::ContentPlugin;
use resource::PoolView;
use spatial::{Footprint, TilePos, chebyshev};
use voxel::query::VoxelWorld;

use crate::ai::next_path_step;
use crate::gameplay::{
    AppSet, ArenaBounds, Dead, EventChoice, MetaShopChoice, MoveRequest, PlayerCastIntent,
    PlayerReactIntent, RewardChoiceRequest, ShopChoice, direction_toward,
};
use crate::scene::{ArenaAssets, Enemy, SceneReady};
use crate::{ArenaState, CombatLog, Player};
use app_core::{EventOffer, Gold, MetaShopOffer, RewardOffer, RewardOption, ShopOffer};

/// 一次无头运行的配置（`--balance` 用它跑网格）。
#[derive(Debug, Clone)]
pub struct RunSetup {
    pub frames: u32,
    pub stg: bool,
    pub map_id: String,
    pub plan: app_core::RunPlan,
    pub difficulty: app_core::Difficulty,
    pub class: app_core::PlayerClass,
    pub branch: usize,
    pub color_vision: app_core::ColorVision,
    pub challenges: app_core::ChallengeChoice,
    pub endless: bool,
    /// 压力测试：场景就绪后额外生成的敌人数（0 = 正常游玩）。
    pub stress_enemies: u32,
}

impl Default for RunSetup {
    fn default() -> Self {
        Self {
            frames: 600,
            stg: false,
            map_id: "forest_clearing".to_string(),
            plan: app_core::RunPlan::default_acts(),
            difficulty: app_core::Difficulty::Normal,
            class: app_core::PlayerClass::Pyromancer,
            branch: 0,
            color_vision: app_core::ColorVision::Default,
            challenges: app_core::ChallengeChoice::default(),
            endless: false,
            stress_enemies: 0,
        }
    }
}

/// 按配置构建无头 App（不打印；`run` 与 `--balance` 共用）。
pub(crate) fn build_app(setup: &RunSetup) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: crate::data_dir_string(),
            ..default()
        },
        ScenePlugin,
        ContentPlugin,
    ));
    app.insert_resource(Time::<Fixed>::from_hz(60.0))
        .insert_resource(TimeUpdateStrategy::FixedTimesteps(1));
    app.add_plugins(crate::EmberLogicPlugin);
    // 场景选择：默认森林空地；`--map island_shallow` 切岛图。
    app.insert_resource(app_core::MapChoice(setup.map_id.clone()));
    app.insert_resource(app_core::ChallengeChoice(setup.challenges.0.clone()));
    app.insert_resource(app_core::EndlessMode(setup.endless));
    if setup.stg {
        // 半即时模式：窗口版同款决策槽暂停（槽空 → 冻结 → 下意图 → 继续）。
        app.add_plugins(app_sim::DecisionPausePlugin);
    }
    if setup.stress_enemies > 0 {
        app.insert_resource(StressPending {
            remaining: setup.stress_enemies,
            ..Default::default()
        })
        .add_systems(Update, stress_spawn_system);
    }
    app.insert_resource(HeadlessScript {
        stg: setup.stg,
        ..Default::default()
    })
    .init_resource::<HeadlessStats>()
    .init_resource::<HeadlessReport>()
    .add_systems(
        Update,
        (
            headless_driver_system.in_set(AppSet::Input),
            headless_stats_system,
        ),
    );
    app.insert_resource(setup.plan.clone());
    app.insert_resource(setup.difficulty);
    app.insert_resource(app_core::ClassChoice(setup.class));
    app.insert_resource(app_core::BranchChoice(setup.branch));
    app.insert_resource(app_core::ColorMode(setup.color_vision));
    app.insert_resource(setup.challenges.clone());
    app.insert_resource(app_core::ColorModeOverride(setup.color_vision));
    app.finish();
    app.cleanup();
    app
}

/// 跑 `frames` 帧，并在需要时替玩家做奖励/商店/事件选择（与窗口输入同一管线）。
fn drive(app: &mut App, frames: u32) {
    let mut reward_picks = 0usize;
    for _ in 0..frames {
        app.update();
        // 清波奖励：无头脚本替玩家做选择（奇偶轮换 heal/upgrade），避免卡在选奖励。
        let (reward_options, reward_kinds) = app
            .world()
            .get_resource::<RewardOffer>()
            .map(|reward| (reward.options.len(), reward.options.clone()))
            .unwrap_or((0, Vec::new()));
        if reward_options > 0 {
            // 低血优先治疗，否则轮换（让平衡取样的职业差异来自战斗而不是随机选奖）。
            let hp_ratio = app
                .world_mut()
                .query_filtered::<PoolView<Health>, With<Player>>()
                .iter(app.world())
                .next()
                .map_or(1.0, |health| health.ratio().to_f32_for_display());
            let heal_index = reward_kinds
                .iter()
                .position(|reward| matches!(reward, RewardOption::Heal { .. }));
            let option = if hp_ratio < 0.55 {
                heal_index.unwrap_or(reward_picks % reward_options)
            } else {
                reward_picks % reward_options
            };
            reward_picks += 1;
            app.world_mut()
                .write_message(RewardChoiceRequest { option });
        }
        // 波间商店：能买第一件就买，否则跳过（避免卡在商店阶段）。
        let shop_choice = {
            let shop = app.world().get_resource::<ShopOffer>();
            let gold = app.world().get_resource::<Gold>().map_or(0, |gold| gold.0);
            shop.filter(|shop| shop.is_active()).and_then(|shop| {
                let first = shop.items.first()?;
                let cost = first.cost();
                Some(if gold >= cost {
                    ShopChoice { buy: Some(0) }
                } else {
                    ShopChoice { buy: None }
                })
            })
        };
        if let Some(choice) = shop_choice {
            app.world_mut().write_message(choice);
        }
        // 幕间 meta 商店：买得起就买第一件，否则跳过继续进入下一幕。
        let meta_shop_choice = {
            let shop = app.world().get_resource::<MetaShopOffer>();
            shop.filter(|shop| shop.is_active()).and_then(|shop| {
                let first = shop.items.first()?;
                let embers = app
                    .world()
                    .get_resource::<app_core::MetaState>()
                    .map_or(0, |meta| meta.profile.embers);
                Some(if embers >= first.cost() {
                    MetaShopChoice { buy: Some(0) }
                } else {
                    MetaShopChoice { buy: None }
                })
            })
        };
        if let Some(choice) = meta_shop_choice {
            app.world_mut().write_message(choice);
        }
        // 幕间随机事件：选第一项。
        let event_active = app
            .world()
            .get_resource::<EventOffer>()
            .is_some_and(EventOffer::is_active);
        if event_active {
            app.world_mut()
                .write_message(EventChoice { choose: Some(0) });
        }
    }
}

/// 无头入口：构建纯逻辑 App，跑 `frames` 帧后打印统计。
#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "无头模式把统计打到 stdout、失败信息打到 stderr，这就是它的产品行为"
)]
pub fn run(
    frames: u32,
    stg: bool,
    map_id: &str,
    plan: app_core::RunPlan,
    difficulty: app_core::Difficulty,
    class: app_core::PlayerClass,
    branch: usize,
    color_vision: app_core::ColorVision,
    challenges: app_core::ChallengeChoice,
) {
    let setup = RunSetup {
        frames,
        stg,
        map_id: map_id.to_string(),
        plan,
        difficulty,
        class,
        branch,
        color_vision,
        challenges,
        endless: std::env::args().any(|arg| arg == "--endless"),
        stress_enemies: 0,
    };
    let mut app = build_app(&setup);
    drive(&mut app, frames);

    let report = build_report(&mut app, frames);
    for line in &report.lines {
        println!("{line}");
    }
    // `--story`：打印本局因果账本的局末史书（诊断用；不进正常 UI，等 #9 决策再上结算页）。
    if std::env::args().any(|arg| arg == "--story") {
        let ledger = app.world().resource::<app_sim::story::StoryLedger>();
        let lines = ledger.chronicle();
        println!(
            "STORY | events={} | lines={}",
            ledger.events.len(),
            lines.len()
        );
        for line in &lines {
            println!("STORY | {line}");
        }
    }
    if !report.ok {
        eprintln!(
            "headless 失败：场景未在 {} 帧内就绪（体素/ NPC 场景资产未加载）。\
             检查 data/voxel/forest_clearing.voxel.scn.json 与 data/npcs/player_pyromancer.npc.scn.json",
            SCENE_READY_TIMEOUT_FRAMES
        );
        std::process::exit(1);
    }
}

/// 一行平衡取样结果（`--balance` 输出）。
#[derive(Debug, Clone)]
pub struct BalanceRow {
    pub class: app_core::PlayerClass,
    /// 职业分支序号（0/1/2；`--balance --branches` 用）。
    pub branch: usize,
    pub difficulty: app_core::Difficulty,
    pub challenges: String,
    pub ready_frame: u32,
    pub wave: u32,
    pub total_waves: u32,
    pub hp: i32,
    pub max_hp: i32,
    pub kills: u32,
    /// 对敌人造成的总伤害。
    pub damage: i32,
    pub gold: u32,
    pub cleared: bool,
    pub failed: bool,
    pub sim_seconds: f32,
}

/// 跑一组平衡取样（构建/驱动/收集，不打印）。
pub fn run_balance(setups: &[RunSetup]) -> Vec<BalanceRow> {
    setups
        .iter()
        .map(|setup| {
            let mut app = build_app(setup);
            drive(&mut app, setup.frames);
            let world = app.world_mut();
            let (wave, total_waves, cleared, failed) = {
                let state = world.resource::<ArenaState>();
                (state.wave, state.total_waves, state.cleared, state.failed)
            };
            let (hp, max_hp) = {
                let mut query = world.query_filtered::<PoolView<Health>, With<Player>>();
                query.iter(world).next().map_or((0, 0), |health| {
                    (health.current().to_int(), health.max().to_int())
                })
            };
            let ready_frame = world
                .resource::<HeadlessReport>()
                .ready_frame
                .unwrap_or(u32::MAX);
            let sim_seconds = world.resource::<Time<Fixed>>().elapsed().as_secs_f32();
            let gold = world.resource::<Gold>().0;
            let stats = world.resource::<app_core::BattleStats>();
            BalanceRow {
                class: setup.class,
                branch: setup.branch,
                difficulty: setup.difficulty,
                challenges: if setup.challenges.is_empty() {
                    "-".to_string()
                } else {
                    setup.challenges.0.join("+")
                },
                ready_frame,
                wave,
                total_waves,
                hp,
                max_hp,
                kills: stats.kills,
                damage: i32::try_from(stats.damage_to_enemies).unwrap_or(i32::MAX),
                gold,
                cleared,
                failed,
                sim_seconds,
            }
        })
        .collect()
}

/// 压力测试报告。
#[derive(Debug, Clone)]
pub struct StressReport {
    pub enemies: u32,
    pub spawned: usize,
    pub frames: u32,
    pub avg_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
    pub entity_count: usize,
    pub surface_count: usize,
    pub trap_count: usize,
    pub sim_seconds: f32,
    pub ready_frame: u32,
}

/// 跑压力测试：场景就绪后刷 `enemies` 个额外敌人，再测 `frames` 帧的 wall-clock 耗时。
pub fn run_stress(setup: RunSetup, enemies: u32) -> StressReport {
    let mut app = build_app(&RunSetup {
        stress_enemies: enemies,
        ..setup.clone()
    });
    // 先跑到场景就绪 + 压力敌人刷出（上限 600 帧，避免死等）。
    let mut spawned = 0usize;
    for _ in 0..600 {
        app.update();
        if let Some(pending) = app.world().get_resource::<StressPending>()
            && pending.done
        {
            spawned = pending.spawned;
            break;
        }
    }
    // 计时：只测稳态帧（跳过刷怪后的前 10 帧，让场景/装备系统就位）。
    for _ in 0..10 {
        app.update();
    }
    let mut samples = Vec::with_capacity(setup.frames as usize);
    for _ in 0..setup.frames {
        let started = std::time::Instant::now();
        app.update();
        samples.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    samples.sort_by(f64::total_cmp);
    let avg = if samples.is_empty() {
        0.0
    } else {
        samples.iter().sum::<f64>() / samples.len() as f64
    };
    let p95 = samples
        .get((samples.len() * 95 / 100).min(samples.len().saturating_sub(1)))
        .copied()
        .unwrap_or(0.0);
    let max = samples.last().copied().unwrap_or(0.0);
    let world = app.world_mut();
    let entity_count = {
        let mut query = world.query_filtered::<Entity, With<Enemy>>();
        query.iter(world).count()
    };
    let surface_count = {
        let mut query = world.query::<&combat_rules::combat::surface::Surface>();
        query.iter(world).count()
    };
    let trap_count = {
        let mut query = world.query::<&crate::gameplay::Trap>();
        query.iter(world).count()
    };
    let sim_seconds = world.resource::<Time<Fixed>>().elapsed().as_secs_f32();
    let ready_frame = world
        .resource::<HeadlessReport>()
        .ready_frame
        .unwrap_or(u32::MAX);
    StressReport {
        enemies,
        spawned,
        frames: setup.frames,
        avg_ms: avg,
        p95_ms: p95,
        max_ms: max,
        entity_count,
        surface_count,
        trap_count,
        sim_seconds,
        ready_frame,
    }
}

/// 打印压力测试报告（`--stress` 的产品输出）。
#[expect(clippy::print_stdout, reason = "`--stress` 的产品输出就是这份性能报告")]
pub fn print_stress(report: &StressReport) {
    println!(
        "STRESS | enemies_requested={} spawned={} frames={} ready_frame={}",
        report.enemies, report.spawned, report.frames, report.ready_frame
    );
    println!(
        "STRESS | frame_ms avg={:.2} p95={:.2} max={:.2} | entities={} surfaces={} traps={} | sim={:.1}s",
        report.avg_ms,
        report.p95_ms,
        report.max_ms,
        report.entity_count,
        report.surface_count,
        report.trap_count,
        report.sim_seconds
    );
}

/// 打印平衡取样表（`--balance` 的产品输出）。
#[expect(clippy::print_stdout, reason = "`--balance` 的产品输出就是这张表")]
pub fn print_balance(rows: &[BalanceRow]) {
    println!(
        "BALANCE | {:<11} | {:<9} | {:<6} | {:<18} | {:>6} | {:>5} | {:>7} | {:>5} | {:>6} | {:>6} | {:>5} | {:>4}",
        "class",
        "branch",
        "diff",
        "challenges",
        "wave",
        "hp",
        "dmg",
        "kills",
        "gold",
        "ready",
        "state",
        "sim"
    );
    for row in rows {
        let state = if row.cleared {
            "CLEAR"
        } else if row.failed {
            "DEAD"
        } else {
            "OPEN"
        };
        println!(
            "BALANCE | {:<11} | {:<9} | {:<6} | {:<18} | {:>2}/{:<2} | {:>2}/{:<2} | {:>7} | {:>5} | {:>6} | {:>6} | {:>5} | {:>4.1}s",
            row.class.label(),
            row.class
                .branches()
                .get(row.branch)
                .map_or("?", |branch| branch.label),
            row.difficulty.id(),
            row.challenges,
            row.wave,
            row.total_waves,
            row.hp,
            row.max_hp,
            row.damage,
            row.kills,
            row.gold,
            row.ready_frame,
            state,
            row.sim_seconds
        );
    }
}
/// 场景加载超时（帧）。数据正常时 2-3 帧就绪；超时说明资产/loader 出问题。
pub const SCENE_READY_TIMEOUT_FRAMES: u32 = 240;
/// 反应窗口出现后等几帧再提交（模拟玩家反应时间）。
pub const REACT_DELAY_FRAMES: u32 = 6;

/// 脚本状态。
#[derive(Resource, Default)]
pub struct HeadlessScript {
    pub frame: u32,
    /// 反应窗口出现后已等待的帧数。
    pub react_hold: u32,
    /// 观察到的反应窗口次数（上升沿）。
    pub react_windows: u32,
    /// 当前是否在反应窗口里（用于数上升沿）。
    pub in_window: bool,
    /// 被 `Time<Virtual>` 暂停的帧数（反应暂停/决策暂停生效的证据）。
    pub paused_frames: u32,
    /// 半即时（决策槽暂停）模式。
    pub stg: bool,
    /// 半即时模式下的决策次数（每次槽空下一次意图）。
    pub decisions: u32,
}

/// 统计。
#[derive(Resource, Default, Debug)]
pub struct HeadlessStats {
    pub damage_events: u32,
    pub damage_total: i32,
    pub crits: u32,
    pub misses: u32,
    pub casts_started: u32,
    pub interrupts: u32,
}

/// 就绪帧。
#[derive(Resource, Default)]
pub struct HeadlessReport {
    pub ready_frame: Option<u32>,
}

/// 是否该风筝走位。
///
/// - 低血（<40%）且贴近（<=3）；
/// - 远程职业（射程 >1）掉血（<85%）后贴脸（<=1）就退。
///
/// 满血远程不退：否则"开局站桩施法/验收脚本"会被走位打断。
fn should_kite(engage_range: u32, hp_ratio: f32, distance: u32) -> bool {
    (hp_ratio < 0.4 && distance <= 3) || (engage_range > 1 && distance <= 1 && hp_ratio < 0.85)
}

/// 按技能 id 查槽位（技能书顺序无关，换职业不用改脚本）。
fn slot_of(ids: &[Option<String>], wanted: &str) -> Option<usize> {
    ids.iter().position(|id| id.as_deref() == Some(wanted))
}
/// 存活玩家及其位置/生命/反应窗口（无头脚本据此决定下一步意图）。
type PlayerScriptState<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Footprint,
        PoolView<Health>,
        Option<&'static ReactWindow>,
    ),
    (With<Player>, Without<Dead>),
>;

/// 压力测试：待生成的额外敌人（`--stress` 使用）。
#[derive(Resource, Debug, Default)]
pub struct StressPending {
    pub remaining: u32,
    pub spawned: usize,
    pub done: bool,
}

/// 压力测试：场景就绪后在玩家周围刷一波额外敌人（只跑一次）。
fn stress_spawn_system(
    mut pending: ResMut<StressPending>,
    mut commands: Commands,
    ready: Res<SceneReady>,
    assets: Res<ArenaAssets>,
    world: Res<VoxelWorld>,
    players: Query<&Footprint, With<Player>>,
) {
    if pending.done || !ready.ready {
        return;
    }
    let positions: Vec<TilePos> = players.iter().map(|footprint| footprint.origin).collect();
    let Some(_) = positions.first() else {
        return;
    };
    let spawned = crate::scene::spawn_stress_enemies(
        &mut commands,
        &assets,
        &world,
        &positions,
        pending.remaining,
    );
    pending.spawned = spawned;
    pending.done = true;
}

/// 脚本意图通道（打包成 `SystemParam`：驱动系统已接近 16 参数上限）。
#[derive(bevy::ecs::system::SystemParam)]
struct ScriptIntents<'w> {
    moves: MessageWriter<'w, MoveRequest>,
    flasks: MessageWriter<'w, crate::gameplay::ThrowFireFlask>,
    traps: MessageWriter<'w, crate::gameplay::PlaceTrap>,
    casts: MessageWriter<'w, PlayerCastIntent>,
    reacts: MessageWriter<'w, PlayerReactIntent>,
    choices: MessageWriter<'w, ReactChoice>,
}

/// 运行上下文资源（打包：降低驱动系统参数数量到 16 以内）。
#[derive(bevy::ecs::system::SystemParam)]
struct RunCtx<'w> {
    combo: Option<Res<'w, app_core::ComboState>>,
    branch: Option<Res<'w, app_core::BranchChoice>>,
    class: Option<Res<'w, app_core::ClassChoice>>,
}
/// 药水控制（打包成 `SystemParam`：驱动系统已接近 16 参数上限）。
#[derive(bevy::ecs::system::SystemParam)]
struct PotionCtl<'w> {
    potions: Option<Res<'w, app_core::Potions>>,
    drink: MessageWriter<'w, crate::gameplay::UsePotion>,
}

/// 脚本 driver：只通过意图消息驱动（与窗口输入同一管线）。
#[expect(
    clippy::too_many_arguments,
    reason = "无头脚本要驱动完整的移动/施法/反应管线"
)]
fn headless_driver_system(
    mut script: ResMut<HeadlessScript>,
    mut report: ResMut<HeadlessReport>,
    ready: Res<SceneReady>,
    virtual_time: Res<Time<Virtual>>,
    players: PlayerScriptState,
    talents: Query<&combat_rules::combat::talent_instance::TalentList>,
    talent_ids: Query<&talent::TalentId>,
    cooldowns: Query<&combat_rules::combat::CooldownRemaining>,
    slots: Query<&DecisionSlot>,
    enemies: Query<(Entity, &Footprint), With<Enemy>>,
    world: Res<VoxelWorld>,
    bounds: Option<Res<ArenaBounds>>,
    ctx: RunCtx,
    mut potions: PotionCtl,
    mut intents: ScriptIntents,
) {
    script.frame += 1;
    if virtual_time.is_paused() {
        script.paused_frames += 1;
    }
    if !ready.ready {
        return;
    }
    if report.ready_frame.is_none() {
        report.ready_frame = Some(script.frame);
    }
    let Ok((actor, footprint, health, react_window)) = players.single() else {
        return;
    };
    let in_window = react_window.is_some();
    if in_window && !script.in_window {
        script.react_windows += 1;
    }
    script.in_window = in_window;
    if health.is_empty() {
        return;
    }
    // 技能书 → `[slot] = skill id`：脚本按 id 选技能，法师/守卫共用同一套脚本。
    let slot_ids: Vec<Option<String>> = talents
        .get(actor)
        .map(|list| {
            list.collection()
                .iter()
                .map(|instance| talent_ids.get(*instance).ok().map(|id| id.0.clone()))
                .collect()
        })
        .unwrap_or_default();
    let slot = |wanted: &str| slot_of(&slot_ids, wanted);
    let slots_entities: Vec<Entity> = talents
        .get(actor)
        .map(|list| list.collection().to_vec())
        .unwrap_or_default();
    // 技能是否冷却完毕（取样脚本按真实冷却选技能，避免"请求被拒但没换技能"浪费帧）。
    let ready = |slot_index: usize| {
        slots_entities
            .get(slot_index)
            .and_then(|instance| cooldowns.get(*instance).ok())
            .is_none_or(|cooldown| cooldown.0 <= 0.0)
    };
    // 通用普攻：法师火花 / 引燃、守卫横扫、游侠速射 —— 谁的技能书里有就用谁。
    let basic = slot("spark")
        .or_else(|| slot("ignite"))
        .or_else(|| slot("cleave"))
        .or_else(|| slot("quick_shot"))
        .or_else(|| slot("jab"))
        .or_else(|| slot("hex_bolt"))
        .or_else(|| slot("shadow_slash"))
        .or_else(|| slot("smite"));
    // 远程技能的最远射程（法师/游侠 8，守卫近战 1）。
    let engage_range =
        if slot("quick_shot").is_some() || slot("ignite").is_some() || slot("smite").is_some() {
            8
        } else {
            1
        };

    // 反应窗口：等几帧后按空格（intercept 打断敌人的前摇）。
    if let Some(window) = react_window {
        script.react_hold += 1;
        if script.react_hold >= REACT_DELAY_FRAMES {
            intents.choices.write(ReactChoice {
                actor,
                kind: window.allowed,
            });
            intents.reacts.write(PlayerReactIntent { actor });
            script.react_hold = 0;
        }
        return;
    }
    script.react_hold = 0;

    let mut nearest: Option<(Entity, TilePos, u32)> = None;
    for (entity, enemy_footprint) in &enemies {
        let distance = chebyshev(footprint.origin, enemy_footprint.origin);
        if nearest.is_none_or(|(_, _, best)| distance < best) {
            nearest = Some((entity, enemy_footprint.origin, distance));
        }
    }
    let Some((_, target_pos, distance)) = nearest else {
        return;
    };
    let pos = footprint.origin;
    let hp_ratio = if health.max() > value::Milli::ZERO {
        health.ratio().to_f32_for_display()
    } else {
        0.0
    };

    // 低血喝药：让平衡取样能跑到更深波次，而不是一被围就死。
    if hp_ratio < 0.35
        && potions
            .potions
            .as_deref()
            .is_some_and(|potions| potions.0 > 0)
        && script.frame.is_multiple_of(20)
    {
        potions.drink.write(crate::gameplay::UsePotion);
        return;
    }

    // 远程职业掉血后贴脸就退：只在真的挨打（hp<85%）时风筝，开局站桩不打断施法。
    let kiting = should_kite(engage_range, hp_ratio, distance);
    if kiting {
        let away = direction_toward(target_pos, pos);
        let step = if away == TilePos::new(0, 0) {
            TilePos::new(0, 1)
        } else {
            away
        };
        let candidate = TilePos::new(pos.x + step.x, pos.y + step.y);
        let walkable = world.is_walkable(candidate)
            && bounds.as_deref().is_none_or(|bounds| {
                candidate.x >= bounds.min.x
                    && candidate.y >= bounds.min.y
                    && candidate.x <= bounds.max.x
                    && candidate.y <= bounds.max.y
            });
        if walkable && script.frame.is_multiple_of(6) {
            intents.moves.write(MoveRequest { actor, dir: step });
            return;
        }
    }

    // ---- 半即时模式：每个"槽空"决策点只下一次意图，然后等行动结束再暂停 ----
    if script.stg {
        let waiting = slots.iter().any(|slot| slot.is_empty());
        if !waiting {
            return;
        }
        script.decisions += 1;
        // 行动槽节奏下每 1s 才有一个决策点，走位比旧模式慢很多：
        // 进入技能射程就先打（法师 5 格 / 守卫近战 1 格），别等到贴身。
        let reach = engage_range;
        if distance > reach {
            let desired = bounds
                .as_deref()
                .and_then(|bounds| {
                    // 墙 = 所有单位格（玩家自己与目标去掉），敌人查询已含位置。
                    let mut walls: HashSet<TilePos> = enemies
                        .iter()
                        .map(|(_, footprint)| footprint.origin)
                        .collect();
                    walls.insert(pos);
                    walls.remove(&pos);
                    walls.remove(&target_pos);
                    next_path_step(pos, target_pos, *bounds, &world, &walls)
                        .map(|next| direction_toward(pos, next))
                })
                .filter(|dir| *dir != TilePos::new(0, 0))
                .unwrap_or_else(|| direction_toward(pos, target_pos));
            if desired != TilePos::new(0, 0) {
                intents.moves.write(MoveRequest {
                    actor,
                    dir: desired,
                });
            }
        } else {
            // 贴身：轮换 引燃(2) → 火花(0) → 火球(1)，覆盖 DoT/直接伤害/投射物三条管线。
            // 每 5 个决策一次战吼（自施法 buff），其余用火花保证有输出——
            // 行动槽节奏下决策点少，必须用 0 冷却的伤害技能打底，否则验收拿不到伤害。
            let main = basic.or_else(|| slot_ids.iter().position(Option::is_some));
            let Some(main) = main else {
                return;
            };
            let chosen = if script.decisions.is_multiple_of(5) {
                slot("warcry").unwrap_or(main)
            } else {
                main
            };
            intents.casts.write(PlayerCastIntent {
                slot: chosen,
                at: None,
            });
        }
        return;
    }

    // 走到敌人身边（dist<=1）站桩，让敌人真的进入攻击距离，触发 AI 施法/反应窗口/打断。
    // BFS 把树/石/水与其它单位当墙，避免直线走位卡在水池边。
    if script.frame.is_multiple_of(9) {
        let desired = if distance > 1 {
            bounds
                .as_deref()
                .and_then(|bounds| {
                    // 墙 = 所有单位格（玩家自己与目标去掉），敌人查询已含位置。
                    let mut walls: HashSet<TilePos> = enemies
                        .iter()
                        .map(|(_, footprint)| footprint.origin)
                        .collect();
                    walls.insert(pos);
                    walls.remove(&pos);
                    walls.remove(&target_pos);
                    next_path_step(pos, target_pos, *bounds, &world, &walls)
                        .map(|next| direction_toward(pos, next))
                })
                .filter(|dir| *dir != TilePos::new(0, 0))
                .unwrap_or_else(|| direction_toward(pos, target_pos))
        } else {
            TilePos::new(0, 0)
        };
        if desired != TilePos::new(0, 0) {
            intents.moves.write(MoveRequest {
                actor,
                dir: desired,
            });
        }
    }

    // 主动道具：附近敌人 ≥2 时扔火焰瓶（每 3 秒最多一次），偶尔放陷阱。
    let nearby = enemies
        .iter()
        .filter(|(_, footprint)| chebyshev(footprint.origin, pos) <= 3)
        .count();
    if nearby >= 2 && script.frame.is_multiple_of(180) {
        intents.flasks.write(crate::gameplay::ThrowFireFlask {
            at: Some(target_pos),
        });
    }
    if script.frame.is_multiple_of(420) {
        intents.traps.write(crate::gameplay::PlaceTrap {
            at: Some(target_pos),
        });
    }

    // 通用伤害兜底：非火法职业没有上面那些专精技能（引燃/火花/水刃…），
    // 这里按"职业自己的低频/平砍技能"周期出手，否则取样会把"脚本不会打"误读成"职业伤害低"。
    if distance <= 7
        && script.frame.is_multiple_of(30)
        && let Some(slot) = [
            "hex_bolt",
            "smite",
            "soul_rot",
            "judgement",
            "cleave",
            "quick_shot",
            "jab",
            "palm_strike",
            "roundhouse",
            "shadow_slash",
            "throwing_fan",
            "venom_strike",
        ]
        .iter()
        .find_map(|id| slot(id).filter(|index| ready(*index)))
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }

    // 施法优先级：引燃（DoT 伤害/法力比最高）→ 火花补刀 → 偶尔火球覆盖投射物管线。
    if distance <= 5
        && script.frame % 30 == 30
        && let Some(slot) = slot("ignite")
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }
    // S5 新技能 smoke：中距离冲锋（槽位 5）、贴身猛踹（槽位 6）。
    if (2..=6).contains(&distance)
        && script.frame % 300 == 60
        && let Some(slot) = slot("charge")
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }
    if distance <= 1
        && script.frame % 300 == 150
        && let Some(slot) = slot("trample")
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }
    // S6b 地表/元素反应 smoke：造水术（地面点）→ 电击（触发转化 + 濡湿）。
    if distance <= 6
        && script.frame % 300 == 90
        && let Some(slot) = slot("water_jet")
    {
        intents.casts.write(PlayerCastIntent {
            slot,
            at: Some(target_pos),
        });
    }
    if distance <= 6
        && script.frame % 300 == 210
        && let Some(slot) = slot("shock")
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }
    // 扩展技能 smoke：引爆（槽位 10）/ 灼烧（槽位 11，地面点）。
    if distance <= 6
        && script.frame % 300 == 240
        && let Some(slot) = slot("detonate")
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }
    if distance <= 6
        && script.frame % 300 == 270
        && let Some(slot) = slot("scorch")
    {
        intents.casts.write(PlayerCastIntent {
            slot,
            at: Some(target_pos),
        });
    }
    // 高级技能 smoke：焚城（大 AoE）/ 火墙（线形地面）。
    if distance <= 9
        && script.frame % 450 == 330
        && let Some(slot) = slot("conflagration")
    {
        intents.casts.write(PlayerCastIntent {
            slot,
            at: Some(target_pos),
        });
    }
    if distance <= 6
        && script.frame % 450 == 420
        && let Some(slot) = slot("fire_wall")
    {
        intents.casts.write(PlayerCastIntent {
            slot,
            at: Some(target_pos),
        });
    }
    // 陨石：需要 CHAIN x3 才能放，脚本在连击够了才尝试。
    let chain = ctx.combo.as_deref().map_or(0, |combo| combo.count);
    if chain >= 3
        && distance <= 10
        && script.frame % 450 == 60
        && let Some(slot) = slot("meteor")
    {
        intents.casts.write(PlayerCastIntent {
            slot,
            at: Some(target_pos),
        });
    }
    // 分支签名天赋（loadout 末尾追加）：通用每 4s 施放一次，保证 `--balance --branches`
    // 的 21 条分支都能覆盖到各自的签名技能（旧脚本只放 spark/fireball，分支天赋从未生效）。
    // 分支签名天赋：按 `BRANCHES` 的 talent id 精确施放（不再猜 loadout 末尾），
    // 保证 `--balance --branches` 的 21 条分支都真的覆盖到各自签名技能。
    if let (Some(class), Some(branch)) = (ctx.class.as_deref(), ctx.branch.as_deref())
        && let Some(info) = class.0.branches().get(branch.0)
        && script.frame % 180 == 40
    {
        for talent_id in info.talents {
            if let Some(slot) = slot(talent_id)
                && ready(slot)
            {
                intents.casts.write(PlayerCastIntent {
                    slot,
                    at: Some(target_pos),
                });
                break;
            }
        }
    }
    if distance <= 6
        && script.frame % 30 == 15
        && let Some(slot) = slot("spark")
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }
    if distance <= 8
        && script.frame % 300 == 120
        && let Some(slot) = slot("fireball")
    {
        intents.casts.write(PlayerCastIntent {
            slot,
            at: Some(target_pos),
        });
    }
    // 武僧：回旋踢（击退）/ 疾风连击（CHAIN x3 门槛）。
    if distance <= 1
        && script.frame % 240 == 80
        && let Some(slot) = slot("roundhouse")
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }
    if chain >= 3
        && distance <= 1
        && script.frame % 120 == 40
        && let Some(slot) = slot("flurry")
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }
    // 咒术师：汲魂（自愈）/ 瘟疫（地面 DoT）。
    if distance <= 4
        && script.frame % 300 == 90
        && let Some(slot) = slot("drain_life")
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }
    if distance <= 7
        && script.frame % 300 == 210
        && let Some(slot) = slot("plague")
    {
        intents.casts.write(PlayerCastIntent {
            slot,
            at: Some(target_pos),
        });
    }
    // 祭司：低血自疗 + 审判/诅咒。
    let hp_percent = if health.max().to_f32() > 0.0 {
        health.current().to_f32() / health.max().to_f32()
    } else {
        1.0
    };
    if hp_percent < 0.6
        && script.frame % 90 == 30
        && let Some(slot) = slot("mend")
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }
    if distance <= 8
        && script.frame % 300 == 180
        && let Some(slot) = slot("judgement")
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }
    if distance <= 8
        && script.frame % 300 == 60
        && let Some(slot) = slot("curse")
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }
    // 游侠：瞄准射击（远距离高伤）/ 猎人印记（上标记）。
    if distance <= 10
        && script.frame % 300 == 150
        && let Some(slot) = slot("aimed_shot")
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }
    if distance <= 9
        && script.frame % 300 == 240
        && let Some(slot) = slot("hunter_mark")
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }
    // 守卫近战连招：只在技能书里有对应技能时触发（换职业共用同一套脚本）。
    if distance <= 1
        && script.frame % 40 == 20
        && let Some(slot) = slot("cleave")
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }
    if distance <= 1
        && script.frame % 240 == 100
        && let Some(slot) = slot("shield_slam")
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }
    // 偶尔战吼（自施法 buff）：验证 buff → 数值变化在真实战斗里跑通。
    if distance <= 3
        && script.frame % 240 == 60
        && let Some(slot) = slot("warcry")
    {
        intents.casts.write(PlayerCastIntent { slot, at: None });
    }
}

/// 观测 content 消息，累计统计（不写日志，日志由 gameplay 负责）。
fn headless_stats_system(
    mut stats: ResMut<HeadlessStats>,
    mut applied: MessageReader<DamageApplied>,
    mut started: MessageReader<CastStarted>,
    mut interrupted: MessageReader<CastInterrupted>,
) {
    for event in applied.read() {
        if event.hit && event.amount.to_int() > 0 {
            stats.damage_events += 1;
            stats.damage_total += event.amount.to_int();
        }
        if event.crit {
            stats.crits += 1;
        }
        if !event.hit {
            stats.misses += 1;
        }
    }
    for _ in started.read() {
        stats.casts_started += 1;
    }
    for _ in interrupted.read() {
        stats.interrupts += 1;
    }
}

struct Report {
    lines: Vec<String>,
    ok: bool,
}

/// 从世界里读出最终统计。
fn build_report(app: &mut App, frames: u32) -> Report {
    let world = app.world_mut();

    let ready = world.resource::<SceneReady>().ready;
    let player_spawned = world.resource::<ArenaAssets>().player_spawned;
    let voxel_cells = world.resource::<VoxelWorld>().len();
    let sim_seconds = world.resource::<Time<Fixed>>().elapsed().as_secs_f32();
    let (wave, total_waves, cleared, failed) = {
        let state = world.resource::<ArenaState>();
        (state.wave, state.total_waves, state.cleared, state.failed)
    };
    let ready_frame = world
        .resource::<HeadlessReport>()
        .ready_frame
        .unwrap_or(u32::MAX);
    let (react_windows, paused_frames, stg, decisions) = {
        let script = world.resource::<HeadlessScript>();
        (
            script.react_windows,
            script.paused_frames,
            script.stg,
            script.decisions,
        )
    };
    let (damage_events, damage_total, crits, misses, casts_started, interrupts) = {
        let stats = world.resource::<HeadlessStats>();
        (
            stats.damage_events,
            stats.damage_total,
            stats.crits,
            stats.misses,
            stats.casts_started,
            stats.interrupts,
        )
    };
    let log_lines: Vec<String> = world
        .resource::<CombatLog>()
        .lines
        .iter()
        .rev()
        .take(5)
        .map(|line| line.text.clone())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();

    let player_hp = {
        let mut query = world.query_filtered::<PoolView<Health>, With<Player>>();
        query
            .iter(world)
            .next()
            .map(|health| (health.current().to_int(), health.max().to_int()))
    };
    let player_pos = {
        let mut query = world.query_filtered::<&Footprint, With<Player>>();
        query.iter(world).next().map(|footprint| footprint.origin)
    };
    let enemy_positions = {
        let mut query = world.query_filtered::<(&Footprint, &Name), With<Enemy>>();
        query
            .iter(world)
            .map(|(footprint, name)| format!("{}@{:?}", name.as_str(), footprint.origin))
            .collect::<Vec<_>>()
    };
    let enemies_alive = {
        let mut query = world.query_filtered::<Entity, With<Enemy>>();
        query.iter(world).count()
    };

    // 未就绪时给出资产诊断，方便定位数据/loader 问题。
    let diagnostics = if ready {
        String::new()
    } else {
        let assets = world.resource::<ArenaAssets>();
        let server = world.resource::<AssetServer>();
        let voxel_loaded = assets
            .voxel
            .as_ref()
            .is_some_and(|handle| server.is_loaded_with_dependencies(handle));
        let player_loaded = assets
            .scenario_data
            .as_ref()
            .and_then(|scenario| assets.npc(&scenario.player.npc))
            .is_some_and(|handle| server.is_loaded_with_dependencies(&handle));
        format!(
            " voxel_asset_loaded={voxel_loaded} player_patch_loaded={player_loaded} player_spawned={player_spawned}"
        )
    };

    let player_hp_text = player_hp.map_or_else(
        || "none".to_string(),
        |(current, max)| format!("{current}/{max}"),
    );
    let lines = vec![
        format!(
            "headless: frames={frames} sim={sim_seconds:.2}s ready={ready} ready_frame={ready_frame} scene_ready={} voxel_cells={voxel_cells}{diagnostics}",
            player_spawned,
        ),
        format!(
            "headless: wave={wave}/{total_waves} enemies_alive={enemies_alive} player_hp={player_hp_text} cleared={cleared} failed={failed}",
        ),
        format!("headless: player_pos={player_pos:?} enemies={enemy_positions:?}",),
        format!(
            "headless: damage_events={damage_events} damage_total={damage_total} crits={crits} misses={misses} casts_started={casts_started} interrupts={interrupts}",
        ),
        format!(
            "headless: react_windows={react_windows} paused_frames={paused_frames} stg={stg} decisions={decisions}",
        ),
        format!("headless: log={log_lines:?}"),
    ];

    // 半即时模式额外验收：确实发生过决策暂停 + 施法 + 命中。
    let stg_ok = !stg || (paused_frames > 0 && casts_started > 0 && damage_events > 0);
    let ok = ready
        && player_spawned
        && voxel_cells > 0
        && ready_frame <= SCENE_READY_TIMEOUT_FRAMES
        && stg_ok;
    Report { lines, ok }
}

/// `--headless --summary`：读取跨局档案，生成 ASCII 战绩卡（可选写文件；打印由调用方负责）。
#[expect(
    clippy::print_stderr,
    reason = "`--summary` 的写文件失败提示就是 CLI 产品输出"
)]
pub fn run_summary(out_path: Option<&str>) -> String {
    let path = std::path::Path::new("target/save/profile.json");
    let profile = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<app_core::MetaProfile>(&text).ok())
        .unwrap_or_default();
    let text = app_core::profile_summary_text(&profile);
    if let Some(out) = out_path
        && let Err(error) = std::fs::write(out, &text)
    {
        eprintln!("SUMMARY: write failed: {error}");
    }
    text
}

#[cfg(test)]
mod kite_tests {
    use super::should_kite;

    #[test]
    fn ranged_full_hp_does_not_kite() {
        // 满血贴脸也不退：开局站桩施法/验收脚本依赖这个行为。
        assert!(!should_kite(8, 1.0, 1));
        assert!(!should_kite(8, 0.9, 1));
    }

    #[test]
    fn ranged_damaged_adjacent_kites() {
        assert!(should_kite(8, 0.8, 1));
        assert!(should_kite(8, 0.2, 1));
    }

    #[test]
    fn low_hp_kites_at_short_range_for_any_class() {
        // 近战低血也退（<=3 格）。
        assert!(should_kite(1, 0.3, 2));
        assert!(should_kite(1, 0.3, 3));
        assert!(!should_kite(1, 0.3, 4));
    }

    #[test]
    fn healthy_melee_or_distant_ranged_does_not_kite() {
        assert!(!should_kite(1, 0.5, 2), "近战半血不该退");
        assert!(!should_kite(8, 0.8, 2), "远程掉血但还有距离时先打");
    }
}
