//! 重算视图与过滤器。

use adjust::{Adjusts, EntitySpec, compute};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use value::Milli;

use crate::computable::Computable;
use crate::final_value::Final;

/// 重算视图：`Final<T>` + 自身输入 + 关系组修正。
#[derive(QueryData)]
#[query_data(mutable)]
pub struct ComputedMut<T, R>
where
    T: Computable,
    R: EntitySpec,
{
    resolved: &'static mut Final<T>,
    inputs: T::Input,
    adjusts: Adjusts<R, T>,
}

impl<'w, 's, T, R> ComputedMutItem<'w, 's, T, R>
where
    T: Computable,
    R: EntitySpec,
{
    /// 算 base → 叠加关系修正 → 写回；返回"值是否发生变化"。
    ///
    /// 值没变不写：避免把 `Changed` 置脏、级联唤醒下游。
    pub fn recompute(&mut self, params: &T::Params) -> bool {
        let base = T::compute_base(&self.inputs, params);
        let next = compute(base, self.adjusts.modifiers());
        if self.resolved.value() == next {
            return false;
        }
        self.resolved.set(next);
        true
    }

    /// 当前最终值。
    pub fn value(&self) -> Milli {
        self.resolved.value()
    }
}

/// 系统过滤器：输入变化 或 关系目标集合变化。
pub type ComputedFilter<T, R> = Or<(<T as Computable>::InputFilter, <R as EntitySpec>::Filter)>;

