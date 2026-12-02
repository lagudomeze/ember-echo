//! 敌人前摇倒计时：世界空间数字（"还有 0.4s 出手"）。
//!
//! 半即时战斗里"敌人什么时候打出来"是玩家做决策的关键信息：
//! 脚下的进度圈只能给个大概，数字才是精确的。本模块只画**敌人**的倒计时
//! （玩家自己的前摇由 HUD 前摇条负责），并且**只读** `CastState`。
//!
//! 生命周期：
//! - 进入 `CastPhase::Windup` → 生成一个 `Text2d` 倒计时实体；
//! - 每帧刷新剩余时间与位置（跟着单位走）；
//! - 离开前摇 / 单位消失 → despawn。

use core::time::Duration;

use bevy::prelude::*;

use combat_rules::action::ActionOf;
use combat_rules::combat::cast::{CastPhase, CastState};
use combat_rules::components::Faction;
use spatial::Footprint;

use crate::{TILE, tile_to_world};

/// 倒计时数字离地面高度（世界单位）。
pub const COUNTDOWN_LIFT: f32 = TILE * 0.62;
/// 前摇剩余不足这么多秒时变红（"快了"）。
pub const COUNTDOWN_URGENT_SECS: f32 = 0.35;

/// 前摇倒计时标记（挂在表现实体上，只影响显示）。
#[derive(Component, Debug, Clone, Copy)]
pub struct CastCountdown {
    /// 这个倒计时跟着哪个单位。
    pub unit: Entity,
}

/// 前摇剩余时间（纯函数）：`started_at + windup - now`，饱和到 0。
pub fn windup_remaining(now: Duration, started_at: Duration, windup: Duration) -> Duration {
    started_at.saturating_add(windup).saturating_sub(now)
}

/// 倒计时文案（纯函数）：保留 1 位小数；快到期时显示 `<0.1`。
pub fn format_countdown(remaining: Duration) -> String {
    let secs = remaining.as_secs_f32();
    if secs < 0.1 {
        "<0.1".to_string()
    } else {
        format!("{secs:.1}")
    }
}

/// 倒计时颜色（纯函数）：平时暖黄，紧急变红。
pub fn countdown_color(remaining_secs: f32) -> Color {
    if remaining_secs <= COUNTDOWN_URGENT_SECS {
        Color::srgb(1.0, 0.38, 0.26)
    } else {
        Color::srgb(1.0, 0.86, 0.42)
    }
}

/// 同步敌人前摇倒计时实体（生成 / 刷新 / 回收）。
pub fn sync_cast_countdowns(
    mut commands: Commands,
    time: Res<Time<Fixed>>,
    casts: Query<(&ActionOf, &CastState)>,
    factions: Query<&Faction>,
    footprints: Query<&Footprint>,
    mut countdowns: Query<(
        Entity,
        &mut CastCountdown,
        &mut Text2d,
        &mut Transform,
        &mut TextColor,
    )>,
) {
    let now = time.elapsed();

    // ① 本帧需要显示倒计时的敌人：`(单位, 剩余时间)`。
    let mut wanted: Vec<(Entity, Duration)> = Vec::new();
    for (action_of, cast) in &casts {
        if cast.phase != CastPhase::Windup {
            continue;
        }
        // 只给敌人画；玩家有自己的 HUD 前摇条。
        if factions
            .get(action_of.0)
            .is_ok_and(|faction| *faction != Faction::Hostile)
        {
            continue;
        }
        wanted.push((
            action_of.0,
            windup_remaining(now, cast.started_at, cast.windup),
        ));
    }

    // ② 刷新已有实体，标记仍然需要的单位。
    let mut seen: Vec<Entity> = Vec::new();
    for (entity, marker, mut text, mut transform, mut color) in &mut countdowns {
        let Some((_, remaining)) = wanted.iter().find(|(unit, _)| *unit == marker.unit) else {
            commands.entity(entity).despawn();
            continue;
        };
        seen.push(marker.unit);
        if let Ok(footprint) = footprints.get(marker.unit) {
            let world = tile_to_world(footprint.origin) + Vec2::new(0.0, COUNTDOWN_LIFT);
            transform.translation = Vec3::new(world.x, world.y, crate::IMPACT_Z + 1.0);
        }
        let value = format_countdown(*remaining);
        if text.0 != value {
            text.0.clone_from(&value);
        }
        let want_color = countdown_color(remaining.as_secs_f32());
        if color.0 != want_color {
            color.0 = want_color;
        }
    }

    // ③ 新进入前摇的敌人：生成倒计时。
    for (unit, remaining) in wanted {
        if seen.contains(&unit) {
            continue;
        }
        let Ok(footprint) = footprints.get(unit) else {
            continue;
        };
        let world = tile_to_world(footprint.origin) + Vec2::new(0.0, COUNTDOWN_LIFT);
        commands.spawn((
            CastCountdown { unit },
            Text2d::new(format_countdown(remaining)),
            TextFont::from_font_size(18.0),
            TextColor(countdown_color(remaining.as_secs_f32())),
            Transform::from_xyz(world.x, world.y, crate::IMPACT_Z + 1.0),
            Name::new("cast_countdown"),
        ));
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use super::{COUNTDOWN_URGENT_SECS, countdown_color, format_countdown, windup_remaining};

    #[test]
    fn remaining_counts_down_and_saturates() {
        let started = Duration::from_millis(1_000);
        let windup = Duration::from_millis(200);
        assert_eq!(
            windup_remaining(Duration::from_millis(1_050), started, windup),
            Duration::from_millis(150)
        );
        // 已过时间：饱和为 0，不会下溢 panic。
        assert_eq!(
            windup_remaining(Duration::from_millis(5_000), started, windup),
            Duration::ZERO
        );
    }

    #[test]
    fn countdown_text_keeps_one_decimal() {
        let text = format_countdown(Duration::from_millis(430));
        assert_eq!(text, "0.4");
        assert_eq!(format_countdown(Duration::from_millis(20)), "<0.1");
        assert_eq!(format_countdown(Duration::ZERO), "<0.1");
    }

    #[test]
    fn countdown_turns_red_when_urgent() {
        let calm = countdown_color(1.0);
        let urgent = countdown_color(COUNTDOWN_URGENT_SECS * 0.5);
        assert_ne!(calm, urgent);
        assert!(urgent.to_srgba().red >= 0.99, "紧急时红色通道应接近满");
    }
}
