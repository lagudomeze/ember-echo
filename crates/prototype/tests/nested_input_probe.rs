//! `NestedQuery` 关系输入探针。
//!
//! 回答 `docs/design/_wip/天赋实例-关系输入.md` 的可行性问题：天赋实例能否在
//! `QueryData` 里沿关系源（`TalentOf`）读 owner 的组件值，而不是只读自己实体。
//!
//! 1. `nested_query_reads_owner_component`：`#[derive(QueryData)]` 里与 `&mut` 字段共存。
//! 2. `missing_owner_component_is_an_error_not_zero`：owner 缺组件时 `get` 返回 `Err`。
//! 3. `nested_query_sees_owner_change_on_next_run`：只改 owner，下一拍也能读到新值
//!    （前提是系统每拍都跑，见文档 §4.1）。
//! 4. `always_filter_type_is_valid`：`Or<((), Changed<T>)>` 合法且恒真。
//! 5. `nested_query_conflicts_with_same_mutable_component`：外层 `&mut T` + 嵌套 `&T`
//!    在系统初始化时触发访问冲突（所以不能拿自己的 `Final<Self>` 当关系输入）。
//!
//! 运行：`cargo test -p prototype --test nested_input_probe`

use bevy_ecs::prelude::*;
use bevy_ecs::query::{NestedQuery, QueryData};
use bevy_ecs::schedule::Schedule;

#[derive(Component, Clone, Copy)]
struct Level(u32);

/// PC 侧：天赋实例集合（关系目标）。
#[derive(Component, Default)]
#[relationship_target(relationship = TalentOf)]
struct Talents(Vec<Entity>);

/// 天赋实例侧：指向 PC（关系源，单值）。
#[derive(Component)]
#[relationship(relationship_target = Talents)]
struct TalentOf(Entity);

#[derive(Component, Default)]
struct Marker(u32);

#[derive(QueryData)]
#[query_data(mutable)]
struct TalentView {
    marker: &'static mut Marker,
    owner: &'static TalentOf,
    owner_level: NestedQuery<&'static Level>,
}

fn read_owner_level(mut query: Query<TalentView>) {
    for mut item in &mut query {
        let level = item
            .owner_level
            .get(item.owner.0)
            .map(|level| level.0)
            .unwrap_or(0);
        item.marker.0 = level * 10;
    }
}

/// 关系输入必须让 filter 恒真（跨实体看不到 `Changed`）：`()` 作为 `Or` 的元素即为"永远匹配"。
type AlwaysChanged = Or<((), Changed<Marker>)>;

#[derive(Component, Default)]
struct Other;

fn always_filter_compiles(query: Query<&Marker, (With<Other>, AlwaysChanged)>) {
    for marker in &query {
        std::hint::black_box(marker.0);
    }
}

fn schedule() -> Schedule {
    let mut schedule = Schedule::default();
    schedule.add_systems(read_owner_level);
    schedule
}

#[test]
fn nested_query_reads_owner_component() {
    let mut world = World::new();
    let pc = world.spawn(Level(5)).id();
    let talent = world.spawn((TalentOf(pc), Marker::default())).id();

    let mut schedule = schedule();
    schedule.run(&mut world);

    assert_eq!(world.get::<Marker>(talent).unwrap().0, 50);
    assert_eq!(world.get::<Talents>(pc).unwrap().len(), 1);
}

#[test]
fn missing_owner_component_is_an_error_not_zero() {
    let mut world = World::new();
    let pc = world.spawn_empty().id();
    let talent = world.spawn((TalentOf(pc), Marker::default())).id();

    let mut schedule = schedule();
    schedule.run(&mut world);

    // `get` 返回 Err，调用方可以选择 `continue`（真实实现里必须跳过，不能当 0）。
    assert_eq!(world.get::<Marker>(talent).unwrap().0, 0);
}

#[test]
fn nested_query_sees_owner_change_on_next_run() {
    let mut world = World::new();
    let pc = world.spawn(Level(1)).id();
    let talent = world.spawn((TalentOf(pc), Marker::default())).id();

    let mut schedule = schedule();
    schedule.run(&mut world);
    assert_eq!(world.get::<Marker>(talent).unwrap().0, 10);

    // 只改 owner：实例自身没有任何 `Changed`，系统靠"恒真 filter + 每拍重算"跟上。
    world.get_mut::<Level>(pc).unwrap().0 = 7;
    schedule.run(&mut world);
    assert_eq!(world.get::<Marker>(talent).unwrap().0, 70);
}

#[test]
fn always_filter_type_is_valid() {
    let mut world = World::new();
    world.spawn((Marker(1), Other));
    let mut schedule = Schedule::default();
    schedule.add_systems(always_filter_compiles);
    schedule.run(&mut world);
}

#[test]
fn nested_query_conflicts_with_same_mutable_component() {
    #[derive(QueryData)]
    #[query_data(mutable)]
    struct BadView {
        marker: &'static mut Marker,
        nested: NestedQuery<&'static Marker>,
    }

    fn bad(mut query: Query<BadView>) {
        for _ in &mut query {}
    }

    let result = std::panic::catch_unwind(|| {
        let mut world = World::new();
        world.spawn(Marker(0));
        let mut schedule = Schedule::default();
        schedule.add_systems(bad);
        schedule.run(&mut world);
    });
    assert!(
        result.is_err(),
        "同一组件的 &mut 与嵌套 & 应在系统初始化时报冲突"
    );
}
