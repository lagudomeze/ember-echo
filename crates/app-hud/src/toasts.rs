//! 短促提示：击倒、完美时机、九命触发、成就解锁。
//!
//! 计时都放在 `HudAnim`，只读消息与时间。

use bevy::prelude::*;
use bevy::text::FontSize;

use crate::HudAnim;
use crate::widgets::{GOLD, label, set_text};

/// 击倒提示（屏幕中央偏上，短促弹出后淡出）。
#[derive(Component)]
pub(crate) struct HudDefeatRoot;

#[derive(Component)]
pub(crate) struct HudDefeatText;

/// 屏幕中央偏上：击倒提示（默认隐藏，敌人阵亡时弹出）。
pub(crate) fn spawn_defeat_toast(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(22.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudDefeatRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((
            label(32.0, Color::srgba(1.0, 0.86, 0.40, 0.0), ""),
            HudDefeatText,
        ));
    });
}

/// 击倒提示总时长（秒）。
pub const DEFEAT_TOAST_SECS: f32 = 1.1;

/// 击倒提示的透明度（纯函数）：前 70% 保持不透明，最后淡出。
pub fn defeat_toast_alpha(timer: f32) -> f32 {
    let t = (timer / DEFEAT_TOAST_SECS).clamp(0.0, 1.0);
    if t > 0.3 { 1.0 } else { t / 0.3 }
}

/// 击倒提示的字号（纯函数）：弹出瞬间放大，再回落到常驻字号。
pub fn defeat_toast_size(timer: f32) -> f32 {
    let pop = (timer / DEFEAT_TOAST_SECS).clamp(0.0, 1.0);
    30.0 + 12.0 * pop
}

/// 敌人阵亡 → 屏幕中央弹"WOLF DEFEATED"，短促放大后淡出。
pub(crate) fn update_defeat_toast(
    real: Res<Time<Real>>,
    mut anim: ResMut<HudAnim>,
    mut defeated: MessageReader<app_core::UnitDefeated>,
    mut roots: Query<&mut Node, With<HudDefeatRoot>>,
    mut texts: Query<(&mut Text, &mut TextColor, &mut TextFont), With<HudDefeatText>>,
) {
    for event in defeated.read() {
        // 玩家阵亡已有 DEFEATED 横幅，不重复弹。
        if !event.hostile {
            continue;
        }
        anim.defeat_toast = DEFEAT_TOAST_SECS;
        for (mut text, _, _) in &mut texts {
            set_text(
                &mut text,
                &format!("{} DEFEATED", event.name.to_uppercase()),
            );
        }
    }
    anim.defeat_toast = (anim.defeat_toast - real.delta_secs()).max(0.0);
    let visible = anim.defeat_toast > 0.0;
    for mut root in &mut roots {
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    if !visible {
        return;
    }
    let alpha = defeat_toast_alpha(anim.defeat_toast);
    let size = defeat_toast_size(anim.defeat_toast);
    for (_, mut color, mut font) in &mut texts {
        color.0 = Color::srgba(1.0, 0.86, 0.40, alpha);
        font.font_size = FontSize::Px(size);
    }
}

/// 完美时机提示（`PERFECT`，短促弹出）。
#[derive(Component)]
pub(crate) struct HudPerfectRoot;

#[derive(Component)]
pub(crate) struct HudPerfectText;

/// 屏幕中央偏上：完美时机提示（`PERFECT`，蓄满后立刻出手时弹出）。
pub(crate) fn spawn_perfect_toast(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(30.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudPerfectRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((label(40.0, GOLD, "PERFECT"), HudPerfectText));
    });
}

/// 完美时机提示总时长（秒）。
pub const PERFECT_TOAST_SECS: f32 = 0.75;

/// 完美提示的透明度（纯函数）：前段不透明，后段淡出。
pub fn perfect_toast_alpha(timer: f32) -> f32 {
    let t = (timer / PERFECT_TOAST_SECS).clamp(0.0, 1.0);
    if t > 0.35 { 1.0 } else { t / 0.35 }
}

