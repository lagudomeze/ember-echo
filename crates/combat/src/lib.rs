//! 战斗判定：概率 / 对抗 / 强度倍率。
//!
//! 定位：只做"数值 → 判定结果"的纯逻辑。强度/豁免本身由
//! `recompute::Computable` 算出来（见 `examples/strength_from_attributes.rs`）。
//!
//! - [`Contest`]：攻方数值 vs 守方数值 → [`Chance`]（要掷骰）；
//! - [`Potency`]：攻方强度 vs 守方豁免 → [`Factor`]（不掷骰，效果倍率）；
//! - [`Chance`]：`0..=1` 的比例，可 [`Chance::roll`]。
//!
//! 语义类型（命中/闪避/物理强度/法术豁免）由上层用 newtype 包装后传进来，
//! 本 crate 只认 [`Milli`](value::Milli) / [`Factor`](value::Factor)。

mod chance;
mod contest;
mod potency;

pub use chance::Chance;
pub use contest::Contest;
pub use potency::Potency;
