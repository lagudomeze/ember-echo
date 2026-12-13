//! 目标锁定 + 射程可视化：锁定的敌人脚下脉冲环、玩家脚下射程圈。
//!
//! 半即时战斗里两个判断必须一眼可见：
//! 1. **我在打谁**（锁定环），否则按技能会打错目标；
//! 2. **够不够得到**（射程圈），否则会白按一次技能。
//!
//! 本模块**只读** [`app_core::Selection`]、玩家天赋实例与位置，不改任何玩法状态。
//!
//! 视觉口径：
//! - 锁定环：金色呼吸环 + 四角刻度；目标在射程内时变**绿色**，超距变**红色**；
//! - 射程圈：锁定目标时在玩家脚下画当前最大技能射程的低透明度圆（虚线感由分段留白近似）。

use bevy::prelude::*;

use combat_rules::combat::talent_instance::TalentList;
use spatial::Footprint;
use talent::TalentParts;

use app_core::{Projection, ground_circle_y_scale, tile_screen_step, tile_to_world_in};

/// 锁定环的呼吸频率（次/秒，弧度）。
pub const TARGET_PULSE_RATE: f32 = 6.0;
/// 射程圈的分段数（每段绘制一圈小弧，做出"虚线圈"的感觉）。
pub const RANGE_RING_DASHES: usize = 24;

/// 主环半径（纯函数）：`phase` 为呼吸相位，返回 `格屏幕步长 × 系数`。
///
/// 等距步长 32（原 `TILE` 值，画面不变），正交步长 64（环相对格子仍是 0.4 格）。
pub fn target_ring_radius(phase: f32, projection: Projection) -> f32 {
    tile_screen_step(projection) * (0.40 + 0.02 * phase.sin())
}

/// 锁定环颜色（纯函数）：在射程内金色/绿色，超距红色；带轻微呼吸透明度。
pub fn target_ring_color(phase: f32, in_range: bool, has_target: bool) -> Color {
    let alpha = 0.75 + 0.15 * phase.sin();
    let alpha = alpha.clamp(0.0, 1.0);
    if !has_target {
        return Color::srgba(1.0, 0.82, 0.30, alpha);
    }
    if in_range {
        // 在射程内：偏绿的金色（"打得到"）。
        Color::srgba(0.65, 1.0, 0.45, alpha)
    } else {
        // 超距：红（"够不到"）。
        Color::srgba(1.0, 0.34, 0.24, alpha)
    }
}

/// 射程圈的段颜色（纯函数）：低透明度暖白，超距时偏红。
pub fn range_ring_color(in_range: bool) -> Color {
    if in_range {
        Color::srgba(0.72, 0.88, 0.62, 0.16)
    } else {
        Color::srgba(0.95, 0.42, 0.30, 0.14)
    }
}

/// 是否在射程内（纯函数）：切比雪夫距离 ≤ 射程。
pub fn within_range(distance: u32, range: u32) -> bool {
    distance <= range
}

/// 玩家所有天赋实例中的最大射程（纯函数；没有实例时为 0）。
pub fn max_cast_range(ranges: impl IntoIterator<Item = u32>) -> u32 {
    ranges.into_iter().max().unwrap_or(0)
}

/// 取某个玩家的最大射程（读天赋实例参数；缺失的实例跳过）。
fn player_max_range(player: Entity, lists: &Query<&TalentList>, parts: &Query<TalentParts>) -> u32 {
    let Ok(list) = lists.get(player) else {
        return 0;
    };
    max_cast_range(
        list.collection()
            .iter()
            .filter_map(|instance| parts.get(*instance).ok())
            .map(|parts| parts.targeting_spec().range),
    )
}

