//! 无上限刻度：只存 current / target。

use core::marker::PhantomData;

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use value::Milli;

/// 刻度描述符。怎么移动由上层系统决定。
pub trait Gauge: Component {
    fn bundle(current: Milli, target: Milli) -> GaugeValue<Self>
    where
        Self: Sized,
    {
        GaugeValue::new(current, target)
    }
}

/// 刻度数据。
#[derive(Component, Debug, Clone, Copy)]
pub struct GaugeValue<P: Gauge> {
    current: Milli,
    target: Milli,
    marker: PhantomData<P>,
}

impl<P: Gauge> GaugeValue<P> {
    pub const fn new(current: Milli, target: Milli) -> Self {
        Self {
            current,
            target,
            marker: PhantomData,
        }
    }

    pub const fn current(&self) -> Milli {
        self.current
    }

    pub const fn target(&self) -> Milli {
        self.target
    }

    pub fn mut_current(&mut self) -> &mut Milli {
        &mut self.current
    }

    pub fn mut_target(&mut self) -> &mut Milli {
        &mut self.target
    }
}

#[derive(QueryData)]
pub struct GaugeView<P: Gauge> {
    value: &'static GaugeValue<P>,
}

impl<'w, 's, P: Gauge> GaugeViewItem<'w, 's, P> {
    pub fn current(&self) -> Milli {
        self.value.current()
    }

    pub fn target(&self) -> Milli {
        self.value.target()
    }

    pub fn diff(&self) -> Milli {
        self.target() - self.current()
    }

    pub fn distance(&self) -> Milli {
        let diff = self.diff();
        if diff < Milli::ZERO { -diff } else { diff }
    }

    pub fn is_at_target(&self) -> bool {
        self.current() == self.target()
    }
}

#[derive(QueryData)]
#[query_data(mutable)]
pub struct GaugeViewMut<P: Gauge> {
    value: &'static mut GaugeValue<P>,
}

impl<'w, 's, P: Gauge> GaugeViewMutItem<'w, 's, P> {
    pub fn current(&self) -> Milli {
        self.value.current()
    }

    pub fn target(&self) -> Milli {
        self.value.target()
    }

    pub fn set_current(&mut self, current: Milli) {
        *self.value.mut_current() = current;
    }

    pub fn set_target(&mut self, target: Milli) {
        *self.value.mut_target() = target;
    }

    pub fn add(&mut self, delta: Milli) {
        *self.value.mut_current() = self.value.current() + delta;
    }

    pub fn diff(&self) -> Milli {
        self.target() - self.current()
    }

    pub fn distance(&self) -> Milli {
        let diff = self.diff();
        if diff < Milli::ZERO { -diff } else { diff }
    }

    pub fn is_at_target(&self) -> bool {
        self.current() == self.target()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Component, Debug, Clone, Copy)]
    struct Equilibrium;

    impl Gauge for Equilibrium {}

    #[test]
    fn reads_and_moves_towards_target() {
        let mut world = World::new();
        world.spawn(Equilibrium::bundle(
            Milli::from_int(10),
            Milli::from_int(30),
        ));

        let mut query = world.query::<GaugeView<Equilibrium>>();
        let view = query.single(&world).unwrap();
        assert_eq!(view.current(), Milli::from_int(10));
        assert_eq!(view.target(), Milli::from_int(30));
        assert_eq!(view.diff(), Milli::from_int(20));
        assert!(!view.is_at_target());

        let mut query = world.query::<GaugeViewMut<Equilibrium>>();
        let mut view = query.single_mut(&mut world).unwrap();
        view.add(Milli::from_int(25));
        assert_eq!(view.current(), Milli::from_int(35));
        assert_eq!(view.distance(), Milli::from_int(5));
        view.set_current(Milli::from_int(30));
        assert!(view.is_at_target());
    }
}
