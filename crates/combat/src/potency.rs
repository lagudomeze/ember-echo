//! 强度对抗：攻方强度对守方豁免 → 效果倍率（不掷骰）。

use value::{Factor, Milli};

/// 强度对抗。
///
/// 命中决定"有没有"，强度差决定"有多严重"：倍率为 [`Potency::MIN`] 时视为完全抵抗。
///
/// ```
/// use combat::Potency;
/// use value::Milli;
///
/// struct PhysicalPower(Milli);
/// impl AsRef<Milli> for PhysicalPower {
///     fn as_ref(&self) -> &Milli { &self.0 }
/// }
/// struct PhysicalSave(Milli);
/// impl AsRef<Milli> for PhysicalSave {
///     fn as_ref(&self) -> &Milli { &self.0 }
/// }
///
/// struct Physical;
/// impl Potency for Physical {
///     type Offense = PhysicalPower;
///     type Defense = PhysicalSave;
/// }
///
/// let factor = Physical::factor(PhysicalPower(Milli::from_int(32)), PhysicalSave(Milli::from_int(18)));
/// assert_eq!(factor.to_string(), "×1.14");
/// ```
pub trait Potency {
    /// 攻方强度类型。
    type Offense: AsRef<Milli>;
    /// 守方豁免类型。
    type Defense: AsRef<Milli>;

    /// 每 1 点差值对应的倍率增量（×0.01 = 每点 +1%）。
    const PER_POINT: Factor = Factor::from_percent(1);
    /// 最低倍率；等于它时视为完全抵抗。
    const MIN: Factor = Factor::ZERO;
    /// 最高倍率：防后期爆炸。
    const MAX: Factor = Factor::from_percent(250);

    /// 默认公式：`clamp(1 + (强度 − 豁免) × PER_POINT, MIN, MAX)`。
    fn factor(power: Self::Offense, save: Self::Defense) -> Factor {
        let diff = *power.as_ref() - *save.as_ref();
        let ratio = Milli::ONE + diff * Self::PER_POINT;
        Factor::from_ratio(ratio).max(Self::MIN).min(Self::MAX)
    }

    /// 是否完全抵抗。
    fn resisted(power: Self::Offense, save: Self::Defense) -> bool {
        Self::factor(power, save) == Self::MIN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Power(Milli);
    impl AsRef<Milli> for Power {
        fn as_ref(&self) -> &Milli {
            &self.0
        }
    }

    struct Save(Milli);
    impl AsRef<Milli> for Save {
        fn as_ref(&self) -> &Milli {
            &self.0
        }
    }

    struct Spell;
    impl Potency for Spell {
        type Offense = Power;
        type Defense = Save;
    }

    #[test]
    fn equal_values_are_neutral() {
        assert_eq!(
            Spell::factor(Power(Milli::from_int(20)), Save(Milli::from_int(20))),
            Factor::ONE
        );
    }

    #[test]
    fn point_difference_scales_by_one_percent() {
        assert_eq!(
            Spell::factor(Power(Milli::from_int(32)), Save(Milli::from_int(18))),
            Factor::from_percent(114)
        );
    }

    #[test]
    fn clamps_and_reports_full_resist() {
        assert_eq!(
            Spell::factor(Power(Milli::from_int(500)), Save(Milli::ZERO)),
            Factor::from_percent(250)
        );
        let resisted = Spell::factor(Power(Milli::ZERO), Save(Milli::from_int(200)));
        assert_eq!(resisted, Spell::MIN);
        assert!(Spell::resisted(
            Power(Milli::ZERO),
            Save(Milli::from_int(200))
        ));
    }
}
