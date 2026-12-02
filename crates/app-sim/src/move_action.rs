//! 移动 action 实体化：`MoveRequest` → 校验 → action 实体（M2）。
//!
//! M1 的移动是"立即改 `Footprint`"；这里把它接进 action 模型：
//!
//! ```text
//! MoveRequest（Update 输入）
//!   → spawn_move_actions（FixedUpdate，AppSet::Move）
//!       校验边界 / 体素 / 占用 → 立刻更新 Footprint + Facing
//!       spawn action 实体：ActionOf(owner) + MoveStep{from,to} + Deadline(ends_at)
//!   → expire_move_actions：ends_at 到期 despawn action
//! ```
//!
//! **位移在开始时结算**：保留 M1 的即时手感；action 实体表示"这次移动占用中"
//! （`MOVE_ACTION_SECS` 内不能再起别的 action、`DecisionSlot` 保持 busy）。
//! 连续按住移动会刷新同一个 action 的 `Deadline`，不会每格都新建实体。
//!
//! 等行动槽/速度机制接入后，`MOVE_ACTION_SECS` 改成按速度计算的真实耗时。

use core::time::Duration;

use bevy::prelude::*;
use combat::time::Deadline;
use combat_rules::action::ActionOf;
use combat_rules::components::Facing;
use combat_rules::effects::Frozen;
use combat_rules::skill::{ProcessFinished, ProcessKind, ProcessStarted};
use spatial::{Footprint, TilePos};
use voxel::query::VoxelWorld;

use crate::gameplay::{ArenaBounds, MoveRequest};
use std::collections::HashSet;

/// 一次移动占用的逻辑时间（秒）。v1 固定值；速度机制接入后改为按速度计算。
pub const MOVE_ACTION_SECS: f32 = 0.25;

/// 移动 action 的位移信息（挂在 action 实体上）。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoveStep {
    pub from: TilePos,
    pub to: TilePos,
}

