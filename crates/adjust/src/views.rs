//! ECS 视图：关系组上的 `Adjust<T>` 读取。

use bevy_ecs::prelude::*;
use bevy_ecs::query::{NestedQuery, QueryData};

use crate::modifier::{Adjust, Modifier};
use crate::relations::EntitySpec;

/// 关系组 `R` 上的 `Adjust<T>` 读取视图。
#[derive(QueryData)]
pub struct Adjusts<R, T>
where
    R: EntitySpec,
    T: Component,
{
    source: R::Data,
    adjusts: NestedQuery<&'static Adjust<T>>,
}

impl<'w, 's, R, T> AdjustsItem<'w, 's, R, T>
where
    R: EntitySpec,
    T: Component,
{
    /// 关系目标上的全部修正（来源缺组件时自动跳过）。
    pub fn modifiers(&self) -> impl Iterator<Item = Modifier> + '_ {
        let entities = <R as EntitySpec>::iter(&self.source);
        self.adjusts
            .iter_many(entities)
            .flatten()
            .map(|adjust| adjust.modifier())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::schedule::Schedule;
    use value::{Factor, Milli};

    #[derive(Component)]
    struct Strength;

    #[derive(Component)]
    #[relationship(relationship_target = Equipment)]
    struct EquipOf(Entity);

    #[derive(Component, Default)]
    #[relationship_target(relationship = EquipOf)]
    struct Equipment(Vec<Entity>);

    #[derive(Resource, Default)]
    struct Collected(Vec<Modifier>);

    fn collect(query: Query<Adjusts<(Equipment,), Strength>>, mut collected: ResMut<Collected>) {
        for item in &query {
            collected.0.extend(item.modifiers());
        }
    }

    #[test]
    fn collects_modifiers_from_relation_targets() {
        let mut world = World::new();
        world.init_resource::<Collected>();
        let actor = world.spawn(Equipment::default()).id();
        world.spawn((EquipOf(actor), Adjust::<Strength>::flat(Milli::from_int(5))));
        world.spawn((
            EquipOf(actor),
            Adjust::<Strength>::incr(Factor::percent(50)),
        ));
        world.flush();

        let mut schedule = Schedule::default();
        schedule.add_systems(collect);
        schedule.run(&mut world);

        let collected = &world.resource::<Collected>().0;
        assert_eq!(collected.len(), 2);
        assert!(collected.contains(&Modifier::Flat(Milli::from_int(5))));
        assert!(collected.contains(&Modifier::Incr(Factor::percent(50))));
    }
}
