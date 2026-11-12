//! 可组合的数值视图：关系修正、输入、派生值都做成 `QueryData`，按需拼装。
//!
//! ```text
//! Adjusts<R, T>      修正来源（R 的关系目标）上的 Adjust<T>
//! AdjustsMut<R, T>   &mut Final<T> + 修正，recompute(base) 一次算完
//! ComputedMut<T, R>  上面两者 + T::Input，recompute() 里调用 T::compute_base
//! ```
//!
//! - 修正的语义约定见 [`crate::base::Adjust`]：**只在来源实体 spawn 时写，之后不可变**。
//! - 系统过滤用 [`ComputedFilter`]：输入变化 或 关系目标集合变化。
//! - `content::attributes` 的属性链仍用旧的 `computed`/`base` 抽象，迁过来之前
//!   `base::{AdjustSources, FinalMut}` 不能删；池子（`resource`）已经切到本模块。
//!
//! 每个系统可以定义自己的 `QueryData`（多个 `ComputedMut` 字段自由组合），不必复用
//! 同一个大视图；但同一个视图里不能同时出现 `&mut Final<T>` 和读 `Final<T>` 的下游
//! （bevy 访问冲突），所以属性链至少要拆成"主属性 → 派生"两个系统。

use std::marker::PhantomData;

use bevy_ecs::{
    prelude::*,
    query::{IterQueryData, NestedQuery, QueryData, QueryFilter, ReadOnlyQueryData},
    relationship::{RelationshipSourceCollection, RelationshipTarget},
};
use variadics_please::all_tuples_enumerated;

pub use crate::base::Adjust;
pub use crate::base::Final;
pub use crate::value::Value;
use crate::{Factor, value::default_accumulator};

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

pub type Filter<T> = <T as EntityIter>::Filter;

/// 关系目标集合的变更过滤（放在系统 `Query` 的 filter 位置）。
///
/// `'static` 只是类型层占位：过滤器不持有数据，实际运行时会用系统的生命周期。
pub type RelationFilter<R> =
    <<<R as QueryData>::ReadOnly as QueryData>::Item<'static, 'static> as EntityIter>::Filter;

/// `ComputedMut<T, R>` 的系统过滤器：输入变化 或 修正来源集合变化。
///
/// 注意 `Adjust<T>` 的值改动在来源实体上，这里的 `Changed` 只看集合本身；
/// 修正不可变的约定见 [`crate::base::Adjust`]。
pub type ComputedFilter<T, R> = Or<(<T as Computeable>::InputFilter, RelationFilter<R>)>;

pub trait AdjustIter<T: Component> {
    type Filter: QueryFilter;
    fn adjusts(&self) -> impl Iterator<Item = &Adjust<T>>;
}

#[derive(QueryData)]
pub struct Adjusts<R, T>
where
    R: ReadOnlyQueryData,
    T: Component,
{
    source: R,
    adjusts: NestedQuery<&'static Adjust<T>>,
}

impl<'w, 's, R, T> AdjustIter<T> for AdjustsItem<'w, 's, R, T>
where
    R: IterQueryData + ReadOnlyQueryData,
    <<R as QueryData>::ReadOnly as QueryData>::Item<'w, 's>: EntityIter,
    T: Component,
{
    type Filter = Filter<<<R as QueryData>::ReadOnly as QueryData>::Item<'w, 's>>;

    fn adjusts(&self) -> impl Iterator<Item = &Adjust<T>> {
        let entities = self.source.iter();
        self.adjusts.iter_many(entities).flatten()
    }
}

#[derive(QueryData)]
#[query_data(mutable)]
pub struct AdjustsMut<T, R>
where
    T: Component,
    R: ReadOnlyQueryData,
{
    resolved: &'static mut Final<T>,
    adjusts: Adjusts<R, T>,
}

