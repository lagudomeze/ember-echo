//! 跨局档案（P）与图鉴（N）面板：默认隐藏，开关用消息切换。
//!
//! 只读 `MetaProfile`；排版按固定列数压缩行数。

use bevy::prelude::*;

use app_core::MetaState;

use crate::widgets::{label, set_text};
use crate::{BestiaryPanel, ProfilePanel};

/// 档案面板根节点（默认隐藏）。
#[derive(Component)]
pub(crate) struct HudProfileRoot;

/// 档案面板文本。
#[derive(Component)]
pub(crate) struct HudProfileText;

/// 图鉴面板根（N 开关，默认隐藏；B 已让给技能书）。
#[derive(Component)]
pub(crate) struct HudBestiaryRoot;

/// 图鉴面板文本。
#[derive(Component)]
pub(crate) struct HudBestiaryText;

/// 档案面板文案（纯函数）：跨局统计 + 18 条成就的解锁状态。
pub fn profile_panel_lines(profile: &app_core::MetaProfile) -> Vec<String> {
    let mut lines = vec![
        "PROFILE".to_string(),
        format!(
            "RUNS {}   CLEARS {}   KILLS {}",
            profile.runs_started, profile.runs_cleared, profile.kills
        ),
        format!(
            "BEST A{}-W{}   EMBERS {}   BOSSES {}",
            profile.best_act.max(1),
            profile.best_wave.max(1),
            profile.embers,
            profile.boss_kills
        ),
        format!(
            "ACHIEVEMENTS {}/{}",
            profile
                .achievements
                .len()
                .min(app_core::Achievement::ALL.len()),
            app_core::Achievement::ALL.len()
        ),
        format!(
            "THEMES {}",
            if profile.cleared_themes.is_empty() {
                "-".to_string()
            } else {
                profile.cleared_themes.join(" ")
            }
        ),
        String::new(),
    ];
    // 成就两列排版：38 条压缩成 19 行，避免面板超高（字体只有 11px，列宽足够）。
    let cells: Vec<String> = app_core::Achievement::ALL
        .iter()
        .map(|achievement| {
            let unlocked = profile.achievements.iter().any(|id| id == achievement.id());
            let mark = if unlocked { "[x]" } else { "[ ]" };
            format!("{mark} {}", achievement.label())
        })
        .collect();
    // 六列排版：成就条数到 296 后五列（60 行）再次顶出 720p；六列（20 字符槽）把行数压到 50 行，
    // 面板宽 620px 可容纳 6×20≈120 字符，字体维持 7.0px。
    for row in cells.chunks(6) {
        let line = row
            .iter()
            .enumerate()
            .map(|(index, cell)| {
                if index + 1 == row.len() {
                    cell.clone()
                } else {
                    format!("{cell:<20}")
                }
            })
            .collect::<String>();
        lines.push(line);
    }
    // 图鉴 + 精通单独一行；每日 + 赛季单独一行（两行都短，避免自动换行破坏行数预算）。
    lines.push(format!(
        "{}  {}",
        app_core::bestiary_progress(profile),
        app_core::mastery_line(profile)
    ));
    let mut daily = app_core::daily_panel_suffix(profile).unwrap_or_default();
    if let Some(season) = profile.season_best.as_ref() {
        if !daily.is_empty() {
            daily.push_str("  ");
        }
        daily.push_str(&format!(
            "{} BEST {}",
            season.label.split_whitespace().nth(1).unwrap_or("-"),
            season.score
        ));
    }
    if !daily.is_empty() {
        lines.push(daily);
    }
    lines.push(app_core::relic_line(profile));
    lines.push("HISTORY".to_string());
    if profile.history.is_empty() {
        lines.push("NO RUNS YET".to_string());
    } else {
        for (index, record) in profile.history.iter().enumerate() {
            let clear = if record.cleared { "CLEAR" } else { "ENDED" };
            let class = if record.class.is_empty() {
                "?"
            } else {
                record.class.as_str()
            };
            let theme = if record.theme.is_empty() {
                "-"
            } else {
                record.theme.as_str()
            };
            let trials = if record.trials > 0 {
                format!(" T{}", record.trials)
            } else {
                String::new()
            };
            lines.push(format!(
                "{}. A{}-W{}  K{}  {class} {theme}{trials}  {}  {}",
                index + 1,
                record.act,
                record.wave,
                record.kills,
                clear,
                record.score
            ));
        }
    }
    lines
}

pub(crate) fn spawn_profile_panel(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(250.0),
            top: Val::Px(18.0),
            width: Val::Px(620.0),
            row_gap: Val::Px(0.0),
            padding: UiRect::all(Val::Px(1.0)),
            border: UiRect::all(Val::Px(2.0)),
            ..default()
        },
        BorderColor::all(Color::srgba(0.95, 0.80, 0.35, 0.85)),
        BackgroundColor(Color::srgba(0.04, 0.05, 0.07, 0.94)),
        Visibility::Hidden,
        HudProfileRoot,
        crate::widgets::pointer_blocker(),
        Name::new("hud_profile_panel"),
    ))
    .with_children(|panel| {
        panel.spawn((
            label(7.0, Color::srgba(0.92, 0.96, 0.88, 0.98), ""),
            HudProfileText,
        ));
    });
}

