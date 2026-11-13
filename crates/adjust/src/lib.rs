//! 数值修正：修正类型、关系收集。
//!
//! | 模块 | 内容 |
//! |---|---|
//! | [`modifier`] | 纯逻辑：`Modifier`（Flat / Incr / More）、`compute`、`Adjust<T>` 组件 |
//! | [`relations`] | 关系组：`EntitySpec`、`RelationFilter`、`restore_empty` 钩子 |
//! | [`views`] | ECS 视图：`Adjusts`（关系组上的修正读取） |
//!
//! 数据流：
//!
//! ```text
//! 关系目标上的 Adjust<T> ──Adjusts──> Modifier
//! ```
//!
//! `Final<T>` 与"值没变不写"的重算机制在 `recompute` crate。
//!
//! 关系组用元组描述，例如 `(Equipment,)`；`EntitySpec` 提供查询项、变更过滤
//! 与实体迭代。
//!
//! 关系目标类型要挂"空集合不删除"钩子，否则 `Changed<Targets>` 在集合变空后不再触发：
//!
//! ```
//! # use bevy_ecs::prelude::*;
//! # #[derive(Component)] #[relationship(relationship_target = Owners)]
//! # struct OwnerOf(Entity);
//! #[derive(Component, Default)]
//! #[relationship_target(relationship = OwnerOf)]
//! #[component(on_remove = adjust::restore_empty::<Owners>)]
//! struct Owners(Vec<Entity>);
//! ```

pub mod modifier;
pub mod relations;
pub mod views;

pub use modifier::{Adjust, Modifier, compute};
pub use relations::{EntitySpec, RelationFilter, restore_empty};
pub use views::Adjusts;
