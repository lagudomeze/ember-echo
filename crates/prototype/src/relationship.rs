//! 关系组件辅助：空集合保留钩子 + 关系组的实体枚举/变更过滤。
//!
//! ## 为什么需要这个
//!
//! Bevy 的 `RelationshipTarget`（自定义关系也一样）在集合**变空时会把组件本身删掉**
//! （`bevy_ecs::relationship` 的 `on_discard` 钩子）。对"缓存 + 变更检测"的系统来说
//! 这是个坑：
//!
//! - 组件被删掉后，`Changed<Targets>` 过滤器匹配不到（组件都没了）；
//! - 于是"最后一个子实体被移除"这件事**不会触发**依赖它的重算，缓存就变脏。
//!
//! 修法：给目标组件装一个 `on_remove` 钩子，发现它被删就补一个**空集合**回来。
//! 这样组件始终存在，`Changed` 能正常触发，查询也始终能匹配。
//!
//! ## 用法
//!
//! 在自定义的 `RelationshipTarget` 上加一行 `#[component(on_remove = ...)]`：
//!
//! ```
//! use bevy_ecs::prelude::*;
//! use prototype::relationship::restore_empty;
//!
//! #[derive(Component)]
//! #[relationship(relationship_target = Owners)]
//! struct OwnerOf(Entity);
//!
//! #[derive(Component, Default)]
//! #[relationship_target(relationship = OwnerOf)]
//! #[component(on_remove = restore_empty::<Owners>)]
//! struct Owners(Vec<Entity>);
//! ```

use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::{Changed, Entity, Or};
use bevy_ecs::query::{QueryData, QueryFilter};
use bevy_ecs::relationship::{RelationshipSourceCollection, RelationshipTarget};
use bevy_ecs::world::{DeferredWorld, World};
use variadics_please::all_tuples_enumerated;

/// `RelationshipTarget` 的 `on_remove` 钩子：集合变空被删时，补一个空集合回来。
///
/// 用 `queue_silenced` + 实体存在性检查：如果 owner 本身正在被 despawn，
/// 这条补组件命令直接跳过，不会报"entity despawned"错误。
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

// ---------------------------------------------------------------------------
// 关系组的实体枚举
// ---------------------------------------------------------------------------

/// 关系组：把一组 `RelationshipTarget` 的集合展开成实体迭代。
///
/// item 类型形如 `(&Equipment,)`；`Filter` 是对应集合的变更过滤。
pub trait EntityIter {
    type Filter: QueryFilter;
    fn iter(&self) -> impl Iterator<Item = Entity>;
}

macro_rules! impl_entity_iter_for_relation_tuple {
    ($(($n:tt, $T:ident)),*) => {
        impl<'a, $($T),*> EntityIter for ($(&'a $T,)*) where $($T:RelationshipTarget,)* {
            type Filter = Or<($(Changed<$T>,)*)>;

            fn iter(&self) -> impl Iterator<Item = Entity> {
                let iter = std::iter::empty();

                $(
                    let iter = self.$n.collection().iter().chain(iter);
                )*

                iter
            }
        }
    }
}

all_tuples_enumerated!(impl_entity_iter_for_relation_tuple, 1, 15, T);

/// 没有修正来源：没有集合可变化，过滤器 `Or<()>` 永不匹配。
impl EntityIter for () {
    type Filter = Or<()>;

    fn iter(&self) -> impl Iterator<Item = Entity> {
        std::iter::empty()
    }
}

/// 关系目标集合的变更过滤（放在系统 `Query` 的 filter 位置）。
///
/// `'static` 只是类型层占位：过滤器不持有数据，实际运行时会用系统的生命周期。
pub type RelationFilter<R> =
    <<<R as QueryData>::ReadOnly as QueryData>::Item<'static, 'static> as EntityIter>::Filter;

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::*;

    #[derive(Component)]
    #[relationship(relationship_target = Owners)]
    struct OwnerOf(Entity);

    #[derive(Component, Default)]
    #[relationship_target(relationship = OwnerOf)]
    #[component(on_remove = restore_empty::<Owners>)]
    struct Owners(Vec<Entity>);

    #[test]
    fn empty_target_survives_last_child_removal() {
        let mut world = World::new();

        let owner = world.spawn_empty().id();
        let child = world.spawn(OwnerOf(owner)).id();
        world.flush();
        assert_eq!(world.get::<Owners>(owner).map(Owners::len), Some(1));

        // 删掉最后一个子实体 → 默认 Bevy 会把 Owners 一起删掉
        world.despawn(child);
        world.flush();

        let owners = world.get::<Owners>(owner).expect("钩子应补回空的目标组件");
        assert_eq!(owners.len(), 0);
    }

    #[test]
    fn target_persists_across_add_remove_cycles() {
        let mut world = World::new();
        let owner = world.spawn_empty().id();
        world.flush();

        for _ in 0..3 {
            let child = world.spawn(OwnerOf(owner)).id();
            world.flush();
            assert_eq!(world.get::<Owners>(owner).map(Owners::len), Some(1));

            world.despawn(child);
            world.flush();
            assert_eq!(
                world.get::<Owners>(owner).map(Owners::len),
                Some(0),
                "每轮清空后都应保留空集合"
            );
        }
    }

    #[test]
    fn owner_despawn_does_not_panic() {
        let mut world = World::new();
        let owner = world.spawn_empty().id();
        world.spawn(OwnerOf(owner));
        world.flush();

        world.despawn(owner);
        world.flush();
        // 只要不 panic 就算通过：entity 已经不在，补组件命令应安全跳过
    }
}
