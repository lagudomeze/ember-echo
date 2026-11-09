use bevy_ecs::{
    prelude::*,
    query::{IterQueryData, QueryData, QueryFilter},
    schedule::Schedule,
};
use variadics_please::all_tuples_enumerated;

use crate::{
    base::{Adjust, AdjustSources, Final, FinalMut},
    value::Value,
};

/// 二级属性的输入：任意能提供 `Final<T>` 的类型。
///
/// `T` 不要求是 [`BaseStat`]；因此 `Computed` 也可以依赖另一个 `Computed`。
/// 调度顺序必须按依赖拓扑排列，prototype 不做环检测。
pub trait InputSources {
    type QueryData: IterQueryData;
    type QueryFilter: QueryFilter;
}

macro_rules! impl_inputs {
    ($(($n:tt, $T:ident)),*) => {
        impl<$($T),*> InputSources for ($($T,)*)
        where
            $($T: Component,)*
        {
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
pub struct ComputedMut<T: Computed> {
    this: &'static T,
    resolved: FinalMut<T, T::AdjustSources>,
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

impl<'w, 's, T> ComputedMutItem<'w, 's, T>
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

/// [`Computed::bundle`] 的产物：marker + 最终值缓存。
#[derive(Debug, Bundle, Clone, Copy)]
pub struct ComputedBundle<T: Computed> {
    /// 最终值缓存。
    pub resolved: Final<T>,
    /// ZST marker（同时也是过滤条件）。
    pub marker: T,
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

    /// marker + 最终值缓存（初值 0，由 [`Computed::recompute`] 写入）。
    fn bundle(self) -> ComputedBundle<Self> {
        ComputedBundle {
            resolved: Final::<Self>::default(),
            marker: self,
        }
    }

    fn recompute(
        params: Res<Self::Params>,
        mut query: Query<ComputedMut<Self>, ComputedFilter<Self>>,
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

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::schedule::Schedule;

    use crate::base::{BaseStat, Final};
    use crate::value::{Factor, Value};

    #[derive(Component, Default, Debug, Clone, Copy)]
    struct Strength;

    impl BaseStat for Strength {
        type AdjustSources = ();
    }

    #[derive(Component, Debug, Clone, Copy)]
    struct Double;

    impl Computed for Double {
        type AdjustSources = ();
        type InputSources = (Strength,);
        type Params = NoParams;

        fn base(inputs: (&Final<Strength>,), _params: &NoParams) -> Value {
            let (strength,) = inputs;
            Value::from_raw(Factor::new(200).apply(strength.val().raw()))
        }
    }

    #[derive(Component, Debug, Clone, Copy)]
    struct Triple;

    impl Computed for Triple {
        type AdjustSources = ();
        type InputSources = (Double,);
        type Params = NoParams;

        fn base(inputs: (&Final<Double>,), _params: &NoParams) -> Value {
            let (double,) = inputs;
            Value::from_raw(Factor::new(300).apply(double.val().raw()))
        }
    }

    #[test]
    fn computed_can_depend_on_computed() {
        let mut world = World::new();
        world.insert_resource(NoParams);

        let entity = world
            .spawn((
                Strength::bundle(Value::from_int(10)),
                Double.bundle(),
                Triple.bundle(),
            ))
            .id();

        let mut schedule = Schedule::default();
        schedule.add_systems((Strength::recompute, Double::recompute, Triple::recompute).chain());
        schedule.run(&mut world);

        assert_eq!(
            *world.get::<Final<Double>>(entity).unwrap().val(),
            Value::from_int(20)
        );
        assert_eq!(
            *world.get::<Final<Triple>>(entity).unwrap().val(),
            Value::from_int(60)
        );
    }
}
