//! 倍率：1.0 = 10000。

use core::fmt;
use std::ops::{Add, AddAssign, Mul, MulAssign};

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::fixed::{FACTOR_SCALE_I64, clamp_i32, format_fixed, parse_fixed};
use crate::milli::Milli;

/// 倍率的序列化小数位（倍率形式）。
const DECIMALS: usize = 4;

/// 倍率。`Factor::percent(50)` = ×1.5，`Factor::percent(-50)` = ×0.5。
///
/// 精度 1.0 = 10000：百分比可以带两位小数（`percent_f32(12.34)` = +12.34%）。
///
/// ## 运算符
///
/// - `+` / `+=`：**百分比叠加**（只加右侧相对 ×1.0 的偏差）：`×1.5 + ×1.2 = ×1.7`；
/// - `*` / `*=`：**倍率相乘**：`×1.5 × ×1.2 = ×1.8`。
///
/// 两种叠法都是原语，具体用哪种由上层决定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Factor(i32);

impl Factor {
    /// 倍率精度：1.0 = 10000（1% = 100）。
    pub const SCALE: i32 = 10000;

    /// ×1.0
    pub const ONE: Factor = Factor(Self::SCALE);
    /// ×0
    pub const ZERO: Factor = Factor(0);

    /// 从整数**加成量**构造：`percent(50)` = ×1.5，`percent(-50)` = ×0.5。
    pub const fn percent(bonus: i32) -> Self {
        Self(Self::SCALE.saturating_add(bonus.saturating_mul(Self::SCALE / 100)))
    }

    /// 从**百分数倍率**构造：`from_percent(150)` = ×1.5，`from_percent(1)` = ×0.01。
    pub const fn from_percent(percent: i32) -> Self {
        Self(percent.saturating_mul(Self::SCALE / 100))
    }

    /// 比例 → 倍率：`Milli::ONE` → ×1.0，`Milli::from_percent(50)` → ×0.5。
    pub const fn from_ratio(ratio: Milli) -> Self {
        Self(ratio.raw().saturating_mul(Self::SCALE / Milli::SCALE))
    }

    /// 从浮点**加成量**构造，保留两位小数：`percent_f32(12.34)` = +12.34%。
    ///
    /// 四舍五入到 0.01%；NaN → ×1.0；越界饱和。
    pub fn percent_f32(bonus: f32) -> Self {
        let delta = (bonus * (Self::SCALE / 100) as f32).round() as i32;
        Self(Self::SCALE.saturating_add(delta))
    }

    /// crate 内部用：定点乘法的原始倍率。
    pub(crate) const fn raw(self) -> i32 {
        self.0
    }

    /// 万分之一整数投影：×1.5 → `15000`。
    ///
    /// 给"按整数换算"的接口用（时长 `×倍率`、进度条刻度）；和 [`Milli::to_permille`]
    /// 同一类投影，调用方不要把它当成一般数值运算的入口。
    pub const fn to_permyriad(self) -> i32 {
        self.0
    }

    /// f32 投影：×1.5 → `1.5`。
    ///
    /// 只给**仍在用 f32 的旧管线**（表现插值、旧伤害公式）用；新逻辑继续用
    /// `Milli × Factor`，别把定点换成浮点。
    pub fn to_ratio_f32(self) -> f32 {
        self.0 as f32 / Self::SCALE as f32
    }
}

impl Default for Factor {
    fn default() -> Self {
        Self::ONE
    }
}

// 倍率相加 = 百分比叠加：只加右侧相对 ×1.0 的偏差（`×1.5 + ×1.2 = ×1.7`）。
impl Add for Factor {
    type Output = Factor;

    fn add(self, rhs: Self) -> Self::Output {
        Factor(self.0.saturating_add(rhs.0.saturating_sub(Self::SCALE)))
    }
}

impl AddAssign for Factor {
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

// 倍率相乘：`raw = a × b / 10000`，`i64` 中间值，整数除法向零截断。
impl Mul for Factor {
    type Output = Factor;

    fn mul(self, rhs: Self) -> Self::Output {
        let raw = (self.0 as i64) * (rhs.0 as i64) / FACTOR_SCALE_I64;
        Factor(clamp_i32(raw))
    }
}

impl MulAssign for Factor {
    fn mul_assign(&mut self, rhs: Self) {
        *self = *self * rhs;
    }
}

impl fmt::Display for Factor {
    /// 日志用：`×1.5`、`×0.995`、`×1`。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "×{}", format_multiplier(self.0))
    }
}

