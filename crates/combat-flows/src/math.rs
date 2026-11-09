//! `prototype::Value` 的算术辅助。
//!
//! `prototype` 只给了表示与比较，没有实现 `Add` / `Sub` / `Mul`，
//! 所以规则层的每个公式都要在裸 `i32` 上写。这里把常用组合收成几个函数，
//! 顺便标注：**这是机制层可以补的一层薄封装**（见 crate 文档的“缺口”一节）。

use core::time::Duration;

use prototype::value::{Factor, Value};

/// `a + b`，饱和。
pub const fn add(a: Value, b: Value) -> Value {
    Value::from_raw(a.raw().saturating_add(b.raw()))
}

/// `a - b`，饱和。
pub const fn sub(a: Value, b: Value) -> Value {
    Value::from_raw(a.raw().saturating_sub(b.raw()))
}

/// `value × factor`。
pub const fn mul_factor(value: Value, factor: Factor) -> Value {
    Value::from_raw(factor.apply(value.raw()))
}

/// `value × percent%`，其中 `percent` 是百分点（`30` = 30%）。
pub const fn percent_of(value: Value, percent: i32) -> Value {
    mul_factor(value, Factor::new(percent))
}

/// 按动作速度缩放时长：`duration × 100 / speed.raw()`。
///
/// 速度倍率 `Factor::BASE` = ×1.0；`Factor::new(200)` = 动作时间减半。
pub fn scale_duration(duration: Duration, speed: Factor) -> Duration {
    let speed = speed.raw().max(1) as u128;
    let nanos = duration.as_nanos().saturating_mul(Factor::SCALE as u128) / speed;
    Duration::from_nanos(nanos.min(u64::MAX as u128) as u64)
}

/// 按倍率缩放时长：`duration × factor`。
///
/// 与 [`scale_duration`] 的方向相反：这里 `Factor::new(50)` = 时长减半。
pub fn scale_by_factor(duration: Duration, factor: Factor) -> Duration {
    let nanos = duration
        .as_nanos()
        .saturating_mul(factor.raw().max(0) as u128)
        / Factor::SCALE as u128;
    Duration::from_nanos(nanos.min(u64::MAX as u128) as u64)
}

/// 时长减半（打断时的半冷却）。
pub fn half_duration(duration: Duration) -> Duration {
    Duration::from_nanos((duration.as_nanos() / 2) as u64)
}

/// 定点平方根（ToME4 天赋等级曲线需要 `sqrt`）。
///
/// `prototype` 没有数学曲线，这里用整数牛顿法补一个。
/// 返回 `sqrt(value)` 的定点表示：`sqrt_value(4.0) = 2.0`。
pub fn sqrt_value(value: Value) -> Value {
    if value.raw() <= 0 {
        return Value::ZERO;
    }
    let scaled = (value.raw() as u64).saturating_mul(Value::SCALE as u64);
    let root = isqrt_u64(scaled).min(i32::MAX as u64) as i32;
    Value::from_raw(root)
}

/// 整数平方根（向下取整）。
fn isqrt_u64(n: u64) -> u64 {
    if n < 2 {
        return n;
    }
    let mut x = n;
    let mut y = x.div_ceil(2);
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

/// ToME4 天赋等级系数：`((sqrt(level) − 1) × 0.8 + 1)`。
///
/// `1 → ×1.0`，`4 → ×1.8`，`9 → ×2.6`。
pub fn talent_level_factor(level: u8) -> Factor {
    let root = sqrt_value(Value::from_int(level as i32)).raw();
    // Value 以 1000 为 1.0，Factor 以 100 为 1.0；先换算再套曲线。
    let root_percent = root / (Value::SCALE / Factor::SCALE);
    let bonus = (root_percent - Factor::SCALE).saturating_mul(8) / 10;
    Factor::new(Factor::SCALE.saturating_add(bonus))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic_helpers_saturate() {
        assert_eq!(
            add(Value::from_int(1), Value::from_int(2)),
            Value::from_int(3)
        );
        assert_eq!(
            add(Value::from_raw(i32::MAX), Value::from_int(1)).raw(),
            i32::MAX
        );
        assert_eq!(
            sub(Value::from_int(2), Value::from_int(5)),
            Value::from_int(-3)
        );
    }

    #[test]
    fn factor_helpers() {
        assert_eq!(
            mul_factor(Value::from_int(10), Factor::new(150)),
            Value::from_int(15)
        );
        assert_eq!(percent_of(Value::from_int(100), 30), Value::from_int(30));
    }

    #[test]
    fn duration_scales_by_speed() {
        let base = Duration::from_secs(2);
        assert_eq!(scale_duration(base, Factor::BASE), base);
        assert_eq!(
            scale_duration(base, Factor::new(200)),
            Duration::from_secs(1)
        );
        assert_eq!(
            scale_duration(base, Factor::new(50)),
            Duration::from_secs(4)
        );
        assert_eq!(half_duration(base), Duration::from_secs(1));
    }

    #[test]
    fn duration_scales_by_factor() {
        let base = Duration::from_secs(4);
        assert_eq!(scale_by_factor(base, Factor::BASE), base);
        assert_eq!(
            scale_by_factor(base, Factor::new(50)),
            Duration::from_secs(2)
        );
        assert_eq!(
            scale_by_factor(base, Factor::new(150)),
            Duration::from_secs(6)
        );
    }

    #[test]
    fn sqrt_is_fixed_point() {
        assert_eq!(sqrt_value(Value::from_int(4)), Value::from_int(2));
        assert_eq!(sqrt_value(Value::from_int(9)), Value::from_int(3));
        assert_eq!(sqrt_value(Value::from_int(2)).to_int(), 1);
        assert_eq!(sqrt_value(Value::ZERO), Value::ZERO);
    }

    #[test]
    fn talent_level_curve_matches_tome() {
        assert_eq!(talent_level_factor(1), Factor::BASE);
        assert_eq!(talent_level_factor(4).raw(), 180);
        assert_eq!(talent_level_factor(9).raw(), 260);
    }
}
