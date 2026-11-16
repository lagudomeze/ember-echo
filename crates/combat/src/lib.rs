//! 战斗：命中、伤害、减伤、状态与投射物。
//!
//! 按 D17，目前**所有战斗代码放在一个 crate**；分层以后再讨论。
//!
//! - 判定原语：[`Chance`] / [`Contest`] / [`Potency`]；
//! - 闪避：[`EvasionCheck`]（[`NeverMiss`] / [`AccuracyVsEvasion`]）；
//! - 减伤：[`DamageReduction`]（[`NoReduction`] / [`ResistanceOnly`] / [`ArmorThenResistance`]）；
//! - 伤害规格：[`DamageSpec`]（Physical / Fire / Arcane），组件 [`DealsDamage`]；
//! - 公式：[`DamageFormula`] + [`Part`]，读 [`StatView`]；
//! - 运行时：`Talent` / `Projectile` / `Status` 容器 + [`Triggered`] 消息。

mod chance;
mod components;
mod contest;
mod formula;
mod health;
mod hit;
mod messages;
mod mitigation;
mod potency;
mod spec;
mod stats;
mod systems;

pub use chance::Chance;
pub use components::{
    ActivationSpec, AreaTargeting, ExpiresAt, Pos, Projectile, ProjectileSpawn, StatusApply,
    StatusOf, StatusSpec, Statuses, Talent, TalentOf, Talents, TargetMode,
};
pub use contest::Contest;
pub use formula::{DamageFormula, Part};
pub use health::{BaseMaxHealth, Dead, Health, HealthMut};
pub use hit::{AccuracyVsEvasion, EvasionCheck, NeverMiss};
pub use messages::{DamageResolved, Triggered, UseTalent};
pub use mitigation::{ArmorThenResistance, DamageReduction, NoReduction, ResistanceOnly};
pub use potency::Potency;
pub use spec::{
    Arcane, ArcaneDamage, DamageSpec, DealsDamage, Fire, FireDamage, Physical, PhysicalDamage,
};
pub use stats::{
    Accuracy, Armor, BasePower, Evasion, MindPower, MindSave, PhysicalPower, PhysicalSave, Resist,
    SpellPower, SpellSave, StatView, accuracy, armor, evasion, mind_power, mind_save,
    physical_power, physical_save, resist, spell_power, spell_save,
};
pub use systems::{
    CombatRng, Turn, activate_talent_system, advance_turn_system, cleanup_projectiles_system,
    damage_effect_system, expire_status_system, projectile_motion_system, projectile_spawn_system,
    status_apply_system,
};
