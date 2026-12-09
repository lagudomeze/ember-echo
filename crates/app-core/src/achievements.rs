//! 跨局成就：定义、稳定 id/标签、评估输入与判定。
//!
//! 负责：`Achievement` 全量枚举与查找、`AchievementInput` 快照、
//! `evaluate_achievements` 纯判定、进度文案与解锁消息。
//! 不负责：档案落盘（`meta`）与 HUD 展示。
//!
//! 成就数量很大，按数据表/判定/输入拆成子模块，公开路径仍从本模块 re-export。

mod all;
mod defs;
mod evaluate;
mod ids;
mod input;
mod labels;
mod tail;

#[cfg(test)]
mod tests;

pub use defs::Achievement;
pub use evaluate::evaluate_achievements;
pub use input::{AchievementInput, AchievementUnlocked, achievement_progress};
