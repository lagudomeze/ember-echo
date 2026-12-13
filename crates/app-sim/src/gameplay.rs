//! 玩法编排：移动/碰撞、施法桥接、反应窗口暂停、死亡与战斗日志。
//!
//! 分工（M1 可玩切片 §6）：
//! - **权威状态全在 content**：位置 `Footprint`、生命 `Health`、施法 `CastState`、天赋实例 `TalentList`。
//!   本文件只把 app 本地意图翻译成 content 消息，并在 content 结算后做观测（日志/胜负/暂停）。
//! - 移动是**唯一入口**：玩家输入与 AI 都写 [`MoveRequest`]，由 [`crate::move_action`] 统一校验
//!   （体素 solid / 已占用格 / 场景边界 / 朝向）。
//! - 暂停不在这里直接改时间：本文件只把"用户暂停（Esc）/ 反制威胁"写进
//!   [`PauseReasons`]，由 `flow::apply_pause` 统一 pause/unpause（见 `调度与暂停规范-v1` §4.3）。
//!   空格提交 `ReactChoice` 后先清掉威胁理由，让 content 的 `react_choice_system` 有机会消费。

use bevy::prelude::*;
use combat::Health;
use combat_rules::combat::cast::CastActivated;
use combat_rules::combat::cast::{CastInterrupted, CastRequest, CastStarted};
use combat_rules::combat::react::{CounterEvent, ReactWindow};
use combat_rules::combat::systems::{ContentSet, DamageApplied};
use combat_rules::combat::talent_instance::CooldownRemaining;
use combat_rules::components::{Facing, Faction};
use resource::{Current, PoolView, PoolViewItem};
use spatial::{Footprint, TilePos, chebyshev};
use talent::{TalentParts, Targeting};
use voxel::query::VoxelWorld;

use crate::flow::PauseReasons;
use crate::move_action::{expire_move_actions, spawn_move_actions};
use app_core::display::{display_name, display_talent};
use app_core::{
    ActiveSkills, ArenaState, BattleStats, CombatLog, ComboState, Gold, MetaState, PerfectTiming,
    Player, Potions, ShopOffer, UnitDefeated, UserPaused,
};

// ---------------------------------------------------------------------------
// app 本地系统集（把"输入 → 移动/施法 → content 结算 → 观测"排成确定顺序）
// ---------------------------------------------------------------------------

/// app 本地调度 Set。
///
/// - `Update`：(Input → Pause) 链；
/// - `FixedUpdate`：(Decide → Move) 在 `ContentSet::CastStart` 之前，`Observe` 在 `ContentSet::Cooldown` 之后。
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AppSet {
    /// 输入/脚本意图（写入 app 消息）。
    Input,
    /// 反应窗口暂停控制（必须在 Input 之后，才能同帧解除暂停）。
    Pause,
    /// AI 决策（写 `MoveRequest` / `CastRequest`）。
    Decide,
    /// 移动与玩家施法桥接。
    Move,
    /// content 结算后的观测：日志/死亡。
    Observe,
}

// ---------------------------------------------------------------------------
// 消息：app 本地意图
// ---------------------------------------------------------------------------

/// 请求把一个单位移动一格（8 方向；对角线会被收敛成主轴）。
#[derive(Message, Debug, Clone, Copy)]
pub struct MoveRequest {
    pub actor: Entity,
    pub dir: TilePos,
}

/// 请求一个单位走到某格（点击地面移动；逐格执行见 [`crate::path_follow`]）。
///
/// 与 [`MoveRequest`] 的区别：这里只说"去哪"，路径由 `spatial::path::find_path_4` 算，
/// 实际位移仍由 [`crate::move_action::spawn_move_actions`] 一格一格结算。
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoveToRequest {
    pub actor: Entity,
    pub target: TilePos,
}

/// 取消单位正在跟随的路径（手动 WASD / 进入瞄准）；消费方幂等移除
/// [`crate::path_follow::PathFollow`]。新的 [`MoveToRequest`] 仍按覆盖旧路径处理。
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CancelPath {
    pub actor: Entity,
}

/// 玩家按键/鼠标产生的施法意图（`slot` = 10 格快捷栏下标，见 [`crate::loadout`]）。
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerCastIntent {
    pub slot: usize,
    /// 鼠标光标格（地面目标技能用；`None` = 用目标实体位置）。
    pub at: Option<TilePos>,
}

/// 玩家按技能键（`slot` = 10 格快捷栏下标）：进入瞄准态或直接自施法。
#[derive(Message, Debug, Clone, Copy)]
pub struct ArmSkill {
    pub slot: usize,
}

/// 玩家在清波奖励里选了第 `option` 项（`app-sim` 结算）。
#[derive(Message, Debug, Clone, Copy)]
pub struct RewardChoiceRequest {
    pub option: usize,
}

/// 玩家在波间商店里的操作：`buy: Some(i)` 购买第 i 件；`None` = 跳过继续。
#[derive(Message, Debug, Clone, Copy)]
pub struct ShopChoice {
    pub buy: Option<usize>,
}

/// 玩家在幕间随机事件中的选择：`choose: Some(i)` 选第 i 项；`None` = 跳过。
#[derive(Message, Debug, Clone, Copy)]
pub struct EventChoice {
    pub choose: Option<usize>,
}

/// 玩家在幕间 meta 商店的操作：`buy: Some(i)` 购买第 i 件；`None` = 跳过进入下一幕。
#[derive(Message, Debug, Clone, Copy)]
pub struct MetaShopChoice {
    pub buy: Option<usize>,
}

/// 玩家请求饮用药水（F 键）。
#[derive(Message, Debug, Clone, Copy)]
pub struct UsePotion;

