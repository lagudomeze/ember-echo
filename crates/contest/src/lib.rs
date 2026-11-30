//! 对抗判定机制（机制层 crate，无游戏内容）。
//!
//! 四种"差值 → 结果"的原语，全部用定点 [`Milli`] / [`Factor`]，零浮点、零运行时分派：
//!
//! | trait | 输入 | 输出 | 掷骰 |
//! |---|---|---|---|
//! | [`Contest`] | 攻方 / 守方数值 | [`Chance`](rng::Chance) | 是 |
//! | [`Potency`] | 强度 / 豁免 | [`Factor`] | 否 |
//! | [`ScaledDuration`] | 倍率 | [`Duration`](core::time::Duration) | 否 |
//! | [`Falloff`] | 环数 | [`Factor`] | 否 |
//!
//! 语义类型（命中 / 闪避 / 三系强度 / 豁免）由上层用 NewType 包出，防止传反；
//! 本 crate 只认 `Milli`。
//!
//! 常量默认值就是[战斗数值契约](../../docs/design/战斗数值契约-v1.md)的口径：
//! 命中基准 50%、夹 5..95%；强度中性 ×1.0、每点差 1%、夹 0..×2.5。

mod contest;
mod duration;
mod falloff;
mod potency;

pub use contest::Contest;
pub use duration::{DurationFactor, ScaledDuration, apply_scaled_durations};
pub use falloff::Falloff;
pub use potency::Potency;
