//! 每个领域一个 loader 文件；**不得**在一个 loader 里加入另一个领域的 enum 变体。
//!
//! 纯解析（不构造实体 scene）的 loader 已迁到 [`content_data`]；这里 re-export 保持
//! `crate::loaders::ai_loader` 等旧路径可用。
//!
//! 留在本 crate 的两个 loader 要构造实体 scene、依赖运行时组件：
//! - [`talent_loader`]：`TalentComp` → `ScenePatch`；
//! - [`npc_loader`]：NPC 配置 → 属性块 / 池 / 组件场景。

pub use content_data::loaders::{
    ai_loader, damage_loader, effect_loader, object_loader, variant_loader,
};

/// 天赋领域（配置 schema + 运行时组件 + loader）已拆到 [`talent`] crate；
/// 这里 re-export 保持 `crate::loaders::talent_loader` 旧路径。
pub use talent as talent_loader;

pub mod npc_loader;