/// 玩家投掷火焰瓶（`G`：在本格/准星格生成火地表并灼烧周围敌人）。
#[derive(Message, Debug, Clone, Copy)]
pub struct ThrowFireFlask {
    pub at: Option<TilePos>,
}

/// 玩家放置束缚陷阱（`V`：踩中的敌人被冻结一次）。
#[derive(Message, Debug, Clone, Copy)]
pub struct PlaceTrap {
    pub at: Option<TilePos>,
}

/// 已放置的束缚陷阱（一次性；敌人进入 1 格内触发）。
#[derive(Component, Debug, Clone, Copy)]
pub struct Trap {
    pub pos: TilePos,
}

/// 主动道具的听觉反馈事件（表现层音效插件消费）。
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsumableSfx {
    FireFlask,
    TrapPlaced,
    TrapTriggered,
}

/// Boss 阶段推进（表现层音效插件消费）。
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct BossPhaseChanged {
    pub phase: u8,
}

/// Boss 入场（表现层音效插件消费；每个 Boss 实体只发一次）。
#[derive(Message, Debug, Clone, Copy)]
pub struct BossEncountered;

/// 无尽深渊里程碑（第 10/15 幕；表现层音效插件消费）。
#[derive(Message, Debug, Clone, Copy)]
pub struct AbyssMilestone {
    pub act: u32,
}

/// 事件结算的色调（表现层音效插件消费：收益/代价两种提示音）。
#[derive(Message, Debug, Clone, Copy)]
pub struct EventResolvedTone {
    pub tone: app_core::EventTone,
}

/// 成就解锁（定义在 app-core：HUD 也要读，避免表现层依赖 app-sim）。
pub use app_core::AchievementUnlocked;

/// 事件选项被资源条件锁住（音效提示）。
#[derive(Message, Debug, Clone, Copy)]
pub struct EventChoiceLocked;

/// 商店购买成功（音效提示）。
#[derive(Message, Debug, Clone, Copy)]
pub struct PurchaseSfx;

/// 音量 +10%（`]` 键）。
#[derive(Message, Debug, Clone, Copy)]
pub struct VolumeUp;

/// 音量 -10%（`[` 键）。
#[derive(Message, Debug, Clone, Copy)]
pub struct VolumeDown;

/// 导出当前战绩卡到 `target/last_result.txt`（`K` 键）。
#[derive(Message, Debug, Clone, Copy)]
pub struct ExportResult;

/// 玩家请求重开一局（R 键：结算后 / 任何时候）。
#[derive(Message, Debug, Clone, Copy)]
pub struct RestartRequest;

/// 玩家请求切换静音（M 键）。
#[derive(Message, Debug, Clone, Copy)]
pub struct ToggleMute;
/// 玩家请求循环色觉模式（C 键）。
#[derive(Message, Debug, Clone, Copy)]
pub struct CycleColorVision;
/// 召唤请求（AI 的 `summons` 行为）：在 `caster` 周围半径 `radius` 内召唤 `count` 个 NPC。
#[derive(Message, Debug, Clone)]
pub struct SummonRequest {
    pub caster: Entity,
    /// NPC 内容 id（日志/立绘查表用）。
    pub npc_id: String,
    /// NPC 场景 patch（AI 档案里已解析的句柄）。
    pub npc: Handle<bevy::scene::ScenePatch>,
    pub count: u8,
    pub radius: u8,
}

/// 请求存档（只在波间安全点生效）。
#[derive(Message, Debug, Clone, Copy)]
pub struct SaveRequest;

/// 请求读档（读取上一次存档）。
#[derive(Message, Debug, Clone, Copy)]
pub struct LoadRequest;

/// 玩家在反应窗口内提交了选择（本文件据此解除暂停）。
#[derive(Message, Debug, Clone, Copy)]
pub struct PlayerReactIntent {
    pub actor: Entity,
}

/// Tab：选择最近的敌人。
#[derive(Message, Debug, Clone, Copy)]
pub struct SelectNearest;

/// Esc：手动暂停/继续。
#[derive(Message, Debug, Clone, Copy)]
pub struct TogglePause;

/// `P`：打开/关闭跨局档案与成就面板（HUD 只读展示，不暂停战斗）。
pub use app_core::ToggleProfile;

// ---------------------------------------------------------------------------
// 资源 / 组件
// ---------------------------------------------------------------------------

use app_core::Selection;

/// 场景可移动边界（由 scene 在体素装载后按格子包围盒写入）。
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArenaBounds {
    pub min: TilePos,
    pub max: TilePos,
}

impl ArenaBounds {
    pub fn contains(&self, pos: TilePos) -> bool {
        (self.min.x..=self.max.x).contains(&pos.x) && (self.min.y..=self.max.y).contains(&pos.y)
    }
}

/// 已提交反应选择：窗口仍在时保持"不再暂停"，等 content 消费完选择。
#[derive(Component, Debug, Clone, Copy)]
pub struct ReactResolved;

/// 玩家已死亡（避免重复写 failed / AI 继续追尸）。
#[derive(Component, Debug, Clone, Copy)]
pub struct Dead;

// ---------------------------------------------------------------------------
// 插件
// ---------------------------------------------------------------------------

pub struct GameplayPlugin;