/// 每帧画锁定环 + 射程圈（没有锁定 / 目标已消失则什么都不画）。
pub fn draw_target_ring(
    mut gizmos: Gizmos,
    time: Res<Time<Real>>,
    projection: Res<Projection>,
    selection: Res<app_core::Selection>,
    targets: Query<&Footprint>,
    players: Query<(Entity, &Footprint), With<app_core::Player>>,
    lists: Query<&TalentList>,
    parts: Query<TalentParts>,
) {
    let Some(selected) = selection.selected else {
        return;
    };
    let Ok(target_footprint) = targets.get(selected) else {
        return;
    };
    let center = tile_to_world_in(target_footprint.origin, *projection);
    let phase = time.elapsed_secs() * TARGET_PULSE_RATE;

    // 玩家与射程（没有玩家/没有天赋时按"超距"处理，显示红色提示）。
    let mut in_range = false;
    if let Ok((player, player_footprint)) = players.single() {
        let range = player_max_range(player, &lists, &parts);
        let distance = chebyshev(player_footprint.origin, target_footprint.origin);
        in_range = within_range(distance, range);
        let player_center = tile_to_world_in(player_footprint.origin, *projection);
        draw_range_ring(&mut gizmos, *projection, player_center, range, in_range);
    }

    let step = tile_screen_step(*projection);
    let color = target_ring_color(phase, in_range, true);
    let radius = target_ring_radius(phase, *projection);
    crate::ellipse_2d(&mut gizmos, *projection, center, radius, color);
    crate::ellipse_2d(
        &mut gizmos,
        *projection,
        center,
        step * 0.26,
        Color::srgba(
            color.to_srgba().red,
            color.to_srgba().green,
            color.to_srgba().blue,
            0.35,
        ),
    );

    // 四角刻度（"锁定框"感）。
    let tick = step * 0.12;
    let corner = step * 0.36;
    for (dx, dy) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
        let x = center.x + dx * corner;
        let y = center.y + dy * corner;
        gizmos.line_2d(Vec2::new(x, y), Vec2::new(x + dx * tick, y), color);
        gizmos.line_2d(Vec2::new(x, y), Vec2::new(x, y + dy * tick), color);
    }
}

/// 玩家脚下的虚线射程圈（分段绘制，低透明度；不遮挡地面）。
fn draw_range_ring(
    gizmos: &mut Gizmos,
    projection: Projection,
    center: Vec2,
    range_tiles: u32,
    in_range: bool,
) {
    if range_tiles == 0 {
        return;
    }
    let radius = tile_screen_step(projection) * (range_tiles as f32 + 0.5);
    let y_scale = ground_circle_y_scale(projection);
    let color = range_ring_color(in_range);
    let step = std::f32::consts::TAU / RANGE_RING_DASHES as f32;
    // 每段画一个短弧，段间留白：形成虚线感（gizmo 没有虚线 API）。
    for index in 0..RANGE_RING_DASHES {
        let start = index as f32 * step;
        let end = start + step * 0.55;
        let segments = 3;
        let mut previous = center + Vec2::new(start.cos() * radius, start.sin() * radius * y_scale);
        for step_index in 1..=segments {
            let t = start + (end - start) * (step_index as f32 / segments as f32);
            let point = center + Vec2::new(t.cos() * radius, t.sin() * radius * y_scale);
            gizmos.line_2d(previous, point, color);
            previous = point;
        }
    }
}

/// 切比雪夫距离（格）。
fn chebyshev(a: spatial::TilePos, b: spatial::TilePos) -> u32 {
    (a.x - b.x).unsigned_abs().max((a.y - b.y).unsigned_abs())
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{
        max_cast_range, range_ring_color, target_ring_color, target_ring_radius, within_range,
    };
    use app_core::{ISO_TILE_W, ORTHO_TILE, Projection};

    #[test]
    fn ring_radius_breathes_around_base() {
        let base = ISO_TILE_W * 0.5 * 0.40;
        for step in 0..64 {
            let phase = f32::from(step as i16) * 0.2;
            let radius = target_ring_radius(phase, Projection::Iso);
            assert!(
                (radius - base).abs() <= ISO_TILE_W * 0.5 * 0.021,
                "半径呼吸应很小"
            );
            assert!(radius > 0.0);
        }
        // 正交下环随 64 格宽等比放大，相对格子比例不变。
        assert!(
            (target_ring_radius(0.0, Projection::Ortho) - ORTHO_TILE * 0.40).abs() < 1e-4,
            "正交锁环 = 0.4 格宽"
        );
    }

    #[test]
    fn target_ring_turns_green_in_range_red_out() {
        let in_range = target_ring_color(0.0, true, true).to_srgba();
        let out_of_range = target_ring_color(0.0, false, true).to_srgba();
        assert!(in_range.green > in_range.red, "在射程内应偏绿");
        assert!(out_of_range.red > out_of_range.green, "超距应偏红");
        assert!(in_range.alpha > 0.5, "锁定环不能淡到看不见");
    }

    #[test]
    fn range_ring_is_faint_but_visible() {
        for in_range in [true, false] {
            let color = range_ring_color(in_range);
            assert!(color.alpha() > 0.05, "射程圈不能完全透明");
            assert!(color.alpha() < 0.30, "射程圈不应抢锁定环的视觉");
        }
    }

    #[test]
    fn range_checks_are_inclusive() {
        assert!(within_range(5, 5), "刚好在射程边缘应可打");
        assert!(!within_range(6, 5));
        assert_eq!(max_cast_range([3, 6, 2]), 6);
        assert_eq!(max_cast_range([]), 0);
    }
}
