//! 玩法编排：移动/碰撞、施法桥接、反应窗口暂停、死亡与战斗日志。
//!
//! 分工（M1 可玩切片 §6）：
//! - **权威状态全在 content**：位置 `Footprint`、生命 `Health`、施法 `CastState`、天赋实例 `TalentList`。
//!   本文件只把 app 本地意图翻译成 content 消息，并在 content 结算后做观测（日志/胜负/暂停）。
//! - 移动是**唯一入口**：玩家输入与 AI 都写 [`MoveRequest`]，由 [`apply_moves`] 统一校验
//!   （体素 solid / 已占用格 / 场景边界 / 朝向）。
//! - 反应暂停用 `Time<Virtual>::pause()` 冻结整个固定步长世界；空格提交 `ReactChoice` 后
//!   先解除暂停，让 content 的 `react_choice_system` 有机会消费它（否则会死锁在暂停里）。

use std::collections::HashSet;

use bevy::prelude::*;
use bevy::time::Virtual;
use combat::Health;
use content::combat::cast::{CastInterrupted, CastRequest, CastStarted};
use content::combat::react::{CounterEvent, ReactWindow};
use content::combat::systems::{ContentSet, DamageApplied};
use content::combat::talent_instance::{CooldownRemaining, TalentList};
use content::components::{Facing, Faction};
use content::loaders::talent_loader::TalentParts;
use resource::{PoolView, PoolViewItem};
use spatial::{Footprint, TilePos, chebyshev};
use voxel::query::VoxelWorld;

use app_core::display::{display_name, display_talent};
use app_core::{ArenaState, CombatLog, Player};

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

/// 玩家按键/鼠标产生的施法意图（`slot` = `TalentList` 顺序下标）。
#[derive(Message, Debug, Clone, Copy)]
pub struct PlayerCastIntent {
    pub slot: usize,
    /// 鼠标光标格（地面目标技能用；`None` = 用目标实体位置）。
    pub at: Option<TilePos>,
}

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

// ---------------------------------------------------------------------------
// 资源 / 组件
// ---------------------------------------------------------------------------

/// 当前锁定的目标（施法与 HUD 共用；实体失效时使用方自行回退）。
#[derive(Resource, Debug, Default)]
pub struct Selection {
    pub selected: Option<Entity>,
}