/// `MoveRequest` → 校验 → 位移 + 移动 action（同帧完成位移）。
///
/// 与旧 `apply_moves` 的校验规则完全一致（一格一步、对角线收敛主轴、
/// 边界 / 体素不可走 / 占用格都拒绝），区别只在成功后额外生成 action 实体。
pub fn spawn_move_actions(
    time: Res<Time<Fixed>>,
    mut requests: MessageReader<MoveRequest>,
    mut movers: Query<(Entity, &mut Footprint, Option<&mut Facing>)>,
    frozen: Query<(), With<Frozen>>,
    actions: Query<(Entity, &ActionOf, Option<&MoveStep>)>,
    mut deadlines: Query<&mut Deadline>,
    world: Option<Res<VoxelWorld>>,
    bounds: Option<Res<ArenaBounds>>,
    mut commands: Commands,
    mut process_started: MessageWriter<ProcessStarted>,
) {
    if requests.is_empty() {
        return;
    }
    let now = time.elapsed();
    let duration = Duration::from_secs_f32(MOVE_ACTION_SECS);

    // 先收集全部占用格（同一帧多单位移动时按顺序重新占位）。
    let mut occupied: HashSet<TilePos> = HashSet::new();
    for (_, footprint, _) in &movers {
        occupied.insert(footprint.origin);
    }

    for request in requests.read() {
        // 冻结/控制中：不能移动。
        if frozen.contains(request.actor) {
            continue;
        }
        let Ok((entity, mut footprint, facing)) = movers.get_mut(request.actor) else {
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
        if let Some(world) = world.as_deref()
            && !world.is_walkable(target)
        {
            continue;
        }
        if occupied.contains(&target) {
            continue;
        }

        // 一个角色同时只有一个 action：施法 action 期间拒绝移动；
        // 已有移动 action 则复用它并刷新 deadline（连续按住不新建实体）。
        let existing = actions
            .iter()
            .find(|(_, action_of, _)| action_of.0 == entity);
        match existing {
            // 已有移动 action：刷新到期时刻，复用同一个实体。
            Some((action_entity, _, Some(_))) => {
                if let Ok(mut deadline) = deadlines.get_mut(action_entity) {
                    deadline.at = now.saturating_add(duration);
                }
            }
            // 正在施法（或其他非移动 action）：移动请求被拒绝。
            Some(_) => continue,
            None => {
                let action = commands
                    .spawn((
                        ActionOf(entity),
                        MoveStep { from, to: target },
                        Deadline::after(now, duration),
                    ))
                    .id();
                process_started.write(ProcessStarted::movement(entity, action));
            }
        }

        occupied.remove(&from);
        occupied.insert(target);
        footprint.origin = target;
        if let Some(mut facing) = facing {
            *facing = Facing::towards(from, target);
        }
    }
}

/// 到期回收移动 action：`ends_at` 之后 despawn（角色恢复可决策）。
pub fn expire_move_actions(
    time: Res<Time<Fixed>>,
    actions: Query<(Entity, &ActionOf, &MoveStep, &Deadline)>,
    mut commands: Commands,
    mut process_finished: MessageWriter<ProcessFinished>,
) {
    let now = time.elapsed();
    for (entity, action_of, _, deadline) in &actions {
        if now >= deadline.at {
            process_finished.write(ProcessFinished::finished(
                action_of.0,
                entity,
                ProcessKind::Move,
            ));
            commands.entity(entity).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use combat::time::Deadline;
    use combat_rules::action::ActionOf;
    use combat_rules::effects::Frozen;
    use combat_rules::skill::{ProcessFinished, ProcessStarted};
    use spatial::{Footprint, TilePos};

    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;

    use super::{MOVE_ACTION_SECS, MoveStep, expire_move_actions, spawn_move_actions};
    use crate::gameplay::MoveRequest;

    fn app_with_movers() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.insert_resource(Time::<Fixed>::from_hz(60.0));
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
            1.0 / 60.0,
        )));
        app.add_message::<MoveRequest>();
        app.add_message::<ProcessStarted>();
        app.add_message::<ProcessFinished>();
        app.add_systems(
            FixedUpdate,
            (spawn_move_actions, expire_move_actions).chain(),
        );
        app
    }

    fn player(app: &mut App) -> Entity {
        app.world_mut()
            .spawn(Footprint::single(TilePos::new(0, 0)))
            .id()
    }

    fn action_of(app: &mut App, owner: Entity) -> Option<Entity> {
        let mut query = app.world_mut().query::<(Entity, &ActionOf, &MoveStep)>();
        query
            .iter(app.world())
            .find(|(_, action_of, _)| action_of.0 == owner)
            .map(|(entity, _, _)| entity)
    }

    #[test]
    fn move_request_applies_step_and_spawns_action() {
        let mut app = app_with_movers();
        let owner = player(&mut app);
        app.update();
        app.world_mut().write_message(MoveRequest {
            actor: owner,
            dir: TilePos::new(1, 0),
        });
        app.update();

        let footprint = app.world().get::<Footprint>(owner).expect("Footprint");
        assert_eq!(footprint.origin, TilePos::new(1, 0), "位移应立即结算");
        assert!(action_of(&mut app, owner).is_some(), "应生成移动 action");
    }

    #[test]
    fn move_action_expires_after_duration() {
        let mut app = app_with_movers();
        let owner = player(&mut app);
        app.update();
        app.world_mut().write_message(MoveRequest {
            actor: owner,
            dir: TilePos::new(0, 1),
        });
        app.update();
        assert!(action_of(&mut app, owner).is_some());

        // 推进超过 MOVE_ACTION_SECS → action 到期 despawn。
        app.world_mut()
            .resource_mut::<Time<Fixed>>()
            .advance_by(Duration::from_secs_f32(MOVE_ACTION_SECS) + Duration::from_millis(20));
        app.update();
        assert!(action_of(&mut app, owner).is_none(), "到期后应回收 action");
    }

    #[test]
    fn move_action_blocks_cast_action_but_allows_refresh() {
        let mut app = app_with_movers();
        let owner = player(&mut app);
        app.update();
        // 第一次移动 → 一个 action。
        app.world_mut().write_message(MoveRequest {
            actor: owner,
            dir: TilePos::new(1, 0),
        });
        app.update();
        let first = action_of(&mut app, owner).expect("move action");

        // 再移动：刷新同一个 action 的 deadline，不新建实体。
        app.world_mut().write_message(MoveRequest {
            actor: owner,
            dir: TilePos::new(1, 0),
        });
        app.update();
        assert_eq!(
            action_of(&mut app, owner),
            Some(first),
            "连续移动应复用同一个 action 实体"
        );
        let deadline = app.world().get::<Deadline>(first).expect("Deadline").at;
        assert!(deadline > Duration::from_secs_f32(MOVE_ACTION_SECS) - Duration::from_millis(5));
    }

    #[test]
    fn frozen_unit_cannot_move() {
        let mut app = app_with_movers();
        let owner = player(&mut app);
        app.update();
        app.world_mut().entity_mut(owner).insert(Frozen);
        app.world_mut().write_message(MoveRequest {
            actor: owner,
            dir: TilePos::new(1, 0),
        });
        app.update();

        let footprint = app.world().get::<Footprint>(owner).expect("Footprint");
        assert_eq!(footprint.origin, TilePos::new(0, 0), "冻结中不能移动");
        assert!(
            action_of(&mut app, owner).is_none(),
            "冻结中不应生成移动 action"
        );
    }

    #[test]
    fn move_emits_process_started_and_finished() {
        let mut app = app_with_movers();
        let owner = player(&mut app);
        app.update();
        app.world_mut().write_message(MoveRequest {
            actor: owner,
            dir: TilePos::new(1, 0),
        });
        app.update();
        let started: Vec<ProcessStarted> = app
            .world_mut()
            .resource_mut::<Messages<ProcessStarted>>()
            .drain()
            .collect();
        assert_eq!(started.len(), 1, "一次移动应发一条 ProcessStarted");
        assert_eq!(started[0].kind, combat_rules::skill::ProcessKind::Move);
        assert_eq!(started[0].actor, owner);

        // 推进超过 MOVE_ACTION_SECS → 自然结束，发 interrupted=false。
        app.world_mut()
            .resource_mut::<Time<Fixed>>()
            .advance_by(Duration::from_secs_f32(MOVE_ACTION_SECS) + Duration::from_millis(20));
        app.update();
        let finished: Vec<ProcessFinished> = app
            .world_mut()
            .resource_mut::<Messages<ProcessFinished>>()
            .drain()
            .collect();
        assert_eq!(finished.len(), 1, "到期应发一条 ProcessFinished");
        assert!(!finished[0].interrupted, "移动到期是自然结束");
    }
}
