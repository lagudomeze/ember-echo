//! 战斗：基础属性与二级属性。
//!
//! - [`stats`]：六项基础属性（`Stats` scene + `recompute` + `StatsView`）；
//! - [`derived`]：九项二级属性（每项一个 SceneComponent + `recompute` + `DerivedView`）。

#[cfg(test)]
pub mod test_support;

mod derived;
mod pools;
mod stats;
mod time;

pub use derived::{
    Accuracy, Armor, DerivedProps, DerivedStats, DerivedView, Evasion, MindPower, MindSave,
    PhysicalPower, PhysicalSave, SpellPower, SpellSave, add_derived_systems,
};
pub use pools::{
    Cost, CostsView, Health, Insufficient, Mana, ModifierOf, Modifiers, PoolProps, PoolsView,
    Stamina, VitalsParams,
};
pub use stats::{
    Constitution, Cunning, Dexterity, Magic, Stat, StatTag, Stats, StatsProps, StatsView,
    StatsViewItem, Strength, Willpower, add_stats_systems,
};
pub use time::{
    ActionTriggered, Casting, Clock, Deadline, Due, ReadyAt, collect_due_system,
    finish_casting_system,
};
