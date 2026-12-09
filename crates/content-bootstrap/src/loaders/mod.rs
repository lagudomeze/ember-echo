//! NPC 场景 loader：本 crate 唯一需要构造实体 scene 的 loader。
//!
//! 纯解析 loader 在 `content_data`，天赋 loader 在 `talent`；其余领域直接由
//! 各自 crate 的模块提供，这里不再保留旧路径 re-export（见 AGENTS §1 分支/迁移约定）。

pub mod npc_loader;
