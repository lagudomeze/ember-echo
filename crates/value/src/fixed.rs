//! 定点小数的公共解析 / 格式化。

use serde::de;

/// 写死的 `Factor::SCALE`（`i64` 版），乘法内联用。
pub(crate) const FACTOR_SCALE_I64: i64 = 10_000;

pub(crate) fn clamp_i32(raw: i64) -> i32 {
    raw.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// 序列化：符号 + 整数部分 + 固定小数位（不裁尾零，便于阅读与 diff）。
pub(crate) fn format_fixed(raw: i32, scale: u32, decimals: usize) -> String {
    let sign = if raw < 0 { "-" } else { "" };
    let abs = raw.unsigned_abs();
    let whole = abs / scale;
    let frac = abs % scale;
    format!("{sign}{whole}.{frac:0width$}", width = decimals)
}

/// 解析定点小数：可选 `+`/`-`、整数可省略小数部分、小数位不得超过 `decimals`。
pub(crate) fn parse_fixed<E: de::Error>(text: &str, scale: i64, decimals: usize) -> Result<i32, E> {
    let text = text.trim();
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (whole_text, frac_text) = match digits.split_once('.') {
        Some((whole, frac)) => (whole, frac),
        None => (digits, ""),
    };
    if (whole_text.is_empty() && frac_text.is_empty())
        || !whole_text.bytes().all(|b| b.is_ascii_digit())
        || !frac_text.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(E::custom(format!("无效的定点数 `{text}`")));
    }
    if frac_text.len() > decimals {
        return Err(E::custom(format!("定点数 `{text}` 最多 {decimals} 位小数")));
    }

    fn overflow<E: de::Error>(text: &str) -> E {
        E::custom(format!("定点数 `{text}` 超出范围"))
    }

    let whole: i64 = if whole_text.is_empty() {
        0
    } else {
        whole_text.parse().map_err(|_| overflow(text))?
    };
    let mut frac: i64 = if frac_text.is_empty() {
        0
    } else {
        frac_text.parse().map_err(|_| overflow(text))?
    };
    for _ in frac_text.len()..decimals {
        frac *= 10;
    }
    let raw = whole
        .checked_mul(scale)
        .and_then(|value| value.checked_add(frac))
        .ok_or_else(|| overflow(text))?;
    let raw = if negative { -raw } else { raw };
    i32::try_from(raw).map_err(|_| overflow(text))
}
