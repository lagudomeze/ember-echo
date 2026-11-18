//! 二级属性集成测试：基础属性 → 派生值（`recompute` 链 + 关系修正 + 配置覆盖）。
//!
//! 只通过公开 API 驱动：`Stats`/`DerivedStats` scene、重算系统、`Final<T>`。

mod common;

use adjust::{Adjust, restore_empty};
use bevy_app::App;
use bevy_asset::{Assets, Handle};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::Schedule;
use bevy_scene::{WorldSceneExt, bsn};
use recompute::Final;
use value::{Factor, Milli};

use combat::{
    Accuracy, Armor, DerivedParams, DerivedStats, Evasion, MindPower, PhysicalPower, Stats,
    add_derived_systems, add_stats_systems,
};
use common::{app, load};

#[derive(Component)]
#[relationship(relationship_target = Gears)]
struct GearOf(Entity);

#[derive(Component, Default)]
#[relationship_target(relationship = GearOf)]
#[component(on_remove = restore_empty::<Gears>)]
struct Gears(Vec<Entity>);

fn setup() -> (App, Schedule, Schedule, Entity, Handle<DerivedParams>) {
    let mut app = app();
    let handle = load::<DerivedParams>(&mut app, "config/derived.json");

    let entity = app
        .world_mut()
        .spawn_scene(bsn! {
            @Stats {
                @strength: 20,
                @dexterity: 20,
                @constitution: 10,
                @magic: 10,
                @willpower: 10,
                @cunning: 10
            }
            @DerivedStats { @params_path: "config/derived.json" }
        })
        .expect("spawn scene failed")
        .id();
    app.world_mut().entity_mut(entity).insert(Gears::default());

    let mut stats = Schedule::default();
    add_stats_systems::<()>(&mut stats);
    let mut derived = Schedule::default();
    add_derived_systems::<(Gears,)>(&mut derived);
    (app, stats, derived, entity, handle)
}

#[test]
fn derived_values_follow_base_stats() {
    let (mut app, mut stats, mut derived, entity, _) = setup();
    stats.run(app.world_mut());
    derived.run(app.world_mut());

    // accuracy = 15 + 0.6×20 = 27
    assert_eq!(
        app.world().get::<Final<Accuracy>>(entity).unwrap().value(),
        Milli::from_int(27)
    );
    // evasion = 8 + 0.5×20 = 18
    assert_eq!(
        app.world().get::<Final<Evasion>>(entity).unwrap().value(),
        Milli::from_int(18)
    );
    // armor = 0.3×20 = 6
    assert_eq!(
        app.world().get::<Final<Armor>>(entity).unwrap().value(),
        Milli::from_int(6)
    );
    // physical power = 10 + 0.8×20 = 26
    assert_eq!(
        app.world()
            .get::<Final<PhysicalPower>>(entity)
            .unwrap()
            .value(),
        Milli::from_int(26)
    );
    // mind power = 10 + 0.6×10 + 0.2×10 = 18
    assert_eq!(
        app.world().get::<Final<MindPower>>(entity).unwrap().value(),
        Milli::from_int(18)
    );
}

#[test]
fn modifiers_are_collected_from_relations() {
    let (mut app, mut stats, mut derived, entity, _) = setup();
    app.world_mut()
        .spawn((GearOf(entity), Adjust::<Accuracy>::flat(Milli::from_int(3))));
    app.world_mut().flush();

    stats.run(app.world_mut());
    derived.run(app.world_mut());

    assert_eq!(
        app.world().get::<Final<Accuracy>>(entity).unwrap().value(),
        Milli::from_int(30),
        "27 + 3"
    );
}

#[test]
fn params_can_override_formulas() {
    let (mut app, mut stats, mut derived, entity, handle) = setup();
    app.world_mut()
        .resource_mut::<Assets<DerivedParams>>()
        .get_mut(&handle)
        .unwrap()
        .accuracy_base = Milli::from_int(10);
    app.world_mut()
        .resource_mut::<Assets<DerivedParams>>()
        .get_mut(&handle)
        .unwrap()
        .accuracy_per_dex = Factor::from_percent(100);

    stats.run(app.world_mut());
    derived.run(app.world_mut());

    assert_eq!(
        app.world().get::<Final<Accuracy>>(entity).unwrap().value(),
        Milli::from_int(30),
        "10 + 1.0×20"
    );
}
