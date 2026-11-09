//! 随机：**随机源 + 骰子 + 概率判定**。
//!
//! 三样东西放在一起，因为它们是同一件事的三个层次：
//!
//! | 类型 | 作用 | 消耗随机数 |
//! |---|---|---|
//! | [`Random`] | ECS 里的随机源（`rand::StdRng`） | — |
//! | [`Dice`] | 产生一个**数值** | 每个骰子一次 |
//! | [`Chance`] | 产生一个**判定**（布尔） | 一次 |
//!
//! ## 不自研 RNG
//!
//! Bevy 本体不带随机库，生态里的 `bevy_rand` 也是包装 `rand`。
//! 这里只做"把 `StdRng` 装进 Resource"，算法全部来自 `rand`。
//!
//! ## 确定性
//!
//! `StdRng`（ChaCha12）在 `seed_from_u64` 之后序列完全可复现。
//! 但它是**有状态**的：消费顺序变了结果就变，所以消耗随机数的系统必须显式排序。
//! 回放需要保存 RNG 状态，而不只是种子（做存档时再处理）。

use std::{
    num::NonZeroU16,
    ops::{Deref, DerefMut},
};

use bevy_ecs::resource::Resource;
use rand::{Rng, RngExt, SeedableRng, rngs::StdRng};

// ---------------------------------------------------------------------------
// Random：随机源
// ---------------------------------------------------------------------------

/// 全局随机源。
#[derive(Resource)]
pub struct Random(StdRng);

impl Random {
    /// 按种子初始化（同一局同一个种子 = 完全相同的随机序列）。
    pub fn from_seed(seed: u64) -> Self {
        Self(StdRng::seed_from_u64(seed))
    }

    /// 重新播种（开新局 / 回放定位）。
    pub fn reseed(&mut self, seed: u64) {
        self.0 = StdRng::seed_from_u64(seed);
    }
}

impl Deref for Random {
    type Target = StdRng;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Random {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

// ---------------------------------------------------------------------------
// Dice：数值
// ---------------------------------------------------------------------------

/// 骰池表达式 `NdM+K`：`count` 个 `1..=sides` 的骰子，再加 `bonus`。
///
/// `count` / `sides` 用 [`NonZeroU16`] 从类型上排除 0：
/// 0 个骰子不是骰子（固定值直接传 `i32`），0 面骰子没有意义。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dice {
    count: NonZeroU16,
    sides: NonZeroU16,
    bonus: i32,
}

/// 骰子的展示统计。**只用于 UI / 平衡表**，不参与逻辑。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiceStats {
    pub min: i32,
    pub max: i32,
    /// 数学期望（expected value）。
    pub expected: f32,
}

impl Dice {
    pub const fn new(count: NonZeroU16, sides: NonZeroU16, bonus: i32) -> Self {
        Self {
            count,
            sides,
            bonus,
        }
    }

    /// `1dM` 的简写。
    pub const fn single(sides: NonZeroU16) -> Self {
        Self {
            count: NonZeroU16::MIN,
            sides,
            bonus: 0,
        }
    }

    pub const fn count(self) -> u16 {
        self.count.get()
    }

    pub const fn sides(self) -> u16 {
        self.sides.get()
    }

    pub const fn bonus(self) -> i32 {
        self.bonus
    }

    /// 掷一次。
    ///
    /// 每个骰子各自调用一次随机源，所以 `2d6` 是两个独立骰子
    /// （不是"掷一次 d6 再乘 2"）。
    pub fn roll(self, rng: &mut impl Rng) -> i32 {
        let mut sum = self.bonus;
        for _ in 0..self.count.get() {
            sum = sum.saturating_add(rng.random_range(1..=self.sides.get() as i32));
        }
        sum
    }

    /// 展示统计：最小值 / 最大值 / 期望。
    pub fn stats(self) -> DiceStats {
        let count = self.count.get() as i32;
        let sides = self.sides.get() as i32;

        DiceStats {
            min: count + self.bonus,
            max: count * sides + self.bonus,
            expected: count as f32 * (sides as f32 + 1.0) / 2.0 + self.bonus as f32,
        }
    }
}

// ---------------------------------------------------------------------------
// Chance：判定
// ---------------------------------------------------------------------------

/// 概率。内部单位是**千分之一百分点**：`100_000` = 100%。
///
/// 只承载"**最终概率**"，不负责"概率怎么算出来"（在 `combat::Contest` 里）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Chance(i32);

impl Chance {
    /// 100% 对应的内部值。
    pub const SCALE: i32 = 100_000;

    pub const ZERO: Chance = Chance(0);
    pub const FULL: Chance = Chance(Self::SCALE);

    /// 从千分之一百分点构造，自动夹取。
    pub const fn from_milli(raw: i32) -> Self {
        if raw <= 0 {
            Self(0)
        } else if raw >= Self::SCALE {
            Self(Self::SCALE)
        } else {
            Self(raw)
        }
    }

    /// 从整数百分比构造：`from_percent(64)` = 64%。
    pub const fn from_percent(percent: i32) -> Self {
        Self::from_milli(percent.saturating_mul(1_000))
    }

    /// 千分之一百分点的原始值。
    pub const fn milli(self) -> i32 {
        self.0
    }

    /// 显示用的整数百分比（四舍五入）。
    ///
    /// 判定用的不是这个值，判定用 [`Chance::milli`]。
    pub const fn display_percent(self) -> i32 {
        (self.0 + 500) / 1_000
    }

    /// 掷一次判定。
    pub fn roll(self, rng: &mut impl Rng) -> bool {
        rng.random_range(0..Self::SCALE) < self.0
    }
}