impl Plugin for GameplayPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Selection>()
            .init_resource::<ComboState>()
            .init_resource::<BattleStats>()
            .init_resource::<Gold>()
            .init_resource::<app_core::EndlessMode>()
            .init_resource::<app_core::Consumables>()
            .init_resource::<ShopOffer>()
            .init_resource::<UserPaused>()
            .add_message::<UnitDefeated>()
            .add_message::<app_core::TriadApotheosis>()
            .add_message::<combat_rules::combat::lethal_save::LethalSaved>()
            .add_message::<combat_rules::combat::plates::PlateBroken>()
            .add_message::<MoveRequest>()
            .add_message::<MoveToRequest>()
            .add_message::<CancelPath>()
            .add_message::<PlayerCastIntent>()
            .add_message::<ArmSkill>()
            .add_message::<PlayerReactIntent>()
            .add_message::<SelectNearest>()
            .add_message::<TogglePause>()
            .add_message::<ToggleProfile>()
            .add_message::<app_core::ToggleBestiary>()
            .add_message::<RewardChoiceRequest>()
            .add_message::<ShopChoice>()
            .add_message::<EventChoice>()
            .add_message::<MetaShopChoice>()
            .add_message::<UsePotion>()
            .add_message::<RestartRequest>()
            .add_message::<ThrowFireFlask>()
            .add_message::<PlaceTrap>()
            .add_message::<ConsumableSfx>()
            .add_message::<BossPhaseChanged>()
            .add_message::<BossEncountered>()
            .add_message::<AbyssMilestone>()
            .add_message::<EventResolvedTone>()
            .add_message::<AchievementUnlocked>()
            .add_message::<EventChoiceLocked>()
            .add_message::<PurchaseSfx>()
            .add_message::<VolumeUp>()
            .add_message::<VolumeDown>()
            .add_message::<ExportResult>()
            .add_message::<ToggleMute>()
            .add_message::<CycleColorVision>()
            .add_message::<SummonRequest>()
            .add_message::<SaveRequest>()
            .add_message::<LoadRequest>()
            .configure_sets(Update, (AppSet::Input, AppSet::Pause).chain())
            .configure_sets(
                FixedUpdate,
                (AppSet::Decide, AppSet::Move)
                    .chain()
                    .before(ContentSet::CastStart),
            )
            .configure_sets(FixedUpdate, AppSet::Observe.after(ContentSet::Cooldown))
            .add_systems(Update, collect_pause_reasons.in_set(AppSet::Pause))
            .add_systems(
                FixedUpdate,
                (
                    select_nearest_system,
                    (
                        spawn_move_actions,
                        expire_move_actions,
                        player_cast_intent_system,
                    )
                        .chain(),
                )
                    .chain()
                    .in_set(AppSet::Move),
            )
            .add_systems(
                FixedUpdate,
                (
                    combat_log_system,
                    handle_player_death,
                    track_combo,
                    track_battle_stats,
                    track_shield_breaks,
                    announce_boss_encounter,
                    use_consumables_system,
                    trigger_traps_system,
                    grant_kill_gold,
                    apply_move_mode_step,
                    drink_potion,
                )
                    .in_set(AppSet::Observe),
            );
    }
}

// ---------------------------------------------------------------------------
// 移动
// ---------------------------------------------------------------------------

/// 四方向朝目标走一步（dominant axis）；AI 也用它保证走位与玩家同一套格规则。
pub fn direction_toward(from: TilePos, to: TilePos) -> TilePos {
    let dx = (to.x - from.x).signum();
    let dy = (to.y - from.y).signum();
    if dx == 0 && dy == 0 {
        return TilePos::new(0, 0);
    }
    if dx.abs() >= dy.abs() {
        TilePos::new(dx, 0)
    } else {
        TilePos::new(0, dy)
    }
}

// ---------------------------------------------------------------------------
// 目标选择 / 玩家施法桥接
// ---------------------------------------------------------------------------

/// 敌人是否敌对且活着。
pub(crate) fn hostile_alive(faction: &Faction, health: &PoolViewItem<'_, '_, Health>) -> bool {
    faction.is_hostile_to(Faction::Player) && !health.is_empty()
}

/// Tab：锁定最近的敌人。
fn select_nearest_system(
    mut requests: MessageReader<SelectNearest>,
    mut selection: ResMut<Selection>,
    players: Query<&Footprint, With<Player>>,
    hostiles: Query<(Entity, &Faction, &Footprint, PoolView<Health>)>,
) {
    if requests.is_empty() {
        return;
    }
    requests.clear();
    let Ok(player_footprint) = players.single() else {
        return;
    };
    let mut best: Option<(Entity, u32)> = None;
    for (entity, faction, footprint, health) in &hostiles {
        if !hostile_alive(faction, &health) {
            continue;
        }
        let distance = chebyshev(player_footprint.origin, footprint.origin);
        if best.is_none_or(|(_, best_distance)| distance < best_distance) {
            best = Some((entity, distance));
        }
    }
    selection.selected = best.map(|(entity, _)| entity);
}

/// 移动型技能的踏步路径（纯函数）：从 `from` 朝 `to` 最多 `max_steps` 格，遇 `blocked` 停。
pub fn move_step_path(
    from: TilePos,
    to: TilePos,
    max_steps: usize,
    blocked: impl Fn(TilePos) -> bool,
) -> Vec<TilePos> {
    let mut path = Vec::new();
    let mut current = from;
    for _ in 0..max_steps {
        let step = direction_toward(current, to);
        if step == TilePos::new(0, 0) {
            break;
        }
        let next = TilePos::new(current.x + step.x, current.y + step.y);
        if blocked(next) {
            break;
        }
        path.push(next);
        current = next;
    }
    path
}

