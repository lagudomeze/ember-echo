//! 关系组：元组的实体枚举、变更过滤与 `on_remove` 钩子。

use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter, ReadOnlyQueryData};
use bevy_ecs::relationship::{RelationshipSourceCollection, RelationshipTarget};
use bevy_ecs::world::{DeferredWorld, World};
use variadics_please::all_tuples_enumerated;

/// 关系组：查询项（`Data`）、变更过滤器（`Filter`）与实体迭代。
///
/// 类型是关系目标元组本身，例如 `(Equipment,)`；查询项是 `(&'static Equipment,)`。
pub trait EntitySpec {
    type Data: ReadOnlyQueryData;
    type Filter: QueryFilter;

    /// 把元组里每个 `RelationshipTarget` 的集合展开成实体迭代。
    fn iter<'w, 's>(item: &<Self::Data as QueryData>::Item<'w, 's>)
    -> impl Iterator<Item = Entity>;
}

macro_rules! impl_entity_spec_for_relation_tuple {
    ($(($n:tt, $T:ident)),*) => {
        impl<$($T),*> EntitySpec for ($($T,)*) where $($T:RelationshipTarget,)* {
            type Data = ($(&'static $T,)*);
            type Filter = Or<($(Changed<$T>,)*)>;

            fn iter<'w, 's>(item: &<Self::Data as QueryData>::Item<'w, 's>) -> impl Iterator<Item = Entity> {
                let iter = std::iter::empty();

                $(
                    let iter = item.$n.collection().iter().chain(iter);
                )*

                iter
            }
        }
    }
}

all_tuples_enumerated!(impl_entity_spec_for_relation_tuple, 1, 15, T);

/// 没有修正来源：没有集合可变化，过滤器 `Or<()>` 永不匹配。
impl EntitySpec for () {
    type Data = ();
    type Filter = Or<()>;

    fn iter<'w, 's>(_: &<Self::Data as QueryData>::Item<'w, 's>) -> impl Iterator<Item = Entity> {
        std::iter::empty()
    }
}

/// 关系组对应的变更过滤器（放在系统 `Query` 的 filter 位置）。
pub type RelationFilter<R> = <R as EntitySpec>::Filter;

/// `RelationshipTarget` 的 `on_remove` 钩子：集合变空被删时，补一个空集合回来。
///
/// 通过类型上的注解挂载（推荐，自动、无启动顺序问题）：
///
/// ```
/// # use bevy_ecs::prelude::*;
/// # #[derive(Component)] #[relationship(relationship_target = Owners)]
/// # struct OwnerOf(Entity);
/// #[derive(Component, Default)]
/// #[relationship_target(relationship = OwnerOf)]
/// #[component(on_remove = adjust::restore_empty::<Owners>)]
/// struct Owners(Vec<Entity>);
/// ```
///
/// 用 `queue_silenced` + 实体存在性检查：如果 owner 本身正在被 despawn，
/// 这条补组件命令直接跳过，不会报 "entity despawned" 错误。
pub fn restore_empty<T>(mut world: DeferredWorld, context: HookContext)
where
    T: RelationshipTarget + Default,
{
    let entity = context.entity;
    world.commands().queue_silenced(move |world: &mut World| {
        if let Ok(mut entity_mut) = world.get_entity_mut(entity)
            && entity_mut.get::<T>().is_none()
        {
            entity_mut.insert(T::default());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Component)]
    #[relationship(relationship_target = Owners)]
    struct OwnerOf(Entity);

    #[derive(Component, Default)]
    #[relationship_target(relationship = OwnerOf)]
    #[component(on_remove = restore_empty::<Owners>)]
    struct Owners(Vec<Entity>);

    #[derive(Component)]
    #[relationship(relationship_target = Slots)]
    struct SlotOf(Entity);

    #[derive(Component, Default)]
    #[relationship_target(relationship = SlotOf)]
    #[component(on_remove = restore_empty::<Slots>)]
    struct Slots(Vec<Entity>);

    #[test]
    fn entity_iter_expands_every_collection() {
        let mut world = World::new();
        let first = world.spawn_empty().id();
        let second = world.spawn_empty().id();

        let owners = Owners(vec![first]);
        let slots = Slots(vec![second]);
        let pair = (&owners, &slots);
        let mut entities: Vec<Entity> = <(Owners, Slots) as EntitySpec>::iter(&pair).collect();
        entities.sort();

        let mut expected = vec![first, second];
        expected.sort();
        assert_eq!(entities, expected);

        let empty: () = ();
        assert_eq!(<() as EntitySpec>::iter(&empty).count(), 0);
    }

    #[test]
    fn annotated_hook_restores_empty_collection() {
        let mut world = World::new();

        let owner = world.spawn(Owners::default()).id();
        let child = world.spawn(OwnerOf(owner)).id();
        world.flush();
        assert_eq!(
            world.get::<Owners>(owner).map(|owners| owners.0.len()),
            Some(1)
        );

        world.despawn(child);
        world.flush();
        assert!(
            world.get::<Owners>(owner).is_some(),
            "钩子应补回空集合，而不是把组件删掉"
        );
        assert_eq!(
            world.get::<Owners>(owner).map(|owners| owners.0.len()),
            Some(0)
        );
    }
}
