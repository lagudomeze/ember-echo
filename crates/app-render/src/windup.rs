//! 敌人前摇倒计时：世界空间数字（"还有 0.4s 出手"）。
//!
//! 半即时战斗里"敌人什么时候打出来"是玩家做决策的关键信息：
//! 脚下的进度圈只能给个大概，数字才是精确的。本模块只画**敌人**的倒计时
//! （玩家自己的前摇由 HUD 前摇条负责），并且**只读** `CastState` / 天赋参数。
//!
//! 文案是 `剩余秒 + 技能名`（`0.8 FIREBALL`）：只给数字时玩家还得自己回忆
//! 是谁在放什么；天赋参数缺失（实例还没 apply）时退回纯数字。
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
use talent::TalentParts;

use app_core::{LIFT_FLOATING_TEXT, Projection, tile_to_world_in};

/// 倒计时数字离地面高度（世界单位）：比状态图标再高一档，整行字落在头顶之上。
pub const COUNTDOWN_LIFT: f32 = LIFT_FLOATING_TEXT;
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

/// 头顶施法标签（纯函数）：有技能名时 `0.8 FIREBALL`，没有时只显示数字。
///
/// 技能名走 `display_talent` 的 ASCII 映射并转大写（默认字体只有 ASCII 子集）。
pub fn cast_label(remaining: Duration, skill: Option<&str>) -> String {
    let seconds = format_countdown(remaining);
    match skill.map(str::trim).filter(|skill| !skill.is_empty()) {
        Some(skill) => format!("{seconds} {}", skill.to_ascii_uppercase()),
        None => seconds,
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
    projection: Res<Projection>,
    casts: Query<(&ActionOf, &CastState)>,
    factions: Query<&Faction>,
    footprints: Query<&Footprint>,
    talents: Query<TalentParts>,
    mut countdowns: Query<(
        Entity,
        &mut CastCountdown,
        &mut Text2d,
        &mut Transform,
        &mut TextColor,
    )>,
) {
    let now = time.elapsed();

    // ① 本帧需要显示倒计时的敌人：`(单位, 剩余时间, 技能名)`。
    let mut wanted: Vec<(Entity, Duration, Option<String>)> = Vec::new();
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
        // 天赋实例参数是异步 apply 的：缺失时不显示技能名，只留数字。
        let skill = cast
            .talent
            .and_then(|talent| talents.get(talent).ok())
            .map(|parts| app_core::display::display_talent(parts.name(), parts.id()));
        wanted.push((
            action_of.0,
            windup_remaining(now, cast.started_at, cast.windup),
            skill,
        ));
    }

    // ② 刷新已有实体，标记仍然需要的单位。
    let mut seen: Vec<Entity> = Vec::new();
    for (entity, marker, mut text, mut transform, mut color) in &mut countdowns {
        let Some((_, remaining, skill)) = wanted.iter().find(|(unit, ..)| *unit == marker.unit)
        else {
            commands.entity(entity).despawn();
            continue;
        };
        seen.push(marker.unit);
        if let Ok(footprint) = footprints.get(marker.unit) {
            let world =
                tile_to_world_in(footprint.origin, *projection) + Vec2::new(0.0, COUNTDOWN_LIFT);
            transform.translation = Vec3::new(world.x, world.y, crate::IMPACT_Z + 1.0);
        }
        let value = cast_label(*remaining, skill.as_deref());
        if text.0 != value {
            text.0.clone_from(&value);
        }
        let want_color = countdown_color(remaining.as_secs_f32());
        if color.0 != want_color {
            color.0 = want_color;
        }
    }

    // ③ 新进入前摇的敌人：生成倒计时。
    for (unit, remaining, skill) in wanted {
        if seen.contains(&unit) {
            continue;
        }
        let Ok(footprint) = footprints.get(unit) else {
            continue;
        };
        let world =
            tile_to_world_in(footprint.origin, *projection) + Vec2::new(0.0, COUNTDOWN_LIFT);
        commands.spawn((
            CastCountdown { unit },
            Text2d::new(cast_label(remaining, skill.as_deref())),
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

    use super::{
        COUNTDOWN_URGENT_SECS, cast_label, countdown_color, format_countdown, windup_remaining,
    };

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
    fn cast_label_prefixes_skill_name() {
        assert_eq!(
            cast_label(Duration::from_millis(830), Some("Fireball")),
            "0.8 FIREBALL"
        );
        assert_eq!(
            cast_label(Duration::from_millis(1_200), Some("Scorch")),
            "1.2 SCORCH"
        );
        // 天赋参数还没 apply / 没有名字：只显示数字，不留尾巴。
        assert_eq!(cast_label(Duration::from_millis(830), None), "0.8");
        assert_eq!(cast_label(Duration::from_millis(830), Some("  ")), "0.8");
    }

    #[test]
    fn countdown_turns_red_when_urgent() {
        let calm = countdown_color(1.0);
        let urgent = countdown_color(COUNTDOWN_URGENT_SECS * 0.5);
        assert_ne!(calm, urgent);
        assert!(urgent.to_srgba().red >= 0.99, "紧急时红色通道应接近满");
    }
}
