//! 命中对抗：内容层唯一的规则实现。
//!
//! 分工：`prototype::combat::Contest` 提供「差值 → 概率」的机制模板（基准 50、夹 5..95）；
//! 这里只补两件事——**语义类型**（防止命中与闪避被传反）和具体规则类型 [`Hit`]。
//!
//! 公式与常量都留在 `prototype`：改平衡性应该去改 `Contest` 的关联常量，
//! 或者给 [`Hit`] 覆盖常量，而不是在这里另写一份。

use prototype::combat::Contest;
use prototype::random::Chance;
use prototype::value::Value;

macro_rules! semantic_value {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub struct $name(Value);

        impl $name {
            pub const fn new(value: Value) -> Self {
                Self(value)
            }

            pub const fn value(self) -> Value {
                self.0
            }
        }

        impl From<Value> for $name {
            fn from(value: Value) -> Self {
                Self(value)
            }
        }

        impl AsRef<Value> for $name {
            fn as_ref(&self) -> &Value {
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

    fn points(n: i32) -> Value {
        Value::from_int(n)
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
            Accuracy::new(Value::from_raw(32_400)).chance(Evasion::new(Value::from_raw(18_100)));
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
}
