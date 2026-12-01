//! 命中对抗：内容层唯一的命中规则实现。
//!
//! 分工：`contest` crate 提供「差值 → 概率」的机制模板（基准 50、夹 5..95）；
//! 这里只补两件事——**语义类型**（防止命中与闪避被传反）和具体规则类型 [`Hit`]。
//!
//! 公式与常量留在 `contest`：改平衡性应该去改 `Contest` 的关联常量，
//! 或者给 [`Hit`] 覆盖常量，而不是在这里另写一份。

use combat::contest::Contest;
use rng::Chance;
use value::Milli;

macro_rules! semantic_value {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub struct $name(Milli);

        impl $name {
            /// 用原始定点值构造。
            pub const fn new(value: Milli) -> Self {
                Self(value)
            }

            /// 原始定点值。
            pub const fn value(self) -> Milli {
                self.0
            }
        }

        impl From<Milli> for $name {
            fn from(value: Milli) -> Self {
                Self(value)
            }
        }

        impl AsRef<Milli> for $name {
            fn as_ref(&self) -> &Milli {
                &self.0
            }
        }
    };
}

semantic_value! {
    /// 攻方的准度。
    Accuracy
}

semantic_value! {
    /// 守方的闪避。
    Evasion
}

/// 命中对抗：`Accuracy` 对 `Evasion`，沿用 `Contest` 的默认公式。
pub struct Hit;

impl Contest for Hit {
    type Offense = Accuracy;
    type Defense = Evasion;
}

impl Accuracy {
    /// 对某个闪避的命中率（掷骰由调用方负责，便于测试固定随机源）。
    pub fn chance(self, evasion: Evasion) -> Chance {
        Hit::chance(self, evasion)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use value::Factor;

    fn points(n: i32) -> Milli {
        Milli::from_int(n)
    }

    #[test]
    fn hit_chance_uses_default_contest() {
        let chance = Accuracy::new(points(0)).chance(Evasion::new(points(0)));
        assert_eq!(chance.display_percent(), 50);
    }

    #[test]
    fn hit_chance_is_linear_and_clamped() {
        // 50 + 32.4 - 18.1 = 64.3
        let chance =
            Accuracy::new(Milli::from_f32(32.4)).chance(Evasion::new(Milli::from_f32(18.1)));
        assert_eq!(chance.display_percent(), 64);

        // 极大优势 → 95%
        assert_eq!(
            Accuracy::new(points(10_000))
                .chance(Evasion::new(points(0)))
                .display_percent(),
            95
        );

        // 极大劣势 → 5%
        assert_eq!(
            Accuracy::new(points(0))
                .chance(Evasion::new(points(10_000)))
                .display_percent(),
            5
        );
    }

    #[test]
    fn weight_is_one_percent_per_point() {
        // 机制层默认 WEIGHT = 每点 1%：14 点差 = +14 个百分点。
        assert_eq!(Hit::WEIGHT, Factor::from_percent(1));
    }
}
