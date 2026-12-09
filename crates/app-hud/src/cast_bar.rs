//! 屏幕中上的前摇/施法进度条（空闲时隐藏）。
//!
//! 只读玩家当前 action 的施法状态。

use bevy::prelude::*;
use bevy::time::Fixed;

use combat_rules::action::ActionOf;
use combat_rules::combat::cast::{CastPhase, CastState};
use talent::TalentParts;

use app_core::Player;

use crate::widgets::{BAR_BG, GOLD, ORANGE, label, safe_label, set_text};

#[derive(Component)]
pub(crate) struct HudCastRoot;

#[derive(Component)]
pub(crate) struct HudCastFill;

#[derive(Component)]
pub(crate) struct HudCastLabel;

/// 屏幕中上：玩家前摇/施法进度条（空闲时隐藏）。
pub(crate) fn spawn_cast_bar(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(28.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudCastRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn(Node {
            width: Val::Px(420.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(2.0),
            ..default()
        })
        .with_children(|column| {
            column.spawn((label(14.0, GOLD, "CASTING"), HudCastLabel));
            column
                .spawn((
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Px(12.0),
                        ..default()
                    },
                    BackgroundColor(BAR_BG),
                ))
                .with_children(|bar| {
                    bar.spawn((
                        Node {
                            width: Val::Percent(0.0),
                            height: Val::Percent(100.0),
                            ..default()
                        },
                        BackgroundColor(ORANGE),
                        HudCastFill,
                    ));
                });
        });
    });
}

/// 屏幕中上施法/前摇进度条。
pub(crate) fn update_cast_bar(
    players: Query<Entity, With<Player>>,
    casts: Query<(&ActionOf, &CastState)>,
    time: Res<Time<Fixed>>,
    talents: Query<TalentParts>,
    mut roots: Query<&mut Node, With<HudCastRoot>>,
    mut fills: Query<&mut Node, (With<HudCastFill>, Without<HudCastRoot>)>,
    mut labels: Query<&mut Text, With<HudCastLabel>>,
) {
    let now = time.elapsed();
    // 执行状态在 action 实体上（M2 S1）：按 `ActionOf` 找玩家当前的 action。
    let cast = players
        .single()
        .ok()
        .and_then(|player| casts.iter().find(|(action_of, _)| action_of.0 == player))
        .map(|(_, cast)| cast)
        .filter(|cast| cast.is_busy());
    for mut root in &mut roots {
        let display = if cast.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    match cast {
        Some(cast) => {
            let progress = if !cast.windup.is_zero() {
                cast.windup_progress(now)
            } else if cast.phase == CastPhase::Idle {
                0.0
            } else {
                1.0
            };
            let name = cast
                .talent
                .and_then(|talent| talents.get(talent).ok())
                .map(|parts| safe_label(parts.name(), parts.id()))
                .unwrap_or_else(|| "-".to_string());
            let width = if cast.phase == CastPhase::Windup {
                progress * 100.0
            } else {
                100.0
            };
            for mut fill in &mut fills {
                fill.width = Val::Percent(width);
            }
            let value = format!(
                "{} {}  {}%",
                phase_label(cast.phase),
                name,
                (progress * 100.0).round() as i32
            );
            for mut label in &mut labels {
                set_text(&mut label, &value);
            }
        }
        None => {
            for mut fill in &mut fills {
                fill.width = Val::Percent(0.0);
            }
        }
    }
}

fn phase_label(phase: CastPhase) -> &'static str {
    match phase {
        CastPhase::Idle => "READY",
        CastPhase::Windup => "CASTING",
        CastPhase::Active => "HIT",
        CastPhase::Recovery => "RECOVER",
        CastPhase::Cooldown => "COOLDOWN",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_labels_are_ascii() {
        for phase in [
            CastPhase::Idle,
            CastPhase::Windup,
            CastPhase::Active,
            CastPhase::Recovery,
            CastPhase::Cooldown,
        ] {
            assert!(phase_label(phase).is_ascii());
        }
    }
}