impl<'w, 's, T, R> AdjustsMutItem<'w, 's, T, R>
where
    T: Component,
    R: ReadOnlyQueryData,
    <<R as QueryData>::ReadOnly as QueryData>::Item<'w, 's>: EntityIter,
{
    #[inline]
    pub fn recompute(&mut self, base: &Value) {
        let mut accumulator = default_accumulator();
        for adjust in self.adjusts.adjusts() {
            match adjust {
                Adjust::Flat(value, ..) => accumulator.add_flat(*value),
                Adjust::Incr(factor, ..) => accumulator.add_incr(*factor),
                Adjust::More(factor, ..) => accumulator.mul_more(*factor),
            };
        }

        let next = accumulator.apply(base);

        // 值没变就不写：否则每次重算都会把 Changed 置脏，级联唤醒下游
        if *self.resolved.val() != next {
            self.resolved.set(next);
        }
    }

    /// 当前解析后的值。
    pub fn val(&self) -> &Value {
        self.resolved.val()
    }
}

pub trait Computeable: Component {
    type Input: ReadOnlyQueryData;
    /// 输入变化时触发重算的过滤器；关系输入（`NestedQuery`）看不到跨实体变化，填 `()`。
    type InputFilter: QueryFilter;

    fn compute_base<'w, 's>(input: &<Self::Input as QueryData>::Item<'w, 's>) -> Value;
}

#[derive(QueryData)]
#[query_data(mutable)]
pub struct ComputedMut<T, R>
where
    T: Computeable,
    R: ReadOnlyQueryData,
{
    adjust: AdjustsMut<T, R>,
    inputs: T::Input,
}

impl<'w, 's, T, R> ComputedMutItem<'w, 's, T, R>
where
    T: Computeable,
    R: ReadOnlyQueryData,
{
    #[inline]
    pub fn recompute(&mut self)
    where
        <<R as QueryData>::ReadOnly as QueryData>::Item<'w, 's>: EntityIter,
    {
        let base = T::compute_base(&self.inputs);

        self.adjust.recompute(&base);
    }

    /// 当前解析后的值。
    pub fn val(&self) -> &Value
    where
        <<R as QueryData>::ReadOnly as QueryData>::Item<'w, 's>: EntityIter,
    {
        self.adjust.val()
    }
}

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Raw<T> {
    marker: PhantomData<T>,
    value: Value,
}

pub trait BaseStat: Component + Sized {
    fn flat(val: Value) -> Adjust<Self> {
        Adjust::Flat(val, PhantomData)
    }

    fn incr(val: Factor) -> Adjust<Self> {
        Adjust::Incr(val, PhantomData)
    }

    fn more(val: Factor) -> Adjust<Self> {
        Adjust::More(val, PhantomData)
    }

    /// marker + 原始值 + 最终值三个组件。
    ///
    /// 带 `Clone` 是为了能塞进场景模板（`ResolvedScene::push_bundle_template`
    /// 要求 `Template`，而 `Template` 的包装通常需要克隆）。
    fn bundle(raw: Value) -> impl Bundle + Clone
    where
        Self: Default + Clone,
    {
        (
            Self::default(),
            Raw::<Self> {
                marker: PhantomData,
                value: raw,
            },
            Final::<Self>::from_value(raw),
        )
    }
}

