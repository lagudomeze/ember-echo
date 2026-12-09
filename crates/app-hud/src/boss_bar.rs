//! 顶部中央 Boss 名字与血条（无 Boss 时隐藏）。
//!
//! 只读第一个存活 `Boss` 的生命池与阶段。

use bevy::prelude::*;

use combat::Health;
use resource::PoolView;

use app_core::{Boss, BossPhase};

use crate::widgets::{label, set_text};

/// Boss 血条（顶部中央；无 Boss 时隐藏）。
#[derive(Component)]
pub(crate) struct HudBossRoot;

#[derive(Component)]
pub(crate) struct HudBossName;

#[derive(Component)]
pub(crate) struct HudBossFill;

/// 顶部中央（波次下方）：Boss 名字 + 血条，默认隐藏。
pub(crate) fn spawn_boss_bar(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(38.0),
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(2.0),
            display: Display::None,
            ..default()
        },
        HudBossRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((label(16.0, Color::srgb(1.0, 0.55, 0.35), ""), HudBossName));
        wrap.spawn((
            Node {
                width: Val::Px(340.0),
                height: Val::Px(14.0),
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.06, 0.02, 0.02, 0.9)),
            BorderColor::all(Color::srgba(0.85, 0.42, 0.25, 0.9)),
        ))
        .with_children(|bar| {
            bar.spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                BackgroundColor(Color::srgb(0.82, 0.18, 0.14)),
                HudBossFill,
            ));
        });
    });
}

/// Boss 阶段配色（纯函数）：1 红 / 2 橙 / 3 紫白。
pub fn boss_phase_color(phase: u8) -> Color {
    match phase {
        2 => Color::srgb(0.95, 0.55, 0.15),
        3 => Color::srgb(0.85, 0.35, 0.95),
        _ => Color::srgb(0.82, 0.18, 0.14),
    }
}

/// Boss 血条刷新：第一个存活 Boss → 显示名字与血量百分比。
pub(crate) fn update_boss_bar(
    bosses: Query<(&Name, PoolView<Health>, Option<&BossPhase>), With<Boss>>,
    mut roots: Query<
        &mut Node,
        (
            With<HudBossRoot>,
            Without<HudBossName>,
            Without<HudBossFill>,
        ),
    >,
    mut names: Query<&mut Text, (With<HudBossName>, Without<HudBossFill>)>,
    mut fills: Query<(&mut Node, &mut BackgroundColor), (With<HudBossFill>, Without<HudBossName>)>,
) {
    let found: Option<(String, f32, u8)> = bosses.iter().next().map(|(name, health, phase)| {
        let max = health.max().to_f32();
        let percent = if max > 0.0 {
            (health.current().to_f32() / max * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        (
            app_core::display::display_name(name.as_str()),
            percent,
            phase.map_or(1, |phase| phase.0),
        )
    });
    let visible = found.is_some();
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
    let Some((name, percent, phase)) = found else {
        return;
    };
    for mut text in &mut names {
        set_text(&mut text, &name);
    }
    let width = Val::Percent(percent);
    let fill = boss_phase_color(phase);
    for (mut node, mut color) in &mut fills {
        if node.width != width {
            node.width = width;
        }
        if color.0 != fill {
            color.0 = fill;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boss_phase_colors_distinguish_stages() {
        assert_ne!(boss_phase_color(1), boss_phase_color(2));
        assert_ne!(boss_phase_color(2), boss_phase_color(3));
        assert_eq!(boss_phase_color(0), boss_phase_color(1));
    }
}
