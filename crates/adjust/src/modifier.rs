//! 纯逻辑：修正类型与累加。

use core::marker::PhantomData;

use bevy_ecs::prelude::*;
use value::{Accumulator, Factor, Milli};

/// 一条修正（不含实体归属）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modifier {
    /// 固定值加减：`base + Σflat`。
    Flat(Milli),
    /// 加法百分比：加成相加后只乘一次（两条 +50% = ×2.0）。
    Incr(Factor),
    /// 乘法百分比：逐条相乘（两条 +50% = ×2.25）。
    More(Factor),
}

impl Modifier {
    /// 累加进 [`Accumulator`]：各通道分开累计，调用顺序不影响结果。
    pub fn accept(self, accumulator: &mut Accumulator) {
        match self {
            Self::Flat(value) => accumulator.add_flat(value),
            Self::Incr(factor) => accumulator.add_incr(factor),
            Self::More(factor) => accumulator.mul_more(factor),
        }
    }
}

/// 一次性计算：`(base + Σflat) × Σincr × Πmore`；空列表返回 `base`。
pub fn compute(base: Milli, modifiers: impl IntoIterator<Item = Modifier>) -> Milli {
    let mut accumulator = Accumulator::new();
    for modifier in modifiers {
        modifier.accept(&mut accumulator);
    }
    accumulator.apply(base)
}

/// 挂在**修正来源**实体上的修正，`T` 是被修正的属性。
///
/// 来源实体通过关系组（如 `(&'static Equipment,)`）被目标实体收集，
/// 由 [`crate::Adjusts`] / [`crate::AdjustsMut`] 读取。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Adjust<T: Component> {
    modifier: Modifier,
    marker: PhantomData<T>,
}

impl<T: Component> Adjust<T> {
    pub const fn flat(value: Milli) -> Self {
        Self {
            modifier: Modifier::Flat(value),
            marker: PhantomData,
        }
    }

    pub const fn incr(factor: Factor) -> Self {
        Self {
            modifier: Modifier::Incr(factor),
            marker: PhantomData,
        }
    }

    pub const fn more(factor: Factor) -> Self {
        Self {
            modifier: Modifier::More(factor),
            marker: PhantomData,
        }
    }

    pub const fn modifier(&self) -> Modifier {
        self.modifier
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn milli(value: f32) -> Milli {
        Milli::from_f32(value)
    }

    #[test]
    fn empty_is_identity() {
        assert_eq!(compute(milli(12.5), []), milli(12.5));
    }

    #[test]
    fn segments_apply_in_order() {
        // (100 + 10) × 1.5 × 1.2 = 198
        let modifiers = [
            Modifier::Flat(milli(10.0)),
            Modifier::Incr(Factor::percent(50)),
            Modifier::More(Factor::percent(20)),
        ];
        assert_eq!(compute(milli(100.0), modifiers), milli(198.0));
    }

    #[test]
    fn modifier_order_does_not_matter() {
        let mut modifiers = vec![
            Modifier::Flat(milli(10.0)),
            Modifier::Incr(Factor::percent(50)),
            Modifier::More(Factor::percent(20)),
        ];
        let forward = compute(milli(100.0), modifiers.clone());
        modifiers.reverse();
        assert_eq!(compute(milli(100.0), modifiers), forward);
    }

    #[test]
    fn adjust_component_exposes_modifier() {
        assert_eq!(
            Adjust::<TestStat>::flat(milli(3.0)).modifier(),
            Modifier::Flat(milli(3.0))
        );
        assert_eq!(
            Adjust::<TestStat>::incr(Factor::percent(50)).modifier(),
            Modifier::Incr(Factor::percent(50))
        );
        assert_eq!(
            Adjust::<TestStat>::more(Factor::percent(20)).modifier(),
            Modifier::More(Factor::percent(20))
        );
    }

    #[derive(Component)]
    struct TestStat;
}
