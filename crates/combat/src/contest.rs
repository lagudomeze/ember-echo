//! 对抗检定：攻方数值对守方数值 → 概率。

use value::{Factor, Milli};

use crate::chance::Chance;

/// 对抗检定。
///
/// 参数是语义 newtype（命中/闪避等），防止传反；具体规则类型只填常量，
/// 想改公式才覆盖 [`Contest::chance`]。
///
/// ```
/// use combat::Contest;
/// use value::Milli;
///
/// struct Accuracy(Milli);
/// impl AsRef<Milli> for Accuracy {
///     fn as_ref(&self) -> &Milli { &self.0 }
/// }
/// struct Evasion(Milli);
/// impl AsRef<Milli> for Evasion {
///     fn as_ref(&self) -> &Milli { &self.0 }
/// }
///
/// struct Hit;
/// impl Contest for Hit {
///     type Offense = Accuracy;
///     type Defense = Evasion;
/// }
///
/// let chance = Hit::chance(Accuracy(Milli::from_int(32)), Evasion(Milli::from_int(18)));
/// // 50% + 14 点 × 1% = 64%
/// assert_eq!(chance.display_percent(), 64);
/// ```
pub trait Contest {
    /// 攻方数值类型。
    type Offense: AsRef<Milli>;
    /// 守方数值类型。
    type Defense: AsRef<Milli>;

    /// 基准概率（50%）。
    const BASE: Milli = Milli::from_percent(50);
    /// 下限：极端劣势也要能翻盘。
    const MIN: Milli = Milli::from_percent(5);
    /// 上限：防止"堆到必中"。
    const MAX: Milli = Milli::from_percent(95);
    /// 每 1 点差值折算的概率（×0.01 = 每点 +1%）。
    const WEIGHT: Factor = Factor::from_percent(1);

    /// 默认公式：`clamp(BASE + (攻 − 守) × WEIGHT, MIN, MAX)`。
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

    struct Accuracy(Milli);
    impl AsRef<Milli> for Accuracy {
        fn as_ref(&self) -> &Milli {
            &self.0
        }
    }

    struct Evasion(Milli);
    impl AsRef<Milli> for Evasion {
        fn as_ref(&self) -> &Milli {
            &self.0
        }
    }

    struct Hit;
    impl Contest for Hit {
        type Offense = Accuracy;
        type Defense = Evasion;
    }

    #[test]
    fn equal_values_give_base_chance() {
        let chance = Hit::chance(Accuracy(Milli::from_int(20)), Evasion(Milli::from_int(20)));
        assert_eq!(chance.display_percent(), 50);
    }

    #[test]
    fn one_point_is_one_percent() {
        let chance = Hit::chance(Accuracy(Milli::from_int(30)), Evasion(Milli::from_int(20)));
        assert_eq!(chance.display_percent(), 60);
    }

    #[test]
    fn clamps_to_five_and_ninety_five() {
        assert_eq!(
            Hit::chance(Accuracy(Milli::ZERO), Evasion(Milli::from_int(500))).display_percent(),
            5
        );
        assert_eq!(
            Hit::chance(Accuracy(Milli::from_int(500)), Evasion(Milli::ZERO)).display_percent(),
            95
        );
    }
}