/// 移动型技能生效时（`CastActivated`）：施法者朝落点踏步最多 `range` 格。
///
/// 位移在伤害结算之后执行：先按"原地→落点"方向结算扇形/线形命中，
/// 再让施法者踏出（撞墙/占位停止），实现「熔岩步」的突进感。
fn apply_move_mode_step(
    mut activated: MessageReader<CastActivated>,
    talents: Query<TalentParts>,
    mut players: Query<(&mut Footprint, Option<&mut Facing>), With<Player>>,
    units: Query<&Footprint, Without<Player>>,
    world: Res<VoxelWorld>,
) {
    for event in activated.read() {
        let Ok(parts) = talents.get(event.talent) else {
            continue;
        };
        if parts.targeting_spec().mode != Targeting::Move {
            continue;
        }
        let Some(target_pos) = event.target_pos else {
            continue;
        };
        let Ok((mut footprint, facing)) = players.single_mut() else {
            continue;
        };
        let start = footprint.origin;
        let max_steps = parts.targeting_spec().range.max(1) as usize;
        let occupied: std::collections::HashSet<TilePos> =
            units.iter().map(|unit| unit.origin).collect();
        let path = move_step_path(start, target_pos, max_steps, |pos| {
            !world.is_walkable(pos) || occupied.contains(&pos)
        });
        let Some(last) = path.last().copied() else {
            continue;
        };
        footprint.origin = last;
        if let Some(mut facing) = facing {
            let direction = direction_toward(start, last);
            if direction != TilePos::new(0, 0) {
                facing.dx = direction.x;
                facing.dy = direction.y;
            }
        }
    }
}
/// 玩家施法意图 → `CastRequest`（资源/冷却仍由 content 的 `cast_start_system` 最终校验）。
fn player_cast_intent_system(
    mut intents: MessageReader<PlayerCastIntent>,
    mut requests: MessageWriter<CastRequest>,
    mut selection: ResMut<Selection>,
    players: Query<(Entity, &ActiveSkills, &Footprint), With<Player>>,
    facings: Query<&Facing>,
    hostiles: Query<(Entity, &Faction, &Footprint, PoolView<Health>)>,
    instances: Query<(TalentParts, &CooldownRemaining)>,
    combo: Option<Res<ComboState>>,
    mut log: ResMut<CombatLog>,
) {
    for intent in intents.read() {
        let Ok((actor, active, footprint)) = players.single() else {
            continue;
        };
        // `slot` 是快捷栏下标；空槽没有实例，直接忽略。
        let Some(instance) = active.slot(intent.slot) else {
            continue;
        };
        // 实例参数还没 apply 完时 `TalentParts` 不成立：静默跳过，下一帧可重试。
        let Ok((parts, cooldown)) = instances.get(instance) else {
            continue;
        };
        if cooldown.0 > 0.0 {
            continue;
        }
        // 连击门槛（如「陨石」需要 CHAIN x3）：不满足时给一条明确提示，不消耗资源。
        if let Some(required) = parts.requires_chain() {
            let chain = combo.as_deref().map_or(0, |combo| combo.count);
            if chain < required {
                let name = display_talent(parts.name(), parts.id());
                log.push(
                    app_core::LogKind::Info,
                    format!("{name} needs CHAIN x{required} (now {chain})"),
                );
                continue;
            }
        }
        let range = parts.targeting_spec().range;
        let player_pos = footprint.origin;
        // 自施法（战吼/护盾）：目标是施法者自己，不做敌人选择。
        if parts.targeting_spec().mode == Targeting::SelfCast {
            requests.write(CastRequest {
                actor,
                talent: instance,
                target: Some(actor),
                target_pos: None,
            });
            continue;
        }
        let at = intent.at.filter(|pos| chebyshev(player_pos, *pos) <= range);

        // 优先锁定目标；失效/超距则回退到射程内最近的敌人。
        let mut best: Option<(Entity, TilePos)> = None;
        if let Some(selected) = selection.selected
            && let Ok((_, faction, selected_footprint, health)) = hostiles.get(selected)
            && hostile_alive(faction, &health)
            && chebyshev(player_pos, selected_footprint.origin) <= range
        {
            best = Some((selected, selected_footprint.origin));
        }
        if best.is_none() {
            let mut best_distance = u32::MAX;
            for (entity, faction, enemy_footprint, health) in &hostiles {
                if !hostile_alive(faction, &health) {
                    continue;
                }
                let distance = chebyshev(player_pos, enemy_footprint.origin);
                if distance <= range && distance < best_distance {
                    best_distance = distance;
                    best = Some((entity, enemy_footprint.origin));
                }
            }
        }

        if best.is_none() && at.is_none() {
            log.push(app_core::LogKind::Info, "No target in range");
            continue;
        }

        // 移动型技能（熔岩步）：朝落点/锁定敌人方向踏步，由 `apply_move_mode_step` 执行位移。
        if parts.targeting_spec().mode == Targeting::Move {
            let facing = facings.get(actor).copied().unwrap_or_default();
            let fallback = TilePos::new(
                player_pos.x + facing.dx.signum(),
                player_pos.y + facing.dy.signum(),
            );
            let at = at.or_else(|| best.map(|(_, pos)| pos)).unwrap_or(fallback);
            requests.write(CastRequest {
                actor,
                talent: instance,
                target: None,
                target_pos: Some(at),
            });
            continue;
        }

        let target = best.map(|(entity, _)| entity);
        let target_pos = at.or(best.map(|(_, pos)| pos));
        if target.is_some() {
            selection.selected = target;
        }
        requests.write(CastRequest {
            actor,
            talent: instance,
            target,
            target_pos,
        });
    }
}

// ---------------------------------------------------------------------------
// 暂停原因采集（用户 / 反制威胁）
// ---------------------------------------------------------------------------

