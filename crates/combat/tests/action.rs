//! 动作槽语义：
//!
//! - 没有瞬发路径——最短前摇也至少跨一个固定 tick；
//! - 前摇结束是一次性的：发 `ActionTriggered` 并清空动作槽；
//! - 同一 tick 多个触发按 `(ready_at, actor)` 排序；
//! - `TargetIntent` 是意图，原样透传（不会在动作阶段被解析成目标实体）。

mod common;

use std::time::Duration;

use bevy_ecs::prelude::*;
use bevy_ecs::schedule::Schedule;

use combat::{Action, ActionTriggered, MIN_WINDUP, TargetIntent, TilePos, finish_action_system};
use common::{advance, fixed_time, step};

#[derive(Resource, Default)]
struct Fired(Vec<ActionTriggered>);

fn record(mut reader: MessageReader<ActionTriggered>, mut fired: ResMut<Fired>) {
    fired.0.extend(reader.read().copied());
}

fn spawn_action(
    world: &mut World,
    ready_at: Duration,
    targeting: TargetIntent,
) -> (Entity, Entity) {
    let payload = world.spawn_empty().id();
    let actor = world.spawn_empty().id();
    world.entity_mut(actor).insert(Action {
        ready_at,
        payload,
        targeting,
    });
    (actor, payload)
}

fn schedule() -> Schedule {
    let mut schedule = Schedule::default();
    schedule.add_systems((finish_action_system, record).chain());
    schedule
}

#[test]
fn action_triggers_only_at_ready_at_and_clears_the_slot() {
    let mut world = World::new();
    world.insert_resource(fixed_time());
    world.init_resource::<Messages<ActionTriggered>>();
    world.init_resource::<Fired>();

    let (actor, payload) = spawn_action(&mut world, Duration::from_secs(2), TargetIntent::SelfOnly);
    let mut schedule = schedule();

    // 1.5s：还没到，不应触发，动作槽保留。
    advance(&mut world, Duration::from_millis(1500));
    schedule.run(&mut world);
    assert!(world.resource::<Fired>().0.is_empty());
    assert!(world.get::<Action>(actor).is_some());

    // 2s：到点，触发一次并清空动作槽（一次性）。
    advance(&mut world, Duration::from_millis(500));
    schedule.run(&mut world);
    let fired = &world.resource::<Fired>().0;
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0].actor, actor);
    assert_eq!(fired[0].payload, payload);
    assert!(world.get::<Action>(actor).is_none());

    // 再跑一步：槽已清空，不应重复触发。
    world.resource_mut::<Fired>().0.clear();
    step(&mut world, &mut schedule);
    assert!(world.resource::<Fired>().0.is_empty());
}

#[test]
fn minimum_windup_never_triggers_in_the_same_step() {
    let mut world = World::new();
    world.insert_resource(fixed_time());
    world.init_resource::<Messages<ActionTriggered>>();
    world.init_resource::<Fired>();

    // 约定：没有瞬发，前摇下限是 MIN_WINDUP；此刻 elapsed 为 0。
    let (actor, _) = spawn_action(&mut world, MIN_WINDUP, TargetIntent::SelfOnly);
    let mut schedule = schedule();

    // 同一固定步内 elapsed 不推进 → ready_at > now，不应触发。
    schedule.run(&mut world);
    assert!(
        world.resource::<Fired>().0.is_empty(),
        "最短前摇也不能在同一 tick 内触发（没有瞬发）"
    );
    assert!(world.get::<Action>(actor).is_some());

    // 下一个固定步才触发。
    step(&mut world, &mut schedule);
    assert_eq!(world.resource::<Fired>().0.len(), 1);
}

#[test]
fn due_actions_trigger_in_ready_at_then_actor_order() {
    let mut world = World::new();
    world.insert_resource(fixed_time());
    world.init_resource::<Messages<ActionTriggered>>();
    world.init_resource::<Fired>();

    // 故意乱序生成：晚触发的先建、同一 ready_at 的两个与 entity 顺序相反。
    let (late, _) = spawn_action(&mut world, Duration::from_secs(3), TargetIntent::SelfOnly);
    let (same_first, _) = spawn_action(&mut world, Duration::from_secs(1), TargetIntent::SelfOnly);
    let (same_second, _) = spawn_action(&mut world, Duration::from_secs(1), TargetIntent::SelfOnly);
    let (early, _) = spawn_action(
        &mut world,
        Duration::from_millis(500),
        TargetIntent::SelfOnly,
    );

    let mut same = [same_first, same_second];
    same.sort_unstable();

    let mut schedule = schedule();
    advance(&mut world, Duration::from_secs(4));
    schedule.run(&mut world);

    let order: Vec<Entity> = world
        .resource::<Fired>()
        .0
        .iter()
        .map(|fired| fired.actor)
        .collect();
    assert_eq!(
        order,
        vec![early, same[0], same[1], late],
        "先按 ready_at 升序，同一 ready_at 内按 actor 升序（不受 spawn / 迭代顺序影响）"
    );
}

#[test]
fn targeting_is_carried_through_unchanged() {
    let mut world = World::new();
    world.insert_resource(fixed_time());
    world.init_resource::<Messages<ActionTriggered>>();
    world.init_resource::<Fired>();

    let target = world.spawn_empty().id();
    let point = TilePos { x: 12, y: 7 };
    let (self_actor, _) = spawn_action(&mut world, Duration::from_secs(1), TargetIntent::SelfOnly);
    let (unit_actor, _) = spawn_action(
        &mut world,
        Duration::from_secs(1),
        TargetIntent::Unit(target),
    );
    let (point_actor, _) = spawn_action(
        &mut world,
        Duration::from_secs(1),
        TargetIntent::Point(point),
    );

    let mut schedule = schedule();
    advance(&mut world, Duration::from_secs(1));
    schedule.run(&mut world);

    let fired = &world.resource::<Fired>().0;
    assert_eq!(fired.len(), 3);
    assert!(
        fired
            .iter()
            .any(|event| event.actor == self_actor && event.targeting == TargetIntent::SelfOnly)
    );
    assert!(
        fired
            .iter()
            .any(|event| event.actor == unit_actor && event.targeting == TargetIntent::Unit(target))
    );
    assert!(
        fired.iter().any(
            |event| event.actor == point_actor && event.targeting == TargetIntent::Point(point)
        )
    );
}
