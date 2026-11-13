use std::marker::PhantomData;

use bevy_ecs::prelude::*;

use crate::value::{Factor, Value};

/// 关系来源上的修正。
///
/// **不可变约定**：只在来源实体 spawn 时写入；改值 = 重建来源实体。计算侧靠关系
/// 目标集合的 `Changed` 触发重算（见 [`crate::relationship::RelationFilter`]），就地 `insert`
/// 覆盖已有来源不会让集合变动，会静默漏算。
#[derive(Debug, Component, Clone, Copy)]
pub enum Adjust<T: Component> {
    Flat(Value, PhantomData<T>),
    Incr(Factor, PhantomData<T>),
    More(Factor, PhantomData<T>),
}

/// 最终值缓存（属性与池的上限共用）。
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

    pub(crate) const fn set(&mut self, val: Value) {
        self.val = val;
    }
}

/// 基础属性的原始值。基础属性本身是 ZST 描述符，数据统一放这里。
#[derive(Debug, Component, Clone, Copy)]
pub struct Raw<T: Component> {
    value: Value,
    marker: PhantomData<T>,
}

impl<T: Component> Raw<T> {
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