impl<T> Computeable for T
where
    T: BaseStat + Component,
{
    type Input = &'static Raw<Self>;
    type InputFilter = Changed<Raw<Self>>;

    #[inline]
    fn compute_base<'w, 's>(input: &<Self::Input as QueryData>::Item<'w, 's>) -> Value {
        input.value
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::schedule::Schedule;

    use super::*;

    #[derive(Component, Default, Clone, Copy)]
    struct Strength;

    impl BaseStat for Strength {}

    #[derive(Component, Default, Clone, Copy)]
    struct Agility;

    impl BaseStat for Agility {}

    /// 修正来源：`EquipOf` ←→ `Equipment`，与 content 的装备关系同形。
    #[derive(Component, Default)]
    #[relationship_target(relationship = EquipOf)]
    struct Equipment(Vec<Entity>);

    #[derive(Component)]
    #[relationship(relationship_target = Equipment)]
    struct EquipOf(Entity);

    #[derive(Component, Default, Clone, Copy)]
    struct Double;

    impl Computeable for Double {
        type Input = (&'static Final<Strength>,);
        type InputFilter = Changed<Final<Strength>>;

        fn compute_base<'w, 's>(input: &<Self::Input as QueryData>::Item<'w, 's>) -> Value {
            Value::from_raw(Factor::new(200).apply(input.0.val().raw()))
        }
    }

    /// 修正来源：本测试里就是装备集合。
    type EquipSources = (&'static Equipment,);
    type StrengthView<'w, 's> =
        Query<'w, 's, ComputedMut<Strength, EquipSources>, ComputedFilter<Strength, EquipSources>>;
    type DoubleView<'w, 's> =
        Query<'w, 's, ComputedMut<Double, EquipSources>, ComputedFilter<Double, EquipSources>>;

    fn recompute_strength(mut query: StrengthView<'_, '_>) {
        for mut item in &mut query {
            item.recompute();
        }
    }

    fn recompute_double(mut query: DoubleView<'_, '_>) {
        for mut item in &mut query {
            item.recompute();
        }
    }

    #[test]
    fn adjustment_from_relation_target_is_applied() {
        let mut world = World::new();
        let actor = world
            .spawn((Strength::bundle(Value::from_int(10)), Equipment::default()))
            .id();
        world.spawn((
            EquipOf(actor),
            Adjust::<Strength>::Flat(Value::from_int(5), PhantomData),
        ));
        world.flush();

        let mut schedule = Schedule::default();
        schedule.add_systems(recompute_strength);
        schedule.run(&mut world);

        assert_eq!(
            *world.get::<Final<Strength>>(actor).unwrap().val(),
            Value::from_int(15),
            "基础值读 Raw<Self>，再叠加关系目标上的 Adjust"
        );
    }

    #[test]
    fn derived_value_chains_off_final() {
        let mut world = World::new();
        let actor = world
            .spawn((
                Strength::bundle(Value::from_int(10)),
                (Final::<Double>::default(), Double),
                Equipment::default(),
            ))
            .id();
        world.flush();

        let mut schedule = Schedule::default();
        schedule.add_systems((recompute_strength, recompute_double).chain());
        schedule.run(&mut world);

        assert_eq!(
            *world.get::<Final<Double>>(actor).unwrap().val(),
            Value::from_int(20),
            "派生值读上游 Final，按链式顺序重算"
        );
    }

    #[derive(QueryData)]
    #[query_data(mutable)]
    struct PrimariesView {
        strength: ComputedMut<Strength, EquipSources>,
        agility: ComputedMut<Agility, EquipSources>,
    }

    type PrimariesFilter = Or<(
        ComputedFilter<Strength, EquipSources>,
        ComputedFilter<Agility, EquipSources>,
    )>;
    type PrimariesQuery<'w, 's> = Query<'w, 's, PrimariesView, PrimariesFilter>;

    fn recompute_primaries(mut query: PrimariesQuery<'_, '_>) {
        for mut item in &mut query {
            item.strength.recompute();
            item.agility.recompute();
        }
    }

    #[test]
    fn one_view_can_compose_independent_stats() {
        let mut world = World::new();
        let actor = world
            .spawn((
                Strength::bundle(Value::from_int(10)),
                Agility::bundle(Value::from_int(7)),
                Equipment::default(),
            ))
            .id();
        world.flush();

        let mut schedule = Schedule::default();
        schedule.add_systems(recompute_primaries);
        schedule.run(&mut world);

        assert_eq!(
            *world.get::<Final<Strength>>(actor).unwrap().val(),
            Value::from_int(10)
        );
        assert_eq!(
            *world.get::<Final<Agility>>(actor).unwrap().val(),
            Value::from_int(7)
        );
    }
}
