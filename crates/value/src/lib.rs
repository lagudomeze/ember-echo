//! 定点数值内核：`Milli`（1.0 = 1000）、`Factor`（1.0 = 10000）与 `Accumulator`。
//!
//! ## 类型规则（编译期强制）
//!
//! ```text
//! Milli + Milli    ✅             Milli + Factor   ❌
//! Milli - Milli    ✅             Milli * Milli    ❌
//! Milli * Factor   ✅             Factor * Milli   ❌
//! Factor + Factor  ✅（百分比叠加）  Factor * Factor  ✅（倍率相乘）
//! ```
//!
//! 数值只通过两种方式变化：同类相加，或者乘一个倍率。其余组合在类型层面不存在。
//!
//! ## 语义
//!
//! - 全程 `i32` 定点，算术溢出饱和、不 panic；
//! - `Milli * Factor` 用 `i64` 中间值（`milli × factor / 10000`），整数除法**向零截断**；
//! - 原始值不对外可读；展示用 `Display` / [`Milli::to_f32_for_display`]。
//!
//! ## 修正累加（[`Accumulator`]）
//!
//! 顺序固定：`(base + Σflat) × Σincr × Πmore`，每段乘法后截断。
//! `Incr` 是加法百分比（两条 +50% = ×2.0），`More` 是乘法百分比（两条 +50% = ×2.25）。
//!
//! ```
//! use value::{Accumulator, Factor, Milli};
//!
//! let mut acc = Accumulator::new();
//! acc.add_flat(Milli::from_int(10));
//! acc.add_incr(Factor::percent(50));
//! let result = acc.apply(Milli::from_int(100));
//! assert_eq!(result, Milli::from_int(165));
//! ```
//!
//! ## 序列化
//!
//! serde 用**定点小数字符串**，不暴露裸整数：
//!
//! - `Milli` → 3 位小数：`"1.500"`、`"-0.001"`、`"0.000"`；
//! - `Factor` → 倍率、4 位小数：`"1.5000"`（×1.5）、`"0.9950"`（×0.995）；
//! - 反序列化接受可选 `+`/`-`、省略小数（`"7"`）；超过精度或越界会报错。
//!
//! ```
//! use value::{Factor, Milli};
//!
//! let base = Milli::from_int(10);
//! let boosted = base * Factor::percent(50); // ×1.5
//! assert_eq!(boosted, Milli::from_int(15));
//! ```
//!
//! 下面两种写法编译不过（`compile_fail` 文档测试守着这条规则）：
//!
//! ```compile_fail
//! use value::{Factor, Milli};
//! let v = Milli::from_int(1) + Factor::ONE;
//! ```
//!
//! ```compile_fail
//! use value::{Factor, Milli};
//! let v = Milli::from_int(2) * Milli::from_int(3);
//! ```

mod accumulator;
mod factor;
mod fixed;
mod milli;

pub use accumulator::Accumulator;
pub use factor::Factor;
pub use milli::Milli;
