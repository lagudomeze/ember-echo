//! 对抗检定：攻方数值对守方数值 → 概率。

use rng::Chance;
use value::{Factor, Milli};

/// 对抗检定：攻方数值对守方数值 → 概率。
///
/// 参数是原始 [`Milli`]；"命中 / 闪避"这类语义由上层用 NewType 包装后传入。
/// 具体规则类型只填常量；想改公式才覆盖 [`Contest::chance`]。
///
/// 常量含义：`BASE` / `MIN` / `MAX` 是**比例**（`from_percent(50)` = 50%）；
/// `WEIGHT` 是"每 1 点差值折算多少比例"（默认 1 点 = 1 个百分点）。
pub trait Contest {
    /// 攻方数值类型。上层用语义 NewType 包装（如"命中"）。
    type Offense: AsRef<Milli>;
    /// 守方数值类型（如"闪避"）。
    type Defense: AsRef<Milli>;

    /// 基准概率。
    const BASE: Milli = Milli::from_percent(50);
    /// 下限：极端劣势也要能翻盘。
    const MIN: Milli = Milli::from_percent(5);
    /// 上限：防止"堆到必中"。
    const MAX: Milli = Milli::from_percent(95);
    /// 每 1 点差值折算的比例（默认 1 点 = 1 个百分点）。
    const WEIGHT: Factor = Factor::from_percent(1);

    /// 默认公式：`clamp(BASE + (攻 − 守) × WEIGHT, MIN, MAX)`。
    ///
    /// 数值永远落在 `MIN..=MAX`；0 / 100 只可能来自规则（必中、不可选中），
    /// 不来自属性。
    fn chance(offense: Self::Offense, defense: Self::Defense) -> Chance {
        let diff = *offense.as_ref() - *defense.as_ref();
        let ratio = (Self::BASE + diff * Self::WEIGHT)
            .max(Self::MIN)
            .min(Self::MAX);
        Chance::from_ratio(ratio)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 具体规则：用默认常量。
    struct Hit;
    impl Contest for Hit {
        type Offense = Milli;
        type Defense = Milli;
    }

    /// 具体规则：自定义常量（更容易命中）。
    struct AccurateHit;
    impl Contest for AccurateHit {
        type Offense = Milli;
        type Defense = Milli;

        const BASE: Milli = Milli::from_percent(60);
        const MAX: Milli = Milli::from_percent(98);
    }

    /// 每点差 = 2%。
    struct Sensitive;
    impl Contest for Sensitive {
        type Offense = Milli;
        type Defense = Milli;

        const WEIGHT: Factor = Factor::from_percent(2);
    }

    fn points(value: i32) -> Milli {
        Milli::from_int(value)
    }

    #[test]
    fn default_formula_is_fifty_percent_at_equal_values() {
        assert_eq!(Hit::chance(points(0), points(0)).display_percent(), 50);
    }

    #[test]
    fn is_linear_in_difference() {
        // 50 + 32.4 - 18.1 = 64.3
        let chance = Hit::chance(Milli::from_f32(32.4), Milli::from_f32(18.1));
        assert_eq!(chance.ratio(), Milli::from_f32(0.643));
        assert_eq!(chance.display_percent(), 64);
    }

    #[test]
    fn clamps_to_five_and_ninety_five() {
        let high = Hit::chance(points(10_000), points(0));
        assert_eq!(high.ratio(), <Hit as Contest>::MAX);

        let low = Hit::chance(points(0), points(10_000));
        assert_eq!(low.ratio(), <Hit as Contest>::MIN);
    }

    #[test]
    fn extreme_values_stay_in_range() {
        for acc in [-1_000_000, 0, 1_000_000] {
            for eva in [-1_000_000, 0, 1_000_000] {
                let chance = Hit::chance(points(acc), points(eva));
                let ratio = chance.ratio();
                assert!(
                    (<Hit as Contest>::MIN..=<Hit as Contest>::MAX).contains(&ratio),
                    "acc={acc} eva={eva} → {ratio:?}"
                );
            }
        }
    }

    #[test]
    fn rules_can_override_constants() {
        assert_eq!(
            AccurateHit::chance(points(0), points(0)).display_percent(),
            60
        );
        assert_eq!(
            AccurateHit::chance(points(100), points(0)).display_percent(),
            98,
            "50+100 被 MAX=98 夹住"
        );
    }

    #[test]
    fn weight_changes_sensitivity() {
        // 50 + 10×2 = 70
        assert_eq!(
            Sensitive::chance(points(10), points(0)).display_percent(),
            70
        );
    }
}
