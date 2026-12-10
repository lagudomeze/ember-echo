//! 战斗：基础属性、二级属性、资源池、时间调度、动作槽与效果。
//!
//! - [`stats`]：六项基础属性（`Stats` scene + `recompute` + `StatsView`）；
//! - [`derived`]：九项二级属性（每项一个 SceneComponent + `recompute` + `DerivedView`）；
//! - [`pools`]：生命 / 法力 / 精力池与扣费；
//! - [`action`]：动作槽 `Action`、目标意图 `TargetIntent`、动作完成消息；
//! - [`effect`]：`Effect` trait（关联触发消息 + `ctx`）+ 具体效果（伤害…）。
//!
//! 机制复用：概率/随机源在 [`rng`]，空间在 [`spatial`]；绝对时刻/到期与对抗判定
//! 曾是两个独立机制 crate（`timeline` / `contest`），按"战斗基础"口径并入本 crate：
//! [`time`]（调度/到期/决策槽）与 [`contest`]（差值 → 概率/倍率/时长/衰减）。
//!
//! 测试布局：纯逻辑单测留在各模块 `#[cfg(test)]`；需要 App / 资产 / scene 的
//! 集成测试放 `tests/`，共享夹具在 `tests/common/mod.rs`。

mod action;
pub mod contest;
mod derived;
mod effect;
mod health;
mod pools;
mod stats;
pub mod time;

pub use action::{Action, ActionTriggered, MIN_WINDUP, TargetIntent, finish_action_system};
pub use derived::{
    Accuracy, Armor, DerivedParams, DerivedProps, DerivedStats, DerivedView, Evasion, MindPower,
    MindSave, PhysicalPower, PhysicalSave, SpellPower, SpellSave, add_derived_systems,
    derived_systems,
};
pub use effect::{
    DamageTriggered, Effect, FireDamage, OnComplete, PhysicalDamage, TriggerContext,
    add_damage_effect_systems, damage_apply_system, trigger_on_complete,
};
pub use health::{Dead, HealthMut};
pub use pools::{
    Cost, CostsView, Health, Insufficient, Mana, ModifierOf, Modifiers, PoolProps, PoolsView,
    Stamina, VitalsParams,
};
pub use rng::{Chance, Random};
pub use spatial::TilePos;
pub use stats::{
    Constitution, Cunning, Dexterity, Level, Magic, Stat, StatTag, Stats, StatsProps, StatsView,
    StatsViewItem, Strength, Willpower, add_stats_systems, stats_systems,
};
pub use time::{Deadline, DeadlineView, ReadyAt, ReadyAtView};