/// 采集"用户暂停（Esc）"与"反制威胁窗口"两类理由，写进 [`PauseReasons`]。
///
/// **不直接碰 `Time<Virtual>`**：暂停的唯一执行点是 `flow::apply_pause`，
/// 这样三类暂停理由不会互相覆盖（调度与暂停规范 §4.3）。
#[expect(
    clippy::too_many_arguments,
    reason = "暂停原因要同时观察玩家/反应窗口/竞技场状态"
)]
pub(crate) fn collect_pause_reasons(
    mut reasons: ResMut<PauseReasons>,
    mut user_paused: ResMut<UserPaused>,
    mut toggles: MessageReader<TogglePause>,
    mut react_intents: MessageReader<PlayerReactIntent>,
    players: Query<Entity, With<Player>>,
    windows: Query<&ReactWindow>,
    resolved: Query<(), With<ReactResolved>>,
    arena: Res<ArenaState>,
    mut commands: Commands,
) {
    for _ in toggles.read() {
        reasons.user = !reasons.user;
    }
    // HUD 只读镜像：玩家手动暂停（区别于顿帧/决策暂停）。
    user_paused.0 = reasons.user;

    let Ok(actor) = players.single() else {
        reasons.threat = false;
        return;
    };

    // 本帧提交了反应选择：打标记，让 content 的 react_choice_system 能在解除暂停后消费。
    let chosen_now = react_intents.read().any(|intent| intent.actor == actor);
    if chosen_now {
        commands.entity(actor).insert(ReactResolved);
    }

    let has_window = windows.contains(actor);
    let is_resolved = chosen_now || resolved.contains(actor);
    if !has_window && resolved.contains(actor) {
        commands.entity(actor).remove::<ReactResolved>();
    }

    let finished = arena.cleared || arena.failed;
    if finished {
        reasons.user = false;
    }
    reasons.threat = !finished && has_window && !is_resolved;
}

// ---------------------------------------------------------------------------
// 观测：战斗日志 / 死亡
// ---------------------------------------------------------------------------

/// 把 content 的结算消息翻译成中文短句（HUD 日志面板）。
#[expect(
    clippy::too_many_arguments,
    reason = "战斗日志要同时读四类 content 消息"
)]
fn combat_log_system(
    mut applied: MessageReader<DamageApplied>,
    mut interrupted: MessageReader<CastInterrupted>,
    mut started: MessageReader<CastStarted>,
    mut counters: MessageReader<CounterEvent>,
    mut lethal: MessageReader<combat_rules::combat::lethal_save::LethalSaved>,
    names: Query<&Name>,
    factions: Query<&Faction>,
    talents: Query<TalentParts>,
    mut log: ResMut<CombatLog>,
) {
    // 内容数据保留中文；表现层在无 CJK 字体时统一显示 ASCII（见 `crate::display`）。
    let name_of = |entity: Entity| {
        names
            .get(entity)
            .map(|name| display_name(name.as_str()))
            .unwrap_or_else(|_| format!("entity{entity}"))
    };

    for event in applied.read() {
        let name = name_of(event.target);
        if !event.hit {
            log.push(app_core::LogKind::Info, format!("{name} dodged the attack"));
        } else if event.crit {
            log.push(
                app_core::LogKind::Crit,
                format!("CRIT! {name} takes {} damage", event.amount.to_int()),
            );
        } else if event.amount.to_int() > 0 {
            log.push(
                app_core::LogKind::Damage,
                format!("{name} takes {} damage", event.amount.to_int()),
            );
        }
    }
    for event in started.read() {
        // 只记录敌方施法（玩家自己的施法由 HUD 前摇条呈现，刷日志没意义）。
        let hostile = factions
            .get(event.actor)
            .is_ok_and(|faction| *faction == Faction::Hostile);
        if !hostile {
            continue;
        }
        let talent = talents
            .get(event.talent)
            .ok()
            .map(|parts| display_talent(parts.name(), parts.id()))
            .unwrap_or_else(|| "skill".to_string());
        log.push(
            app_core::LogKind::Info,
            format!("{} starts casting [{talent}]", name_of(event.actor)),
        );
    }
    for event in interrupted.read() {
        log.push(
            app_core::LogKind::Interrupt,
            format!("Interrupted: {} cast was stopped", name_of(event.actor)),
        );
    }
    for event in counters.read() {
        log.push(
            app_core::LogKind::Interrupt,
            counter_log_text(&name_of(event.actor), event.is_dodge()),
        );
    }
    for event in lethal.read() {
        log.push(
            app_core::LogKind::Kill,
            format!(
                "{} survives a lethal blow with {} HP",
                name_of(event.unit),
                event.remaining_hp.to_int()
            ),
        );
    }
}

/// 反应类消息的日志文案。
///
/// 用 `CounterEvent::is_dodge` 判别，生产代码不出现 `ReactKind`（xtask 分层规则）。
/// 闪避的机制是位移（`CounterEvent` 只是既有表现层反馈），文案写成「躲开」；
/// Reflect 仍沿用反制文案（表现层未单独区分）。
fn counter_log_text(name: &str, is_dodge: bool) -> String {
    if is_dodge {
        format!("{name} dodged")
    } else {
        format!("{name} counterattacked")
    }
}

/// 存活玩家及其生命值。
type AlivePlayerHealth<'w, 's> =
    Query<'w, 's, (Entity, PoolView<Health>), (With<Player>, Without<Dead>)>;

