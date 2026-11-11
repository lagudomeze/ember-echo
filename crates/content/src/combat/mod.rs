//! 施法管线：cast 状态机 + 天赋书 + 反应窗口 + 打断 + 效果运行时。
//!
//! 这条管线**独立于伤害管线**：只产出 `CastActivated` / `InterruptEvent` / `CounterEvent` 等消息，
//! 具体伤害由 talent 效果系统走 `DamageEvent`。

pub mod cast;
pub mod contest;
pub mod effect_runtime;
pub mod interrupt;

pub mod projectile;
pub mod react;
pub mod systems;
pub mod talent_book;
pub mod talent_defs;

pub use cast::{
    CastActivated, CastFinished, CastInterrupted, CastPhase, CastRequest, CastStarted, CastState,
};
pub use contest::{Accuracy, Evasion, Hit};
pub use interrupt::{InterruptClass, InterruptEvent, interrupt_system};
pub use projectile::{Projectile, ProjectileImpact, projectile_system, spawn_projectile};
pub use react::{CounterEvent, ReactChoice, ReactKind, ReactWindow};
pub use systems::{
    ApplyEffect, ContentSet, DamageApplied, DamageEvent, build_schedule, build_world, step, step_n,
};
pub use talent_book::{TalentBook, TalentEntry, TalentLevelUp};
pub use talent_defs::{TalentDefs, Talents, spawn_talent, track_talent_defs};
