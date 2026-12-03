//! 窗口版截图自检：启动后等待若干帧截取主窗口落盘，再自动退出。
//!
//! 仅用于本地/无人值守的渲染冒烟：`cargo run -p app -- --screenshot target/shots/game.png`。
//! 由 `main` 在窗口版分支按 CLI 参数挂载；headless 不加载本插件。

use std::path::PathBuf;

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};

#[derive(Resource, Debug, Clone)]
struct ScreenshotRig {
    path: PathBuf,
    warmup_frames: u32,
    exit_frames: u32,
    captured: bool,
}

/// 截图自检插件：`warmup_frames` 帧后截图，`exit_frames` 帧后退出。
pub struct ScreenshotPlugin {
    path: PathBuf,
    warmup_frames: u32,
}

impl ScreenshotPlugin {
    /// 默认等 300 帧（约 5 秒）再截图，确保资源与场景都已就绪。
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            warmup_frames: 300,
        }
    }
}

impl Plugin for ScreenshotPlugin {
    fn build(&self, app: &mut App) {
        if let Some(parent) = self.path.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            bevy::log::warn!("截图目录创建失败: {error}");
        }
        app.insert_resource(ScreenshotRig {
            path: self.path.clone(),
            warmup_frames: self.warmup_frames,
            exit_frames: 120,
            captured: false,
        })
        .add_systems(Update, drive_screenshot);
    }
}

fn drive_screenshot(
    mut rig: ResMut<ScreenshotRig>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    if !rig.captured {
        if rig.warmup_frames > 0 {
            rig.warmup_frames -= 1;
            return;
        }
        let path = rig.path.clone();
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path));
        rig.captured = true;
        return;
    }
    if rig.exit_frames > 0 {
        rig.exit_frames -= 1;
        return;
    }
    exit.write(AppExit::Success);
}
