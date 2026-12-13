//! 玩家施法前摇的"聚能"反馈：收束光环 + 临界闪光。
//!
//! 半即时战斗里玩家按完技能到真正打出之间有前摇（0.1–0.6s），
//! 这段空档如果没有画面反馈，会觉得"按了没反应"。本模块在玩家脚下画：
//!
//! - **收束环**：从前摇开始的大圈向中心收缩，进度 = 已过 / 前摇；
//! - **内圈**：反相微光，让收束有层次；
//! - **临界闪光**：最后 25% 时间整环变白并加速脉动（"要打出去了"）。
//!
//! 只读 `CastState`（`app-render` 的硬约束：不写玩法状态）。

use bevy::prelude::*;

use combat_rules::action::ActionOf;
use combat_rules::combat::cast::{CastPhase, CastState};
use spatial::Footprint;

use app_core::{Projection, tile_screen_step, tile_to_world_in};

/// 临界闪光的起始进度（0.75 = 前摇最后 25%）。
pub const CRITICAL_PROGRESS: f32 = 0.75;
/// 收束环的起始半径（格比例）。
pub const CHARGE_BASE_RADIUS: f32 = 0.85;
/// 收束环的结束半径（格比例）。
pub const CHARGE_MIN_RADIUS: f32 = 0.22;

/// 前摇进度（纯函数）：`0..=1`；前摇为 0 时视为已完成（直接返回 1）。
pub fn windup_progress(
    now: core::time::Duration,
    started_at: core::time::Duration,
    windup: core::time::Duration,
) -> f32 {
    if windup.is_zero() {
        return 1.0;
    }
    let elapsed = now.saturating_sub(started_at).as_secs_f32();
    (elapsed / windup.as_secs_f32()).clamp(0.0, 1.0)
}

/// 收束环半径（纯函数，格比例）：随进度线性收束。
///
/// 以"格屏幕步长"为基准（等距 32 / 正交 64），相对格子比例在两套投影下一致。
pub fn charge_radius(progress: f32, projection: Projection) -> f32 {
    let t = progress.clamp(0.0, 1.0);
    tile_screen_step(projection)
        * (CHARGE_BASE_RADIUS - (CHARGE_BASE_RADIUS - CHARGE_MIN_RADIUS) * t)
}

/// 收束环颜色（纯函数）：金 → 白，临界阶段闪白。
pub fn charge_color(progress: f32, clock: f32) -> Color {
    let t = progress.clamp(0.0, 1.0);
    if t < CRITICAL_PROGRESS {
        // 金 → 亮金
        let g = 0.72 + 0.18 * t;
        return Color::srgba(1.0, g, 0.22, 0.55 + 0.25 * t);
    }
    // 临界：白闪（不要让 alpha 到 0，否则看起来像消失了）
    let blink = (clock * 26.0).sin() * 0.5 + 0.5;
    let alpha = 0.55 + 0.45 * blink;
    Color::srgba(1.0, 0.97, 0.88, alpha)
}

/// 内圈半径（纯函数）：与外环反相，制造"聚拢"层次。
pub fn charge_inner_radius(progress: f32, projection: Projection) -> f32 {
    let t = progress.clamp(0.0, 1.0);
    tile_screen_step(projection) * (0.55 - 0.38 * t) * (1.0 - 0.35 * t)
}

/// 玩家前摇时在脚下画聚能环（敌人不画：敌人用头顶倒计时 + 脚下进度圈）。
pub fn draw_player_cast_charge(
    mut gizmos: Gizmos,
    time: Res<Time<Fixed>>,
    real: Res<Time<Real>>,
    projection: Res<Projection>,
    casts: Query<(&ActionOf, &CastState)>,
    players: Query<(), With<app_core::Player>>,
    footprints: Query<&Footprint>,
) {
    let now = time.elapsed();
    for (action_of, cast) in &casts {
        if cast.phase != CastPhase::Windup || players.get(action_of.0).is_err() {
            continue;
        }
        let Ok(footprint) = footprints.get(action_of.0) else {
            continue;
        };
        let center = tile_to_world_in(footprint.origin, *projection);
        let progress = windup_progress(now, cast.started_at, cast.windup);
        let color = charge_color(progress, real.elapsed_secs());
        let radius = charge_radius(progress, *projection);
        crate::ellipse_2d(&mut gizmos, *projection, center, radius, color);
        crate::ellipse_2d(
            &mut gizmos,
            *projection,
            center,
            charge_inner_radius(progress, *projection),
            Color::srgba(1.0, 0.95, 0.72, 0.30 + 0.35 * progress),
        );
        // 临界阶段：四个方向向外"迸"一下的短刻线。
        if progress >= CRITICAL_PROGRESS {
            let tick = radius + tile_screen_step(*projection) * 0.10;
            for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                let dir = Vec2::new(dx, dy);
                gizmos.line_2d(center + dir * radius, center + dir * tick, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use super::{charge_color, charge_inner_radius, charge_radius, windup_progress};
    use app_core::{ISO_TILE_W, Projection};

    #[test]
    fn progress_is_clamped_and_handles_zero_windup() {
        let started = Duration::from_millis(1_000);
        assert_eq!(
            windup_progress(
                Duration::from_millis(1_100),
                started,
                Duration::from_millis(200)
            ),
            0.5
        );
        assert_eq!(
            windup_progress(
                Duration::from_millis(9_000),
                started,
                Duration::from_millis(200)
            ),
            1.0
        );
        assert_eq!(
            windup_progress(started, started, Duration::ZERO),
            1.0,
            "零前摇视为已完成"
        );
    }

    #[test]
    fn ring_converges_toward_center() {
        let step = ISO_TILE_W * 0.5;
        let start = charge_radius(0.0, Projection::Iso);
        let end = charge_radius(1.0, Projection::Iso);
        assert!(start > end, "半径应随进度收缩");
        assert_eq!(start, step * 0.85);
        assert!(end < step * 0.3, "结束时贴近脚下");
        assert!(
            charge_inner_radius(1.0, Projection::Iso) < charge_inner_radius(0.0, Projection::Iso)
        );
        // 正交下等比放大，相对格子比例不变。
        assert!(
            (charge_radius(0.0, Projection::Ortho) - step * 2.0 * 0.85).abs() < 1e-4,
            "正交聚能环 = 0.85 格步长"
        );
    }

    #[test]
    fn color_shifts_to_white_when_critical() {
        let early = charge_color(0.0, 0.0).to_srgba();
        let critical = charge_color(0.95, 0.0).to_srgba();
        assert!(critical.blue > early.blue, "临界应更白");
        assert!(critical.green > early.green);
        // 不同相位闪烁（alpha 变化），但始终可见。
        let a = charge_color(0.9, 0.0).to_srgba().alpha;
        let b = charge_color(0.9, 0.06).to_srgba().alpha;
        assert!(a > 0.5 && b > 0.5 && (a - b).abs() > 0.05);
    }
}