/// 暂停状态：手动暂停（Esc）与反应窗口暂停分离，互不覆盖。
#[derive(Resource, Debug, Default)]
pub struct PauseState {
    pub manual: bool,
}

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
            .init_resource::<PauseState>()
            .add_message::<MoveRequest>()
            .add_message::<PlayerCastIntent>()
            .add_message::<PlayerReactIntent>()
            .add_message::<SelectNearest>()
            .add_message::<TogglePause>()
            .configure_sets(Update, (AppSet::Input, AppSet::Pause).chain())
            .configure_sets(
                FixedUpdate,
                (AppSet::Decide, AppSet::Move)
                    .chain()
                    .before(ContentSet::CastStart),
            )
            .configure_sets(FixedUpdate, AppSet::Observe.after(ContentSet::Cooldown))
            .add_systems(Update, pause_control_system.in_set(AppSet::Pause))
            .add_systems(
                FixedUpdate,
                (
                    select_nearest_system,
                    (apply_moves, player_cast_intent_system).chain(),
                )
                    .chain()
                    .in_set(AppSet::Move),
            )
            .add_systems(
                FixedUpdate,
                (combat_log_system, handle_player_death).in_set(AppSet::Observe),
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

/// 统一移动入口：校验边界 / 体素 solid / 单位占用，更新 `Footprint` 与 `Facing`。
fn apply_moves(
    mut requests: MessageReader<MoveRequest>,
    mut movers: Query<(Entity, &mut Footprint, Option<&mut Facing>)>,
    world: Option<Res<VoxelWorld>>,
    bounds: Option<Res<ArenaBounds>>,
) {
    if requests.is_empty() {
        return;
    }

    // 先收集全部占用格（同一帧多单位移动时按顺序重新占位）。
    let mut occupied: HashSet<TilePos> = HashSet::new();
    for (_, footprint, _) in &movers {
        occupied.insert(footprint.origin);
    }

    for request in requests.read() {
        let Ok((_, mut footprint, facing)) = movers.get_mut(request.actor) else {
            continue;
        };
        let (mut dx, mut dy) = (request.dir.x.clamp(-1, 1), request.dir.y.clamp(-1, 1));
        // 一格一步：对角线收敛到主轴，避免一次移动两格。
        if dx != 0 && dy != 0 {
            if dx.abs() >= dy.abs() {
                dy = 0;
            } else {
                dx = 0;
            }
        }
        let from = footprint.origin;
        let target = from.offset(dx, dy);
        if target == from {
            continue;
        }
        if bounds
            .as_deref()
            .is_some_and(|bounds| !bounds.contains(target))
        {
            continue;
        }
        if let Some(world) = world.as_deref() {
            // 体素领域统一回答"这一格能不能走"（solid 与 liquid 都不可走）。
            if !world.is_walkable(target) {
                continue;
            }
        }
        if occupied.contains(&target) {
            continue;
        }

        occupied.remove(&from);
        occupied.insert(target);
        footprint.origin = target;
        if let Some(mut facing) = facing {
            *facing = Facing::towards(from, target);
        }
    }
}

// ---------------------------------------------------------------------------
// 目标选择 / 玩家施法桥接
// ---------------------------------------------------------------------------

/// 敌人是否敌对且活着。
fn hostile_alive(faction: &Faction, health: &PoolViewItem<'_, '_, Health>) -> bool {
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

/// 玩家施法意图 → `CastRequest`（资源/冷却仍由 content 的 `cast_start_system` 最终校验）。
fn player_cast_intent_system(
    mut intents: MessageReader<PlayerCastIntent>,
    mut requests: MessageWriter<CastRequest>,
    mut selection: ResMut<Selection>,
    players: Query<(Entity, &TalentList, &Footprint), With<Player>>,
    hostiles: Query<(Entity, &Faction, &Footprint, PoolView<Health>)>,
    instances: Query<(TalentParts, &CooldownRemaining)>,
    mut log: ResMut<CombatLog>,
) {
    for intent in intents.read() {
        let Ok((actor, list, footprint)) = players.single() else {
            continue;
        };
        let Some(&instance) = list.collection().get(intent.slot) else {
            continue;
        };
        // 实例参数还没 apply 完时 `TalentParts` 不成立：静默跳过，下一帧可重试。
        let Ok((parts, cooldown)) = instances.get(instance) else {
            continue;
        };
        if cooldown.0 > 0.0 {
            continue;
        }
        let range = parts.targeting_spec().range;
        let player_pos = footprint.origin;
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
            log.push("No target in range");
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
// 反应窗口暂停
// ---------------------------------------------------------------------------

/// 反应窗口出现 → 暂停整个固定步长世界；提交选择 → 先解除暂停再让 content 消费。
#[expect(
    clippy::too_many_arguments,
    reason = "暂停控制要同时观察玩家/反应窗口/竞技场状态"
)]
fn pause_control_system(
    mut time: ResMut<Time<Virtual>>,
    mut pause: ResMut<PauseState>,
    mut toggles: MessageReader<TogglePause>,
    mut react_intents: MessageReader<PlayerReactIntent>,
    players: Query<Entity, With<Player>>,
    windows: Query<&ReactWindow>,
    resolved: Query<(), With<ReactResolved>>,
    arena: Res<ArenaState>,
    mut commands: Commands,
) {
    for _ in toggles.read() {
        pause.manual = !pause.manual;
    }

    let Ok(actor) = players.single() else {
        if time.is_paused() {
            time.unpause();
        }
        return;
    };

    // 本帧提交了反应选择：打标记并解除暂停，让 content 的 react_choice_system 能跑。
    let chosen_now = {
        let mut chosen = false;
        for intent in react_intents.read() {
            if intent.actor == actor {
                chosen = true;
            }
        }
        chosen
    };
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
        pause.manual = false;
    }
    let desired = !finished && (pause.manual || (has_window && !is_resolved));
    if desired && !time.is_paused() {
        time.pause();
    } else if !desired && time.is_paused() {
        time.unpause();
    }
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
            log.push(format!("{name} dodged the attack"));
        } else if event.crit {
            log.push(format!(
                "CRIT! {name} takes {} damage",
                event.amount.to_int()
            ));
        } else if event.amount.to_int() > 0 {
            log.push(format!("{name} takes {} damage", event.amount.to_int()));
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
        log.push(format!(
            "{} starts casting [{talent}]",
            name_of(event.actor)
        ));
    }
    for event in interrupted.read() {
        log.push(format!(
            "Interrupted: {} cast was stopped",
            name_of(event.actor)
        ));
    }
    for event in counters.read() {
        log.push(format!("{} counterattacked", name_of(event.actor)));
    }
}

/// 存活玩家及其生命值。
type AlivePlayerHealth<'w, 's> =
    Query<'w, 's, (Entity, PoolView<Health>), (With<Player>, Without<Dead>)>;

/// 玩家死亡：写 `failed`（敌人清理在 scene 的 `despawn_defeated_enemies`）。
fn handle_player_death(
    mut commands: Commands,
    players: AlivePlayerHealth,
    mut arena: ResMut<ArenaState>,
    mut log: ResMut<CombatLog>,
) {
    for (entity, health) in &players {
        if !health.is_empty() {
            continue;
        }
        arena.failed = true;
        commands.entity(entity).insert(Dead);
        log.push("You have fallen... M1 challenge failed");
    }
}
