//! Ember Echo 表现层（M1 可玩垂直切片）。
//!
//! 分层：规则/数值全在 `content` + `prototype` + `game`；本 crate 只负责
//! 窗口、像素渲染、输入、镜头、HUD、AI 行为编排与波次/胜负。
//! 详细契约见 `docs/design/M1-可玩切片-v1.md`。

pub mod ai;
pub mod display;
pub mod gameplay;
pub mod headless;
pub mod hud;
pub mod input;
pub mod render;
pub mod scene;
pub mod visuals;

use std::collections::VecDeque;

/// 玩家标记（app 本地；玩法权威状态仍来自 content 组件）。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Player;

/// 竞技场波次/胜负状态（HUD 与玩法共享）。
#[derive(Resource, Debug, Clone)]
pub struct ArenaState {
    pub wave: u32,
    pub total_waves: u32,
    pub cleared: bool,
    pub failed: bool,
}

impl Default for ArenaState {
    fn default() -> Self {
        Self {
            wave: 0,
            total_waves: 2,
            cleared: false,
            failed: false,
        }
    }
}

/// 战斗日志（HUD 显示最近 N 条）。
#[derive(Resource, Debug, Default)]
pub struct CombatLog {
    pub lines: VecDeque<String>,
}

impl CombatLog {
    pub const CAPACITY: usize = 8;

    pub fn push(&mut self, line: impl Into<String>) {
        self.lines.push_back(line.into());
        while self.lines.len() > Self::CAPACITY {
            self.lines.pop_front();
        }
    }
}

use std::path::{Path, PathBuf};

use bevy::asset::AssetPlugin;
use bevy::image::ImagePlugin;
use bevy::prelude::*;
use content::ContentPlugin;

/// 开发期数据根目录：仓库根 `data/`。
pub fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
}

pub fn data_dir_string() -> String {
    data_dir().to_string_lossy().into_owned()
}

/// 纯逻辑插件（场景 / 输入 / AI / 玩法）：headless 也用它，不依赖渲染后端。
pub struct EmberLogicPlugin;

impl Plugin for EmberLogicPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            scene::ArenaPlugin,
            input::InputPlugin,
            ai::AiPlugin,
            gameplay::GameplayPlugin,
        ));
    }
}

/// 表现层总插件（逻辑 + 渲染 + HUD）。
pub struct EmberEchoPlugin;

impl Plugin for EmberEchoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((EmberLogicPlugin, render::RenderPlugin, hud::HudPlugin));
    }
}

/// 构建带窗口的完整 App（不 run）。
pub fn build_windowed_app() -> App {
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Ember Echo - M1 Forest Clearing".to_string(),
                    resolution: (1280, 720).into(),
                    ..default()
                }),
                ..default()
            })
            .set(AssetPlugin {
                file_path: data_dir_string(),
                ..default()
            })
            .set(ImagePlugin::default_nearest()),
    );
    // ContentPlugin 的 NPC 场景 loader 需要 `ScenePlugin`；Bevy 0.20 的 `DefaultPlugins`
    // 已经包含它（headless 用 MinimalPlugins 时才需要显式加），这里不能再加一次。
    app.add_plugins(ContentPlugin);
    app.add_plugins(EmberEchoPlugin);
    app
}