/// 标准重算系统：把全局配置资源传进视图。
///
/// 注册时实例化：`recompute_system::<Strength, (Equipment,)>`。
pub fn recompute_system<T, R>(
    params: Res<T::Params>,
    mut query: Query<ComputedMut<T, R>, ComputedFilter<T, R>>,
) where
    T: Computable,
    R: EntitySpec,
{
    for mut item in &mut query {
        item.recompute(&params);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::computable::NoParams;
    use adjust::{Adjust, restore_empty};
    use bevy_ecs::schedule::Schedule;
    use value::Factor;

    #[derive(Component)]
    struct Level(i32);

    #[derive(Component)]
    struct Strength;

    impl Computable for Strength {
        type Input = &'static Level;
        type InputFilter = Changed<Level>;
        type Params = NoParams;

        fn compute_base<'w, 's>(
            input: &<Self::Input as QueryData>::Item<'w, 's>,
            _params: &NoParams,
        ) -> Milli {
            Milli::from_int(input.0 * 10)
        }
    }

    #[derive(Component)]
    #[relationship(relationship_target = Equipment)]
    struct EquipOf(Entity);

    #[derive(Component, Default)]
    #[relationship_target(relationship = EquipOf)]
    #[component(on_remove = restore_empty::<Equipment>)]
    struct Equipment(Vec<Entity>);

    #[derive(Resource, Default)]
    struct Changes(Vec<bool>);

    fn recompute(
        params: Res<NoParams>,
        mut query: Query<ComputedMut<Strength, (Equipment,)>>,
        mut changes: ResMut<Changes>,
    ) {
        for mut item in &mut query {
            changes.0.push(item.recompute(&params));
        }
    }

    fn recompute_filtered(
        params: Res<NoParams>,
        mut query: Query<
            ComputedMut<Strength, (Equipment,)>,
            ComputedFilter<Strength, (Equipment,)>,
        >,
        mut changes: ResMut<Changes>,
    ) {
        for mut item in &mut query {
            changes.0.push(item.recompute(&params));
        }
    }

    fn setup() -> (World, Schedule, Entity) {
        let mut world = World::new();
        world.insert_resource(NoParams);
        world.init_resource::<Changes>();
        let actor = world
            .spawn((
                Final::<Strength>::new(Milli::ZERO),
                Level(2),
                Equipment::default(),
            ))
            .id();
        let mut schedule = Schedule::default();
        schedule.add_systems(recompute);
        (world, schedule, actor)
    }

    #[test]
    fn base_comes_from_input_and_adjusts_from_relations() {
        let (mut world, mut schedule, actor) = setup();
        world.spawn((EquipOf(actor), Adjust::<Strength>::flat(Milli::from_int(5))));
        world.spawn((
            EquipOf(actor),
            Adjust::<Strength>::incr(Factor::percent(50)),
        ));
        world.flush();

        schedule.run(&mut world);

        // (2 × 10 + 5) × 1.5 = 37.5
        assert_eq!(
            world.get::<Final<Strength>>(actor).unwrap().value(),
            Milli::from_f32(37.5)
        );
    }

    #[test]
    fn recompute_reports_changes_and_follows_removal() {
        let (mut world, mut schedule, actor) = setup();
        let equip = world
            .spawn((EquipOf(actor), Adjust::<Strength>::flat(Milli::from_int(5))))
            .id();
        world.flush();

        schedule.run(&mut world);
        schedule.run(&mut world);
        assert_eq!(
            world.resource::<Changes>().0,
            vec![true, false],
            "第二次值没变，不应重复写"
        );
        assert_eq!(
            world.get::<Final<Strength>>(actor).unwrap().value(),
            Milli::from_int(25)
        );

        world.despawn(equip);
        world.flush();
        schedule.run(&mut world);
        assert_eq!(
            world.get::<Final<Strength>>(actor).unwrap().value(),
            Milli::from_int(20),
            "来源移除后回到 base（空集合被钩子保住）"
        );
    }

    #[test]
    fn filter_compiles_and_runs() {
        let (mut world, _, actor) = setup();
        let mut schedule = Schedule::default();
        schedule.add_systems(recompute_filtered);
        schedule.run(&mut world);

        assert_eq!(
            world.get::<Final<Strength>>(actor).unwrap().value(),
            Milli::from_int(20)
        );
        assert_eq!(world.resource::<Changes>().0, vec![true]);
    }

    #[test]
    fn empty_relation_group_keeps_base() {
        #[derive(Resource, Default)]
        struct PlainChanges(Vec<bool>);

        fn recompute_plain(
            params: Res<NoParams>,
            mut query: Query<ComputedMut<Strength, ()>>,
            mut changes: ResMut<PlainChanges>,
        ) {
            for mut item in &mut query {
                changes.0.push(item.recompute(&params));
            }
        }

        let mut world = World::new();
        world.insert_resource(NoParams);
        world.init_resource::<PlainChanges>();
        let actor = world
            .spawn((Final::<Strength>::new(Milli::ZERO), Level(3)))
            .id();
        world.flush();

        let mut schedule = Schedule::default();
        schedule.add_systems(recompute_plain);
        schedule.run(&mut world);

        assert_eq!(
            world.get::<Final<Strength>>(actor).unwrap().value(),
            Milli::from_int(30),
            "没有关系来源时只用 base"
        );
        assert_eq!(world.resource::<PlainChanges>().0, vec![true]);
    }

    #[derive(Resource)]
    struct Tuning(i32);

    #[derive(Component)]
    struct Cunning;

    impl Computable for Cunning {
        type Input = &'static Level;
        type InputFilter = Changed<Level>;
        type Params = Tuning;

        fn compute_base<'w, 's>(
            input: &<Self::Input as QueryData>::Item<'w, 's>,
            params: &Tuning,
        ) -> Milli {
            Milli::from_int(input.0 * params.0)
        }
    }

    #[test]
    fn global_params_resource_reaches_the_formula() {
        let mut world = World::new();
        world.insert_resource(Tuning(4));
        let actor = world
            .spawn((Final::<Cunning>::new(Milli::ZERO), Level(2)))
            .id();
        world.flush();

        let mut schedule = Schedule::default();
        schedule.add_systems(recompute_system::<Cunning, ()>);
        schedule.run(&mut world);

        assert_eq!(
            world.get::<Final<Cunning>>(actor).unwrap().value(),
            Milli::from_int(8),
            "2 × 4 = 8，配置资源参与公式"
        );
    }
}
