//! 战斗：基础属性、二级属性、资源池、时间调度与动作槽。
//!
//! - [`stats`]：六项基础属性（`Stats` scene + `recompute` + `StatsView`）；
//! - [`derived`]：九项二级属性（每项一个 SceneComponent + `recompute` + `DerivedView`）；
//! - [`pools`]：生命 / 法力 / 精力池与扣费；
//! - [`time`]：绝对 `Deadline` + `ReadyAt`（只读 Bevy `Time<Fixed>`）与 UI 视图；
//! - [`action`]：动作槽 `Action`、目标意图 `Targeting`、动作完成消息。
//!
//! 测试布局：纯逻辑单测留在各模块 `#[cfg(test)]`；需要 App / 资产 / scene 的
//! 集成测试放 `tests/`，共享夹具在 `tests/common/mod.rs`。

mod action;
mod derived;
mod pools;
mod stats;
mod time;

pub use action::{Action, ActionTriggered, MIN_WINDUP, Targeting, TilePos, finish_action_system};
pub use derived::{
    Accuracy, Armor, DerivedParams, DerivedProps, DerivedStats, DerivedView, Evasion, MindPower,
    MindSave, PhysicalPower, PhysicalSave, SpellPower, SpellSave, add_derived_systems,
};
pub use pools::{
    Cost, CostsView, Health, Insufficient, Mana, ModifierOf, Modifiers, PoolProps, PoolsView,
    Stamina, VitalsParams,
};
pub use stats::{
    Constitution, Cunning, Dexterity, Magic, Stat, StatTag, Stats, StatsProps, StatsView,
    StatsViewItem, Strength, Willpower, add_stats_systems,
};
pub use time::{Deadline, DeadlineView, ReadyAt, ReadyAtView};