/// 玩家死亡：写 `failed`（敌人清理在 scene 的 `despawn_defeated_enemies`）。
fn handle_player_death(
    mut commands: Commands,
    players: AlivePlayerHealth,
    footprints: Query<&Footprint>,
    mut arena: ResMut<ArenaState>,
    mut log: ResMut<CombatLog>,
    mut defeated: MessageWriter<UnitDefeated>,
) {
    for (entity, health) in &players {
        if !health.is_empty() {
            continue;
        }
        arena.failed = true;
        commands.entity(entity).insert(Dead);
        log.push(
            app_core::LogKind::System,
            "You have fallen... M1 challenge failed",
        );
        if let Ok(footprint) = footprints.get(entity) {
            defeated.write(UnitDefeated {
                unit: entity,
                pos: footprint.origin,
                hostile: false,
                boss: false,
                elite: false,
                name: "PYROMANCER".to_string(),
                npc: "player_pyromancer".to_string(),
            });
        }
    }
}

/// 连击计数：敌人受击累积连击（真实时间窗口 2s），HUD 画 `CHAIN xN`。
///
/// 只做表现层激励，**不改伤害/节奏**；Miss 不计数也不断连（空挥不该惩罚）。
fn track_combo(
    real: Res<Time<Real>>,
    mut combo: ResMut<ComboState>,
    mut applied: MessageReader<DamageApplied>,
    hostiles: Query<&Faction>,
) {
    combo.tick(real.delta_secs());
    for event in applied.read() {
        if !event.hit || event.amount <= value::Milli::ZERO {
            continue;
        }
        // 只在打敌人时计数（打自己/无阵营不连击）。
        if hostiles
            .get(event.target)
            .is_ok_and(|faction| faction.is_hostile_to(Faction::Player))
        {
            combo.hit();
        }
    }
}

/// 饮用药水：消耗 1 瓶，回复 30 HP（不超过上限）。
fn drink_potion(
    mut requests: MessageReader<UsePotion>,
    challenge: Option<Res<crate::scene::ChallengeMods>>,
    mut potions: ResMut<Potions>,
    mut healths: ParamSet<(
        Query<PoolView<Health>, With<Player>>,
        Query<&mut Current<Health>, With<Player>>,
    )>,
    mut log: ResMut<CombatLog>,
) {
    let potions_banned = challenge.as_deref().is_some_and(|mods| mods.no_potions);
    for _ in requests.read() {
        if potions_banned {
            log.push(
                app_core::LogKind::Info,
                "POTION: banned by trial".to_string(),
            );
            continue;
        }
        if potions.0 == 0 {
            log.push(app_core::LogKind::Info, "POTION: none left".to_string());
            continue;
        }
        let max_hp = healths.p0().single().ok().map(|view| view.max());
        if let Ok(mut current) = healths.p1().single_mut() {
            let healed = match max_hp {
                Some(max_hp) => (current.current() + value::Milli::from_int(30)).min(max_hp),
                None => current.current() + value::Milli::from_int(30),
            };
            *current.mut_current() = healed;
        }
        potions.0 -= 1;
        log.push(
            app_core::LogKind::System,
            format!("POTION: +30 HP ({} left)", potions.0),
        );
    }
}
/// 击杀掉金币：普通 +3 / 精英 +8 / Boss +25（按 `UnitDefeated` 的显示名判断）。
fn grant_kill_gold(
    mut gold: ResMut<Gold>,
    mut meta: ResMut<MetaState>,
    mut stats: ResMut<BattleStats>,
    arena: Option<Res<ArenaState>>,
    challenge: Option<Res<crate::scene::ChallengeMods>>,
    mut defeated: MessageReader<UnitDefeated>,
) {
    for event in defeated.read() {
        if !event.hostile {
            continue;
        }
        let base = if event.boss {
            25
        } else if event.name.starts_with("Elite") {
            8
        } else {
            3
        };
        // 挑战词条「金币倍率」（如血契 +50%）× 无尽深度奖励（第 6 幕起每幕 +12%）。
        let challenge_mult = challenge
            .as_deref()
            .map_or(1.0, |mods| mods.gold_mult.max(0.0));
        let depth_mult = arena
            .as_deref()
            .map_or(1.0, |state| app_core::depth_reward_multiplier(state.act));
        // 诅咒等级：每级 +25% 击杀金币（与挑战/深度倍率相乘）。
        let curse_mult =
            app_core::curse_tier_gold_multiplier(app_core::curse_tier(stats.curses_equipped));
        let reward = (base as f32 * challenge_mult * depth_mult * curse_mult).round() as u32;
        gold.0 = gold.0.saturating_add(reward);
        meta.profile.kills = meta.profile.kills.saturating_add(1);
        meta.profile.gold_earned = meta.profile.gold_earned.saturating_add(reward);
        meta.dirty = true;
        stats.kills = stats.kills.saturating_add(1);
        stats.gold_earned = stats.gold_earned.saturating_add(reward);
    }
}
/// Boss 入场：新生成的 Boss 实体（`Added<Boss>`）发一次音效事件。
fn announce_boss_encounter(
    new_bosses: Query<(), (Added<app_core::Boss>, With<crate::scene::Enemy>)>,
    mut sfx: MessageWriter<BossEncountered>,
    mut fired: Local<bool>,
) {
    if !*fired && !new_bosses.is_empty() {
        *fired = true;
        sfx.write(BossEncountered);
    }
}

