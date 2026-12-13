//! 清波奖励二选一面板（`WAVE CLEAR - CHOOSE REWARD`）。
//!
//! 只读 `RewardOffer`、天赋参数与等级，解析升级项名称。

use bevy::prelude::*;

use combat_rules::combat::talent_instance::TalentLevel;
use talent::TalentParts;

use app_core::{RewardOffer, RewardOption};

use crate::widgets::{GOLD, GREEN, HUD_PANEL, WHITE, label, safe_label, set_text};

/// 奖励选项文案：回血（纯函数）。
pub fn reward_heal_line(amount: i32) -> String {
    format!("1  HEAL +{amount} HP")
}

/// 奖励选项文案：升级（纯函数）。
pub fn reward_upgrade_line(index: usize, name: &str, next_level: u8) -> String {
    format!("{}  UPGRADE  {name} Lv{next_level}", index + 1)
}

/// 奖励选项文案：赋能（纯函数）。
pub fn reward_empower_line(index: usize, seconds: u32) -> String {
    format!("{}  EMPOWER  +2 STR/ARMOR {seconds}s", index + 1)
}

/// 奖励选项文案：永久成长（纯函数）。
pub fn reward_growth_line(index: usize, strength: i32, armor: i32) -> String {
    format!("{}  GROWTH  +{strength} STR / +{armor} ARMOR", index + 1)
}

/// 祝福奖励行文案（纯函数）：`3  BOON: VIGOR  +15% MAX HP`。
pub fn reward_boon_line(index: usize, boon: app_core::BoonKind) -> String {
    format!("{}  BOON: {}", index + 1, boon.label())
}

/// 清波奖励面板（默认隐藏）。
#[derive(Component)]
pub(crate) struct HudRewardRoot;

/// 奖励面板里的一行选项（0/1 对应选项下标）。
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct HudRewardLine(usize);

/// 屏幕中央偏下：清波奖励二选一面板（默认隐藏）。
pub(crate) fn spawn_reward_panel(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(34.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudRewardRoot,
        crate::widgets::pointer_blocker(),
    ))
    .with_children(|wrap| {
        wrap.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(3.0),
                padding: UiRect::axes(Val::Px(18.0), Val::Px(8.0)),
                border: UiRect::all(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(HUD_PANEL),
            BorderColor::all(GOLD),
        ))
        .with_children(|panel| {
            panel.spawn(label(17.0, GOLD, "WAVE CLEAR - CHOOSE REWARD"));
            panel.spawn((label(15.0, WHITE, ""), HudRewardLine(0)));
            panel.spawn((label(15.0, WHITE, ""), HudRewardLine(1)));
            panel.spawn((label(15.0, WHITE, ""), HudRewardLine(2)));
            panel.spawn((label(15.0, WHITE, ""), HudRewardLine(3)));
        });
    });
}

/// 奖励面板刷新：显示/隐藏 + 两项文案（升级项要解析技能名与下一级）。
pub(crate) fn update_reward_panel(
    reward: Option<Res<RewardOffer>>,
    talents: Query<TalentParts>,
    levels: Query<&TalentLevel>,
    mut roots: Query<&mut Node, With<HudRewardRoot>>,
    mut lines: Query<(&HudRewardLine, &mut Text, &mut TextColor)>,
) {
    let active = reward.as_deref().is_some_and(RewardOffer::is_active);
    for mut root in &mut roots {
        let display = if active { Display::Flex } else { Display::None };
        if root.display != display {
            root.display = display;
        }
    }
    let mut texts: [String; 4] = [String::new(), String::new(), String::new(), String::new()];
    for (index, option) in reward
        .as_deref()
        .map(|reward| reward.options.as_slice())
        .unwrap_or_default()
        .iter()
        .take(4)
        .enumerate()
    {
        match option {
            RewardOption::Heal { amount } => texts[index] = reward_heal_line(*amount),
            RewardOption::Empower { seconds } => {
                texts[index] = reward_empower_line(index, *seconds);
            }
            RewardOption::Growth { strength, armor } => {
                texts[index] = reward_growth_line(index, *strength, *armor);
            }
            RewardOption::Boon { boon } => {
                texts[index] = reward_boon_line(index, *boon);
            }
            RewardOption::UpgradeTalent { talent } => {
                let name = talents.get(*talent).map_or_else(
                    |_| "skill".to_string(),
                    |parts| safe_label(parts.name(), parts.id()),
                );
                let level = levels.get(*talent).map_or(1, |level| level.0);
                texts[index] = reward_upgrade_line(index, &name, level.saturating_add(1));
            }
        }
    }
    for (line, mut text, mut color) in &mut lines {
        let content = texts.get(line.0).cloned().unwrap_or_default();
        if content.is_empty() {
            set_text(&mut text, "-");
        } else {
            set_text(&mut text, &content);
        }
        let tint = match line.0 {
            0 => GREEN,
            1 => GOLD,
            2 => Color::srgba(0.62, 0.86, 1.0, 0.95),
            _ => Color::srgba(0.95, 0.55, 0.95, 0.95),
        };
        if color.0 != tint {
            color.0 = tint;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reward_lines_are_clear() {
        assert_eq!(reward_heal_line(20), "1  HEAL +20 HP");
        assert_eq!(
            reward_upgrade_line(1, "Fireball", 3),
            "2  UPGRADE  Fireball Lv3"
        );
    }
}
