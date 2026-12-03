//! Ember Echo M1 入口。
//!
//! - 正常启动：`cargo run -p app`（打开窗口）
//! - 无头 smoke：`cargo run -p app -- --headless --frames 600`
//! - 无头半即时（决策槽暂停）：`cargo run -p app -- --headless --frames 600 --stg`
//! - 指定地图：`cargo run -p app -- --headless --frames 600 --map island_shallow`

mod screenshot;

use app::{build_windowed_app_with_map, headless};
use screenshot::ScreenshotPlugin;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let map_id = app_core::MapChoice::from_args(&args);
    let explicit_map = args.iter().any(|arg| arg == "--map");
    let difficulty = app_core::Difficulty::from_args(&args);
    if args.iter().any(|arg| arg == "--headless") {
        let frames = parse_frames(&args);
        let stg = args.iter().any(|arg| arg == "--stg");
        let plan = if explicit_map {
            app_core::RunPlan::single(map_id.id())
        } else {
            app_core::RunPlan::default_acts()
        };
        headless::run(frames, stg, map_id.id(), plan, difficulty);
    } else {
        let screenshot_path = parse_screenshot_path(&args);
        let mut app = if explicit_map {
            build_windowed_app_with_map(map_id.id())
        } else {
            app::build_windowed_app()
        };
        app.insert_resource(difficulty);
        if let Some(path) = screenshot_path {
            app.add_plugins(ScreenshotPlugin::new(path));
        }
        app.run();
    }
}

/// `--screenshot <path>`：窗口版截图自检。
fn parse_screenshot_path(args: &[String]) -> Option<String> {
    args.iter()
        .position(|arg| arg == "--screenshot")
        .and_then(|index| args.get(index + 1).cloned())
}

fn parse_frames(args: &[String]) -> u32 {
    args.iter()
        .position(|arg| arg == "--frames")
        .and_then(|index| args.get(index + 1))
        .and_then(|value| value.parse().ok())
        .unwrap_or(600)
}
