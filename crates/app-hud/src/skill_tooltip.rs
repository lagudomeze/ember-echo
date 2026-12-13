//! 技能说明浮层与反应窗口高亮：悬停显示消耗/冷却/射程，反应窗口点亮反制技能格。
//!
//! 只读天赋与反应窗口，不写玩法状态；面板本体在启动时构建。

use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use combat_rules::combat::react::ReactWindow;
use combat_rules::combat::talent_instance::{CooldownRemaining, TalentLevel, TalentList};
use talent::TalentParts;

use app_core::Player;

use crate::skill_bar::{HudSkillSlot, skill_key_label};
use crate::widgets::{HUD_PANEL, SLOT_BORDER, WHITE, label, safe_label, set_text};

/// 技能说明面板（底部技能栏上方）。
#[derive(Component)]
pub(crate) struct HudTooltipRoot;

#[derive(Component)]
pub(crate) struct HudTooltipText;

/// 技能说明面板：底部技能栏上方，悬停技能格时显示。
pub(crate) fn spawn_skill_tooltip(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            bottom: Val::Px(116.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudTooltipRoot,
        crate::widgets::pointer_blocker(),
    ))
    .with_children(|wrap| {
        wrap.spawn((
            Node {
                padding: UiRect::axes(Val::Px(14.0), Val::Px(6.0)),
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(HUD_PANEL),
            BorderColor::all(SLOT_BORDER),
        ))
        .with_children(|panel| {
            panel.spawn((label(13.0, WHITE, ""), HudTooltipText));
        });
    });
}

/// 技能说明文案（纯函数）：`[4] 火焰喷发   14 Mana   CD 5.0s (2.3s)   RANGE 8`。
pub fn skill_tooltip_text(
    name: &str,
    key: usize,
    level: u8,
    cost: i32,
    resource: &str,
    cooldown: f32,
    remaining: f32,
    range: i32,
) -> String {
    let mut text = if level > 1 {
        format!("[{}] {name} Lv{level}", skill_key_label(key))
    } else {
        format!("[{}] {name}", skill_key_label(key))
    };
    if cost > 0 {
        text.push_str(&format!("   {cost} {resource}"));
    }
    if cooldown > 0.0 {
        if remaining > 0.05 {
            text.push_str(&format!("   CD {cooldown:.1}s ({remaining:.1}s)"));
        } else {
            text.push_str(&format!("   CD {cooldown:.1}s"));
        }
    }
    if range > 0 {
        text.push_str(&format!("   RANGE {range}"));
    }
    text
}

/// 技能说明：悬停技能格 → 显示技能名/消耗/冷却/射程；移开隐藏。
///
/// 只读玩法数据（天赋实例/冷却），不写任何状态；面板本身在 `spawn_skill_tooltip` 里建好。
pub(crate) fn update_skill_tooltip(
    slots: Query<(&Hovered, &HudSkillSlot)>,
    player: Query<&TalentList, With<Player>>,
    talents: Query<TalentParts>,
    levels: Query<&TalentLevel>,
    cooldowns: Query<&CooldownRemaining>,
    mut roots: Query<&mut Node, With<HudTooltipRoot>>,
    mut texts: Query<&mut Text, With<HudTooltipText>>,
) {
    let hovered = slots
        .iter()
        .find(|(hovered, _)| hovered.get())
        .map(|(_, slot)| slot.0);

    let mut line: Option<String> = None;
    if let (Some(slot), Ok(list)) = (hovered, player.single())
        && let Some(&instance) = list.collection().get(slot)
        && let Ok(parts) = talents.get(instance)
    {
        let level = levels.get(instance).map_or(1, |level| level.0);
        let cost = parts.cost();
        let resource = format!("{:?}", cost.kind);
        line = Some(skill_tooltip_text(
            &safe_label(parts.name(), parts.id()),
            slot,
            level,
            cost.amount(level),
            &resource,
            parts.cooldown_with_level(level),
            cooldowns.get(instance).map_or(0.0, |cooldown| cooldown.0),
            parts.targeting_spec().range as i32,
        ));
    }
    let visible = line.is_some();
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
    if let Some(line) = line {
        for mut text in &mut texts {
            set_text(&mut text, &line);
        }
    }
}

/// 反应窗口时，反制技能格的脉冲边框颜色（纯函数）：金色呼吸。
pub fn reaction_slot_glow(pulse: f32) -> Color {
    let p = pulse.clamp(0.0, 1.0);
    Color::srgba(1.0, 0.84, 0.36, 0.5 + 0.5 * p)
}

/// 反应窗口打开时，把"反制技能格"的边框点亮（脉冲），告诉玩家按哪个键。
///
/// 反制技能 = 实例上带 `ReactSpec` 的天赋；只读天赋/窗口数据，不写玩法状态。
pub(crate) fn update_skill_reaction_highlight(
    player: Query<(&TalentList, Option<&ReactWindow>), With<Player>>,
    talents: Query<TalentParts>,
    levels: Query<&TalentLevel>,
    real: Res<Time<Real>>,
    mut slots: Query<(&HudSkillSlot, &mut BorderColor)>,
) {
    let (reaction_slot, window_open) = match player.single() {
        Ok((list, window)) => {
            let slot = list.collection().iter().position(|&instance| {
                let level = levels.get(instance).map_or(1, |level| level.0);
                talents
                    .get(instance)
                    .ok()
                    .and_then(|parts| parts.react_at(level).map(|_| ()))
                    .is_some()
            });
            (slot, window.is_some())
        }
        Err(_) => (None, false),
    };
    let pulse = 0.5 + 0.5 * (real.elapsed_secs() * 6.0).sin();
    let glow = reaction_slot_glow(pulse);
    for (slot, mut border) in &mut slots {
        let want = if window_open && Some(slot.0) == reaction_slot {
            glow
        } else {
            SLOT_BORDER
        };
        if border.top != want {
            border.top = want;
            border.right = want;
            border.bottom = want;
            border.left = want;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tooltip_shows_cost_cooldown_and_range() {
        let line = skill_tooltip_text("Spark", 3, 1, 6, "Mana", 5.0, 2.3, 6);
        assert!(line.contains("[4] Spark"), "{line}");
        assert!(line.contains("6 Mana"), "{line}");
        assert!(line.contains("CD 5.0s (2.3s)"), "{line}");
        assert!(line.contains("RANGE 6"), "{line}");
        // 0 消耗/0 冷却/射程 0（自施法）不显示冗余段。
        assert_eq!(
            skill_tooltip_text("Warcry", 4, 1, 0, "Stamina", 0.0, 0.0, 0),
            "[5] Warcry"
        );
        // 升级后的技能在说明里显示等级。
        let leveled = skill_tooltip_text("Spark", 3, 3, 6, "Mana", 5.0, 0.0, 6);
        assert!(leveled.contains("Spark Lv3"), "{leveled}");
    }

    #[test]
    fn reaction_slot_glow_pulses_within_alpha_range() {
        let dim = reaction_slot_glow(0.0);
        let bright = reaction_slot_glow(1.0);
        assert!(dim.to_srgba().alpha >= 0.5 && bright.to_srgba().alpha <= 1.0);
        assert!(bright.to_srgba().alpha > dim.to_srgba().alpha);
        assert_eq!(
            reaction_slot_glow(-1.0).to_srgba().alpha,
            dim.to_srgba().alpha
        );
    }
}
