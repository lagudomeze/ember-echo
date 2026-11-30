//! # content —— 配置化内容层（组合根）
//!
//! 规则见 `docs/design/配置化内容层-v1.md`：
//! **新领域 = 新资产目录 + 新 loader + 私有 enum**，不往战斗 loader 里塞。
//!
//! - 资产：`data/**.scn.json`（JSON + 复合扩展名），机械工具在 `content-asset` crate
//! - loader：`loaders/`，每个领域一个文件，产出领域 `Asset` 或 `ScenePatch`
//! - 运行时：`attributes`（属性块的实体接线）、`vitals`（池的接线）、
//!   `combat/`（施法/反应/打断）、`crafting/`（制造）
//!
//! 已拆出的领域 crate：`voxel`（体素资产/查询/破坏）。
//!
//! 数值机制（定点数、修正、派生、池、随机）来自机制层小 crate：
//! `value` / `adjust` / `recompute` / `resource` / `rng` / `spatial` / `timeline` / `contest`。
//! 本 crate 只保留**游戏规则与内容接线**，不重复实现机制。
//!
//! 本 crate 不含渲染/窗口；`ContentPlugin` 只做资产与固定步长系统接线。

pub mod attributes;
pub mod combat;
pub mod components;
pub mod effects;
pub mod equipment;
pub mod loaders;
pub mod plugin;
pub mod prelude;
pub mod vitals;

/// 制造领域已拆成独立 crate [`crafting`]；这里 re-export 保持 `content::crafting` 路径。
pub use crafting;

pub use plugin::ContentPlugin;
