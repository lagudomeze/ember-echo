//! 时间层：绝对时刻、冷却，以及给 UI 用的视图。
//!
//! 动作/前摇的语义在 `tests/action.rs`；这里只验收调度原语与视图。

mod common;

use std::time::Duration;

use bevy_ecs::prelude::*;
use bevy_time::{Fixed, Time};

use combat::{Deadline, DeadlineView, ReadyAt, ReadyAtView};
use common::{advance, fixed_time};

#[test]
fn deadline_math() {
    let deadline = Deadline::after(Duration::from_secs(1), Duration::from_millis(500));
    assert_eq!(deadline.at, Duration::from_millis(1500));
    assert!(!deadline.is_due(Duration::from_millis(1499)));
    assert!(deadline.is_due(Duration::from_millis(1500)));
    assert_eq!(
        deadline.remaining(Duration::from_secs(1)),
        Duration::from_millis(500)
    );
    assert_eq!(deadline.remaining(Duration::from_secs(2)), Duration::ZERO);
}

#[test]
fn ready_at_compares_absolute_time() {
    let ready = ReadyAt::after(Duration::from_secs(1), Duration::from_secs(2));
    assert!(!ready.is_ready(Duration::from_secs(2)));
    assert!(ready.is_ready(Duration::from_secs(3)));
    assert_eq!(
        ready.remaining(Duration::from_secs(1)),
        Duration::from_secs(2)
    );
    assert_eq!(ready.remaining(Duration::from_secs(9)), Duration::ZERO);
}

#[test]
fn views_convert_absolute_time_to_remaining_for_ui() {
    let mut world = World::new();
    world.insert_resource(fixed_time());

    let deadline_entity = world
        .spawn(Deadline::after(Duration::ZERO, Duration::from_secs(2)))
        .id();
    let ready_entity = world
        .spawn(ReadyAt::after(Duration::ZERO, Duration::from_secs(3)))
        .id();

    // UI 只负责把当前时间传进去，不自己算 `at - elapsed`。
    advance(&mut world, Duration::from_millis(500));
    {
        let mut deadlines = world.query::<DeadlineView>();
        let deadline_view = deadlines.get(&world, deadline_entity).unwrap();
        let time = world.resource::<Time<Fixed>>();
        assert_eq!(deadline_view.remaining(time), Duration::from_millis(1500));
        assert!(!deadline_view.is_due(time));
    }
    {
        let mut readies = world.query::<ReadyAtView>();
        let ready_view = readies.get(&world, ready_entity).unwrap();
        let time = world.resource::<Time<Fixed>>();
        assert_eq!(ready_view.remaining(time), Duration::from_millis(2500));
        assert!(!ready_view.is_ready(time));
    }

    // 过期后剩余归零、状态翻转。
    advance(&mut world, Duration::from_secs(3));
    {
        let mut deadlines = world.query::<DeadlineView>();
        let deadline_view = deadlines.get(&world, deadline_entity).unwrap();
        let time = world.resource::<Time<Fixed>>();
        assert_eq!(deadline_view.remaining(time), Duration::ZERO);
        assert!(deadline_view.is_due(time));
    }
    {
        let mut readies = world.query::<ReadyAtView>();
        let ready_view = readies.get(&world, ready_entity).unwrap();
        let time = world.resource::<Time<Fixed>>();
        assert_eq!(ready_view.remaining(time), Duration::ZERO);
        assert!(ready_view.is_ready(time));
    }
}
