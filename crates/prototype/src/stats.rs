use std::marker::PhantomData;

use bevy_ecs::{
    bundle::Bundle,
    component::Component,
    entity::Entity,
    query::{Changed, IterQueryData, Or, QueryData, QueryFilter, With},
    relationship::{RelationshipSourceCollection, RelationshipTarget},
    resource::Resource,
    system::{Query, Res},
};
use variadics_please::all_tuples_enumerated;

use crate::value::{Factor, Value, default_accumulator};

#[derive(Debug, Component, Clone, Copy)]
pub struct Resolved<T> {
    marker: PhantomData<T>,
    val: Value,
}

impl<T> Default for Resolved<T> {
    fn default() -> Self {
        Self {
            marker: PhantomData,
            val: Value::ZERO,
        }
    }
}

impl<T> Resolved<T> {
    pub const fn val(&self) -> &Value {
        &self.val
    }

    pub const fn from(val: Value) -> Self {
        Self {
            marker: PhantomData,
            val,
        }
    }
}

#[derive(Debug, Component, Clone, Copy)]
pub enum Adjust<T> {
    Flat(Value, PhantomData<T>),
    Incr(Factor, PhantomData<T>),
    More(Factor, PhantomData<T>),
}

pub trait RelationTargets {
    type QueryData: IterQueryData;

    type QueryFilter: QueryFilter;

    fn iter<'w, 's>(
        data: <Self::QueryData as QueryData>::Item<'w, 's>,
    ) -> impl Iterator<Item = Entity>;
}

