//! 表现层共享底座（不依赖 content、不依赖渲染后端）。
//!
//! 只放"多个表现层 crate 都要用"的东西，按职责拆成模块，公开路径统一从 crate 根
//! re-export（`app_core::Player`、`app_core::MetaProfile` 等原路径保持不变）：
//!
//! - [`shared`]：玩家/职业/色觉/日志/等距坐标等通用类型与纯 helper；
//! - [`meta`]：跨局档案、每日/赛季、历史/图鉴/精通、故事账本；
//! - [`catalog`]：事件/商店/挑战/奖励目录与文案 helper；
//! - [`economy`]：价格/金币/掉落/奖励数值 helper；
//! - [`achievements`]：成就定义、稳定 id/标签、评估输入与判定。
//!
//! 依赖只有 `bevy` + `spatial`：可以在无窗口、无 content 的环境里单测。

pub mod display;

mod achievements;
mod catalog;
mod economy;
mod meta;
mod shared;

pub use achievements::*;
pub use catalog::*;
pub use economy::*;
pub use meta::*;
pub use shared::*;
