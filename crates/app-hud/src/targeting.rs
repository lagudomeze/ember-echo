//! 状态面板里的目标行：Tab 选中目标的名字、射程与护甲提示。
//!
//! 只读选中实体、天赋射程与护甲板。目标行常驻状态面板（没选中时显示 `NO TARGET`），
//! 敌人名走 `app_core::display` 的中文 → ASCII 映射。

use bevy::prelude::*;

use combat_rules::combat::talent_instance::TalentList;
use spatial::{Footprint, chebyshev};
use talent::TalentParts;

use app_core::Player;

use crate::widgets::set_text;

/// 当前锁定目标（Tab）。
#[derive(Component)]
pub(crate) struct HudTargetText;

/// 目标行的射程+护甲提示文案（纯函数）：
/// `TARGET: WOLF  IN RANGE` / `TARGET: SHIELD GUARD  IN RANGE  ARMOR [F] Tower Shield 20/20`；
/// 没有选中时 `NO TARGET`。
pub fn target_line_text(
    name: Option<&str>,
    in_range: bool,
    armor: Option<(&str, i32, i32)>,
) -> String {
    let Some(name) = name else {
        return "NO TARGET".to_string();
    };
    let name = name.to_ascii_uppercase();
    let range = if in_range { "IN RANGE" } else { "OUT OF RANGE" };
    match armor {
        Some((part, current, max)) => {
            format!("TARGET: {name}  {range}  ARMOR {part} {current}/{max}")
        }
        None => format!("TARGET: {name}  {range}"),
    }
}

/// 状态面板里的"当前锁定目标"：Tab 选中谁、够不够得到（目标已消失则显示 `NO TARGET`）。
pub(crate) fn update_target_line(
    selection: Res<app_core::Selection>,
    names: Query<&Name>,
    armor: Query<&combat_rules::combat::plates::ArmorPlates>,
    footprints: Query<&Footprint>,
    players: Query<(Entity, &Footprint), With<Player>>,
    lists: Query<&TalentList>,
    talents: Query<TalentParts>,
    mut texts: Query<(&mut Text, &mut TextColor), With<HudTargetText>>,
) {
    let mut name: Option<String> = None;
    let mut in_range = false;
    if let Some(selected) = selection.selected
        && let Ok(display) = names.get(selected)
    {
        // 中文内容名 → ASCII 显示名（默认字体没有 CJK 字形）。
        name = Some(app_core::display::display_name(display.as_str()));
        if let (Ok((player, player_footprint)), Ok(target_footprint)) =
            (players.single(), footprints.get(selected))
            && let Ok(list) = lists.get(player)
        {
            // 玩家所有技能里的最大射程：够得到任何一个技能就算"在射程内"。
            let max_range = list
                .collection()
                .iter()
                .filter_map(|instance| talents.get(*instance).ok())
                .map(|parts| parts.targeting_spec().range)
                .max()
                .unwrap_or(0);
            let distance = chebyshev(player_footprint.origin, target_footprint.origin);
            in_range = distance <= max_range;
        }
    }
    let armor_line = selection
        .selected
        .and_then(|selected| armor.get(selected).ok())
        .and_then(|plates| {
            plates.first_unbroken().map(|plate| {
                use combat_rules::combat::plates::PlateSide;
                let mark = match plate.side {
                    PlateSide::Front => "[F] ",
                    PlateSide::Back => "[B] ",
                    PlateSide::All => "",
                };
                (
                    format!("{mark}{}", app_core::display::display_name(&plate.name)),
                    plate.hp.to_int(),
                    plate.max_hp.to_int(),
                )
            })
        });
    let value = target_line_text(
        name.as_deref(),
        in_range,
        armor_line
            .as_ref()
            .map(|(part, current, max)| (part.as_str(), *current, *max)),
    );
    let color = if name.is_none() {
        Color::srgba(0.78, 0.86, 0.95, 0.55)
    } else if in_range {
        Color::srgba(0.62, 0.95, 0.55, 0.95)
    } else {
        Color::srgba(1.0, 0.55, 0.42, 0.95)
    };
    for (mut text, mut text_color) in &mut texts {
        set_text(&mut text, &value);
        if text_color.0 != color {
            text_color.0 = color;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_line_reports_range_status() {
        assert_eq!(
            target_line_text(Some("wolf"), true, None),
            "TARGET: WOLF  IN RANGE"
        );
        assert_eq!(
            target_line_text(Some("goblin"), false, None),
            "TARGET: GOBLIN  OUT OF RANGE"
        );
        assert_eq!(target_line_text(None, false, None), "NO TARGET");
        // 护甲板目标：附带部位名与耐久（正面盾带 [F] 标记）。
        assert_eq!(
            target_line_text(
                Some("shield guard"),
                true,
                Some(("[F] Tower Shield", 12, 20))
            ),
            "TARGET: SHIELD GUARD  IN RANGE  ARMOR [F] Tower Shield 12/20"
        );
    }
}
