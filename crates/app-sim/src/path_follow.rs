//! 路径执行器：`MoveToRequest` → 4 邻路径 → 每 `PATH_STEP_SECS` 复用 `MoveRequest` 走一格。
//!
//! 负责什么：把"点到一个格子"翻译成逐格移动请求，并发现"这一格没走成"（被挡）。
//! 不负责：鼠标/点击路由、路径预览、行动槽公式，也**不直接改 `Footprint`**——
//! 边界 / 体素 / 占用的校验与位移全交给 [`crate::move_action::spawn_move_actions`]，
//! 这里只按路径发方向。
//!
//! ```text
//! MoveToRequest → accept_move_to_requests：BFS → PathFollow
//!   → advance_path_follow：核对上一格是否走到 → 到点下一格写 MoveRequest
//!     → spawn_move_actions：校验 + 位移 + 行动 action
//! ```
//!
//! 节奏：`PATH_STEP_SECS`（0.15s）必须小于 `MOVE_ACTION_SECS`（0.25s），
//! 否则两步之间移动 action 会到期回收，决策槽闪回暂停（UI-04 §3.3）。

use core::time::Duration;

use bevy::prelude::*;
use combat::time::DecisionSlot;
use spatial::path::find_path_4;
use spatial::{Footprint, TilePos};
use voxel::query::VoxelWorld;

use crate::gameplay::{
    AppSet, ArenaBounds, CancelPath, Dead, MoveRequest, MoveToRequest, direction_toward,
};
use crate::move_action::{MOVE_ACTION_SECS, spawn_move_actions};
use app_core::{ArenaState, CombatLog, LogKind};

/// 路径每走一格的间隔（秒）。
///
/// 取 0.15 是为了让下一格落在移动 action（`MOVE_ACTION_SECS = 0.25`）到期之前，
/// 连续移动复用同一条 action，`DecisionSlot` 不会在两步之间清空（UI-04 §3.3）。
pub const PATH_STEP_SECS: f32 = 0.15;

// 编译期护栏：步间隔必须短于移动 action 的占用时间，否则两步之间 action 会到期回收。
const _: () = assert!(
    PATH_STEP_SECS < MOVE_ACTION_SECS,
    "PATH_STEP_SECS 必须小于 MOVE_ACTION_SECS"
);

/// 一次寻路最多几步（与路径预览上限一致，防止意外输入卡帧）。
const MAX_PATH_STEPS: u32 = 64;

/// 单位正在跟随的 4 邻路径（不含起点）。
#[derive(Component, Debug, Clone)]
pub struct PathFollow {
    /// 4 邻路径；最后一格是目标，`path[next..]` 是还没走的格子。
    pub path: Vec<TilePos>,
    /// 下一格在 `path` 里的下标（已确认走到的格数为 `next`）。
    pub next: usize,
    /// 下次允许发下一格的逻辑时刻（`Time<Fixed>` 绝对时刻，避免累加误差）。
    pub next_step_at: Duration,
    /// 已发出、还没确认到位的格子；用来发现 `spawn_move_actions` 的静默拒绝。
    expected: Option<TilePos>,
    /// 被挡后是否已经重算过路径；确认走到一格后复位，保证每次被挡最多重算一次。
    retried: bool,
}

impl PathFollow {
    /// 从一条 4 邻路径开始跟随（`next = 0`，当前时刻即可发第一格）。
    pub fn new(path: Vec<TilePos>, now: Duration) -> Self {
        Self {
            path,
            next: 0,
            next_step_at: now,
            expected: None,
            retried: false,
        }
    }

    /// 相对当前站位还没走到的剩余格，供渲染层画"随走随减"的白点。
    ///
    /// 位移在 `spawn_move_actions` 里同帧结算，`next` 要到下一逻辑帧才确认，
    /// 所以这里额外跳过"已经站上去但 `next` 还没跟上"的那一格，避免白点压在脚下。
    pub fn remaining_from(&self, origin: TilePos) -> &[TilePos] {
        let mut start = self.next.min(self.path.len());
        if self.path.get(start) == Some(&origin) {
            start += 1;
        }
        &self.path[start..]
    }
}

/// 路径执行器插件。
///
/// 系统顺序是硬要求：`accept → advance → spawn_move_actions`，且都在 `AppSet::Move`。
pub struct PathFollowPlugin;

