//! 表现层共享类型：玩家/职业/色觉/日志/等距坐标。
//!
//! 负责：多个表现层 crate 都要用的纯数据组件、资源、调度 Set 与坐标投影。
//! 不负责：成就、跨局档案、事件/商店目录与经济数值（见 crate 根同名模块）。
//!
//! 依赖只有 `bevy` + `spatial`，可在无窗口、无 content 的环境里单测。

mod class;
mod combat;
mod geometry;
mod loadout;
mod preview;
mod skill_book;
mod ui;

pub use class::*;
pub use combat::*;
pub use geometry::*;
pub use loadout::*;
pub use preview::*;
pub use skill_book::*;
pub use ui::*;

use std::path::{Path, PathBuf};

/// 开发期数据根目录：仓库根 `data/`。
///
/// 定义在共享底座里，表现层各 crate 的测试都用同一个数据根
/// （`CARGO_MANIFEST_DIR` 对 `crates/app-core` 与 `crates/app` 都指到仓库根下两级）。
pub fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
}

/// [`data_dir`] 的字符串形式（Bevy `AssetPlugin { file_path }` 用）。
pub fn data_dir_string() -> String {
    data_dir().to_string_lossy().into_owned()
}
