//! 一次判定的概率。

use rand::RngExt;
use value::Milli;

/// 概率：内部是 `0..=1` 的比例，精度 0.1%。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Chance(Milli);

impl Chance {
    pub const ZERO: Chance = Chance(Milli::ZERO);
    pub const FULL: Chance = Chance(Milli::ONE);

    /// 从比例构造并夹到 `[0, 1]`。
    pub fn from_ratio(ratio: Milli) -> Self {
        Self(ratio.max(Milli::ZERO).min(Milli::ONE))
    }

    /// 从整数百分比构造：`from_percent(64)` = 64%。
    pub fn from_percent(percent: i32) -> Self {
        Self::from_ratio(Milli::from_percent(percent))
    }

    pub fn ratio(self) -> Milli {
        self.0
    }

    /// 显示用整数百分比（四舍五入）。
    pub fn display_percent(self) -> i32 {
        (self.0.to_f32_for_display() * 100.0).round() as i32
    }

    /// 掷一次判定。
    pub fn roll(self, rng: &mut impl RngExt) -> bool {
        let permille = (self.0.to_f32_for_display() * 1000.0).round() as i32;
        rng.random_range(0..1000) < permille
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    #[test]
    fn clamps_to_zero_and_one() {
        assert_eq!(Chance::from_percent(-10), Chance::ZERO);
        assert_eq!(Chance::from_percent(120), Chance::FULL);
        assert_eq!(Chance::from_percent(64).display_percent(), 64);
        assert_eq!(Chance::from_percent(64).ratio(), Milli::from_percent(64));
    }

    #[test]
    fn zero_never_rolls_and_full_always_rolls() {
        let mut rng = StdRng::seed_from_u64(7);
        for _ in 0..100 {
            assert!(!Chance::ZERO.roll(&mut rng));
            assert!(Chance::FULL.roll(&mut rng));
        }
    }
}
