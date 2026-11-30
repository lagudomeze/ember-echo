//! 概率与随机源：`Chance`（判定）+ `Random`（可复现的 Bevy 资源）。
//!
//! 为什么单独成 crate：概率与随机是**跨领域的机制**（战斗、掉落、制造、AI 都要用），
//! 不属于 combat。上层只依赖这个 crate 的 `Chance` / `Random`，不直接碰 `rand`。

mod chance;
mod random;

pub use chance::Chance;
pub use random::Random;
