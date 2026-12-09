//! AI loader 的跨领域依赖：`skills[].talent` / `reaction_talents[]` 在 JSON 里只写
//! talent id，由 loader 解析成 `Handle<ScenePatch>`，并由真实 `TalentLoader` 加载。
//!
//! 这份测试放在 `talent` 里（而不是 `content-data`）：`AiLoader` 属于 `content-data`，
//! 但它引用的 `ScenePatch` 由 `talent` 定义；`talent` 本来就依赖 `content-data`，
//! 因此不必为测试制造反向依赖。
//!
//! 运行：`cargo test --offline -p talent --test ai_loader`
//!
//! 等待策略：异步加载靠**限时** `app.update()` 循环推进，绝不死等。

use std::path::Path;
use std::time::{Duration, Instant};

use bevy::app::TaskPoolPlugin;
use bevy::asset::{AssetApp, AssetPlugin, AssetServer, Assets, Handle};
use bevy::prelude::*;
use bevy::scene::ScenePatch;

use content_data::loaders::ai_loader::{AiLoader, AiProfileAsset};
use content_data::loaders::damage_loader::{DamageLoader, DamageTypeAsset};
use talent::TalentLoader;

// =============================================================================
// 0. 测试基础设施
// =============================================================================

/// `crates/talent/tests/fixtures/` 绝对路径（`CARGO_MANIFEST_DIR` = `crates/talent`）。
fn fixtures_dir() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .to_string_lossy()
        .into_owned()
}

/// 限时 `app.update()` 循环：资产加载是异步的，推进到条件成立；超时 panic。
fn drive(app: &mut App, what: &str, mut done: impl FnMut(&App) -> bool) {
    const TIMEOUT: Duration = Duration::from_secs(10);
    let start = Instant::now();
    loop {
        app.update();
        if done(app) {
            return;
        }
        assert!(start.elapsed() < TIMEOUT, "等待超时（{TIMEOUT:?}）：{what}");
        // 让 IoTaskPool 的读盘线程有机会推进。
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// fixtures App：资产根 = `tests/fixtures/`，注册 object + talent + ai + damage_type loader
/// 中本测试需要的三种（talent 产出的 `ScenePatch` 依赖 `DamageTypeAsset`）。
fn fixtures_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        AssetPlugin {
            file_path: fixtures_dir(),
            ..default()
        },
    ));
    app.init_asset::<ScenePatch>()
        .register_asset_loader(TalentLoader)
        .init_asset::<DamageTypeAsset>()
        .register_asset_loader(DamageLoader)
        .init_asset::<AiProfileAsset>()
        .register_asset_loader(AiLoader);
    app.finish();
    app.cleanup();
    app
}

// =============================================================================
// 1. ai fixture（跨领域引用 talent；talent 依赖 damage_type）
// =============================================================================

#[test]
fn loads_ai_fixture_and_resolves_talent_handles() {
    let mut app = fixtures_app();
    let asset_server = app.world().resource::<AssetServer>().clone();

    let ai_handle: Handle<AiProfileAsset> = asset_server.load("ai/probe.ai.scn.json");
    drive(&mut app, "probe.ai.scn.json 及其 talent 依赖", |_app| {
        asset_server.is_loaded_with_dependencies(&ai_handle)
    });

    let profiles = app.world().resource::<Assets<AiProfileAsset>>();
    let profile = profiles.get(&ai_handle).expect("AI fixture 应已加载");
    assert_eq!(profile.id, "probe");
    assert_eq!(profile.name, "探针 AI");
    assert!((profile.aggression - 0.75).abs() < f32::EPSILON);
    assert_eq!(profile.preferred_range, 2);
    assert!((profile.flee_hp_pct - 0.15).abs() < f32::EPSILON);
    assert!((profile.reaction_chance - 0.5).abs() < f32::EPSILON);

    assert_eq!(profile.skills.len(), 1);
    assert_eq!(profile.skills[0].priority, 5);
    assert_eq!(profile.skills[0].range, 2);
    assert_eq!(profile.reaction_talents.len(), 1);

    // 依赖的天赋 `ScenePatch` 必须真的加载好（`LoadedWithDependencies` 等了它）。
    let talents = app.world().resource::<Assets<ScenePatch>>();
    assert!(
        talents.get(&profile.skills[0].talent).is_some(),
        "skills[0].talent 的 Handle<ScenePatch> 应能解析"
    );
    assert!(
        talents.get(&profile.reaction_talents[0]).is_some(),
        "reaction_talents[0] 的 Handle<ScenePatch> 应能解析"
    );
}
