//! 定点值：1.0 = 1000。

use core::fmt;
use std::ops::{Add, AddAssign, Mul, MulAssign, Neg, Sub, SubAssign};

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::factor::Factor;
use crate::fixed::{FACTOR_SCALE_I64, clamp_i32, format_fixed, parse_fixed};

/// 序列化小数位。
const DECIMALS: usize = 3;

/// 定点值：`Milli::from_int(1)` = 1.0，精度 1.0 = 1000。
///
/// 原始值不对外可读；展示用 `Display` / [`Milli::to_f32_for_display`]。
/// 序列化是 3 位小数的字符串（见 crate 文档）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Milli(i32);

impl Milli {
    /// 定点精度：1.0 = 1000。
    pub const SCALE: i32 = 1000;

    pub const ZERO: Milli = Milli(0);
    pub const ONE: Milli = Milli(Self::SCALE);

    /// 整数 → 定点：`7` → `7.0`。溢出饱和。
    pub const fn from_int(value: i32) -> Self {
        Self(value.saturating_mul(Self::SCALE))
    }

    /// 百分数 → 比例：`from_percent(50)` = 0.5，`from_percent(1)` = 0.01。
    pub const fn from_percent(percent: i32) -> Self {
        Self(percent.saturating_mul(Self::SCALE / 100))
    }

    /// crate 内部：定点原始值。
    pub(crate) const fn raw(self) -> i32 {
        self.0
    }

    /// 浮点 → 定点：四舍五入到千分位（`from_f32(1.5)` = 1.5）。
    ///
    /// NaN → 0；越界饱和（Rust 的 float→int `as` 语义）。
    pub fn from_f32(value: f32) -> Self {
        Self((value * Self::SCALE as f32).round() as i32)
    }

    /// 定点 → 浮点：与浮点倍率/常量相乘等**机制换算**入口（结果仍以 `Milli` 保存）。
    ///
    /// 表现层展示请用 [`Milli::to_f32_for_display`]；游戏数值不要改成 `f32` 存储。
    pub fn to_f32(self) -> f32 {
        self.0 as f32 / Self::SCALE as f32
    }

    /// 只在 UI / 日志里用的浮点表示。
    pub fn to_f32_for_display(self) -> f32 {
        self.to_f32()
    }

    /// 把 `0..=1` 的比例换成千分位整数：`0.640` → `640`。
    ///
    /// 给需要整数比较的场合用（随机判定的阈值、进度条刻度）。原始值仍然不对外
    /// 暴露——这里只投影成一个语义明确的整数，调用方不要把它当一般数值运算的入口。
    pub const fn to_permille(self) -> i32 {
        self.0
    }

    /// 取整（四舍五入，`.5` 远离零）：`2.7` → `3`、`-2.7` → `-3`。
    ///
    /// 给**以整数为契约**的接口用（伤害结算、日志、存档）：这类接口要的是"点数"，
    /// 不是定点数。要截断时调用方自己用 `Milli::trunc_int`（需要再加）。
    pub const fn to_int(self) -> i32 {
        let whole = self.0 / Self::SCALE;
        let frac = self.0 % Self::SCALE;
        if frac >= Self::SCALE / 2 {
            whole.saturating_add(1)
        } else if frac <= -(Self::SCALE / 2) {
            whole.saturating_sub(1)
        } else {
            whole
        }
    }
}

impl fmt::Display for Milli {
    /// 调试 / 日志用：内部 `1500` → `1.5`。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let raw = self.0;
        let sign = if raw < 0 { "-" } else { "" };
        let abs = raw.unsigned_abs();
        let whole = abs / Self::SCALE as u32;
        let frac = abs % Self::SCALE as u32;

        if frac == 0 {
            write!(f, "{sign}{whole}")
        } else {
            let digits = format!("{frac:03}");
            write!(f, "{sign}{whole}.{}", digits.trim_end_matches('0'))
        }
    }
}

impl Add for Milli {
    type Output = Milli;

    fn add(self, rhs: Self) -> Self::Output {
        Milli(self.0.saturating_add(rhs.0))
    }
}

impl AddAssign for Milli {
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

impl Sub for Milli {
    type Output = Milli;

    fn sub(self, rhs: Self) -> Self::Output {
        Milli(self.0.saturating_sub(rhs.0))
    }
}

impl SubAssign for Milli {
    fn sub_assign(&mut self, rhs: Self) {
        *self = *self - rhs;
    }
}

impl Neg for Milli {
    type Output = Milli;

    fn neg(self) -> Self::Output {
        Milli(self.0.saturating_neg())
    }
}

impl Mul<Factor> for Milli {
    type Output = Milli;

    fn mul(self, factor: Factor) -> Self::Output {
        let raw = (self.0 as i64) * (factor.raw() as i64) / FACTOR_SCALE_I64;
        Milli(clamp_i32(raw))
    }
}

impl MulAssign<Factor> for Milli {
    fn mul_assign(&mut self, factor: Factor) {
        *self = *self * factor;
    }
}

impl AsRef<Milli> for Milli {
    /// 让 `combat::contest::Contest` / `combat::contest::Potency` 的关联类型可以直接用 [`Milli`]。
    fn as_ref(&self) -> &Milli {
        self
    }
}

impl Serialize for Milli {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format_fixed(self.0, Self::SCALE as u32, DECIMALS))
    }
}