macro_rules! impl_relation_targets {
    ($(($n:tt, $T:ident)),*) => {

        impl<$($T),*> RelationTargets for ($($T,)*) where $($T:RelationshipTarget,)* {
            type QueryData = ($(&'static $T,)*);
            type QueryFilter = Or<($(Changed<$T>,)*)>;

            fn iter<'w, 's>(_data: <Self::QueryData as QueryData>::Item<'w, 's>) -> impl Iterator<Item = Entity> {
                let iter = std::iter::empty();

                $(
                    let iter = _data.$n.collection().iter().chain(iter);
                )*

                iter
            }
        }
    };
}

all_tuples_enumerated!(impl_relation_targets, 1, 10, T);

/// 没有任何关系来源的标记：保证空元组的过滤器**永不匹配**。
///
/// 不能直接给 `()` 用 `Or<()>`——空 `Or` 恒为真，会导致每帧重算。
#[derive(Component)]
pub struct NoRelations;

impl RelationTargets for () {
    type QueryData = ();
    type QueryFilter = With<NoRelations>;

    fn iter<'w, 's>(
        _data: <Self::QueryData as QueryData>::Item<'w, 's>,
    ) -> impl Iterator<Item = Entity> {
        std::iter::empty()
    }
}

pub trait Stat: Component + Sized {
    type RelationTargets: RelationTargets;

    fn with_resolved_bundle(self) -> impl Bundle {
        (Resolved::<Self>::from(*self.get()), self)
    }

    fn recompute(
        mut query: Query<
            (
                &mut Resolved<Self>,
                &Self,
                <Self::RelationTargets as RelationTargets>::QueryData,
            ),
            Or<(
                Changed<Self>,
                <Self::RelationTargets as RelationTargets>::QueryFilter,
            )>,
        >,
        adjusts: Query<&Adjust<Self>>,
    ) {
        for (mut resolved, this, relations) in query.iter_mut() {
            let entities = <Self::RelationTargets as RelationTargets>::iter(relations);

            let mut accumulator = default_accumulator();
            for result in adjusts.iter_many(entities) {
                if let Ok(adjust) = result {
                    match adjust {
                        Adjust::Flat(value, ..) => accumulator.add_flat(*value),
                        Adjust::Incr(factor, ..) => accumulator.add_incr(*factor),
                        Adjust::More(factor, ..) => accumulator.mul_more(*factor),
                    };
                }
            }
            let next = accumulator.apply(this.get());

            // 值没变就不写：否则每次重算都会把 Changed 置脏，级联唤醒下游
            if *resolved.val() != next {
                resolved.val = next;
            }
        }
    }

    fn get(&self) -> &Value;

    fn set(&mut self, val: &Value);
}





// ---------------------------------------------------------------------------
// 二级属性
// ---------------------------------------------------------------------------

/// 二级属性的输入：一组属性（读它们的 [`Resolved`] 缓存）。
///
/// 实现为"属性类型的元组"，例如 `(Strength, Agility)`：
///
/// - `QueryData`：`(&Resolved<Strength>, &Resolved<Agility>)`
/// - `QueryFilter`：任一输入属性的缓存变化
pub trait InputGroup {
    type QueryData: QueryData + IterQueryData;
    type QueryFilter: QueryFilter;
}

macro_rules! impl_input_group {
    ($(($n:tt, $T:ident)),*) => {
        impl<$($T: Stat),*> InputGroup for ($($T,)*) {
            type QueryData = ($(&'static Resolved<$T>,)*);
            type QueryFilter = Or<($(Changed<Resolved<$T>>,)*)>;
        }
    };
}

all_tuples_enumerated!(impl_input_group, 1, 10, T);

/// 不需要参数的公式用它。
#[derive(Resource, Default)]
pub struct NoParams;

/// 二级属性：由"自身其他属性 + 关系修正"算出，**自己不保存值**。
///
/// 与 [`Stat`] 的区别：
///
/// - 组件本身是零大小标记，值只在 [`Resolved<Self>`] 缓存里；
/// - 没有 base、没有 `set`：base 每次重算现算，算完就丢；
/// - 输入只能是 [`Stat`]，不能依赖另一个二级属性（避免环；ToME4 也没有）。
///
/// 公式参数 `Params` 是数据驱动的（可从资产加载 → 构建 Resource → 这里读），
/// 调参不需要重新编译。
pub trait Derived: Component + Sized {
    /// 修正来源（与 Stat 相同）。
    type Relations: RelationTargets;
    /// 自身输入：一组属性缓存。
    type Inputs: InputGroup;
    /// 公式参数；不需要就填 [`NoParams`]。
    type Params: Resource;

    /// 计算基础值——**公式由具体类型实现，trait 不定义公式**。
    fn base<'w, 's>(
        inputs: <<Self::Inputs as InputGroup>::QueryData as QueryData>::Item<'w, 's>,
        params: &Self::Params,
    ) -> Value;

    /// "标记 + 缓存"的 bundle。
    fn with_resolved(self) -> impl Bundle {
        (Resolved::<Self>::default(), self)
    }

    /// 重算系统：base → 累加修正 → 写缓存（值没变不写）。
    fn recompute(
        params: Res<Self::Params>,
        mut query: Query<
            (
                &mut Resolved<Self>,
                <Self::Inputs as InputGroup>::QueryData,
                <Self::Relations as RelationTargets>::QueryData,
            ),
            Or<(
                <Self::Inputs as InputGroup>::QueryFilter,
                <Self::Relations as RelationTargets>::QueryFilter,
            )>,
        >,
        adjusts: Query<&Adjust<Self>>,
    ) {
        for (mut resolved, inputs, relations) in query.iter_mut() {
            let base = Self::base(inputs, &params);

            let mut accumulator = default_accumulator();
            for result in adjusts.iter_many(<Self::Relations as RelationTargets>::iter(relations)) {
                if let Ok(adjust) = result {
                    match adjust {
                        Adjust::Flat(value, ..) => accumulator.add_flat(*value),
                        Adjust::Incr(factor, ..) => accumulator.add_incr(*factor),
                        Adjust::More(factor, ..) => accumulator.mul_more(*factor),
                    };
                }
            }

            let next = accumulator.apply(&base);
            if *resolved.val() != next {
                resolved.val = next;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::*;
    use bevy_ecs::schedule::Schedule;

    // --- 一个最简 Stat：力量 -------------------------------------------------

    #[derive(Component, Debug, Clone, Copy)]
    struct Strength(Value);

    impl Stat for Strength {
        type RelationTargets = ();

        fn get(&self) -> &Value {
            &self.0
        }

        fn set(&mut self, val: &Value) {
            self.0 = *val;
        }
    }

    /// 公式：最大生命 = 力量 ×10
    fn hp_from_strength<'w, 's>(inputs: (&'w Resolved<Strength>,)) -> Value {
        let (strength,) = inputs;
        Value::from_raw(Factor::new(1_000).apply(strength.val().raw()))
    }

    fn run<D: Derived>(world: &mut World) {
        let mut schedule = Schedule::default();
        schedule.add_systems(D::recompute);
        schedule.run(world);
    }

    // --- 不带装备的二级属性 -------------------------------------------------

    #[derive(Component, Debug)]
    struct MaxHp;

    impl Derived for MaxHp {
        type Relations = ();
        type Inputs = (Strength,);
        type Params = NoParams;

        fn base<'w, 's>(
            inputs: <<Self::Inputs as InputGroup>::QueryData as QueryData>::Item<'w, 's>,
            _params: &NoParams,
        ) -> Value {
            hp_from_strength(inputs)
        }
    }

    #[test]
    fn derived_is_computed_from_inputs() {
        let mut world = World::new();
        world.insert_resource(NoParams);

        let entity = world
            .spawn((
                Strength(Value::from_int(12)),
                Resolved::<Strength>::from(Value::from_int(12)),
                Resolved::<MaxHp>::default(),
                MaxHp,
            ))
            .id();

        run::<MaxHp>(&mut world);

        assert_eq!(
            *world.get::<Resolved<MaxHp>>(entity).unwrap().val(),
            Value::from_int(120),
            "12 力量 → 120 生命"
        );
    }

    #[test]
    fn input_change_triggers_recompute() {
        let mut world = World::new();
        world.insert_resource(NoParams);

        let entity = world
            .spawn((
                Strength(Value::from_int(12)),
                Resolved::<Strength>::from(Value::from_int(12)),
                Resolved::<MaxHp>::default(),
                MaxHp,
            ))
            .id();

        run::<MaxHp>(&mut world);
        assert_eq!(
            *world.get::<Resolved<MaxHp>>(entity).unwrap().val(),
            Value::from_int(120)
        );

        // 输入缓存变化 → 下一帧应重算
        world.get_mut::<Resolved<Strength>>(entity).unwrap().val = Value::from_int(20);
        run::<MaxHp>(&mut world);

        assert_eq!(
            *world.get::<Resolved<MaxHp>>(entity).unwrap().val(),
            Value::from_int(200)
        );
    }

    #[test]
    fn unchanged_value_does_not_dirty_cache() {
        let mut world = World::new();
        world.insert_resource(NoParams);

        let entity = world
            .spawn((
                Strength(Value::from_int(12)),
                Resolved::<Strength>::from(Value::from_int(12)),
                Resolved::<MaxHp>::default(),
                MaxHp,
            ))
            .id();

        run::<MaxHp>(&mut world);
        let before = world.get::<Resolved<MaxHp>>(entity).unwrap().val().raw();

        run::<MaxHp>(&mut world);
        let after = world.get::<Resolved<MaxHp>>(entity).unwrap().val().raw();

        assert_eq!(before, after);
    }

    // --- 带装备修正的二级属性 -----------------------------------------------

    #[derive(Component)]
    #[relationship(relationship_target = Items)]
    struct ItemOf(Entity);

    #[derive(Component, Default)]
    #[relationship_target(relationship = ItemOf)]
    #[component(on_remove = crate::relationship::restore_empty::<Items>)]
    struct Items(Vec<Entity>);

    #[derive(Component, Debug)]
    struct MaxHpWithGear;

    impl Derived for MaxHpWithGear {
        type Relations = (Items,);
        type Inputs = (Strength,);
        type Params = NoParams;

        fn base<'w, 's>(
            inputs: <<Self::Inputs as InputGroup>::QueryData as QueryData>::Item<'w, 's>,
            _params: &NoParams,
        ) -> Value {
            hp_from_strength(inputs)
        }
    }

    #[test]
    fn adjustments_from_related_entities_are_applied() {
        let mut world = World::new();
        world.insert_resource(NoParams);

        let entity = world
            .spawn((
                Strength(Value::from_int(12)),
                Resolved::<Strength>::from(Value::from_int(12)),
                Resolved::<MaxHpWithGear>::default(),
                MaxHpWithGear,
            ))
            .id();

        // 一件 +7 生命的装备
        world.spawn((
            ItemOf(entity),
            Adjust::<MaxHpWithGear>::Flat(Value::from_int(7), PhantomData),
        ));
        world.flush();

        let mut schedule = Schedule::default();
        schedule.add_systems(MaxHpWithGear::recompute);
        schedule.run(&mut world);

        assert_eq!(
            *world.get::<Resolved<MaxHpWithGear>>(entity).unwrap().val(),
            Value::from_int(127),
            "120（力量）+ 7（装备）"
        );
    }
}
