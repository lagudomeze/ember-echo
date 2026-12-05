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
    let class = parse_arg(&args, "--class")
        .and_then(|raw| app_core::PlayerClass::parse(&raw))
        .unwrap_or_default();
    let branch = parse_arg(&args, "--branch")
        .and_then(|raw| app_core::parse_branch(class, &raw))
        .unwrap_or(0);
    let color_vision = parse_arg(&args, "--colorblind")
        .and_then(|raw| app_core::ColorVision::parse(&raw))
        .unwrap_or_default();
    let challenges = parse_arg(&args, "--challenge")
        .map(|raw| app_core::ChallengeChoice::parse(&raw))
        .unwrap_or_default();
    let endless = app_core::EndlessMode(args.iter().any(|arg| arg == "--endless"));
    if args.iter().any(|arg| arg == "--headless") {
        let frames = parse_frames(&args);
        let stg = args.iter().any(|arg| arg == "--stg");
        let plan = if explicit_map {
            app_core::RunPlan::single(map_id.id())
        } else {
            app_core::RunPlan::default_acts()
        };
        headless::run(
            frames,
            stg,
            map_id.id(),
            plan,
            difficulty,
            class,
            branch,
            color_vision,
            challenges,
        );
    } else {
        let path = parse_screenshot_path(&args);
        let mut app = if explicit_map {
            build_windowed_app_with_map(map_id.id())
        } else {
            app::build_windowed_app()
        };
        app.insert_resource(difficulty);
        app.insert_resource(app_core::ClassChoice(class));
        app.insert_resource(app_core::BranchChoice(branch));
        app.insert_resource(app_core::ColorMode(color_vision));
        app.insert_resource(challenges);
        app.insert_resource(endless);
        if parse_arg(&args, "--colorblind").is_some() {
            app.insert_resource(app_core::ColorModeOverride(color_vision));
        }
        if let Some(path) = path {
            let demo = parse_arg(&args, "--demo");
            // 截图自检用独立档案：预置一份"老兵"进度，保证截图里的 meta 数字稳定，
            // 且不会污染玩家真实 profile。
            if let Some(profile) = seed_demo_profile() {
                app.insert_resource(profile);
            }
            app.add_plugins(ScreenshotPlugin::new(path).with_demo(demo));
        }
        app.run();
    }
}

/// 截图自检专用档案：每次重写一份固定进度的 profile，返回路径资源。
fn seed_demo_profile() -> Option<app_sim::scene::ProfilePath> {
    const DEMO_PROFILE: &str = r#"{
  "runs_started": 7,
  "runs_cleared": 2,
  "kills": 91,
  "gold_earned": 240,
  "best_act": 3,
  "best_wave": 6,
  "embers": 166,
  "upgrades": [],
  "achievements": [],
  "sfx_muted": false
}"#;
    let path = std::path::Path::new("target/shots/demo-profile.json");
    std::fs::create_dir_all("target/shots").ok()?;
    std::fs::write(path, DEMO_PROFILE).ok()?;
    Some(app_sim::scene::ProfilePath(path.to_path_buf()))
}

/// `--screenshot <path>`：窗口版截图自检。
fn parse_screenshot_path(args: &[String]) -> Option<String> {
    parse_arg(args, "--screenshot")
}

/// `<flag> <value>` 形式的参数取值。
fn parse_arg(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == flag)
        .and_then(|index| args.get(index + 1).cloned())
}

fn parse_frames(args: &[String]) -> u32 {
    args.iter()
        .position(|arg| arg == "--frames")
        .and_then(|index| args.get(index + 1))
        .and_then(|value| value.parse().ok())
        .unwrap_or(600)
}