/// 玩家主动道具：`G` 火焰瓶（火地表 + 范围灼烧）/ `V` 束缚陷阱（踩中冻结）。
fn use_consumables_system(
    mut flasks: MessageReader<ThrowFireFlask>,
    mut traps: MessageReader<PlaceTrap>,
    mut consumables: ResMut<app_core::Consumables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
    players: Query<&Footprint, With<Player>>,
    enemies: Query<(Entity, &Footprint), With<crate::scene::Enemy>>,
    mut effects: MessageWriter<combat_rules::combat::systems::ApplyEffect>,
    mut sfx: MessageWriter<ConsumableSfx>,
    mut stats: ResMut<BattleStats>,
    mut log: ResMut<CombatLog>,
) {
    let Ok(player_footprint) = players.single() else {
        return;
    };
    let player_pos = player_footprint.origin;
    for request in flasks.read() {
        if consumables.fire_flasks == 0 {
            log.push(app_core::LogKind::Info, "FLASK: none left".to_string());
            continue;
        }
        consumables.fire_flasks -= 1;
        let at = request.at.unwrap_or(player_pos);
        let surface: Handle<content_data::loaders::surface_loader::SurfaceAsset> =
            asset_server.load(content_asset::surface_path("fire"));
        commands.spawn((
            combat_rules::combat::surface::Surface {
                asset: surface,
                pos: at,
            },
            combat_rules::combat::surface::SurfaceHazardTimer { remaining: 0.6 },
        ));
        // 范围灼烧：半径 2 内的敌人各挂 2 层 burning。
        let burning: Handle<content_data::loaders::effect_loader::EffectAsset> =
            asset_server.load(content_asset::effect_path("burning"));
        let mut hit = 0u32;
        for (entity, footprint) in &enemies {
            if chebyshev(footprint.origin, at) <= 2 {
                effects.write(combat_rules::combat::systems::ApplyEffect {
                    target: entity,
                    effect: burning.clone(),
                    stacks: 2,
                    power: value::Milli::from_int(500),
                    kind: content_data::loaders::damage_loader::PowerKind::Spell,
                });
                hit += 1;
            }
        }
        sfx.write(ConsumableSfx::FireFlask);
        stats.consumables_used = stats.consumables_used.saturating_add(1);
        log.push(
            app_core::LogKind::System,
            format!(
                "FLASK: fire at ({}, {}) (+{hit} burning, {} left)",
                at.x, at.y, consumables.fire_flasks
            ),
        );
    }
    for request in traps.read() {
        if consumables.traps == 0 {
            log.push(app_core::LogKind::Info, "TRAP: none left".to_string());
            continue;
        }
        consumables.traps -= 1;
        let at = request.at.unwrap_or(player_pos);
        commands.spawn(Trap { pos: at });
        sfx.write(ConsumableSfx::TrapPlaced);
        stats.consumables_used = stats.consumables_used.saturating_add(1);
        log.push(
            app_core::LogKind::System,
            format!(
                "TRAP: placed at ({}, {}) ({} left)",
                at.x, at.y, consumables.traps
            ),
        );
    }
}

/// 陷阱触发：敌人进入 1 格内 → 冻结 + 消耗陷阱。
fn trigger_traps_system(
    mut commands: Commands,
    traps: Query<(Entity, &Trap)>,
    enemies: Query<(Entity, &Footprint), With<crate::scene::Enemy>>,
    asset_server: Res<AssetServer>,
    mut effects: MessageWriter<combat_rules::combat::systems::ApplyEffect>,
    mut sfx: MessageWriter<ConsumableSfx>,
    mut log: ResMut<CombatLog>,
) {
    for (entity, trap) in &traps {
        let caught: Vec<Entity> = enemies
            .iter()
            .filter(|(_, footprint)| chebyshev(footprint.origin, trap.pos) <= 1)
            .map(|(enemy, _)| enemy)
            .collect();
        if caught.is_empty() {
            continue;
        }
        let frozen: Handle<content_data::loaders::effect_loader::EffectAsset> =
            asset_server.load(content_asset::effect_path("frozen"));
        for enemy in &caught {
            effects.write(combat_rules::combat::systems::ApplyEffect {
                target: *enemy,
                effect: frozen.clone(),
                stacks: 1,
                power: value::Milli::from_int(500),
                kind: content_data::loaders::damage_loader::PowerKind::Spell,
            });
        }
        commands.entity(entity).try_despawn();
        sfx.write(ConsumableSfx::TrapTriggered);
        log.push(
            app_core::LogKind::System,
            format!(
                "TRAP: triggered at ({}, {}) (+{} frozen)",
                trap.pos.x,
                trap.pos.y,
                caught.len()
            ),
        );
    }
}
/// 玩家护甲板破碎统计（成就 `shield_breaker` 用）：只数玩家身上的板子。
fn track_shield_breaks(
    mut broken: MessageReader<combat_rules::combat::plates::PlateBroken>,
    players: Query<(), With<Player>>,
    mut stats: ResMut<BattleStats>,
) {
    for event in broken.read() {
        if players.contains(event.unit) {
            stats.shields_broken = stats.shields_broken.saturating_add(1);
        }
    }
}

/// 本局战斗统计（结算面板用）：伤害/暴击/施法/连击/九命/完美时机。
fn track_battle_stats(
    mut stats: ResMut<BattleStats>,
    combo: Res<ComboState>,
    mut applied: MessageReader<DamageApplied>,
    mut started: MessageReader<CastStarted>,
    mut saved: MessageReader<combat_rules::combat::lethal_save::LethalSaved>,
    mut perfect: MessageReader<PerfectTiming>,
    hostiles: Query<&Faction>,
    names: Query<&Name>,
    players: Query<Entity, With<Player>>,
) {
    stats.nine_lives = stats.nine_lives.saturating_add(saved.read().count() as u32);
    stats.perfects = stats.perfects.saturating_add(perfect.read().count() as u32);
    stats.best_chain = combo.best.max(stats.best_chain);
    for event in applied.read() {
        if !event.hit || event.amount <= value::Milli::ZERO {
            continue;
        }
        if hostiles
            .get(event.target)
            .is_ok_and(|faction| faction.is_hostile_to(Faction::Player))
        {
            let amount = event.amount.to_int().max(0) as u32;
            stats.damage_to_enemies = stats.damage_to_enemies.saturating_add(amount);
            stats.max_hit = stats.max_hit.max(amount);
            if event.crit {
                stats.crits = stats.crits.saturating_add(1);
            }
        }
        // 玩家承伤 + 最后一击来源（结算面板的"被谁打死"）。
        if hostiles
            .get(event.target)
            .is_ok_and(|faction| *faction == Faction::Player)
        {
            let amount = event.amount.to_int().max(0) as u32;
            stats.damage_taken = stats.damage_taken.saturating_add(amount);
            stats.death_blow = event.source.and_then(|source| {
                names
                    .get(source)
                    .ok()
                    .map(|name| display_name(name.as_str()))
            });
        }
    }

    if let Ok(player) = players.single() {
        stats.casts = stats
            .casts
            .saturating_add(started.read().filter(|event| event.actor == player).count() as u32);
    }
}