/// 完美提示的字号（纯函数）：弹出瞬间放大到 58，再回到 40。
pub fn perfect_toast_size(timer: f32) -> f32 {
    let pop = (timer / PERFECT_TOAST_SECS).clamp(0.0, 1.0);
    40.0 + 18.0 * pop
}

/// 完美时机提示：蓄满后立刻出手 → `PERFECT` 弹出放大后淡出。
pub(crate) fn update_perfect_toast(
    real: Res<Time<Real>>,
    mut anim: ResMut<HudAnim>,
    mut perfect: MessageReader<app_core::PerfectTiming>,
    mut roots: Query<&mut Node, With<HudPerfectRoot>>,
    mut texts: Query<(&mut Text, &mut TextColor, &mut TextFont), With<HudPerfectText>>,
) {
    for _ in perfect.read() {
        anim.perfect_timer = PERFECT_TOAST_SECS;
    }
    anim.perfect_timer = (anim.perfect_timer - real.delta_secs()).max(0.0);
    let visible = anim.perfect_timer > 0.0;
    for mut root in &mut roots {
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    if !visible {
        return;
    }
    let alpha = perfect_toast_alpha(anim.perfect_timer);
    let size = perfect_toast_size(anim.perfect_timer);
    for (_, mut color, mut font) in &mut texts {
        color.0 = Color::srgba(1.0, 0.90, 0.42, alpha);
        font.font_size = FontSize::Px(size);
    }
}

/// 九命触发提示（`NINE LIVES`，金色爆闪）。
#[derive(Component)]
pub(crate) struct HudLethalRoot;

#[derive(Component)]
pub(crate) struct HudLethalText;

/// 屏幕中央偏上：九命触发（`NINE LIVES 3 HP`，金色爆闪后淡出）。
pub(crate) fn spawn_lethal_toast(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(22.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudLethalRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((label(44.0, GOLD, "NINE LIVES"), HudLethalText));
    });
}

/// 九命触发提示总时长（秒）。
pub const LETHAL_TOAST_SECS: f32 = 1.5;

/// 九命提示透明度（纯函数）：前段不透明，后段淡出。
pub fn lethal_toast_alpha(timer: f32) -> f32 {
    let t = (timer / LETHAL_TOAST_SECS).clamp(0.0, 1.0);
    if t > 0.3 { 1.0 } else { t / 0.3 }
}

/// 九命提示字号（纯函数）：弹出瞬间放大，再回落。
pub fn lethal_toast_size(timer: f32) -> f32 {
    let pop = (timer / LETHAL_TOAST_SECS).clamp(0.0, 1.0);
    44.0 + 26.0 * pop
}

/// 九命触发：`NINE LIVES 3 HP` 金色爆闪，提示"这一下本来该死"。
pub(crate) fn update_lethal_toast(
    real: Res<Time<Real>>,
    mut anim: ResMut<HudAnim>,
    mut saved: MessageReader<combat_rules::combat::lethal_save::LethalSaved>,
    mut roots: Query<&mut Node, With<HudLethalRoot>>,
    mut texts: Query<(&mut Text, &mut TextColor, &mut TextFont), With<HudLethalText>>,
) {
    for event in saved.read() {
        anim.lethal_timer = LETHAL_TOAST_SECS;
        for (mut text, _, _) in &mut texts {
            set_text(
                &mut text,
                &format!("NINE LIVES  {} HP", event.remaining_hp.to_int()),
            );
        }
    }
    anim.lethal_timer = (anim.lethal_timer - real.delta_secs()).max(0.0);
    let visible = anim.lethal_timer > 0.0;
    for mut root in &mut roots {
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    if !visible {
        return;
    }
    let alpha = lethal_toast_alpha(anim.lethal_timer);
    let size = lethal_toast_size(anim.lethal_timer);
    for (_, mut color, mut font) in &mut texts {
        // 金色偏白，爆闪感更强。
        color.0 = Color::srgba(1.0, 0.92, 0.55, alpha);
        font.font_size = FontSize::Px(size);
    }
}

/// 成就解锁 toast 根节点 / 文本。
#[derive(Component)]
pub(crate) struct HudAchievementRoot;

#[derive(Component)]
pub(crate) struct HudAchievementText;

/// 成就解锁 toast（屏幕上方，淡出）。
pub(crate) fn spawn_achievement_toast(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(16.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudAchievementRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((label(24.0, GOLD, ""), HudAchievementText));
    });
}

