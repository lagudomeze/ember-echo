//! 生命 / 法力 / 精力，以及可选的扣费。

use core::marker::PhantomData;

use bevy_asset::Asset;
use bevy_ecs::{prelude::*, query::QueryData};
use bevy_reflect::TypePath;
use bevy_scene::{Scene, SceneComponent, bsn};
use recompute::Final;
use resource::{Current, Max, Pool, PoolMut};
use serde::Deserialize;
use value::{Factor, Milli};

/// 池上限的公式参数。
#[derive(Asset, TypePath, Deserialize, Debug, Clone, Copy)]
pub struct VitalsParams {
    pub health_base: Milli,
    pub health_per_con: Factor,
    pub mana_base: Milli,
    pub mana_per_mag: Factor,
    pub mana_per_wil: Factor,
    pub stamina_base: Milli,
    pub stamina_per_wil: Factor,
}

impl Default for VitalsParams {
    fn default() -> Self {
        Self {
            health_base: Milli::from_int(25),
            health_per_con: Factor::from_percent(350),
            mana_base: Milli::from_int(50),
            mana_per_mag: Factor::from_percent(300),
            mana_per_wil: Factor::from_percent(200),
            stamina_base: Milli::from_int(100),
            stamina_per_wil: Factor::from_percent(200),
        }
    }
}

/// 池的场景参数。
#[derive(Debug, Clone, Default)]
pub struct PoolProps {
    pub current: i32,
    pub params_path: String,
}

/// 生命池。
#[derive(SceneComponent, Debug, Clone, Default)]
#[scene(PoolProps)]
pub struct Health;

impl Health {
    fn scene(props: PoolProps) -> impl Scene {
        let current = Milli::from_int(props.current);
        let path = props.params_path;
        bsn! {
            Max::<Self> {handle:path}
            Current::<Self> { current: current }
            Final::<Max<Self>>{value: 100 }
        }
    }
}

/// 法力池。
#[derive(Debug, Clone, Default, SceneComponent)]
#[scene(PoolProps)]
pub struct Mana;

impl Mana {
    fn scene(props: PoolProps) -> impl Scene {
        let current = Milli::from_int(props.current);
        let path = props.params_path;
        bsn! {
            Max::<Self> {handle:path}
            Current::<Self> { current: current }
            Final::<Max<Self>>{value: 100 }
        }
    }
}

/// 精力池。
#[derive(Debug, Clone, Default, SceneComponent)]
#[scene(PoolProps)]
pub struct Stamina;

impl Stamina {
    fn scene(props: PoolProps) -> impl Scene {
        let current = Milli::from_int(props.current);
        let path = props.params_path;
        bsn! {
            Max::<Self> {handle:path}
            Current::<Self> { current: current }
            Final::<Max<Self>>{value: 100 }
        }
    }
}

/// 修改来源（职业 / 种族 / 天赋 / 装备）。
#[derive(Component, Debug, Clone, Copy)]
#[relationship(relationship_target = Modifiers)]
pub struct ModifierOf(pub Entity);

/// 角色 → 修改来源集合。
#[derive(Component, Debug, Clone, Default)]
#[relationship_target(relationship = ModifierOf)]
#[component(on_remove = adjust::restore_empty::<Modifiers>)]
pub struct Modifiers(Vec<Entity>);

type ConChanged = Changed<Final<crate::stats::Constitution>>;
type MagWilChanged = Or<(
    Changed<Final<crate::stats::Magic>>,
    Changed<Final<crate::stats::Willpower>>,
)>;
type WilChanged = Changed<Final<crate::stats::Willpower>>;

impl Pool for Health {
    type MaxSources = (Modifiers,);
    type MaxInput = crate::stats::StatsView;
    type MaxFilter = ConChanged;
    type MaxParams = VitalsParams;

    fn max_base<'w, 's>(
        input: &<Self::MaxInput as QueryData>::Item<'w, 's>,
        params: Option<&VitalsParams>,
    ) -> Milli {
        let params = params.copied().unwrap_or_default();
        params.health_base + input.constitution.value() * params.health_per_con
    }
}

impl Pool for Mana {
    type MaxSources = (Modifiers,);
    type MaxInput = crate::stats::StatsView;
    type MaxFilter = MagWilChanged;
    type MaxParams = VitalsParams;