impl Plugin for PathFollowPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            (accept_move_to_requests, advance_path_follow)
                .chain()
                .before(spawn_move_actions)
                .in_set(AppSet::Move),
        );
    }
}

/// 接受路径请求：寻路成功后挂 [`PathFollow`]（覆盖旧路径），失败写一条日志。
///
/// 行动门槛：单位存活，且决策槽为空或已有路径（允许覆盖）。槽里装"本帧有意图"的
/// 占位（玩家自己）时同样算可接受——否则同帧提交的 `MoveToRequest` 会被自己的
/// 占位槽挡掉，路径永远起不来。
fn accept_move_to_requests(
    time: Res<Time<Fixed>>,
    mut requests: MessageReader<MoveToRequest>,
    actors: Query<
        (
            Entity,
            &Footprint,
            Option<&DecisionSlot>,
            Option<&PathFollow>,
        ),
        Without<Dead>,
    >,
    units: Query<(Entity, &Footprint)>,
    world: Option<Res<VoxelWorld>>,
    bounds: Option<Res<ArenaBounds>>,
    mut commands: Commands,
    mut log: ResMut<CombatLog>,
) {
    if requests.is_empty() {
        return;
    }
    // 占用格子只扫一次：本系统不移动任何单位，且排在所有移动系统之前。
    let occupied: Vec<(Entity, TilePos)> = units
        .iter()
        .map(|(entity, footprint)| (entity, footprint.origin))
        .collect();
    let now = time.elapsed();

    for request in requests.read() {
        let Ok((actor, footprint, slot, following)) = actors.get(request.actor) else {
            continue;
        };
        if following.is_none() && !decision_point_open(slot, actor) {
            continue;
        }
        let start = footprint.origin;
        let can_enter =
            |pos: TilePos| tile_open(actor, pos, bounds.as_deref(), world.as_deref(), &occupied);
        match find_path_4(start, request.target, MAX_PATH_STEPS, can_enter) {
            Some(path) if !path.is_empty() => {
                commands.entity(actor).insert(PathFollow::new(path, now));
            }
            // 起点 = 目标：已经在目的地，不需要跟随。
            Some(_) => {}
            None => log.push(
                LogKind::Info,
                format!("No path to ({}, {})", request.target.x, request.target.y),
            ),
        }
    }
}

/// 沿 [`PathFollow`] 逐格推进：核对上一格 → 到点发下一格 `MoveRequest`。
///
/// 收到 [`CancelPath`]（手动 WASD / 进入瞄准）的单位先被移除路径，本帧不再发步。
/// 被挡（上一格没走到）时重算一次路径；重算也失败 → 移除组件并写 `PATH BLOCKED`。
/// 死亡 / 本局结束直接放弃路径，不再发移动请求。
fn advance_path_follow(
    time: Res<Time<Fixed>>,
    mut commands: Commands,
    arena: Option<Res<ArenaState>>,
    mut cancels: MessageReader<CancelPath>,
    mut followers: Query<(Entity, &mut PathFollow, &Footprint, Option<&Dead>)>,
    units: Query<(Entity, &Footprint)>,
    world: Option<Res<VoxelWorld>>,
    bounds: Option<Res<ArenaBounds>>,
    mut requests: MessageWriter<MoveRequest>,
    mut log: ResMut<CombatLog>,
) {
    // 无条件读掉取消消息，避免旧消息在 2 帧生命周期内误伤后来开始的路径。
    let cancelled: Vec<Entity> = cancels.read().map(|cancel| cancel.actor).collect();
    if followers.is_empty() {
        return;
    }
    let now = time.elapsed();
    let step_interval = Duration::from_secs_f32(PATH_STEP_SECS);
    let finished = arena
        .as_deref()
        .is_some_and(|arena| arena.cleared || arena.failed);
    let occupied: Vec<(Entity, TilePos)> = units
        .iter()
        .map(|(entity, footprint)| (entity, footprint.origin))
        .collect();

    for (actor, mut follow, footprint, dead) in &mut followers {
        if cancelled.contains(&actor) {
            commands.entity(actor).remove::<PathFollow>();
            continue;
        }
        if dead.is_some() || finished {
            commands.entity(actor).remove::<PathFollow>();
            continue;
        }
        if follow.next >= follow.path.len() {
            commands.entity(actor).remove::<PathFollow>();
            continue;
        }
        let origin = footprint.origin;

        // 核对在途格：到了就推进；没到说明 `spawn_move_actions` 拒绝了这一格。
        if let Some(expected) = follow.expected.take() {
            if origin == expected {
                follow.next += 1;
                follow.retried = false;
            } else {
                if follow.retried {
                    log.push(
                        LogKind::Info,
                        format!("PATH BLOCKED at ({}, {})", origin.x, origin.y),
                    );
                    commands.entity(actor).remove::<PathFollow>();
                    continue;
                }
                let goal = follow.path[follow.path.len() - 1];
                let can_enter = |pos: TilePos| {
                    tile_open(actor, pos, bounds.as_deref(), world.as_deref(), &occupied)
                };
                match find_path_4(origin, goal, MAX_PATH_STEPS, can_enter) {
                    Some(path) if !path.is_empty() => {
                        follow.path = path;
                        follow.next = 0;
                        follow.retried = true;
                    }
                    // 重算发现已经在终点（被别的位移带过去了）。
                    Some(_) => {
                        commands.entity(actor).remove::<PathFollow>();
                        continue;
                    }
                    None => {
                        log.push(
                            LogKind::Info,
                            format!("PATH BLOCKED at ({}, {})", origin.x, origin.y),
                        );
                        commands.entity(actor).remove::<PathFollow>();
                        continue;
                    }
                }
            }
        }

        if follow.next >= follow.path.len() {
            commands.entity(actor).remove::<PathFollow>();
            continue;
        }
        // 步间隔没到：等。逻辑时间在暂停时自然冻结，路径不会偷偷走。
        if now < follow.next_step_at {
            continue;
        }

        let target = follow.path[follow.next];
        requests.write(MoveRequest {
            actor,
            dir: direction_toward(origin, target),
        });
        follow.expected = Some(target);
        follow.next_step_at = now + step_interval;
    }
}

