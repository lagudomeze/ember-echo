//! # content-bootstrap —— 内容组合根
//!
//! 内容层已按 D33 crate 地图拆成小 crate，本 crate 只保留**组合职责**：
//!
//! | crate | 职责 |
//! |---|---|
//! | [`content_asset`] | 内容资产机械工具（JSON / include / Scene-Bundle 组合） |
//! | [`content_data`] | 纯配置 schema + loader（ai/challenge/damage/effect/event/object/scenario/surface/variant） |
//! | [`talent`] | 天赋 schema + 运行时组件 + `ScenePatch` loader |
//! | [`crafting`] | 配方/工作台资产 + 背包 + 制造系统 |
//! | [`voxel`] | 体素资产/查询/破坏（自带 `VoxelPlugin`） |
//! | [`combat_rules`] | 战斗规则运行时（属性/池/装备/施法/反应/打断/天赋/投射物/效果） |
//!
//! 本 crate 里只剩：
//! - `loaders/npc_loader.rs`：把 NPC 配置展开成实体 scene（要构造运行时组件）；
//! - `plugin.rs`：内容启动装配，把各领域 crate 的 loader/插件装进 `App`。
//!
//! 本 crate 不含渲染/窗口；`ContentPlugin` 只做资产注册与领域插件装配。
//!
//! ## 依赖方向（D33）
//!
//! 本 crate 是组合根，只依赖领域 crate：`combat-rules` / `talent` /
//! `content-data` / `content-asset` / `crafting` / `voxel`。
//! 机制层（`value` / `adjust` / `recompute` / `resource` / `rng` / `spatial`）与
//! 战斗基础（`combat::time` / `combat::contest`）由领域 crate 使用，本 crate 不直接依赖。
//!
//! **注意**：迁移期的 facade（旧 `content` crate 的 `combat` 等 re-export）已在 P1 删除；
//! 新代码直接依赖 `combat_rules` / `talent` / `content_data` 等新 crate。

pub mod loaders;
pub mod plugin;

pub use plugin::ContentPlugin;
