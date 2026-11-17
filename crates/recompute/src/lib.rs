//! 派生值重算。
//!
//! ```text
//! Final<T> ──ComputedMut::recompute()──> base（自身 Input 算出的）
//!                                     └> 关系组上的 Adjust<T>
//! ```
//!
//! - [`Final<T>`](Final)：只存最终值，不提供写入入口；
//! - [`Computable`]：描述"自己的输入"、公式（base）与全局配置资源（`Params`）；
//! - [`ComputedMut`]：把 base 与关系修正合成，值没变不写，返回 `bool`；
//! - [`ComputedFilter`]：输入变化 或 关系集合变化；
//! - [`recompute_system`]：标准重算系统（`Res<Params>` + 视图）。

mod computable;
mod final_value;
mod views;

pub use bevy_asset::{Asset, Assets, Handle, HandleTemplate};
pub use bevy_reflect::{TypePath, prelude::*};
pub use computable::{Computable, NoParams};
pub use final_value::Final;
pub use views::{ComputedFilter, ComputedMut, recompute_system};
