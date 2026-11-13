//! # content —— 配置化内容层
//!
//! 规则见 `docs/design/配置化内容层-v1.md`：
//! **新领域 = 新资产目录 + 新 loader + 私有 enum**，不往战斗 loader 里塞。
//!
//! - 资产：`data/**.scn.json`（JSON + 复合扩展名）
//! - loader：`loaders/`，每个领域一个文件，产出领域 `Asset` 或 `ScenePatch`
//! - 运行时：`attributes`（主属性→二级属性派生链）、`resource`（池/刻度的通用机制）、
//!   `vitals`（生命/耐力/法力池）、`combat/`（施法/反应/打断）、
//!   `voxel/`（查询）、`crafting/`（制造）
//!
//! 本 crate 不含渲染/窗口；`ContentPlugin` 只做资产与固定步长系统接线。

pub mod asset;
pub mod attributes;
pub mod combat;
pub mod components;
pub mod crafting;
pub mod effects;
pub mod equipment;
pub mod loaders;
pub mod plugin;
pub mod prelude;
pub mod resource;
pub mod vitals;
pub mod voxel;

pub use plugin::ContentPlugin;