/// 成就解锁提示文案（纯函数）：`ACHIEVEMENT - CHAIN x10`。
pub fn achievement_toast_text(label: &str) -> String {
    format!("ACHIEVEMENT - {label}")
}

/// 从队列取出下一条成就名（纯函数，FIFO）。
pub fn next_achievement_toast(queue: &mut Vec<String>) -> Option<String> {
    if queue.is_empty() {
        None
    } else {
        Some(queue.remove(0))
    }
}

/// 成就解锁：收消息 → 设定 toast 计时；无消息时按时间淡出。
pub(crate) fn update_achievement_toast(
    real: Res<Time<Real>>,
    mut anim: ResMut<HudAnim>,
    mut unlocked: MessageReader<app_core::AchievementUnlocked>,
    mut roots: Query<&mut Node, With<HudAchievementRoot>>,
    mut texts: Query<(&mut Text, &mut TextColor), With<HudAchievementText>>,
) {
    // 入队（同帧多条成就都会播到，不再只显示最后一条）。
    for event in unlocked.read() {
        anim.achievement_queue.push(event.label.clone());
    }
    if anim.achievement_toast <= 0.0
        && let Some(label) = next_achievement_toast(&mut anim.achievement_queue)
    {
        anim.achievement_label = label;
        anim.achievement_toast = 2.6;
        for (mut text, mut color) in &mut texts {
            set_text(&mut text, &achievement_toast_text(&anim.achievement_label));
            color.0 = GOLD;
        }
    }
    anim.achievement_toast = (anim.achievement_toast - real.delta_secs()).max(0.0);
    let visible = anim.achievement_toast > 0.0;
    for mut root in &mut roots {
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    if visible {
        let alpha = (anim.achievement_toast / 0.8).min(1.0);
        for (_, mut color) in &mut texts {
            color.0 = Color::srgba(0.98, 0.84, 0.38, alpha);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn achievement_toasts_queue_in_order() {
        let mut queue = vec!["CHAIN x10".to_string(), "BOSS SLAYER".to_string()];
        assert_eq!(
            next_achievement_toast(&mut queue).as_deref(),
            Some("CHAIN x10")
        );
        assert_eq!(
            next_achievement_toast(&mut queue).as_deref(),
            Some("BOSS SLAYER")
        );
        assert_eq!(next_achievement_toast(&mut queue), None, "队列空返回 None");
    }

    #[test]
    fn achievement_toast_text_is_ascii_ready() {
        assert_eq!(
            achievement_toast_text("CHAIN x10"),
            "ACHIEVEMENT - CHAIN x10"
        );
        assert!(achievement_toast_text("BOSS SLAYER").is_ascii());
    }

    #[test]
    fn defeat_toast_pops_then_fades() {
        let start_size = defeat_toast_size(DEFEAT_TOAST_SECS);
        let end_size = defeat_toast_size(0.0);
        assert!(start_size > end_size, "弹出时应更大");
        assert!((defeat_toast_alpha(DEFEAT_TOAST_SECS) - 1.0).abs() < 1e-3);
        assert!(
            defeat_toast_alpha(0.0) < 0.05,
            "结束时接近透明，实际 {}",
            defeat_toast_alpha(0.0)
        );
        // 前段保持不透明（先看清字再淡出）。
        assert!((defeat_toast_alpha(DEFEAT_TOAST_SECS * 0.6) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn perfect_toast_pops_and_fades() {
        assert!((perfect_toast_alpha(PERFECT_TOAST_SECS) - 1.0).abs() < 1e-3);
        assert!(perfect_toast_alpha(0.0) < 0.05);
        assert!(perfect_toast_size(PERFECT_TOAST_SECS) > perfect_toast_size(0.0));
    }
}
