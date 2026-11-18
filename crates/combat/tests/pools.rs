//! 资源池集成测试：scene 组合、扣费原子性、上限来自属性 + 修正。
//!
//! 只通过公开 API 驱动：`Health`/`Mana`/`Stamina` scene、`CostsView::deduct`、
//! `recompute_pool_system`。

mod common;

use adjust::Adjust;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::Schedule;
use bevy_scene::{Scene, SceneComponent, WorldSceneExt, bsn};
use recompute::Final;
use resource::{Current as PoolCurrent, Max, recompute_pool_system};
use value::Milli;

use combat::{
    Cost, CostsView, Health, Insufficient, Mana, ModifierOf, Modifiers, PoolsView, Stamina, Stats,
    VitalsParams, add_stats_systems,
};
use common::{app, load};

const VITALS: &str = "config/vitals.json";

#[derive(Resource, Default)]
struct Last(Option<Result<(), Insufficient>>);

fn deduct_system(
    costs: Query<CostsView>,
    mut pools: Query<(Entity, PoolsView)>,
    mut last: ResMut<Last>,
) {
    for (entity, mut pool_view) in &mut pools {
        if let Ok(cost_view) = costs.get(entity) {
            last.0 = Some(cost_view.deduct(&mut pool_view));
        }
    }
}

#[derive(Default, Debug)]
pub struct ActorParam {
    pub mana: i32,
    pub stamina: i32,
    pub cost0: i32,
    pub cost1: i32,
}

#[derive(Debug, Clone, Copy, Default, SceneComponent)]
#[scene(ActorParam)]
pub struct Actor;

impl Actor {
    fn scene(info: ActorParam) -> impl Scene {
        let ActorParam {
            mana,
            stamina,
            cost0,
            cost1,
        } = info;
        bsn! {
            @Health { @current: 10, @params_path: "config/vitals.json" }
            @Mana { @current: mana, @params_path: "config/vitals.json" }
            @Stamina { @current: stamina, @params_path: "config/vitals.json" }
            Cost::<Mana>::new(Milli::from_int(cost0))
            Cost::<Stamina>::new(Milli::from_int(cost1))
        }
    }
}

#[test]
fn pool_scene_components_spawn_components() {
    let mut app = app();
    let entity = app
        .world_mut()
        .spawn_scene(bsn! {
            @Health { @current: 10, @params_path: "config/vitals.json" }
            @Mana { @current: 5, @params_path: "config/vitals.json" }
            @Stamina { @current: 3, @params_path: "config/vitals.json" }
        })
        .expect("spawn scene failed")
        .id();
    let world = app.world();

    assert_eq!(
        world.get::<PoolCurrent<Health>>(entity).unwrap().current(),
        Milli::from_int(10)
    );
    assert_eq!(
        world.get::<PoolCurrent<Mana>>(entity).unwrap().current(),
        Milli::from_int(5)
    );
    assert_eq!(
        world.get::<PoolCurrent<Stamina>>(entity).unwrap().current(),
        Milli::from_int(3)
    );
    assert!(world.get::<Final<Max<Health>>>(entity).is_some());
    assert!(world.get::<Final<Max<Mana>>>(entity).is_some());
    assert!(world.get::<Final<Max<Stamina>>>(entity).is_some());
}

#[test]
fn deduct_is_atomic_and_reports_missing_resource() {
    let mut app = app();
    app.world_mut().init_resource::<Last>();
    let entity = app
        .world_mut()
        .spawn_scene(bsn! {
            @Actor { @mana: 5, @stamina: 3, @cost0: 4, @cost1: 5 }
        })
        .expect("spawn scene failed")
        .id();

    let mut schedule = Schedule::default();
    schedule.add_systems(deduct_system);
    schedule.run(app.world_mut());

    assert_eq!(
        app.world().resource::<Last>().0,
        Some(Err(Insufficient::Stamina {
            required: Milli::from_int(5),
            available: Milli::from_int(3),
        }))
    );
    assert_eq!(
        app.world()
            .get::<PoolCurrent<Mana>>(entity)
            .unwrap()
            .current(),
        Milli::from_int(5),
        "失败时不扣任何资源"
    );
}

#[test]
fn deduct_spends_all_costs() {
    let mut app = app();
    app.world_mut().init_resource::<Last>();
    let entity = app
        .world_mut()
        .spawn_scene(bsn! {
            @Actor { @mana: 5, @stamina: 3, @cost0: 4, @cost1: 2 }
        })
        .expect("spawn scene failed")
        .id();

    let mut schedule = Schedule::default();
    schedule.add_systems(deduct_system);
    schedule.run(app.world_mut());

    assert_eq!(app.world().resource::<Last>().0, Some(Ok(())));
    assert_eq!(
        app.world()
            .get::<PoolCurrent<Mana>>(entity)
            .unwrap()
            .current(),
        Milli::from_int(1)
    );
    assert_eq!(
        app.world()
            .get::<PoolCurrent<Stamina>>(entity)
            .unwrap()
            .current(),
        Milli::from_int(1)
    );
}

#[test]
fn max_comes_from_stats_and_modifiers() {
    let mut app = app();
    load::<VitalsParams>(&mut app, VITALS);

    let entity = app
        .world_mut()
        .spawn_scene(bsn! {
            @Stats {
                @strength: 20,
                @dexterity: 10,
                @constitution: 10,
                @magic: 10,
                @willpower: 10,
                @cunning: 10
            }
            @Actor { @mana: 1, @stamina: 1, @cost0: 0, @cost1: 0 }
        })
        .expect("spawn scene failed")
        .id();
    app.world_mut()
        .entity_mut(entity)
        .insert(Modifiers::default());
    app.world_mut().spawn((
        ModifierOf(entity),
        Adjust::<Max<Health>>::flat(Milli::from_int(5)),
    ));
    app.world_mut().flush();

    let mut stats = Schedule::default();
    add_stats_systems::<()>(&mut stats);
    stats.run(app.world_mut());

    let mut pools = Schedule::default();
    pools.add_systems((
        recompute_pool_system::<Health>,
        recompute_pool_system::<Mana>,
        recompute_pool_system::<Stamina>,
    ));
    pools.run(app.world_mut());

    // 生命 = 25 + 3.5×10 + 5 = 65
    assert_eq!(
        app.world()
            .get::<Final<Max<Health>>>(entity)
            .unwrap()
            .value(),
        Milli::from_int(65)
    );
    // 法力 = 50 + 3.0×10 + 2.0×10 = 100
    assert_eq!(
        app.world().get::<Final<Max<Mana>>>(entity).unwrap().value(),
        Milli::from_int(100)
    );
    // 精力 = 100 + 2.0×10 = 120
    assert_eq!(
        app.world()
            .get::<Final<Max<Stamina>>>(entity)
            .unwrap()
            .value(),
        Milli::from_int(120)
    );
}
