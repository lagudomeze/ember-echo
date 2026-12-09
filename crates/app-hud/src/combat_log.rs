//! 右上战斗日志：最近 6 行，按事件类型加前缀与颜色。
//!
//! 只读 `CombatLog` 资源；中文正文原样显示。

use bevy::prelude::*;

use app_core::{CombatLog, LogKind};

use crate::widgets::{GOLD, HUD_PANEL, PANEL_BORDER, label, set_text};

/// 战斗日志 HUD 显示的行数。
const LOG_LINES: usize = 6;

#[derive(Component)]
pub(crate) struct HudLogLine(usize);

/// 右上：战斗日志（最近 6 条，新的在下面）。
pub(crate) fn spawn_combat_log(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            right: Val::Px(16.0),
            top: Val::Px(16.0),
            width: Val::Px(340.0),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(1.0),
            padding: UiRect::all(Val::Px(8.0)),
            border: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        BackgroundColor(HUD_PANEL),
        BorderColor::all(PANEL_BORDER),
        Name::new("hud_combat_log"),
    ))
    .with_children(|panel| {
        panel.spawn(label(13.0, GOLD, "COMBAT LOG"));
        for index in 0..LOG_LINES {
            panel.spawn((
                label(12.0, Color::srgba(0.86, 0.86, 0.82, 0.9), ""),
                HudLogLine(index),
            ));
        }
    });
}

/// 右侧战斗日志：新的在下。
/// 日志行前缀（纯函数）：一眼分辨事件类型（ASCII，避免默认字体缺字）。
pub fn log_prefix(kind: LogKind) -> &'static str {
    match kind {
        LogKind::Info => "  ",
        LogKind::Damage => "> ",
        LogKind::Crit => "! ",
        LogKind::Kill => "X ",
        LogKind::Interrupt => "~ ",
        LogKind::Status => "* ",
        LogKind::System => "# ",
    }
}

/// 日志行颜色（纯函数）：伤害红、暴击金、击杀亮金、打断橙、系统灰蓝。
pub fn log_color(kind: LogKind) -> Color {
    match kind {
        LogKind::Info => Color::srgba(0.80, 0.80, 0.78, 0.85),
        LogKind::Damage => Color::srgb(1.0, 0.50, 0.40),
        LogKind::Crit => Color::srgb(1.0, 0.86, 0.30),
        LogKind::Kill => Color::srgb(1.0, 0.94, 0.62),
        LogKind::Interrupt => Color::srgb(1.0, 0.68, 0.30),
        LogKind::Status => Color::srgb(0.78, 0.66, 1.0),
        LogKind::System => Color::srgba(0.62, 0.72, 0.95, 0.75),
    }
}

/// 日志行最终文本（纯函数）：前缀 + 正文。
pub fn format_log_line(kind: LogKind, text: &str) -> String {
    format!("{}{}", log_prefix(kind), text)
}

pub(crate) fn update_combat_log(
    log: Option<Res<CombatLog>>,
    mut lines: Query<(&HudLogLine, &mut Text, &mut TextColor)>,
) {
    let Some(log) = log else {
        return;
    };
    let total = log.lines.len();
    let first = total.saturating_sub(LOG_LINES);
    for (marker, mut text, mut color) in &mut lines {
        let (value, kind) = log.lines.get(first + marker.0).map_or_else(
            || (String::new(), LogKind::Info),
            |line| (format_log_line(line.kind, &line.text), line.kind),
        );
        set_text(&mut text, &value);
        let want = log_color(kind);
        if color.0 != want {
            color.0 = want;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_lines_are_typed_and_colored() {
        // 前缀能区分事件类型，且不同分类颜色不同。
        assert_eq!(
            format_log_line(LogKind::Crit, "CRIT! Wolf takes 9 damage"),
            "! CRIT! Wolf takes 9 damage"
        );
        assert_eq!(
            format_log_line(LogKind::Kill, "Wolf defeated"),
            "X Wolf defeated"
        );
        assert_ne!(log_color(LogKind::Damage), log_color(LogKind::Kill));
        assert_ne!(log_color(LogKind::Interrupt), log_color(LogKind::System));
        assert_eq!(log_prefix(LogKind::Info).len(), 2, "信息行保持缩进对齐");
    }
}