impl<'de> Deserialize<'de> for Milli {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(MilliVisitor)
    }
}

struct MilliVisitor;

impl Visitor<'_> for MilliVisitor {
    type Value = Milli;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("定点小数字符串，如 \"1.500\"")
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        parse_fixed(value, Milli::SCALE as i64, DECIMALS).map(Milli)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_round_trip() {
        assert_eq!(Milli::from_int(7), Milli(7_000));
        assert_eq!(Milli::from_int(7).to_string(), "7");
    }

    #[test]
    fn addition_and_subtraction_are_saturating() {
        assert_eq!(Milli(i32::MAX) + Milli::ONE, Milli(i32::MAX));
        assert_eq!(Milli(i32::MIN) - Milli::ONE, Milli(i32::MIN));
        assert_eq!(-Milli(i32::MIN), Milli(i32::MAX), "取负也饱和，不 panic");
    }

    #[test]
    fn assign_operators_match_their_binary_forms() {
        let mut value = Milli::from_int(4);
        value += Milli::ONE;
        value -= Milli::ONE;
        value *= Factor::percent(50);
        assert_eq!(value, Milli::from_int(6));
    }

    #[test]
    fn multiply_by_factor() {
        assert_eq!(
            Milli::from_int(10) * Factor::percent(50),
            Milli::from_int(15)
        );
        assert_eq!(
            Milli::from_int(10) * Factor::percent(-50),
            Milli::from_int(5)
        );
        assert_eq!(
            Milli::from_int(-10) * Factor::percent(50),
            Milli::from_int(-15)
        );
        assert_eq!(Milli::from_int(10) * Factor::ONE, Milli::from_int(10));
        assert_eq!(Milli::from_int(10) * Factor::ZERO, Milli::ZERO);
    }

    #[test]
    fn multiply_truncates_toward_zero() {
        // 1.234 × 1.5 = 1.851
        assert_eq!(
            Milli::from_f32(1.234) * Factor::percent(50),
            Milli::from_f32(1.851)
        );
        // 0.001 × 0.5 = 0.0005 → 截断为 0.000
        assert_eq!(Milli::from_f32(0.001) * Factor::percent(-50), Milli::ZERO);
        assert_eq!(Milli(-1) * Factor::percent(-50), Milli::ZERO);
    }

    #[test]
    fn multiply_is_saturating() {
        assert_eq!(Milli(i32::MAX) * Factor::percent(100), Milli(i32::MAX));
        assert_eq!(Milli(i32::MIN) * Factor::percent(100), Milli(i32::MIN));
    }

    #[test]
    fn display_matches_fixed_point() {
        assert_eq!(Milli(1_500).to_string(), "1.5");
        assert_eq!(Milli(-2_250).to_string(), "-2.25");
        assert_eq!(Milli::from_int(3).to_string(), "3");
    }

    #[test]
    fn from_f32_rounds_half_away_from_zero() {
        assert_eq!(Milli::from_f32(1.5), Milli::ONE * Factor::percent(50));
        assert_eq!(Milli::from_f32(-0.001), Milli(-1));
        assert_eq!(Milli::from_f32(0.0004), Milli::ZERO);
        assert_eq!(Milli::from_f32(0.0005), Milli(1));
        assert_eq!(Milli::from_f32(-0.0005), Milli(-1));
        assert_eq!(Milli::from_f32(f32::NAN), Milli::ZERO);
        assert_eq!(Milli::from_f32(1e30), Milli(i32::MAX));
    }

    #[test]
    fn permille_projects_thousandths() {
        assert_eq!(Milli::ZERO.to_permille(), 0);
        assert_eq!(Milli::from_percent(64).to_permille(), 640);
        assert_eq!(Milli::ONE.to_permille(), 1_000);
    }

    #[test]
    fn to_int_rounds_half_away_from_zero() {
        assert_eq!(Milli::from_f32(2.7).to_int(), 3);
        assert_eq!(Milli::from_f32(-2.7).to_int(), -3);
        assert_eq!(Milli::from_f32(2.5).to_int(), 3);
        assert_eq!(Milli::from_f32(-2.5).to_int(), -3);
        assert_eq!(Milli::from_int(-3).to_int(), -3);
    }

    #[test]
    fn serde_uses_decimal_strings() {
        assert_eq!(
            serde_json::to_string(&Milli::from_int(2)).unwrap(),
            "\"2.000\""
        );
        assert_eq!(serde_json::to_string(&Milli(-1)).unwrap(), "\"-0.001\"");

        let back: Milli = serde_json::from_str("\"-0.001\"").unwrap();
        assert_eq!(back, Milli(-1));
        let with_plus: Milli = serde_json::from_str("\"+1.5\"").unwrap();
        assert_eq!(with_plus, Milli(1_500));
        let integer: Milli = serde_json::from_str("\"7\"").unwrap();
        assert_eq!(integer, Milli::from_int(7));
        assert!(
            serde_json::from_str::<Milli>("\"1.0001\"").is_err(),
            "超过 3 位小数应报错"
        );
        assert!(serde_json::from_str::<Milli>("\"1.0x\"").is_err());
        assert!(serde_json::from_str::<Milli>("\"9999999999\"").is_err());
    }
}