impl core::fmt::Display for Chance {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}%", self.display_percent())
    }
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn seed(seed: u64) -> StdRng {
        StdRng::seed_from_u64(seed)
    }

    fn nz(value: u16) -> NonZeroU16 {
        NonZeroU16::new(value).expect("测试值非零")
    }

    // --- Random -------------------------------------------------------------

    #[test]
    fn same_seed_same_sequence() {
        let mut a = Random::from_seed(42);
        let mut b = Random::from_seed(42);
        for _ in 0..100 {
            assert_eq!(a.random_range(0..1_000_000), b.random_range(0..1_000_000));
        }
    }

    #[test]
    fn different_seed_different_sequence() {
        let mut a = Random::from_seed(1);
        let mut b = Random::from_seed(2);
        assert_ne!(a.random_range(0..1_000_000), b.random_range(0..1_000_000));
    }

    #[test]
    fn reseed_resets_sequence() {
        let mut rng = Random::from_seed(7);
        let first: Vec<i32> = (0..10).map(|_| rng.random_range(0..1000)).collect();
        rng.reseed(7);
        let again: Vec<i32> = (0..10).map(|_| rng.random_range(0..1000)).collect();
        assert_eq!(first, again);
    }

    // --- Dice ---------------------------------------------------------------

    #[test]
    fn constructor_rejects_zero_via_type() {
        assert_eq!(NonZeroU16::new(0), None);
        assert!(NonZeroU16::new(1).is_some());
    }

    #[test]
    fn stats_are_correct() {
        // 2d6+3：最小 5，最大 15，期望 10
        let dice = Dice::new(nz(2), nz(6), 3);
        let stats = dice.stats();
        assert_eq!(stats.min, 5);
        assert_eq!(stats.max, 15);
        assert!((stats.expected - 10.0).abs() < f32::EPSILON);
    }

    #[test]
    fn single_is_one_die() {
        let dice = Dice::single(nz(8));
        assert_eq!(dice.count(), 1);
        assert_eq!(dice.sides(), 8);
        assert_eq!(dice.bonus(), 0);
        assert_eq!(dice.stats().min, 1);
        assert_eq!(dice.stats().max, 8);
    }

    #[test]
    fn dice_roll_stays_within_bounds() {
        let dice = Dice::new(nz(2), nz(6), 3);
        let mut rng = seed(2026);
        for _ in 0..500 {
            let value = dice.roll(&mut rng);
            assert!((5..=15).contains(&value), "越界：{value}");
        }
    }

    #[test]
    fn two_dice_are_independent() {
        // 如果 2d6 实际是"一个骰子乘 2"，和永远是偶数
        let dice = Dice::new(nz(2), nz(6), 0);
        let mut rng = seed(2026);
        let mut saw_odd = false;
        for _ in 0..200 {
            if dice.roll(&mut rng) % 2 != 0 {
                saw_odd = true;
                break;
            }
        }
        assert!(saw_odd, "2d6 的奇数和从未出现，说明骰子不独立");
    }

    #[test]
    fn all_values_are_reachable_for_small_dice() {
        let dice = Dice::single(nz(2));
        let mut rng = seed(2026);
        let mut seen_one = false;
        let mut seen_two = false;
        for _ in 0..200 {
            match dice.roll(&mut rng) {
                1 => seen_one = true,
                2 => seen_two = true,
                other => panic!("1d2 出现了 {other}"),
            }
        }
        assert!(seen_one && seen_two);
    }

    // --- Chance -------------------------------------------------------------

    #[test]
    fn chance_construction_clamps() {
        assert_eq!(Chance::from_milli(-1).milli(), 0);
        assert_eq!(Chance::from_milli(0).milli(), 0);
        assert_eq!(Chance::from_milli(64_300).milli(), 64_300);
        assert_eq!(Chance::from_milli(i32::MAX).milli(), 100_000);
        assert_eq!(Chance::from_percent(100), Chance::FULL);
        assert_eq!(Chance::from_percent(0), Chance::ZERO);
    }

    #[test]
    fn zero_never_rolls() {
        let mut rng = seed(2026);
        for _ in 0..500 {
            assert!(!Chance::ZERO.roll(&mut rng));
        }
    }

    #[test]
    fn full_always_rolls() {
        let mut rng = seed(2026);
        for _ in 0..500 {
            assert!(Chance::FULL.roll(&mut rng));
        }
    }

    #[test]
    fn half_is_roughly_half() {
        let chance = Chance::from_percent(50);
        let mut rng = seed(2026);
        let mut wins = 0;
        for _ in 0..10_000 {
            if chance.roll(&mut rng) {
                wins += 1;
            }
        }
        assert!(
            (4_500..=5_500).contains(&wins),
            "50% 掷 10000 次应接近 5000，实际 {wins}"
        );
    }

    #[test]
    fn same_seed_same_outcomes() {
        let chance = Chance::from_percent(37);
        let mut a = seed(11);
        let mut b = seed(11);
        for _ in 0..100 {
            assert_eq!(chance.roll(&mut a), chance.roll(&mut b));
        }
    }

    #[test]
    fn display_rounds_to_integer_percent() {
        assert_eq!(Chance::from_milli(64_300).display_percent(), 64);
        assert_eq!(Chance::from_milli(64_500).display_percent(), 65);
        assert_eq!(Chance::from_milli(5_000).display_percent(), 5);
        assert_eq!(Chance::ZERO.display_percent(), 0);
        assert_eq!(Chance::FULL.display_percent(), 100);
        assert_eq!(Chance::from_milli(64_300).to_string(), "64%");
    }
}
