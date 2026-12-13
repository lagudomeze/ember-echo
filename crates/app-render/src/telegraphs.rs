//! 施法预警：敌人前摇 / 玩家地面目标的 gizmo 圈。
//!
//! 负责什么：读 `CastState` + 阵营/位置，按当前投影画施法进度与目标准星
//! （等距压扁椭圆 / 正交正圆）。
//! 不负责什么：不推进施法状态，也不画伤害数字/技能特效。

use bevy::prelude::*;
use bevy::time::Fixed;

use combat_rules::action::ActionOf;
use combat_rules::combat::cast::{CastPhase, CastState};
use combat_rules::components::Faction;
use spatial::Footprint;

use app_core::{Projection, tile_screen_step, tile_to_world_in};

use crate::camera::ellipse_2d;

/// 敌人吟唱时在脚下画进度圆环（黄 → 红）；玩家地面目标画一个准星圈。
pub(super) fn draw_cast_telegraphs(
    mut gizmos: Gizmos,
    time: Res<Time<Fixed>>,
    projection: Res<Projection>,
    casts: Query<(&ActionOf, &CastState)>,
    factions: Query<&Faction>,
    footprints: Query<&Footprint>,
) {
    let now = time.elapsed();
    let step = tile_screen_step(*projection);
    for (action_of, cast) in &casts {
        if cast.phase != CastPhase::Windup {
            continue;
        }
        // 位置/阵营属于执行者（action 实体只装执行状态）。
        let (Ok(faction), Ok(footprint)) = (factions.get(action_of.0), footprints.get(action_of.0))
        else {
            continue;
        };
        let progress = if cast.windup.is_zero() {
            1.0
        } else {
            cast.windup_progress(now)
        };
        let feet = tile_to_world_in(footprint.origin, *projection);

        if matches!(*faction, Faction::Hostile) {
            // 外层圆环：黄 → 红
            let color = Color::srgba(1.0, 1.0 - progress, 0.08, 0.9);
            let radius = step * (0.30 + 0.20 * progress);
            ellipse_2d(&mut gizmos, *projection, feet, radius, color);
            // 内层收缩圈：提示"还有多久出招"
            let inner = step * (0.28 * (1.0 - progress)).max(0.06);
            ellipse_2d(
                &mut gizmos,
                *projection,
                feet,
                inner,
                Color::srgba(1.0, 0.55, 0.15, 0.55),
            );
        } else if matches!(*faction, Faction::Player)
            && let Some(target_pos) = cast.target_pos
        {
            // 玩家地面技能的目标格准星（前摇期间显示）。
            let target = tile_to_world_in(target_pos, *projection);
            ellipse_2d(
                &mut gizmos,
                *projection,
                target,
                step * 0.42,
                Color::srgba(1.0, 0.62, 0.20, 0.85),
            );
            ellipse_2d(
                &mut gizmos,
                *projection,
                target,
                step * (0.20 + 0.22 * progress),
                Color::srgba(1.0, 0.85, 0.35, 0.5),
            );
        }
    }
}
