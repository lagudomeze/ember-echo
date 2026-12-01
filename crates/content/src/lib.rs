//! # content —— 内容组合根
//!
//! 内容层已按 D33 crate 地图拆成小 crate，本 crate 只保留**组合职责**：
//!
//! | crate | 职责 |
//! |---|---|
//! | [`content_asset`] | 内容资产机械工具（JSON / include / Scene-Bundle 组合） |
//! | [`content_data`] | 纯配置 schema + loader（ai/damage/object/effect/variant） |
//! | [`talent`] | 天赋 schema + 运行时组件 + `ScenePatch` loader |
//! | [`crafting`] | 配方/工作台资产 + 背包 + 制造系统 |
//! | [`voxel`] | 体素资产/查询/破坏（自带 `VoxelPlugin`） |
//! | [`combat_rules`] | 战斗规则运行时（属性/池/装备/施法/反应/打断/天赋/投射物/效果） |
//!
//! 本 crate 里只剩：
//! - `loaders/npc_loader.rs`：把 NPC 配置展开成实体 scene（要构造运行时组件）；
//! - `plugin.rs`：**内容组合根**，把各领域 crate 的 loader/系统装进 `App`；
//!
//! 拆到 `combat_rules` 等 crate 的模块在这里 re-export，保持 `content::combat` /
//! `content::attributes` 等旧路径可用（迁移期兼容，最终路径以新 crate 为准）。
//!
//! 本 crate 不含渲染/窗口；`ContentPlugin` 只做资产与固定步长系统接线。
//!
//! ## 依赖方向（D33）
//!
//! `content` 是组合根，只依赖领域 crate：`combat-rules` / `voxel` / `crafting` /
//! `content-data`。机制层（`adjust` / `contest` / `resource` / `spatial` / `value`）
//! 由 `combat-rules` 与 `combat` 使用，本 crate **不直接依赖**；下面的 re-export
//! 只提供模块路径兼容（`content::attributes` 等）。

pub mod loaders;
pub mod plugin;

/// 战斗规则运行时已拆成独立 crate [`combat_rules`]；这里 re-export 保持旧模块路径。
pub use combat_rules::{action, attributes, combat, components, effects, equipment, vitals};
/// 制造领域已拆成独立 crate [`crafting`]；这里 re-export 保持 `content::crafting` 路径。
pub use crafting;

pub use plugin::ContentPlugin;