/// 决策槽是否允许起新路径。
///
/// 槽里装的是玩家自己时只是"本帧有意图 / 时间在推进"的占位（见 `decision` 模块），
/// 不是执行中的 action；真正执行中的 action 是另一个 action 实体。
fn decision_point_open(slot: Option<&DecisionSlot>, actor: Entity) -> bool {
    slot.is_none_or(|slot| slot.action().is_none_or(|action| action == actor))
}

/// 某格能否作为路径的一格：边界内、体素可走、且没被 `actor` 以外的单位占住。
///
/// 与 `spawn_move_actions` 的校验保持同一套规则；最终是否真的能走仍由它决定。
fn tile_open(
    actor: Entity,
    pos: TilePos,
    bounds: Option<&ArenaBounds>,
    world: Option<&VoxelWorld>,
    occupied: &[(Entity, TilePos)],
) -> bool {
    bounds.is_none_or(|bounds| bounds.contains(pos))
        && world.is_none_or(|world| world.is_walkable(pos))
        && !occupied
            .iter()
            .any(|(entity, origin)| *entity != actor && *origin == pos)
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use bevy::time::TimeUpdateStrategy;
    use combat_rules::skill::{ProcessFinished, ProcessStarted};
    use spatial::{Footprint, TilePos};
    use std::time::Duration;

    use super::{PathFollow, PathFollowPlugin, accept_move_to_requests, advance_path_follow};
    use crate::gameplay::{CancelPath, MoveRequest, MoveToRequest};
    use crate::move_action::{expire_move_actions, spawn_move_actions};
    use app_core::CombatLog;

    fn p(x: i32, y: i32) -> TilePos {
        TilePos::new(x, y)
    }

    /// 60Hz 的无头 App：每个 `app.update()` 推进一个固定步（1/60s）。
    fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.insert_resource(Time::<Fixed>::from_hz(60.0));
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
            1.0 / 60.0,
        )));
        app.add_message::<MoveRequest>();
        app.add_message::<MoveToRequest>();
        app.add_message::<CancelPath>();
        app.add_message::<ProcessStarted>();
        app.add_message::<ProcessFinished>();
        app.init_resource::<CombatLog>();
        // 与插件相同的顺序：接受 → 推进 → 校验/位移 → 回收 action。
        app.add_systems(
            FixedUpdate,
            (
                accept_move_to_requests,
                advance_path_follow,
                spawn_move_actions,
                expire_move_actions,
            )
                .chain(),
        );
        app
    }

    fn spawn_actor(app: &mut App, (x, y): (i32, i32)) -> Entity {
        app.world_mut().spawn(Footprint::single(p(x, y))).id()
    }

    fn origin_of(app: &App, actor: Entity) -> TilePos {
        app.world()
            .get::<Footprint>(actor)
            .map(|footprint| footprint.origin)
            .expect("单位应始终带 Footprint")
    }

    fn log_texts(app: &App) -> Vec<String> {
        app.world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.clone())
            .collect()
    }

    fn log_contains(app: &App, needle: &str) -> bool {
        app.world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .any(|line| line.text.contains(needle))
    }

    /// 推进到"到达 `goal` 且 PathFollow 已移除"，返回最终位置。
    fn run_until_arrived(app: &mut App, actor: Entity, goal: TilePos) -> TilePos {
        for _ in 0..240 {
            app.update();
            let origin = origin_of(app, actor);
            if origin == goal && app.world().get::<PathFollow>(actor).is_none() {
                return origin;
            }
        }
        let origin = origin_of(app, actor);
        let following = app.world().get::<PathFollow>(actor).is_some();
        panic!("240 步后仍未到达 {goal:?}：实际 {origin:?}，PathFollow 仍在 = {following}");
    }

    #[test]
    fn walks_straight_path_to_goal_and_clears_component() {
        let mut app = test_app();
        let actor = spawn_actor(&mut app, (0, 0));
        app.update();
        app.world_mut().write_message(MoveToRequest {
            actor,
            target: p(2, 0),
        });
        app.update();
        let path = app
            .world()
            .get::<PathFollow>(actor)
            .map(|follow| follow.path.clone())
            .expect("应插入 PathFollow");
        assert_eq!(
            path,
            vec![p(1, 0), p(2, 0)],
            "(0,0) → (2,0) 的 4 邻路径应为直线，实际 {path:?}"
        );

        let origin = run_until_arrived(&mut app, actor, p(2, 0));
        assert_eq!(origin, p(2, 0), "应沿路径走到目标");
        assert!(
            app.world().get::<PathFollow>(actor).is_none(),
            "到达后 PathFollow 必须被移除"
        );
    }

    #[test]
    fn occupied_goal_is_rejected_with_log() {
        let mut app = test_app();
        let actor = spawn_actor(&mut app, (0, 0));
        let _blocker = spawn_actor(&mut app, (2, 0));
        app.update();
        app.world_mut().write_message(MoveToRequest {
            actor,
            target: p(2, 0),
        });
        app.update();

        assert!(
            app.world().get::<PathFollow>(actor).is_none(),
            "目标格被其他单位占用时不应插入 PathFollow"
        );
        assert_eq!(origin_of(&app, actor), p(0, 0), "请求被拒时不应移动");
        assert!(
            log_contains(&app, "No path"),
            "应写一条 No path 日志，实际 {:?}",
            log_texts(&app)
        );
    }

    #[test]
    fn new_request_replaces_followed_path() {
        let mut app = test_app();
        let actor = spawn_actor(&mut app, (0, 0));
        app.update();
        app.world_mut().write_message(MoveToRequest {
            actor,
            target: p(4, 0),
        });
        app.update();
        let before = app
            .world()
            .get::<PathFollow>(actor)
            .map(|follow| follow.path.clone())
            .expect("应开始跟随 (4,0) 的路径");
        assert!(
            before.len() >= 3,
            "到 (4,0) 的路径至少 3 格，实际 {before:?}"
        );

        app.world_mut().write_message(MoveToRequest {
            actor,
            target: p(0, 2),
        });
        app.update();
        let after = app
            .world()
            .get::<PathFollow>(actor)
            .map(|follow| follow.path.clone())
            .expect("新请求应覆盖旧路径");
        assert_eq!(
            after.last(),
            Some(&p(0, 2)),
            "路径终点应换成新目标，实际 {after:?}"
        );

        let origin = run_until_arrived(&mut app, actor, p(0, 2));
        assert_eq!(origin, p(0, 2), "应沿覆盖后的路径走到新目标");
    }

    #[test]
    fn blocked_step_replans_once_and_detours() {
        let mut app = test_app();
        let actor = spawn_actor(&mut app, (0, 0));
        app.update();
        app.world_mut().write_message(MoveToRequest {
            actor,
            target: p(3, 0),
        });
        app.update();
        assert_eq!(origin_of(&app, actor), p(1, 0), "第一格应正常走到");

        // 在直线路径上下一步放一个单位：下一格会被 `spawn_move_actions` 静默拒绝。
        let _blocker = spawn_actor(&mut app, (2, 0));

        let origin = run_until_arrived(&mut app, actor, p(3, 0));
        assert_eq!(origin, p(3, 0), "被挡后应重算路径并绕行到目标");
        assert!(
            !log_contains(&app, "PATH BLOCKED"),
            "重算成功不应报 PATH BLOCKED，实际 {:?}",
            log_texts(&app)
        );
    }

    #[test]
    fn blocked_goal_stops_path_with_log() {
        let mut app = test_app();
        let actor = spawn_actor(&mut app, (0, 0));
        app.update();
        app.world_mut().write_message(MoveToRequest {
            actor,
            target: p(3, 0),
        });
        app.update();

        // 目标格被占：重算一次仍无路 → 停下，不无限重试。
        let _blocker = spawn_actor(&mut app, (3, 0));
        for _ in 0..240 {
            app.update();
            if app.world().get::<PathFollow>(actor).is_none() {
                break;
            }
        }
        assert!(
            app.world().get::<PathFollow>(actor).is_none(),
            "目标被占后应移除 PathFollow"
        );
        assert!(
            log_contains(&app, "PATH BLOCKED"),
            "应写一条 PATH BLOCKED 日志，实际 {:?}",
            log_texts(&app)
        );
        assert!(origin_of(&app, actor) != p(3, 0), "不能走到被占的目标格");
    }

    #[test]
    fn cancel_path_removes_follow_and_stops() {
        let mut app = test_app();
        let actor = spawn_actor(&mut app, (0, 0));
        app.update();
        app.world_mut().write_message(MoveToRequest {
            actor,
            target: p(4, 0),
        });
        app.update();
        assert!(
            app.world().get::<PathFollow>(actor).is_some(),
            "应开始跟随 (4,0) 的路径"
        );

        app.world_mut().write_message(CancelPath { actor });
        app.update();
        assert!(
            app.world().get::<PathFollow>(actor).is_none(),
            "CancelPath 应移除 PathFollow"
        );

        let stopped_at = origin_of(&app, actor);
        for _ in 0..10 {
            app.update();
        }
        assert_eq!(
            origin_of(&app, actor),
            stopped_at,
            "取消后不得再沿旧路径移动"
        );
    }

    /// UI-06/A2：真实逐格移动时，剩余白点数每走一格减一，到达后不再有剩余。
    #[test]
    fn remaining_shrinks_by_one_per_real_step() {
        let mut app = test_app();
        let actor = spawn_actor(&mut app, (0, 0));
        app.world_mut().write_message(MoveToRequest {
            actor,
            target: p(3, 0),
        });

        let mut counts = Vec::new();
        for _ in 0..240 {
            app.update();
            let origin = origin_of(&app, actor);
            let remaining = app
                .world()
                .get::<PathFollow>(actor)
                .map(|follow| follow.remaining_from(origin).len());
            counts.push(remaining);
            if remaining.is_none() && origin == p(3, 0) {
                break;
            }
        }

        // 每格要等 `PATH_STEP_SECS`（0.15s ≈ 9 个 60Hz 帧），先把同值帧折叠掉。
        let mut drawn: Vec<usize> = counts.into_iter().flatten().collect();
        drawn.dedup();
        assert_eq!(drawn, vec![2, 1, 0], "剩余白点应逐格减一，实际 {drawn:?}");
        assert_eq!(origin_of(&app, actor), p(3, 0), "应到达终点");
        assert!(
            app.world().get::<PathFollow>(actor).is_none(),
            "到达后应清理 PathFollow"
        );
    }

    #[test]
    fn plugin_boots_and_updates_twice() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.init_resource::<CombatLog>();
        app.add_message::<MoveToRequest>();
        app.add_message::<CancelPath>();
        app.add_plugins(PathFollowPlugin);
        // 首帧才会暴露缺资源 / 查询冲突（B0001/B0002）。
        for _ in 0..2 {
            app.update();
        }
    }
}