pub(crate) fn spawn_bestiary_panel(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(330.0),
            top: Val::Px(40.0),
            width: Val::Px(620.0),
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(Val::Px(2.0)),
            row_gap: Val::Px(0.0),
            border: UiRect::all(Val::Px(2.0)),
            ..default()
        },
        BorderColor::all(Color::srgba(0.60, 0.85, 0.95, 0.85)),
        BackgroundColor(Color::srgba(0.04, 0.05, 0.07, 0.94)),
        Visibility::Hidden,
        HudBestiaryRoot,
        crate::widgets::pointer_blocker(),
        Name::new("hud_bestiary_panel"),
    ))
    .with_children(|panel| {
        panel.spawn((
            label(12.0, Color::srgba(0.88, 0.94, 0.96, 0.98), ""),
            HudBestiaryText,
        ));
    });
}

pub(crate) fn toggle_bestiary_panel(
    mut toggles: MessageReader<app_core::ToggleBestiary>,
    mut panel: ResMut<BestiaryPanel>,
) {
    for _ in toggles.read() {
        panel.open = !panel.open;
    }
}

pub(crate) fn update_bestiary_panel(
    panel: Res<BestiaryPanel>,
    meta: Option<Res<MetaState>>,
    mut roots: Query<&mut Visibility, With<HudBestiaryRoot>>,
    mut texts: Query<&mut Text, With<HudBestiaryText>>,
) {
    let visible = panel.open;
    for mut visibility in &mut roots {
        let want = if visible {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if *visibility != want {
            *visibility = want;
        }
    }
    if !visible {
        return;
    }
    let Some(meta) = meta else {
        return;
    };
    // 单列排版：图鉴条目 + 词缀速查每行一条，避免词缀块被两列切碎。
    let entries = app_core::bestiary_panel_lines(&meta.profile);
    let body = entries.join("\n");
    for mut text in &mut texts {
        set_text(&mut text, &body);
    }
}

pub(crate) fn toggle_profile_panel(
    mut toggles: MessageReader<app_core::ToggleProfile>,
    mut panel: ResMut<ProfilePanel>,
) {
    for _ in toggles.read() {
        panel.open = !panel.open;
    }
}

pub(crate) fn update_profile_panel(
    panel: Res<ProfilePanel>,
    meta: Option<Res<MetaState>>,
    mut roots: Query<&mut Visibility, With<HudProfileRoot>>,
    mut profile_texts: Query<&mut Text, With<HudProfileText>>,
) {
    let visible = panel.open;
    for mut visibility in &mut roots {
        let want = if visible {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if *visibility != want {
            *visibility = want;
        }
    }
    if !visible {
        return;
    }
    let Some(meta) = meta else {
        return;
    };
    let body = profile_panel_lines(&meta.profile).join("\n");
    for mut text in &mut profile_texts {
        set_text(&mut text, &body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_panel_lists_all_achievements_with_state() {
        let profile = app_core::MetaProfile {
            runs_started: 4,
            runs_cleared: 1,
            kills: 23,
            best_act: 3,
            best_wave: 6,
            embers: 55,
            boss_kills: 2,
            achievements: vec!["boss_slayer".to_string(), "chain_ten".to_string()],
            history: Vec::new(),
            daily_best: Vec::new(),
            daily_streak: 0,
            daily_last_days: None,
            season_best: None,
            ..Default::default()
        };
        let lines = profile_panel_lines(&profile);
        assert_eq!(lines[0], "PROFILE");
        assert!(lines[1].contains("RUNS 4") && lines[1].contains("CLEARS 1"));
        assert!(lines[2].contains("BEST A3-W6") && lines[2].contains("EMBERS 55"));
        assert_eq!(lines[3], "ACHIEVEMENTS 2/302");
        assert_eq!(lines.len(), 61);
        assert!(
            lines[57].starts_with("BESTIARY 0/29"),
            "图鉴行：{}",
            lines[57]
        );
        assert!(lines[57].contains("MASTERY P 0"), "精通行：{}", lines[71]);
        assert_eq!(lines[59], "HISTORY");
        assert_eq!(lines[60], "NO RUNS YET");
        let body = lines[5..].join("\n");
        assert!(body.contains("[x] BOSS SLAYER"));
        assert!(body.contains("[x] CHAIN x10"));
        assert!(body.contains("[ ] NINE LIVES"));
        // 历史榜单：有记录时按名次展示。
        let mut with_history = profile;
        with_history.history = vec![app_core::RunRecord {
            act: 7,
            wave: 3,
            kills: 44,
            cleared: false,
            score: 774,
            class: "shade".into(),
            theme: "RUIN".into(),
            trials: 2,
        }];
        let history_lines = profile_panel_lines(&with_history);
        assert_eq!(
            history_lines.last().map(String::as_str),
            Some("1. A7-W3  K44  shade RUIN T2  ENDED  774")
        );
    }
}
