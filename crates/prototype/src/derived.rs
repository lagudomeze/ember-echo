use bevy_ecs::{
    prelude::*,
    query::{IterQueryData, QueryData, QueryFilter},
    schedule::Schedule,
};
use variadics_please::all_tuples_enumerated;

use crate::{
    resolve::{Adjust, AdjustSources, BaseStat, Final, FinalViewMut},
    value::Value,
};

pub trait InputSources {
    type QueryData: IterQueryData;
    type QueryFilter: QueryFilter;
}

macro_rules! impl_inputs {
    ($(($n:tt, $T:ident)),*) => {
        impl<$($T: BaseStat),*> InputSources for ($($T,)*) {
            type QueryData = ($(&'static Final<$T>,)*);
            type QueryFilter = Or<($(Changed<Final<$T>>,)*)>;
        }
    };
}

all_tuples_enumerated!(impl_inputs, 1, 15, T);

/// 不需要参数的公式用它。
#[derive(Resource, Default)]
pub struct NoParams;

#[derive(QueryData)]
#[query_data(mutable)]
pub struct ComputedViewMut<T: Computed> {
    this: &'static T,
    resolved: FinalViewMut<T, T::AdjustSources>,
    inputs: <T::InputSources as InputSources>::QueryData,
}

type ComputedChanged<T> = Or<(
    <<T as Computed>::AdjustSources as AdjustSources>::QueryFilter,
    <<T as Computed>::InputSources as InputSources>::QueryFilter,
)>;

#[derive(QueryFilter)]
pub struct ComputedFilter<T: Computed> {
    with_resolved: With<Final<T>>,
    changed: ComputedChanged<T>,
}

impl<'w, 's, T> ComputedViewMutItem<'w, 's, T>
where
    T: Computed,
{
    /// 计算 base、写 `Final`，然后调用 `after`（用于同一系统内联动其他组件）。
    pub fn recompute_with<F>(
        self,
        adjusts: Query<&Adjust<T>>,
        params: &T::Params,
        after: F,
    ) -> Value
    where
        F: FnOnce(&Value),
    {
        let base = T::base(self.inputs, params);
        let mut resolved = self.resolved;
        resolved.recompute(adjusts, &base);
        let value = *resolved.val();
        after(&value);
        value
    }
}

pub trait Computed: Component + Sized {
    type AdjustSources: AdjustSources;
    /// 自身输入：一组属性缓存。
    type InputSources: InputSources;
    /// 公式参数；不需要就填 [`NoParams`]。
    type Params: Resource;

    fn base<'w, 's>(
        inputs: <<Self::InputSources as InputSources>::QueryData as QueryData>::Item<'w, 's>,
        params: &Self::Params,
    ) -> Value;

    fn bundle(self) -> impl Bundle {
        (Final::<Self>::default(), self)
    }

    fn recompute(
        params: Res<Self::Params>,
        mut query: Query<ComputedViewMut<Self>, ComputedFilter<Self>>,
        adjusts: Query<&Adjust<Self>>,
    ) {
        for mut dvm in query.iter_mut() {
            let base = Self::base(dvm.inputs, &params);
            dvm.resolved.recompute(adjusts, &base);
        }
    }

    /// 把本类型的重算系统注册到一个 Schedule。
    fn register(schedule: &mut Schedule) {
        schedule.add_systems(Self::recompute);
    }
}
