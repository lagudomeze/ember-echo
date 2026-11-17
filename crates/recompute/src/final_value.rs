//! 最终值缓存组件。

use core::marker::PhantomData;

use bevy_ecs::prelude::*;
use value::Milli;

/// 派生值的最终值缓存。`T` 是派生值的标记。
///
/// 初值 0；只对外暴露读取，写入由 [`crate::ComputedMut::recompute`] 负责。
#[derive(Component, Debug, Clone, Copy)]
pub struct Final<T> {
    value: Milli,
    marker: PhantomData<T>,
}

pub struct FinalTemplate<T> {
    marker: PhantomData<T>,
    pub value: i32,
}

impl<T> Default for FinalTemplate<T> {
    fn default() -> Self {
        Self {
            marker: Default::default(),
            value: Default::default(),
        }
    }
}

impl<T> Template for FinalTemplate<T> {
    type Output = Final<T>;

    fn build_template(&self, _: &mut bevy_ecs::template::TemplateContext) -> Result<Self::Output> {
        Ok(Self::Output {
            marker: self.marker,
            value: Milli::from_int(self.value),
        })
    }

    fn clone_template(&self) -> Self {
        Self {
            marker: self.marker,
            value: self.value,
        }
    }
}

impl<T> FromTemplate for Final<T> {
    type Template = FinalTemplate<T>;
}

impl<T> Final<T> {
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
