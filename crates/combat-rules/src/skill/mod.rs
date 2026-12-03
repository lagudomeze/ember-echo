//! 技能组织：按「Ability → Execution（Process + Effect）→ Trigger」三层收口。
//!
//! 设计见 `docs/design/半季时制-技能系统-v1.md`：S1 = Effect 统一结算，S2 = Process 生命周期事件。
//!
//! ```text
//! Ability（技能入口）      cast_start_system：校验/扣费/冷却/生成 action 实体
//!   ↓
//! Execution（执行层）      action 实体（施法/移动） + 投射物实体   ← Process（[`process`] 统一生命周期事件）
//!   Effect（瞬时结算）     本模块：Effect 数据 + settle_effects 统一结算
//!   ↓
//! Trigger（事件层）        react / interrupt / damage_interrupt / DoT tick   ← 后续切片统一
//! ```
//!
//! ## 为什么要有 `Effect` 消息
//!
//! 之前「技能打出伤害/状态」散落在 `talent_effect_system`、`projectile_system` 里，
//! 各自直接写 `DamageEvent` / `ApplyEffect`。现在统一成：
//!
//! ```text
//! 执行层 ── 写 Effect（纯数据）──> settle_effects ──> DamageEvent / ApplyEffect
//! ```
//!
//! 好处：
//! - **单一结算入口**：以后加 Effect 种类（治疗/位移/生成地表）只改 resolver；
//! - **可观测**：Effect 是消息，测试/日志可以直接断言「本次技能结算了什么」；
//! - **贴合设计**：Effect 管"这一刻结算了什么"，不持有跨帧状态。
//!
//! 本模块**不碰时间**（Process/Deadline 的职责），也不做 Trigger 匹配。

pub mod effect;
pub mod execution;
pub mod process;
pub mod trigger;

pub use effect::{
    DamageEffect, DisplaceEffect, DisplaceMode, DisplacementApplied, Effect, RemoveStatus,
    StatusApply, settle_effects,
};
pub use execution::{ExecutionContext, execute_root, hp_percent};
pub use process::{ProcessFinished, ProcessKind, ProcessStarted};
pub use trigger::{OnHit, OnKill, OnMiss, TriggerEvent, Triggers};
