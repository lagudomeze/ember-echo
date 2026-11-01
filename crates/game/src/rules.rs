//! 具体战斗规则：**语义类型**与**规则常量**。
//!
//! 分工：
//!
//! | 层 | 内容 |
//! |---|---|
//! | `prototype::combat` | 机制：差值 → 概率/倍率的模板 |
//! | 本模块（game） | 什么是命中/闪避/强度/豁免；每种效果多久；衰减几环 |
//!
//! `prototype` 里**没有**这些具体类型——它只认 `Value`。

use core::time::Duration;

use prototype::random::Chance;
use prototype::combat::{Contest, Falloff, Potency, ScaledDuration};
use prototype::value::{Factor, Value};

// ---------------------------------------------------------------------------
// 语义 NewType：防止"命中"和"闪避"被传反
// ---------------------------------------------------------------------------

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

semantic_value! {
    /// 攻方的强度。
    Power
}

semantic_value! {
    /// 守方的豁免。
    Save
}

// ---------------------------------------------------------------------------
// 对抗规则
// ---------------------------------------------------------------------------

/// 命中对抗：`Accuracy` 对 `Evasion`。
///
/// 用 `prototype::combat::Contest` 的默认公式（50 ± 差值，夹 5..95）。
pub struct Hit;

impl Contest for Hit {
    type Offense = Accuracy;
    type Defense = Evasion;
}

/// 物理强度的对抗规则。
pub struct Physical;

impl Potency for Physical {
    type Offense = Power;
    type Defense = Save;
}

/// 法术强度的对抗规则。
pub struct Magical;

impl Potency for Magical {
    type Offense = Power;
    type Defense = Save;
}

/// 精神强度的对抗规则。
pub struct Mental;

impl Potency for Mental {
    type Offense = Power;
    type Defense = Save;
}

impl Accuracy {
    /// 对某个闪避的命中率（调用后自行掷骰）。
    pub fn chance(self, evasion: Evasion) -> Chance {
        Hit::chance(self, evasion)
    }
}

impl Power {
    /// 对豁免的效果倍率；`P` 是强度类别（[`Physical`] / [`Magical`] / [`Mental`]）。
    pub fn effect<P>(self, save: Save) -> Factor
    where
        P: Potency<Offense = Power, Defense = Save>,
    {
        P::factor(self, save)
    }
}

// ---------------------------------------------------------------------------
// 状态时长
// ---------------------------------------------------------------------------

/// 燃烧：基础 4 秒。
pub struct Burn;

impl ScaledDuration for Burn {
    const BASE: Duration = Duration::from_secs(4);
}

/// 流血：基础 6 秒。
pub struct Bleed;

impl ScaledDuration for Bleed {
    const BASE: Duration = Duration::from_secs(6);
}

/// 震慑：基础 3 秒。
pub struct Stun;

impl ScaledDuration for Stun {
    const BASE: Duration = Duration::from_secs(3);
}

/// 冻结：基础 2 秒。
pub struct Freeze;

impl ScaledDuration for Freeze {
    const BASE: Duration = Duration::from_secs(2);
}

/// 虚弱：基础 6 秒。
pub struct Weakness;

impl ScaledDuration for Weakness {
    const BASE: Duration = Duration::from_secs(6);
}

// ---------------------------------------------------------------------------
// AoE 衰减
// ---------------------------------------------------------------------------

/// 环表衰减：`rings[0]` 是中心，超出表长沿用最后一环。
pub struct Rings(pub &'static [Factor]);

impl Falloff for Rings {
    fn factor(&self, ring: u32) -> Factor {
        if self.0.is_empty() {
            return Factor::BASE;
        }
        self.0[(ring as usize).min(self.0.len() - 1)]
    }
}

/// 火球：中心 100%，边缘 50%。
pub static FIREBALL_FALLOFF: Rings = Rings(&[Factor::new(100), Factor::new(50)]);

/// 大范围火焰：四环递减。
pub static FIRE_STORM_FALLOFF: Rings =
    Rings(&[Factor::new(100), Factor::new(90), Factor::new(75), Factor::new(50)]);

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn points(n: i32) -> Value {
        Value::from_int(n)
    }

    fn milli_points(raw: i32) -> Value {
        Value::from_raw(raw)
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
            Accuracy::new(milli_points(32_400)).chance(Evasion::new(milli_points(18_100)));
        assert_eq!(chance.display_percent(), 64);

        // 极大优势 → 95%
        let chance = Accuracy::new(points(10_000)).chance(Evasion::new(points(0)));
        assert_eq!(chance.display_percent(), 95);

        // 极大劣势 → 5%
        let chance = Accuracy::new(points(0)).chance(Evasion::new(points(10_000)));
        assert_eq!(chance.display_percent(), 5);
    }

    #[test]
    fn physical_potency() {
        let neutral = Power::new(points(50)).effect::<Physical>(Save::new(points(50)));
        assert_eq!(neutral, Factor::BASE);

        let doubled = Power::new(points(150)).effect::<Physical>(Save::new(points(50)));
        assert_eq!(doubled.raw(), 200);

        let resisted = Power::new(points(50)).effect::<Physical>(Save::new(points(150)));
        assert_eq!(resisted.raw(), 0);
    }

    #[test]
    fn three_potency_categories_are_distinct_types() {
        // 同一对数值可以分别走物理/法术/精神规则（目前常量相同，故意如此）
        let physical = Power::new(points(100)).effect::<Physical>(Save::new(points(50)));
        let magical = Power::new(points(100)).effect::<Magical>(Save::new(points(50)));
        let mental = Power::new(points(100)).effect::<Mental>(Save::new(points(50)));
        assert_eq!(physical, magical);
        assert_eq!(magical, mental);
    }

    #[test]
    fn status_durations_scale() {
        assert_eq!(Burn::duration(Factor::new(100)), Duration::from_secs(4));
        assert_eq!(Burn::duration(Factor::new(150)), Duration::from_secs(6));
        assert_eq!(Bleed::duration(Factor::new(50)), Duration::from_secs(3));
        assert_eq!(
            Stun::duration(Factor::new(0)),
            Duration::from_millis(1),
            "至少 1ms"
        );
        assert_eq!(Freeze::duration(Factor::new(0)), Duration::from_millis(1));
    }

    #[test]
    fn fireball_falloff() {
        assert_eq!(FIREBALL_FALLOFF.factor(0).raw(), 100);
        assert_eq!(FIREBALL_FALLOFF.factor(1).raw(), 50);
        assert_eq!(FIREBALL_FALLOFF.factor(99).raw(), 50);
    }

    #[test]
    fn fire_storm_falloff_has_four_rings() {
        assert_eq!(FIRE_STORM_FALLOFF.factor(0).raw(), 100);
        assert_eq!(FIRE_STORM_FALLOFF.factor(1).raw(), 90);
        assert_eq!(FIRE_STORM_FALLOFF.factor(2).raw(), 75);
        assert_eq!(FIRE_STORM_FALLOFF.factor(3).raw(), 50);
        assert_eq!(FIRE_STORM_FALLOFF.factor(10).raw(), 50);
    }
}




