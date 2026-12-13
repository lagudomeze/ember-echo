//! 跨局档案：MetaProfile/MetaState、每日/赛季、历史/图鉴/精通、故事账本。
//!
//! 负责：纯数据与纯函数（存档结构、派生文案、日期/种子换算）。
//! 不负责：落盘 I/O 与 ECS 系统（在 `app-sim`）。

mod daily;
mod profile;
mod progress;
mod save_migration;
mod story;

pub use daily::*;
pub use profile::*;
pub use progress::*;
pub use save_migration::*;
pub use story::*;
