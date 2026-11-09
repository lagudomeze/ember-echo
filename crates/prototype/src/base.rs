use std::marker::PhantomData;

use bevy_ecs::{
    prelude::*,
    query::{IterQueryData, QueryData, QueryFilter},
    relationship::{RelationshipSourceCollection, RelationshipTarget},
    schedule::Schedule,
};
use variadics_please::all_tuples_enumerated;

use crate::value::{Factor, Value, default_accumulator};

#[derive(Debug, Component, Clone, Copy)]
pub enum Adjust<T: Component> {
    Flat(Value, PhantomData<T>),
    Incr(Factor, PhantomData<T>),
    More(Factor, PhantomData<T>),
}

pub trait AdjustSources {
    type QueryData: IterQueryData;

    type QueryFilter: QueryFilter;

    fn iter<'w, 's>(
        _data: &<Self::QueryData as QueryData>::Item<'w, 's>,
    ) -> impl Iterator<Item = Entity> {
        std::iter::empty()
    }
}

macro_rules! impl_relation_source {
    ($(($n:tt, $T:ident)),*) => {
        impl<$($T),*> AdjustSources for ($($T,)*) where $($T:RelationshipTarget,)* {
            type QueryData = ($(&'static $T,)*);
            type QueryFilter = Or<($(Changed<$T>,)*)>;

            fn iter<'w, 's>(_data: &<Self::QueryData as QueryData>::Item<'w, 's>) -> impl Iterator<Item = Entity> {
                let iter = std::iter::empty();

                $(
                    let iter = _data.$n.collection().iter().chain(iter);
                )*

                iter
            }
        }
    }
}

all_tuples_enumerated!(impl_relation_source, 1, 15, T);

/// 没有任何关系来源的标记：保证空元组的过滤器**永不匹配**。
///
/// 不能直接给 `()` 用 `Or<()>`——空 `Or` 恒为真，会导致每帧重算。
#[derive(Component)]
pub struct NoAdjustSources;

impl AdjustSources for () {
    type QueryData = ();
    type QueryFilter = With<NoAdjustSources>;
}

#[derive(Debug, Component, Clone, Copy)]
pub struct Final<T: Component> {
    marker: PhantomData<T>,
    val: Value,
}

impl<T: Component> Default for Final<T> {
    fn default() -> Self {
        Self {
            marker: Default::default(),
            val: Default::default(),
        }
    }
}

impl<T: Component> Final<T> {
    pub const fn val(&self) -> &Value {
        &self.val
    }

    /// 直接构造缓存值（测试 / 初始化用；正常流程由 recompute 写入）。
    pub const fn from_value(val: Value) -> Self {
        Self {
            marker: PhantomData,
            val,
        }
    }
}

/// 基础属性的原始值。基础属性本身是 ZST 描述符，数据统一放这里。
#[derive(Debug, Component, Clone, Copy)]
pub struct Raw<T: BaseStat> {
    value: Value,
    marker: PhantomData<T>,
}

impl<T: BaseStat> Raw<T> {
    pub const fn new(value: Value) -> Self {
        Self {
            value,
            marker: PhantomData,
        }
    }

    pub const fn get(&self) -> &Value {
        &self.value
    }

    pub fn set(&mut self, value: Value) {
        self.value = value;
    }
}

/// `Final<T>` 的可写视图：同时持有 `Final<T>` 的 `&mut` 和 `AdjustSources` 的查询数据。
///
/// 对外只暴露 [`FinalMutItem::recompute`] / [`FinalMutItem::val`]；
/// base 由调用方计算，这里只负责“收集 Adjust → 累加 → 值没变不写”。
#[derive(QueryData)]
#[query_data(mutable)]
pub struct FinalMut<T: Component, R: AdjustSources> {
    resolved: &'static mut Final<T>,
    relations: R::QueryData,
}

impl<'w, 's, T: Component, R: AdjustSources> FinalMutItem<'w, 's, T, R> {
    pub fn recompute(&mut self, adjusts: Query<&Adjust<T>>, base: &Value) {
        let entities = R::iter(&self.relations);

        let mut accumulator = default_accumulator();
        for adjust in adjusts.iter_many(entities).flatten() {
            match adjust {
                Adjust::Flat(value, ..) => accumulator.add_flat(*value),
                Adjust::Incr(factor, ..) => accumulator.add_incr(*factor),
                Adjust::More(factor, ..) => accumulator.mul_more(*factor),
            };
        }

        let next = accumulator.apply(base);

        // 值没变就不写：否则每次重算都会把 Changed 置脏，级联唤醒下游
        if *self.resolved.val() != next {
            self.resolved.val = next;
        }
    }

    /// 当前解析后的值。
    pub fn val(&self) -> &Value {
        self.resolved.val()
    }
}

/// 基础属性重算视图：raw + FinalMut。
#[derive(QueryData)]
#[query_data(mutable)]
pub struct BaseStatMut<T: BaseStat> {
    pub raw: &'static Raw<T>,
    pub final_value: FinalMut<T, <T as BaseStat>::AdjustSources>,
}

type BaseStatChanged<T> = Or<(
    Changed<Raw<T>>,
    <<T as BaseStat>::AdjustSources as AdjustSources>::QueryFilter,
)>;

#[derive(QueryFilter)]
pub struct BaseStatFilter<T: BaseStat> {
    with_final: With<Final<T>>,
    changed: BaseStatChanged<T>,
}

/// [`BaseStat::bundle`] 的产物：marker + 原始值 + 最终值。
#[derive(Debug, Bundle, Clone, Copy)]
pub struct BaseBundle<T: BaseStat> {
    /// ZST marker（同时也是过滤条件）。
    pub marker: T,
    /// 原始值（装备/成长直接改这里）。
    pub raw: Raw<T>,
    /// 解析后的最终值（由 [`BaseStat::recompute`] 写）。
    pub resolved: Final<T>,
}

/// 基础属性：自身是 ZST marker，原始值在 [`Raw<Self>`]，最终值在 [`Final<Self>`]。
pub trait BaseStat: Component + Sized {
    type AdjustSources: AdjustSources;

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
    /// 返回具名类型而不是 `impl Bundle`：调用方需要它是 `Clone` 才能塞进
    /// 场景模板（`ResolvedScene::push_bundle_template`），而 `impl Bundle`
    /// 不携带 `Clone` 约束。
    fn bundle(raw: Value) -> BaseBundle<Self>
    where
        Self: Default,
    {
        BaseBundle {
            marker: Self::default(),
            raw: Raw::<Self>::new(raw),
            resolved: Final::<Self>::from_value(raw),
        }
    }

    fn recompute(
        mut query: Query<BaseStatMut<Self>, BaseStatFilter<Self>>,
        adjusts: Query<&Adjust<Self>>,
    ) {
        for mut view in &mut query {
            let base = *view.raw.get();
            view.final_value.recompute(adjusts, &base);
        }
    }

    /// 把本类型的重算系统注册到一个 Schedule。
    fn register(schedule: &mut Schedule) {
        schedule.add_systems(Self::recompute);
    }
}