    fn max_base<'w, 's>(
        input: &<Self::MaxInput as QueryData>::Item<'w, 's>,
        params: Option<&VitalsParams>,
    ) -> Milli {
        let params = params.copied().unwrap_or_default();
        params.mana_base
            + input.magic.value() * params.mana_per_mag
            + input.willpower.value() * params.mana_per_wil
    }
}

impl Pool for Stamina {
    type MaxSources = (Modifiers,);
    type MaxInput = crate::stats::StatsView;
    type MaxFilter = WilChanged;
    type MaxParams = VitalsParams;

    fn max_base<'w, 's>(
        input: &<Self::MaxInput as QueryData>::Item<'w, 's>,
        params: Option<&VitalsParams>,
    ) -> Milli {
        let params = params.copied().unwrap_or_default();
        params.stamina_base + input.willpower.value() * params.stamina_per_wil
    }
}

/// 某个池的扣费数量。
#[derive(Component, Debug, Clone, Copy)]
pub struct Cost<T: Pool> {
    amount: Milli,
    marker: PhantomData<T>,
}

impl<T: Pool> Cost<T> {
    pub const fn new(amount: Milli) -> Self {
        Self {
            amount,
            marker: PhantomData,
        }
    }

    pub const fn amount(&self) -> Milli {
        self.amount
    }
}

impl<T: Pool> Default for Cost<T> {
    fn default() -> Self {
        Self::new(Milli::ZERO)
    }
}

/// 三个池的当前值。
#[derive(QueryData)]
#[query_data(mutable)]
pub struct PoolsView {
    pub health: PoolMut<Health>,
    pub mana: PoolMut<Mana>,
    pub stamina: PoolMut<Stamina>,
}

/// 一个实体上所有可能的扣费；没有对应组件的为 `None`。
#[derive(QueryData)]
pub struct CostsView {
    pub health: Option<&'static Cost<Health>>,
    pub mana: Option<&'static Cost<Mana>>,
    pub stamina: Option<&'static Cost<Stamina>>,
}

/// 扣费失败的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Insufficient {
    Health { required: Milli, available: Milli },
    Mana { required: Milli, available: Milli },
    Stamina { required: Milli, available: Milli },
}

impl CostsViewItem<'_, '_> {
    /// 先全部检查，再一起扣；失败时不扣任何资源。
    pub fn deduct(&self, pools: &mut PoolsViewItem<'_, '_>) -> Result<(), Insufficient> {
        if let Some(cost) = self.health {
            let available = pools.health.current();
            if available < cost.amount() {
                return Err(Insufficient::Health {
                    required: cost.amount(),
                    available,
                });
            }
        }
        if let Some(cost) = self.mana {
            let available = pools.mana.current();
            if available < cost.amount() {
                return Err(Insufficient::Mana {
                    required: cost.amount(),
                    available,
                });
            }
        }
        if let Some(cost) = self.stamina {
            let available = pools.stamina.current();
            if available < cost.amount() {
                return Err(Insufficient::Stamina {
                    required: cost.amount(),
                    available,
                });
            }
        }

        if let Some(cost) = self.health {
            pools.health.spend(cost.amount());
        }
        if let Some(cost) = self.mana {
            pools.mana.spend(cost.amount());
        }
        if let Some(cost) = self.stamina {
            pools.stamina.spend(cost.amount());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use adjust::Adjust;
    use bevy_ecs::schedule::Schedule;
    use bevy_scene::WorldSceneExt;
    use resource::{Current as PoolCurrent, Max, recompute_pool_system};

    use crate::stats::{Stats, add_stats_systems};
    use crate::test_support;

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
        let mut app = test_support::app();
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
            world.get::<Current<Health>>(entity).unwrap().current(),
            Milli::from_int(10)
        );
        assert_eq!(
            world.get::<Current<Mana>>(entity).unwrap().current(),
            Milli::from_int(5)
        );
        assert_eq!(
            world.get::<Current<Stamina>>(entity).unwrap().current(),
            Milli::from_int(3)
        );
        assert!(world.get::<Final<Max<Health>>>(entity).is_some());
        assert!(world.get::<Final<Max<Mana>>>(entity).is_some());
        assert!(world.get::<Final<Max<Stamina>>>(entity).is_some());
    }

    #[test]
    fn deduct_is_atomic_and_reports_missing_resource() {
        let mut app = test_support::app();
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
        let mut app = test_support::app();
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
        let mut app = test_support::app();
        test_support::load::<VitalsParams>(&mut app, VITALS);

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
}
