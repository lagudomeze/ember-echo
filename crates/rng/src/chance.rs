//! 一次判定的概率：内部是 `0..=1` 的比例，判定粒度 0.1%（千分位）。

use rand::RngExt;
use value::Milli;

use crate::random::Random;

/// 概率：内部是 `0..=1` 的比例。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Chance(Milli);

impl Chance {
    /// 0%。
    pub const ZERO: Chance = Chance(Milli::ZERO);
    /// 100%。
    pub const FULL: Chance = Chance(Milli::ONE);

    /// 从比例构造并夹到 `[0, 1]`。
    pub fn from_ratio(ratio: Milli) -> Self {
        Self(ratio.max(Milli::ZERO).min(Milli::ONE))
    }

    /// 从整数百分比构造：`from_percent(64)` = 64%。
    pub fn from_percent(percent: i32) -> Self {
        Self::from_ratio(Milli::from_percent(percent))
    }

    /// 比例（`0..=1`）。
    pub fn ratio(self) -> Milli {
        self.0
    }

    /// 显示用整数百分比（四舍五入，只用于 UI / 日志）。
    pub fn display_percent(self) -> i32 {
        (self.0.to_f32_for_display() * 100.0).round() as i32
    }

    /// 掷一次判定。
    ///
    /// 100% / 0% 直接返回，不消耗随机数——避免打乱确定性回放时的随机序列。
    pub fn roll(self, rng: &mut impl RngExt) -> bool {
        if self == Self::FULL {
            return true;
        }
        if self == Self::ZERO {
            return false;
        }
        rng.random_range(0..1000) < self.0.to_permille()
    }

    /// 用 [`Random`] 资源掷一次判定（调用方不必直接依赖 `rand`）。
    pub fn roll_with(self, random: &mut Random) -> bool {
        self.roll(random.rng())
    }
}

#[cfg(test)]
mod tests {
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    use super::*;

    #[test]
    fn clamps_to_zero_and_one() {
        assert_eq!(Chance::from_percent(-10), Chance::ZERO);
        assert_eq!(Chance::from_percent(120), Chance::FULL);
        assert_eq!(Chance::from_percent(64).display_percent(), 64);
    }

    #[test]
    fn extremes_never_roll() {
        let mut rng = StdRng::seed_from_u64(7);
        for _ in 0..100 {
            assert!(!Chance::ZERO.roll(&mut rng));
            assert!(Chance::FULL.roll(&mut rng));
        }
    }

    #[test]
    fn rolls_are_reproducible_with_same_seed() {
        let mut first = Random::from_seed(42);
        let mut second = Random::from_seed(42);
        let chance = Chance::from_percent(37);
        for _ in 0..64 {
            assert_eq!(chance.roll_with(&mut first), chance.roll_with(&mut second));
        }
    }
}
