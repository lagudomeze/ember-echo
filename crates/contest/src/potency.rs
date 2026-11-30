//! 强度对抗：攻方强度对守方豁免 → 效果倍率（**不掷骰**）。

use value::{Factor, Milli};

/// 强度对抗：攻方强度对守方豁免 → 效果倍率。
///
/// 命中决定"有没有"，强度差决定"有多严重"：倍率等于最小值（默认 0）表示完全抵抗，
/// 调用方据此不施加效果。
///
/// 常量：`NEUTRAL` 是中性倍率（×1.0）；`PER_POINT_PERCENT` 是每 1 点差值加成的百分比
/// （默认 1 = 每点 +1%）；`MIN` 等于它时视为完全抵抗；`MAX` 防后期时长/层数爆炸。
pub trait Potency {
    /// 攻方强度类型。上层用语义 NewType 包装（物理/法术/精神三系）。
    type Offense: AsRef<Milli>;
    /// 守方豁免类型。
    type Defense: AsRef<Milli>;

    /// 中性倍率（×1.0）。
    const NEUTRAL: Factor = Factor::ONE;
    /// 每 1 点差值加成的百分比（默认 1 = 每点 +1%）。
    const PER_POINT_PERCENT: i32 = 1;
    /// 最低倍率；等于它时视为完全抵抗。
    const MIN: Factor = Factor::ZERO;
    /// 最高倍率：防后期时长/层数爆炸。
    const MAX: Factor = Factor::from_percent(250);

    /// 默认公式：`clamp(NEUTRAL + (强度 − 豁免)点 × PER_POINT, MIN, MAX)`。
    fn factor(power: Self::Offense, save: Self::Defense) -> Factor {
        let diff = *power.as_ref() - *save.as_ref();
        // 差值取整到"点"：`Milli` 的千分位截断与旧实现一致（向零）。
        let points = diff.to_permille() / Milli::SCALE;
        let bonus = Factor::percent(points.saturating_mul(Self::PER_POINT_PERCENT));
        (Self::NEUTRAL + bonus).max(Self::MIN).min(Self::MAX)
    }

    /// 是否完全抵抗。
    fn resisted(power: Self::Offense, save: Self::Defense) -> bool {
        Self::factor(power, save) == Self::MIN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Physical;
    impl Potency for Physical {
        type Offense = Milli;
        type Defense = Milli;
    }

    /// 火系更敏感：每点差 2%。
    struct Fire;
    impl Potency for Fire {
        type Offense = Milli;
        type Defense = Milli;

        const PER_POINT_PERCENT: i32 = 2;
    }

    fn points(value: i32) -> Milli {
        Milli::from_int(value)
    }

    #[test]
    fn neutral_is_one_at_equal_values() {
        let factor = Physical::factor(points(50), points(50));
        assert_eq!(factor, Factor::ONE);
        assert!(!Physical::resisted(points(50), points(50)));
    }

    #[test]
    fn doubles_at_hundred_points_advantage() {
        assert_eq!(
            Physical::factor(points(150), points(50)),
            Factor::from_percent(200)
        );
    }

    #[test]
    fn halves_at_fifty_points_disadvantage() {
        assert_eq!(
            Physical::factor(points(50), points(100)),
            Factor::from_percent(50)
        );
    }

    #[test]
    fn zero_is_full_resist() {
        let factor = Physical::factor(points(50), points(150));
        assert_eq!(factor, <Physical as Potency>::MIN);
        assert!(Physical::resisted(points(50), points(150)));
    }

    #[test]
    fn is_capped() {
        assert_eq!(
            Physical::factor(points(10_000), points(0)),
            <Physical as Potency>::MAX
        );
    }

    #[test]
    fn rules_can_be_more_sensitive() {
        // 火系每点 2%：+50 点 = ×2.0
        assert_eq!(
            Fire::factor(points(100), points(50)),
            Factor::from_percent(200)
        );
    }
}
