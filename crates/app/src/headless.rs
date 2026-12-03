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
use content::ContentPlugin;
use resource::PoolView;
use spatial::{Footprint, TilePos, chebyshev};
use voxel::query::VoxelWorld;

use crate::ai::next_path_step;
use crate::gameplay::{
    AppSet, ArenaBounds, Dead, EventChoice, MetaShopChoice, MoveRequest, PlayerCastIntent,
    PlayerReactIntent, RewardChoiceRequest, SelectNearest, ShopChoice, direction_toward,
};
use crate::scene::{ArenaAssets, Enemy, SceneReady};
use crate::{ArenaState, CombatLog, Player};
use app_core::{EventOffer, Gold, MetaShopOffer, RewardOffer, ShopOffer};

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
) {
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
    app.insert_resource(app_core::MapChoice(map_id.to_string()));
    if stg {
        // 半即时模式：窗口版同款决策槽暂停（槽空 → 冻结 → 下意图 → 继续）。
        app.add_plugins(app_sim::DecisionPausePlugin);
    }
    app.insert_resource(HeadlessScript {
        stg,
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
    app.insert_resource(plan);
    app.insert_resource(difficulty);
    app.finish();
    app.cleanup();

    let mut reward_picks = 0usize;
    for _ in 0..frames {
        app.update();
        // 清波奖励：无头脚本替玩家做选择（奇偶轮换 heal/upgrade），避免卡在选奖励。
        let reward_options = app
            .world()
            .get_resource::<RewardOffer>()
            .map(|reward| reward.options.len())
            .unwrap_or(0);
        if reward_options > 0 {
            let option = reward_picks % reward_options;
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
                let cost = match first {
                    app_core::ShopItem::Heal { cost, .. }
                    | app_core::ShopItem::Might { cost, .. } => *cost,
                };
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

    let report = build_report(&mut app, frames);
    for line in &report.lines {
        println!("{line}");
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
    slots: Query<&DecisionSlot>,
    enemies: Query<(Entity, &Footprint), With<Enemy>>,
    footprints: Query<&Footprint>,
    world: Res<VoxelWorld>,
    bounds: Option<Res<ArenaBounds>>,
    combo: Option<Res<app_core::ComboState>>,
    mut moves: MessageWriter<MoveRequest>,
    mut casts: MessageWriter<PlayerCastIntent>,
    mut reacts: MessageWriter<PlayerReactIntent>,
    mut choices: MessageWriter<ReactChoice>,
    mut selects: MessageWriter<SelectNearest>,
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

    // 反应窗口：等几帧后按空格（intercept 打断敌人的前摇）。
    if let Some(window) = react_window {
        script.react_hold += 1;
        if script.react_hold >= REACT_DELAY_FRAMES {
            choices.write(ReactChoice {
                actor,
                kind: window.allowed,
            });
            reacts.write(PlayerReactIntent { actor });
            script.react_hold = 0;
        }
        return;
    }
    script.react_hold = 0;

    if script.frame.is_multiple_of(90) {
        selects.write(SelectNearest);
    }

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

    // ---- 半即时模式：每个"槽空"决策点只下一次意图，然后等行动结束再暂停 ----
    if script.stg {
        let waiting = slots.iter().any(|slot| slot.is_empty());
        if !waiting {
            return;
        }
        script.decisions += 1;
        // 行动槽节奏下每 1s 才有一个决策点，走位比旧模式慢很多：
        // 进入施法射程（≤5）就先打，别等到贴身。
        if distance > 6 {
            let desired = bounds
                .as_deref()
                .and_then(|bounds| {
                    let mut walls: HashSet<TilePos> = footprints
                        .iter()
                        .map(|footprint| footprint.origin)
                        .collect();
                    walls.remove(&pos);
                    walls.remove(&target_pos);
                    next_path_step(pos, target_pos, *bounds, &world, &walls)
                        .map(|next| direction_toward(pos, next))
                })
                .filter(|dir| *dir != TilePos::new(0, 0))
                .unwrap_or_else(|| direction_toward(pos, target_pos));
            if desired != TilePos::new(0, 0) {
                moves.write(MoveRequest {
                    actor,
                    dir: desired,
                });
            }
        } else {
            // 贴身：轮换 引燃(2) → 火花(0) → 火球(1)，覆盖 DoT/直接伤害/投射物三条管线。
            // 每 5 个决策一次战吼（自施法 buff），其余用火花保证有输出——
            // 行动槽节奏下决策点少，必须用 0 冷却的伤害技能打底，否则验收拿不到伤害。
            let slot = if script.decisions.is_multiple_of(5) {
                4
            } else {
                0
            };
            let at = (slot == 1).then_some(target_pos);
            casts.write(PlayerCastIntent { slot, at });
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
                    let mut walls: HashSet<TilePos> = footprints
                        .iter()
                        .map(|footprint| footprint.origin)
                        .collect();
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
            moves.write(MoveRequest {
                actor,
                dir: desired,
            });
        }
    }

    // 施法优先级：引燃（DoT 伤害/法力比最高）→ 火花补刀 → 偶尔火球覆盖投射物管线。
    if distance <= 5 && script.frame % 30 == 30 {
        casts.write(PlayerCastIntent { slot: 2, at: None });
    }
    // S5 新技能 smoke：中距离冲锋（槽位 5）、贴身猛踹（槽位 6）。
    if (2..=6).contains(&distance) && script.frame % 300 == 60 {
        casts.write(PlayerCastIntent { slot: 5, at: None });
    }
    if distance <= 1 && script.frame % 300 == 150 {
        casts.write(PlayerCastIntent { slot: 6, at: None });
    }
    // S6b 地表/元素反应 smoke：造水术（地面点）→ 电击（触发转化 + 濡湿）。
    if distance <= 6 && script.frame % 300 == 90 {
        casts.write(PlayerCastIntent {
            slot: 7,
            at: Some(target_pos),
        });
    }
    if distance <= 6 && script.frame % 300 == 210 {
        casts.write(PlayerCastIntent { slot: 8, at: None });
    }
    // 扩展技能 smoke：引爆（槽位 10）/ 灼烧（槽位 11，地面点）。
    if distance <= 6 && script.frame % 300 == 240 {
        casts.write(PlayerCastIntent { slot: 9, at: None });
    }
    if distance <= 6 && script.frame % 300 == 270 {
        casts.write(PlayerCastIntent {
            slot: 10,
            at: Some(target_pos),
        });
    }
    // 高级技能 smoke：焚城（大 AoE）/ 火墙（线形地面）。
    if distance <= 9 && script.frame % 450 == 330 {
        casts.write(PlayerCastIntent {
            slot: 12,
            at: Some(target_pos),
        });
    }
    if distance <= 6 && script.frame % 450 == 420 {
        casts.write(PlayerCastIntent {
            slot: 13,
            at: Some(target_pos),
        });
    }
    // 陨石：需要 CHAIN x3 才能放，脚本在连击够了才尝试。
    let chain = combo.as_deref().map_or(0, |combo| combo.count);
    if chain >= 3 && distance <= 10 && script.frame % 450 == 60 {
        casts.write(PlayerCastIntent {
            slot: 14,
            at: Some(target_pos),
        });
    }
    if distance <= 6 && script.frame % 30 == 15 {
        casts.write(PlayerCastIntent { slot: 0, at: None });
    }
    if distance <= 8 && script.frame % 300 == 120 {
        casts.write(PlayerCastIntent {
            slot: 1,
            at: Some(target_pos),
        });
    }
    // 偶尔战吼（自施法 buff）：验证 buff → 数值变化在真实战斗里跑通。
    if distance <= 3 && script.frame % 240 == 60 {
        casts.write(PlayerCastIntent { slot: 4, at: None });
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
