//! 战斗时间原语：绝对时刻的调度/到期/决策槽（原独立 crate `timeline`，并入 `combat`）。
//!
//! 同一件事的四种表达，全部基于**绝对时刻**（`Time<Fixed>` 的 `elapsed()` 时间轴）：
//!
//! | 问题 | 类型 / 系统 | 语义 |
//! |---|---|---|
//! | 某个动作到什么时刻结算 | [`Deadline`] + [`Due`] + [`collect_due`] | 到点后由上层消费，可改写下一次 |
//! | 某个东西什么时候消失 | [`ExpiresAt`] + [`Expired`] + [`expire_deadlines`] | 到期只打标记，销毁是上层语义 |
//! | 某个能力什么时候冷却好 | [`ReadyAt`] | 只读的绝对就绪时刻 |
//! | 什么时候该暂停等玩家 | [`DecisionSlot`] + [`SimFlow`] | 槽位空 = 暂停，不排期 |
//!
//! 约定：
//!
//! - 不用 `Timer`、不存"剩余时间"：比较 `now >= at` 是 O(1)，漏步不累积误差，暂停时绝对时刻天然冻结；
//! - 不自己维护时钟：模拟只在 `FixedUpdate` 里跑，[`fixed_clock`] 只是按默认频率造一个
//!   `Time<Fixed>` 给测试/无头环境用；暂停/倍速交给 `Time<Virtual>`；
//! - 只依赖 `bevy_ecs` + `bevy_time`，不 import 任何游戏资产/表现类型。

mod clock;
mod deadline;
mod expiry;
mod flow;

pub use clock::{DEFAULT_SIM_HZ, fixed_clock};
pub use deadline::{Deadline, DeadlineView, ReadyAt, ReadyAtView};
pub use expiry::{Expired, ExpiresAt, expire_deadlines};
pub use flow::{
    DecisionSlot, Due, SimFlow, collect_due, is_advancing, pause_when_slot_empty, resume,
};