#[cfg(test)]
mod battle_stats_tests {
    use super::track_battle_stats;
    use app_core::{BattleStats, ComboState, Player};
    use bevy::prelude::*;
    use combat_rules::combat::systems::DamageApplied;
    use combat_rules::components::Faction;
    use value::Milli;

    #[test]
    fn tracks_max_hit_against_enemies() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.add_message::<DamageApplied>();
        app.add_message::<combat_rules::combat::cast::CastStarted>();
        app.add_message::<combat_rules::combat::lethal_save::LethalSaved>();
        app.add_message::<app_core::PerfectTiming>();
        app.init_resource::<BattleStats>();
        app.init_resource::<ComboState>();
        // 玩家 + 一个敌对目标。
        app.world_mut().spawn((Name::new("PYROMANCER"), Player));
        let enemy = app
            .world_mut()
            .spawn((Name::new("WOLF"), Faction::Hostile))
            .id();
        app.add_systems(Update, track_battle_stats);
        app.update();
        for amount in [12, 40, 8] {
            app.world_mut().write_message(DamageApplied {
                source: None,
                target: enemy,
                damage_type: None,
                amount: Milli::from_int(amount),
                hit: true,
                crit: false,
                direct: true,
            });
            app.update();
        }
        let stats = app.world().resource::<BattleStats>();
        assert_eq!(stats.damage_to_enemies, 60);
        assert_eq!(stats.max_hit, 40, "max_hit 应取最大单次伤害");
    }
}

#[cfg(test)]
mod move_mode_tests {
    use super::move_step_path;
    use spatial::TilePos;

    #[test]
    fn move_step_path_respects_blockers_and_range() {
        let from = TilePos::new(0, 0);
        let to = TilePos::new(5, 0);
        let open = move_step_path(from, to, 2, |_| false);
        assert_eq!(open, vec![TilePos::new(1, 0), TilePos::new(2, 0)]);
        // 第一格被挡：原地不动。
        let blocked = move_step_path(from, to, 2, |pos| pos == TilePos::new(1, 0));
        assert!(blocked.is_empty());
        // 第二格被挡：只走一格。
        let half = move_step_path(from, to, 2, |pos| pos == TilePos::new(2, 0));
        assert_eq!(half, vec![TilePos::new(1, 0)]);
        // 与目标同格：无位移。
        assert!(move_step_path(from, from, 2, |_| false).is_empty());
    }
}
#[cfg(test)]
mod shield_stat_tests {
    use super::*;
    use combat_rules::combat::plates::{PlateBroken, PlateSide};
    use combat_rules::components::CombatStats;

    #[test]
    fn shield_breaks_count_only_player_plates() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.add_message::<PlateBroken>()
            .init_resource::<BattleStats>();

        let player = app
            .world_mut()
            .spawn((
                Player,
                CombatStats::default(),
                combat_rules::combat::plates::ArmorPlates::new(vec![
                    combat_rules::combat::plates::Plate::with_gold("盾", 10, None, 1, 0)
                        .with_side(PlateSide::Front),
                ]),
            ))
            .id();
        let enemy = app
            .world_mut()
            .spawn((crate::scene::Enemy, CombatStats::default()))
            .id();

        app.add_systems(Update, track_shield_breaks);
        app.update();
        app.world_mut().write_message(PlateBroken {
            unit: player,
            name: "盾".to_string(),
        });
        app.world_mut().write_message(PlateBroken {
            unit: enemy,
            name: "甲壳".to_string(),
        });
        app.update();
        assert_eq!(
            app.world().resource::<BattleStats>().shields_broken,
            1,
            "只统计玩家护甲板"
        );
    }
}

#[cfg(test)]
mod counter_log_tests {
    use super::counter_log_text;
    use bevy::prelude::Entity;
    use combat_rules::combat::react::{CounterEvent, ReactKind};

    /// 用真实消息的判别方法取 `is_dodge`，避免测试复制被测逻辑。
    fn is_dodge(kind: ReactKind) -> bool {
        CounterEvent {
            actor: Entity::PLACEHOLDER,
            target: Entity::PLACEHOLDER,
            kind,
        }
        .is_dodge()
    }

    #[test]
    fn dodge_logs_dodged() {
        assert_eq!(
            counter_log_text("WOLF", is_dodge(ReactKind::Dodge)),
            "WOLF dodged",
            "闪避是位移，不能显示成 counterattacked"
        );
    }

    #[test]
    fn counter_and_reflect_keep_counterattacked() {
        assert_eq!(
            counter_log_text("WOLF", is_dodge(ReactKind::Counter)),
            "WOLF counterattacked",
            "反制文案不变"
        );
        assert_eq!(
            counter_log_text("WOLF", is_dodge(ReactKind::Reflect)),
            "WOLF counterattacked",
            "反射文案本次不扩范围"
        );
    }
}
