//! Ember Echo M1 入口。
//!
//! - 正常启动：`cargo run -p app`（打开窗口）
//! - 无头 smoke：`cargo run -p app -- --headless --frames 600`
//! - 无头半即时（决策槽暂停）：`cargo run -p app -- --headless --frames 600 --stg`
//! - 指定地图：`cargo run -p app -- --headless --frames 600 --map island_shallow`

use app::{build_windowed_app_with_map, headless};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let map_id = app_core::MapChoice::from_args(&args);
    if args.iter().any(|arg| arg == "--headless") {
        let frames = parse_frames(&args);
        let stg = args.iter().any(|arg| arg == "--stg");
        headless::run(frames, stg, map_id.id());
    } else {
        build_windowed_app_with_map(map_id.id()).run();
    }
}

fn parse_frames(args: &[String]) -> u32 {
    args.iter()
        .position(|arg| arg == "--frames")
        .and_then(|index| args.get(index + 1))
        .and_then(|value| value.parse().ok())
        .unwrap_or(600)
}
