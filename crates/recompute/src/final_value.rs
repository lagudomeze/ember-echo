//! 最终值缓存组件。

use core::marker::PhantomData;

use bevy_ecs::prelude::*;
use value::Milli;

/// 派生值的最终值缓存。`T` 是派生值的标记。
///
/// 初值 0；只对外暴露读取，写入由 [`crate::ComputedMut::recompute`] 负责。
#[derive(Component, Debug, Clone, Copy)]
pub struct Final<T: Component> {
    value: Milli,
    marker: PhantomData<T>,
}

impl<T: Component> Default for Final<T> {
    fn default() -> Self {
        Self {
            value: Milli::ZERO,
            marker: PhantomData,
        }
    }
}

impl<T: Component> Final<T> {
    pub const fn new(value: Milli) -> Self {
        Self {
            value,
            marker: PhantomData,
        }
    }

    pub const fn value(&self) -> Milli {
        self.value
    }

    pub(crate) fn set(&mut self, value: Milli) {
        self.value = value;
    }
}
