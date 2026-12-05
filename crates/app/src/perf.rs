//! 窗口版性能取样（`--perf [n] --frames N`）：真实渲染 + 逻辑帧耗时统计。
//!
//! 与 `--headless --stress` 的区别：这里跑完整渲染管线（体素/单位/特效/HUD），
//! 关闭垂直同步后逐帧测量，用于回答"画面层能撑多少敌人"。
//!
//! 输出一行 `PERF ...` 后自动退出；不进 CI（需要图形环境），结果人工记录到
//! `docs/DELIVERY.md` 的性能基线小节。

use std::time::Instant;

use bevy::prelude::*;
use bevy::window::{PresentMode, PrimaryWindow};

use crate::scene::{ArenaAssets, SceneReady};

/// 性能取样配置。
#[derive(Resource, Debug, Clone, Copy)]
pub struct PerfConfig {
    /// 额外生成的敌人数。
    pub enemies: u32,
    /// 采样帧数。
    pub samples: u32,
    /// 采样前的预热帧（让场景/资产/首帧着色器就位）。
    pub warmup: u32,
}

#[derive(Resource, Default)]
struct PerfState {
    spawned: bool,
    warmed: u32,
    samples: Vec<f64>,
    last: Option<Instant>,
    presented: bool,
}

/// 把性能取样系统装到窗口 App 上。
pub fn install(app: &mut App, enemies: u32, samples: u32) {
    app.insert_resource(PerfConfig {
        enemies,
        samples,
        warmup: 90,
    })
    .init_resource::<PerfState>()
    .add_systems(
        Update,
        (perf_disable_vsync, perf_spawn, perf_measure).chain(),
    );
}

/// 关闭垂直同步：否则帧耗时会被 60Hz 显示刷新钳到 16.6ms，测不出真实开销。
fn perf_disable_vsync(
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
    mut state: ResMut<PerfState>,
) {
    if state.presented {
        return;
    }
    state.presented = true;
    for mut window in &mut windows {
        window.present_mode = PresentMode::AutoNoVsync;
    }
}

/// 场景就绪后在玩家周围刷额外敌人（与 `--headless --stress` 同一份生成逻辑）。
fn perf_spawn(
    mut state: ResMut<PerfState>,
    config: Res<PerfConfig>,
    mut commands: Commands,
    ready: Res<SceneReady>,
    assets: Res<ArenaAssets>,
    world: Res<voxel::query::VoxelWorld>,
    players: Query<&spatial::Footprint, With<app_core::Player>>,
) {
    if state.spawned || !ready.ready {
        return;
    }
    let positions: Vec<spatial::TilePos> =
        players.iter().map(|footprint| footprint.origin).collect();
    if positions.is_empty() {
        return;
    }
    let spawned = crate::scene::spawn_stress_enemies(
        &mut commands,
        &assets,
        &world,
        &positions,
        config.enemies,
    );
    state.spawned = true;
    print_spawn(config.enemies, spawned);
}

/// 逐帧计时并在采样完成后打印统计、退出。
fn perf_measure(
    mut state: ResMut<PerfState>,
    config: Res<PerfConfig>,
    mut exit: MessageWriter<AppExit>,
    enemies: Query<(), With<crate::scene::Enemy>>,
) {
    if !state.spawned {
        return;
    }
    let now = Instant::now();
    let delta_ms = state
        .last
        .map(|last| now.duration_since(last).as_secs_f64() * 1000.0);
    state.last = Some(now);
    if state.warmed < config.warmup {
        state.warmed += 1;
        return;
    }
    if let Some(delta_ms) = delta_ms {
        state.samples.push(delta_ms);
    }
    if state.samples.len() < config.samples as usize {
        return;
    }
    let mut sorted = state.samples.clone();
    sorted.sort_by(f64::total_cmp);
    let avg = sorted.iter().sum::<f64>() / sorted.len() as f64;
    let p95 = sorted[(sorted.len() * 95 / 100).min(sorted.len() - 1)];
    let max = *sorted.last().unwrap_or(&avg);
    print_report(sorted.len(), avg, p95, max, enemies.iter().count());
    exit.write(AppExit::Success);
}

/// 打印刷怪进度（`--perf` 的产品输出）。
#[expect(clippy::print_stdout, reason = "`--perf` 的产品输出就是这份性能报告")]
fn print_spawn(requested: u32, spawned: usize) {
    println!("PERF | spawn requested={requested} spawned={spawned}");
}

/// 打印性能统计（`--perf` 的产品输出）。
#[expect(clippy::print_stdout, reason = "`--perf` 的产品输出就是这份性能报告")]
fn print_report(frames: usize, avg: f64, p95: f64, max: f64, enemies: usize) {
    println!(
        "PERF | frames={frames} avg_ms={avg:.2} p95_ms={p95:.2} max_ms={max:.2} fps={:.0} enemies={enemies}",
        1000.0 / avg.max(0.001)
    );
}
