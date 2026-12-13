//! 内容数据层：**纯配置 schema + 各领域 loader**（数据 → `Asset`）。
//!
//! 这一层只回答"配置文件长什么样、怎么解析成资产"，**不引用任何运行时组件/系统**：
//! - 每个领域一个 loader 文件（`ai` / `challenge` / `damage` / `effect` / `event` /
//!   `object` / `scenario` / `surface` / `variant`）；
//! - 领域私有 enum 只允许在定义处与解释处被 `match`（见工程约束 §3）；
//! - 依赖只有 `bevy`（asset/reflect）、`serde` 与 [`content_asset`]（JSON/include/组合工具）。
//!
//! 需要构造实体 scene 的 loader（`talent` / `npc`）仍在 `content`：
//! 它们要写入运行时组件，必须依赖 `content` 的领域类型，因此不放在本层。

pub mod loaders;
pub mod visual_manifest;
