//! 玩家手动暂停覆盖层（Esc，`PAUSED`）。
//!
//! 只读 `UserPaused`，顿帧/决策暂停不显示。

use bevy::prelude::*;

use app_core::UserPaused;

use crate::skill_bar::skill_keys_line;
use crate::widgets::{GOLD, HUD_PANEL, WHITE, label};

/// 玩家手动暂停覆盖层（Esc，默认隐藏）。
#[derive(Component)]
pub(crate) struct HudPauseRoot;

/// 屏幕中央：玩家手动暂停覆盖层（`PAUSED`，Esc 恢复）。
pub(crate) fn spawn_pause_overlay(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(36.0),
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(6.0),
            display: Display::None,
            ..default()
        },
        HudPauseRoot,
        crate::widgets::pointer_blocker(),
    ))
    .with_children(|wrap| {
        wrap.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(4.0),
                padding: UiRect::axes(Val::Px(26.0), Val::Px(10.0)),
                border: UiRect::all(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(HUD_PANEL),
            BorderColor::all(GOLD),
        ))
        .with_children(|panel| {
            panel.spawn(label(46.0, GOLD, "PAUSED"));
            panel.spawn(label(15.0, WHITE, "观察 · 选择移动/技能后自动继续"));
            panel.spawn(label(
                13.0,
                Color::srgba(0.82, 0.82, 0.78, 0.85),
                format!(
                    "WASD MOVE  {} SKILLS  TAB LOCK  SPACE REACT",
                    skill_keys_line()
                ),
            ));
            panel.spawn(label(
                13.0,
                Color::srgba(0.82, 0.82, 0.78, 0.85),
                "F POTION   R NEW RUN   F5 SAVE   F9 LOAD   ESC RESUME",
            ));
        });
    });
}

/// 玩家手动暂停 → 显示 `PAUSED` 覆盖层（顿帧/决策暂停不显示，避免闪烁）。
pub(crate) fn update_pause_overlay(
    paused: Option<Res<UserPaused>>,
    mut roots: Query<&mut Node, With<HudPauseRoot>>,
) {
    let visible = paused.as_deref().is_some_and(|paused| paused.0);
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
}