impl Serialize for Factor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format_fixed(self.0, Self::SCALE as u32, DECIMALS))
    }
}

impl<'de> Deserialize<'de> for Factor {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(FactorVisitor)
    }
}

struct FactorVisitor;

impl Visitor<'_> for FactorVisitor {
    type Value = Factor;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("倍率小数字符串，如 \"1.5000\"")
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        parse_fixed(value, Factor::SCALE as i64, DECIMALS).map(Factor)
    }
}

/// 日志展示用：倍率小数，裁掉尾零（`1.5000` → `1.5`，`1.0000` → `1`）。
fn format_multiplier(raw: i32) -> String {
    let sign = if raw < 0 { "-" } else { "" };
    let abs = raw.unsigned_abs();
    let whole = abs / Factor::SCALE as u32;
    let frac = abs % Factor::SCALE as u32;
    if frac == 0 {
        return format!("{sign}{whole}");
    }
    let digits = format!("{frac:04}");
    format!("{sign}{whole}.{}", digits.trim_end_matches('0'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_constructors() {
        assert_eq!(Factor::percent(50), Factor(15_000));
        assert_eq!(Factor::percent(-50), Factor(5_000));
        assert_eq!(Factor::percent(0), Factor::ONE);
        assert_eq!(Factor::percent_f32(50.0), Factor::percent(50));
        assert_eq!(Factor::percent_f32(-50.0), Factor::percent(-50));
        assert_eq!(Factor::percent_f32(12.5), Factor(11_250), "+12.5%");
        assert_eq!(Factor::percent_f32(0.25), Factor(10_025), "+0.25%");
        assert_eq!(Factor::percent_f32(f32::NAN), Factor::ONE);
    }

    #[test]
    fn addition_stacks_percentages() {
        assert_eq!(
            Factor::percent(50) + Factor::percent(20),
            Factor::percent(70),
            "×1.5 + ×1.2 = ×1.7"
        );
        assert_eq!(Factor::percent(-50) + Factor::percent(50), Factor::ONE);
        assert_eq!(
            Factor::percent(50) + Factor::percent(50),
            Factor::percent(100),
            "两条 +50% = ×2.0"
        );
    }

    #[test]
    fn multiplication_multiplies_multipliers() {
        assert_eq!(
            Factor::percent(50) * Factor::percent(20),
            Factor::percent(80),
            "×1.5 × ×1.2 = ×1.8"
        );
        assert_eq!(Factor::ONE * Factor::percent(50), Factor::percent(50));
        assert_eq!(Factor::ZERO * Factor::percent(50), Factor::ZERO);

        let near_one = Factor::percent_f32(-0.01); // ×0.9999
        assert_eq!(
            (near_one * near_one).to_string(),
            "×0.9998",
            "0.9999 × 0.9999 = 0.99980001 → 截断"
        );
    }

    #[test]
    fn arithmetic_is_saturating() {
        assert_eq!(Factor(i32::MAX) + Factor::percent(50), Factor(i32::MAX));
        assert_eq!(Factor(i32::MAX) * Factor::percent(100), Factor(i32::MAX));
        assert_eq!(Factor::percent(i32::MAX), Factor(i32::MAX));
        assert_eq!(Factor::percent(i32::MIN), Factor(i32::MIN + 10_000));
    }

    #[test]
    fn display_uses_multiplier_form() {
        assert_eq!(Factor::percent(50).to_string(), "×1.5");
        assert_eq!(Factor::percent_f32(-0.5).to_string(), "×0.995");
        assert_eq!(Factor::ONE.to_string(), "×1");
    }

    #[test]
    fn serde_uses_decimal_strings() {
        assert_eq!(
            serde_json::to_string(&Factor::percent(50)).unwrap(),
            "\"1.5000\""
        );
        let factor: Factor = serde_json::from_str("\"1.5\"").unwrap();
        assert_eq!(factor, Factor::percent(50));
        let factor: Factor = serde_json::from_str("\"0.9950\"").unwrap();
        assert_eq!(factor, Factor::percent_f32(-0.5));
        let negative: Factor = serde_json::from_str("\"-1.5000\"").unwrap();
        assert_eq!(negative, Factor::percent(-250));
        assert!(
            serde_json::from_str::<Factor>("\"1.00001\"").is_err(),
            "超过 4 位小数应报错"
        );
        assert!(serde_json::from_str::<Factor>("\"-9999999999\"").is_err());
    }
}
