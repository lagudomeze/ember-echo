//! 中央反应窗口提示（`SPACE: INTERRUPT`，无窗口时隐藏）。
//!
//! 只读 `ReactWindow` 与天赋名，倒计时按模拟时间绝对计算。

use bevy::prelude::*;
use bevy::time::Fixed;

use combat_rules::combat::react::ReactWindow;
use talent::TalentParts;

use app_core::Player;

use crate::widgets::{GOLD, label, safe_label, set_text};

#[derive(Component)]
pub(crate) struct HudReactRoot;

#[derive(Component)]
pub(crate) struct HudReactText;

/// 屏幕中央偏下：反应窗口提示（无窗口时隐藏）。
pub(crate) fn spawn_reaction_prompt(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(44.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudReactRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((
            Node {
                padding: UiRect::all(Val::Px(8.0)),
                border: UiRect::all(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.28, 0.10, 0.02, 0.92)),
            BorderColor::all(GOLD),
        ))
        .with_children(|box_node| {
            box_node.spawn((
                label(20.0, Color::srgb(1.0, 0.92, 0.55), "SPACE: INTERRUPT"),
                HudReactText,
            ));
        });
    });
}

/// 中央反应窗口提示。
/// 反应提示文案（纯函数）：`SPACE: INTERRUPT [block]  0.8s`。
///
/// 剩余时间不足 0.4s 时加 `!` 提醒"快来不及了"。
pub fn react_hint_text(kind: &str, talent: &str, remaining: f32) -> String {
    let secs = remaining.max(0.0);
    if secs < 0.4 {
        format!("SPACE: {kind} [{talent}]  {secs:.1}s !")
    } else {
        format!("SPACE: {kind} [{talent}]  {secs:.1}s")
    }
}

/// 反应提示的闪烁颜色（纯函数）：越接近到期越红、越快。
pub fn react_hint_color(remaining: f32, clock: f32) -> Color {
    if remaining >= 0.4 {
        return Color::srgb(1.0, 0.92, 0.55);
    }
    let blink = (clock * 18.0).sin() > 0.0;
    if blink {
        Color::srgb(1.0, 0.42, 0.30)
    } else {
        Color::srgb(1.0, 0.92, 0.55)
    }
}

pub(crate) fn update_reaction_prompt(
    player: Query<&ReactWindow, With<Player>>,
    time: Res<Time<Fixed>>,
    real: Res<Time<Real>>,
    talents: Query<TalentParts>,
    mut roots: Query<&mut Node, With<HudReactRoot>>,
    mut texts: Query<(&mut Text, &mut TextColor), With<HudReactText>>,
) {
    let window = player.single().ok();
    for mut root in &mut roots {
        let display = if window.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    if let Some(window) = window {
        // `ReactKind` 是领域私有 enum，这里只 Debug 格式化用于显示，不 match。
        let kind = format!("{:?}", window.allowed).to_ascii_uppercase();
        let talent = talents
            .get(window.talent)
            .ok()
            .map(|parts| safe_label(parts.name(), parts.id()))
            .unwrap_or_else(|| "react".to_string());
        // 倒计时：窗口到期时刻 - 当前模拟时刻（绝对时间，不需要累加）。
        let remaining = window
            .expires_at
            .saturating_sub(time.elapsed())
            .as_secs_f32();
        let value = react_hint_text(&kind, &talent, remaining);
        let color = react_hint_color(remaining, real.elapsed_secs());
        for (mut text, mut text_color) in &mut texts {
            set_text(&mut text, &value);
            if text_color.0 != color {
                text_color.0 = color;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn react_hint_shows_countdown_and_warns_when_late() {
        let normal = react_hint_text("INTERRUPT", "block", 0.84);
        assert_eq!(normal, "SPACE: INTERRUPT [block]  0.8s");
        let late = react_hint_text("INTERRUPT", "block", 0.21);
        assert!(late.ends_with('!'), "快到期要提醒，实际 {late}");
    }

    #[test]
    fn react_hint_color_turns_red_when_late() {
        let calm = react_hint_color(1.0, 0.0);
        assert_eq!(calm, Color::srgb(1.0, 0.92, 0.55));
        // 同一时刻不同闪烁相位会给出两种颜色（一红一亮）。
        let red = react_hint_color(0.2, 0.0);
        let gold = react_hint_color(0.2, 0.09);
        assert_ne!(red, gold, "临近到期应有闪烁");
    }
}
