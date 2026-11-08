//! Ember Echo M1 入口。
//!
//! - 正常启动：`cargo run -p app`（打开窗口）
//! - 无头 smoke：`cargo run -p app -- --headless --frames 600`

use app::{build_windowed_app, headless};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--headless") {
        let frames = parse_frames(&args);
        headless::run(frames);
    } else {
        build_windowed_app().run();
    }
}

fn parse_frames(args: &[String]) -> u32 {
    args.iter()
        .position(|arg| arg == "--frames")
        .and_then(|index| args.get(index + 1))
        .and_then(|value| value.parse().ok())
        .unwrap_or(600)
}
