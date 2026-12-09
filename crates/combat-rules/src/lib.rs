//! 战斗规则运行时：属性块、资源池、装备修正、施法/反应/打断/天赋/投射物/效果。
//!
//! 这一层是"角色与战斗"的领域实现，**不依赖 `content` 组合根**：
//! - 配置数据来自 [`content_data`]（effect/damage/object/variant）与 [`talent`]（天赋 schema）；
//! - 数值/时间/随机/对抗机制来自机制层小 crate（`value`/`adjust`/`recompute`/`resource`/
//!   `rng`/`spatial`/`timeline`/`contest`）；
//! - 地形只读查询来自 [`voxel`]。
//!
//! 模块分工：
//!
//! | 模块 | 职责 |
//! |---|---|
//! | [`attributes`] | `attributes` 配置 → 属性块实体（Stats/DerivedStats 接线；伤害管线直读 `Final<T>`） |
//! | [`components`] | 战斗/资源/状态相关的运行时组件（`CombatStats`/`Loadout`/抗性…） |
//! | [`effects`] | 状态效果实体（`EffectInstance` + 关系目标） |
//! | [`equipment`] | `Loadout` → 装备实体 + `Adjust<T>` 修正 |
//! | [`vitals`] | 生命/耐力/法力池的接线 |
//! | [`combat`] | 施法相位、命中/豁免、反应窗口、打断、投射物、天赋实例、效果运行时 |
//! | [`npc_loader`] | NPC 场景 loader（`NpcComp` → `ScenePatch`），跟它构造的运行时组件同住 |
//!
//! 装配入口是 [`CombatRulesPlugin`]：它初始化运行时资源、注册消息、声明
//! [`combat::ContentSet`] 顺序并把系统链挂到 `FixedUpdate`。loader 的**注册**仍由
//! 内容组合根（`content-bootstrap`）负责，本 crate 只提供 loader 实现。

pub mod action;
pub mod action_gauge;
pub mod attributes;
pub mod combat;
pub mod components;
pub mod effects;
pub mod equipment;
pub mod npc_loader;
mod plugin;
pub mod skill;
pub mod stat_modifiers;
pub mod vitals;

pub use plugin::CombatRulesPlugin;
