//! Ember Echo 表现层**组合根**。
//!
//! 表现层已拆成小 crate（见 D33 crate 地图）：
//!
//! | crate | 职责 |
//! |---|---|
//! | [`app_core`] | 共享状态（Player / ArenaState / CombatLog）、调度 Set、格坐标、显示名 |
//! | [`app_visuals`] | 程序化占位纹理、调色板、真素材句柄、UnitLook 映射 |
//! | [`app_sim`] | 场景搭建、输入、AI 决策、玩法编排（无渲染后端，headless 可用） |
//! | `app_render` | 窗口渲染（相机/体素/单位/特效） |
//! | `app_hud` | HUD（资源条/技能栏/日志/波次/暂停） |
//!
//! 本 crate 只做三件事：**插件装配**、窗口版 App 构建、headless 入口。
//! 详细契约见 `docs/design/M1-可玩切片-v1.md`。

pub mod acceptance;
pub mod audio;
pub mod headless;
pub mod perf;

/// 共享状态与显示名映射在 [`app_core`]；这里 re-export 保持模块路径不变。
pub use app_core::display;
pub use app_core::{ArenaState, CombatLog, Player, data_dir, data_dir_string};
/// 逻辑插件与模块在 [`app_sim`]；这里 re-export 让 headless 与测试沿用 `app::ai` 等路径。
pub use app_sim::LogicPlugin as EmberLogicPlugin;
pub use app_sim::{ai, gameplay, input, scene};

use bevy::asset::AssetPlugin;
use bevy::image::ImagePlugin;
use bevy::prelude::*;
use content_bootstrap::ContentPlugin;

/// 表现层总插件（逻辑 + 渲染 + HUD）。
pub struct EmberEchoPlugin;

impl Plugin for EmberEchoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            EmberLogicPlugin,
            // 窗口版才启用决策槽暂停：无头/测试是连续推进驱动，不装这个插件。
            app_sim::DecisionPausePlugin,
            app_render::RenderPlugin,
            app_hud::HudPlugin,
            // 程序化音效只用 rodio 合成，无素材依赖；无设备时静默降级。
            audio::AudioPlugin,
        ));
    }
}

/// 构建带窗口的完整 App（默认五幕流程；不 run）。
pub fn build_windowed_app() -> App {
    build_windowed_app_with_plan("forest_clearing", app_core::RunPlan::default_acts())
}

/// 构建带窗口的完整 App，并指定单幕地图 id（调试/测试用；`data/scenes/{id}...` 或 `gen:seed`）。
pub fn build_windowed_app_with_map(map_id: &str) -> App {
    build_windowed_app_with_plan(map_id, app_core::RunPlan::single(map_id))
}

/// 构建带窗口的完整 App，指定起始地图与整局幕规划。
pub fn build_windowed_app_with_plan(map_id: &str, plan: app_core::RunPlan) -> App {
    build_windowed_app_with_plan_and_size(map_id, plan, (1280, 720))
}

/// 构建带窗口的完整 App，并指定窗口分辨率（截图基线需要 1280×720 / 1920×1080 两档）。
pub fn build_windowed_app_with_plan_and_size(
    map_id: &str,
    plan: app_core::RunPlan,
    resolution: (u32, u32),
) -> App {
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            // 内容层按"场景补丁"应用 `CombatStats` 等场景组件，Bevy 会在 spawn 钩子里
            // 打一条 ERROR（行为正常，只是噪音）；压测时 150 个敌人会刷屏，这里关掉该目标。
            .set(bevy::log::LogPlugin {
                filter: "wgpu=error,naga=warn,bevy_scene::scene_component=off".to_string(),
                ..default()
            })
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Ember Echo - M1 Forest Clearing".to_string(),
                    resolution: resolution.into(),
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
    app.insert_resource(app_core::MapChoice(map_id.to_string()));
    app.insert_resource(plan);
    app
}
