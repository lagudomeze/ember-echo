//! 目标锁定提示：被 Tab 锁定的敌人脚下画一圈脉冲金环 + 四角标记。
//!
//! 半即时战斗里"我正在对谁出手"必须一眼可见，否则按技能会打错目标。
//! 本模块**只读** [`app_core::Selection`] 与目标的 `Footprint`，不改任何玩法状态。
//!
//! 视觉口径：
//! - 主环：半径随 `sin(t·6)` 轻微呼吸（±5%），金色半透明；
//! - 内环：固定细环，标示格子中心；
//! - 四角：`|`/`-` 短刻度，强化"锁定框"的机械感。

use bevy::prelude::*;

use spatial::Footprint;

use crate::{TILE, tile_to_world};

/// 锁定的敌人已被 despawn 时，最多保留提示的宽限（秒），避免残留幽灵标记。
pub const TARGET_STALE_SECS: f32 = 0.1;

/// 锁定环的呼吸频率（次/秒，弧度）。
pub const TARGET_PULSE_RATE: f32 = 6.0;

/// 主环半径（格比例，纯函数）：`phase` 为呼吸相位，返回 `TILE × 系数`。
pub fn target_ring_radius(phase: f32) -> f32 {
    TILE * (0.40 + 0.02 * phase.sin())
}

/// 锁定环颜色（纯函数）：金色，带轻微呼吸透明度。
pub fn target_ring_color(phase: f32) -> Color {
    let alpha = 0.75 + 0.15 * phase.sin();
    Color::srgba(1.0, 0.82, 0.30, alpha.clamp(0.0, 1.0))
}

/// 每帧给锁定目标画环（没有锁定 / 目标已消失则什么都不画）。
pub fn draw_target_ring(
    mut gizmos: Gizmos,
    time: Res<Time<Real>>,
    selection: Res<app_core::Selection>,
    targets: Query<&Footprint>,
) {
    let Some(selected) = selection.selected else {
        return;
    };
    let Ok(footprint) = targets.get(selected) else {
        return;
    };
    let center = tile_to_world(footprint.origin);
    let phase = time.elapsed_secs() * TARGET_PULSE_RATE;
    let radius = target_ring_radius(phase);
    let color = target_ring_color(phase);

    gizmos
        .circle_2d(Isometry2d::from_translation(center), radius, color)
        .resolution(36);
    gizmos
        .circle_2d(
            Isometry2d::from_translation(center),
            TILE * 0.26,
            Color::srgba(1.0, 0.92, 0.55, 0.35),
        )
        .resolution(24);

    // 四角刻度（"锁定框"感）。
    let tick = TILE * 0.12;
    let corner = TILE * 0.36;
    for (dx, dy) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
        let x = center.x + dx * corner;
        let y = center.y + dy * corner;
        gizmos.line_2d(Vec2::new(x, y), Vec2::new(x + dx * tick, y), color);
        gizmos.line_2d(Vec2::new(x, y), Vec2::new(x, y + dy * tick), color);
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{TARGET_PULSE_RATE, target_ring_color, target_ring_radius};
    use crate::TILE;

    #[test]
    fn ring_radius_breathes_around_base() {
        let base = TILE * 0.40;
        for step in 0..64 {
            let phase = f32::from(step as i16) * TARGET_PULSE_RATE / 8.0;
            let radius = target_ring_radius(phase);
            assert!((radius - base).abs() <= TILE * 0.021, "半径呼吸应很小");
            assert!(radius > 0.0);
        }
    }

    #[test]
    fn ring_color_stays_readable() {
        for step in 0..64 {
            let phase = f32::from(step as i16) * 0.2;
            let color = target_ring_color(phase);
            assert!(color.alpha() > 0.5, "锁定环不能淡到看不见");
        }
    }
}
