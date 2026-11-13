//! 修正累加：Flat / Incr / More 三个通道。

use crate::{Factor, Milli};

/// 修正累加器。
///
/// 三个通道分开累计，`apply` 时按固定顺序合并：
///
/// ```text
/// (base + Σflat) × Σincr × Πmore
/// ```
///
/// 每段乘法后截断（向零）。`Incr` 是加法百分比（只取相对 ×1.0 的偏差），
/// `More` 是乘法百分比（逐条相乘）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accumulator {
    flat: Milli,
    incr: Factor,
    more: Factor,
}

impl Default for Accumulator {
    fn default() -> Self {
        Self {
            flat: Milli::ZERO,
            incr: Factor::ONE,
            more: Factor::ONE,
        }
    }
}

impl Accumulator {
    pub fn new() -> Self {
        Self::default()
    }

    /// 固定值加减（多条相加）。
    pub fn add_flat(&mut self, value: Milli) {
        self.flat += value;
    }

    /// 加法百分比（多条加成相加，最后只乘一次）。
    pub fn add_incr(&mut self, factor: Factor) {
        self.incr += factor;
    }

    /// 乘法百分比（逐条相乘）。
    pub fn mul_more(&mut self, factor: Factor) {
        self.more *= factor;
    }

    /// 应用：`(base + flat) × incr × more`，每段乘法后截断。
    pub fn apply(&self, base: Milli) -> Milli {
        (base + self.flat) * self.incr * self.more
    }

    /// 是否什么都没加。
    pub fn is_empty(&self) -> bool {
        self.flat == Milli::ZERO && self.incr == Factor::ONE && self.more == Factor::ONE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn milli(value: f32) -> Milli {
        Milli::from_f32(value)
    }

    #[test]
    fn empty_accumulator_is_identity() {
        let accumulator = Accumulator::new();
        assert!(accumulator.is_empty());
        assert_eq!(accumulator.apply(milli(12.5)), milli(12.5));
    }

    #[test]
    fn pipeline_order_is_flat_then_incr_then_more() {
        let mut accumulator = Accumulator::new();
        accumulator.add_flat(milli(10.0));
        accumulator.add_incr(Factor::percent(50));
        accumulator.mul_more(Factor::percent(20));
        // (100 + 10) × 1.5 × 1.2 = 198
        assert_eq!(accumulator.apply(milli(100.0)), milli(198.0));
    }

    #[test]
    fn incr_is_additive_and_applied_once() {
        let mut accumulator = Accumulator::new();
        accumulator.add_incr(Factor::percent(50));
        accumulator.add_incr(Factor::percent(50));
        assert_eq!(
            accumulator.apply(milli(100.0)),
            milli(200.0),
            "两条 +50% = ×2.0，不是 ×2.25"
        );
    }

    #[test]
    fn more_is_multiplicative() {
        let mut accumulator = Accumulator::new();
        accumulator.mul_more(Factor::percent(50));
        accumulator.mul_more(Factor::percent(50));
        assert_eq!(
            accumulator.apply(milli(100.0)),
            milli(225.0),
            "两条 +50% = ×2.25"
        );
    }

    #[test]
    fn each_segment_truncates() {
        // 0.001 ×1.5 = 0.001（截断）→ ×1.5 = 0.001（再截断）
        let mut step_by_step = Accumulator::new();
        step_by_step.add_incr(Factor::percent(50));
        step_by_step.mul_more(Factor::percent(50));
        assert_eq!(step_by_step.apply(milli(0.001)), milli(0.001));

        // 合并成 ×2.25 再乘：0.001 × 2.25 = 0.002
        let mut combined = Accumulator::new();
        combined.mul_more(Factor::percent(125));
        assert_eq!(combined.apply(milli(0.001)), milli(0.002));
    }

    #[test]
    fn apply_is_saturating() {
        let mut accumulator = Accumulator::new();
        accumulator.add_flat(milli(1.0));
        accumulator.mul_more(Factor::percent(100));
        let max = Milli::from_f32(1e30); // 饱和到 i32::MAX
        assert_eq!(accumulator.apply(max), max);
    }
}
