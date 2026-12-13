//! HUD 通用工具：样式常量、文本构建/写回、ASCII 兜底标签。
//!
//! 只放跨面板复用的最小工具，不放任何具体面板的布局或系统。

use bevy::picking::Pickable;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use app_core::UiPointerBlocker;

pub(crate) const GOLD: Color = Color::srgb(0.95, 0.78, 0.32);

pub(crate) const WHITE: Color = Color::srgb(0.94, 0.94, 0.90);

pub(crate) const DIM: Color = Color::srgb(0.55, 0.55, 0.52);

pub(crate) const GREEN: Color = Color::srgb(0.55, 0.85, 0.45);

pub(crate) const ORANGE: Color = Color::srgb(0.95, 0.60, 0.20);

pub(crate) const HP_COLOR: Color = Color::srgb(0.78, 0.20, 0.16);

pub(crate) const MP_COLOR: Color = Color::srgb(0.22, 0.42, 0.85);

pub(crate) const HUD_PANEL: Color = Color::srgba(0.02, 0.03, 0.02, 0.70);

pub(crate) const BAR_BG: Color = Color::srgba(0.10, 0.02, 0.02, 0.90);

pub(crate) const PANEL_BORDER: Color = Color::srgba(0.55, 0.45, 0.20, 0.65);

pub(crate) const SLOT_BORDER: Color = Color::srgba(0.62, 0.50, 0.22, 0.85);

/// HUD 节点的指针捕获组件组（可交互/模态根节点使用）。
///
/// `Pickable` 让节点参与 picking 命中并挡住下层；`Hovered` 由 picking 维护"指针在其上
/// 或其后代上"；`UiPointerBlocker` 让 `app-sim` 不依赖 HUD 也能识别 UI 命中。
/// Bevy 0.20 的 `Interaction` 已废弃，仓库统一走 picking（与技能格一致）。
pub(crate) fn pointer_blocker() -> (Pickable, Hovered, UiPointerBlocker) {
    (Pickable::default(), Hovered::default(), UiPointerBlocker)
}

/// 一行 UI 文本。
pub(crate) fn label(size: f32, color: Color, content: impl Into<String>) -> impl Bundle {
    (
        Text::new(content),
        TextFont::from_font_size(size),
        TextColor(color),
    )
}

/// 写回一行 UI 文本（值没变就不触发变更检测，省布局重排）。
pub(crate) fn set_text(text: &mut Text, value: &str) {
    if text.0 != value {
        text.0.clear();
        text.0.push_str(value);
    }
}

/// 中文风险兜底：名字是纯 ASCII 就用名字，否则用 id（数据里的中文名在默认字体下是方块）。
pub(crate) fn safe_label(name: &str, id: &str) -> String {
    let trimmed = name.trim();
    if !trimmed.is_empty() && trimmed.is_ascii() {
        trimmed.to_string()
    } else if !id.is_empty() {
        id.to_string()
    } else {
        "?".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_label_falls_back_to_id_for_non_ascii() {
        assert_eq!(safe_label("spark", "spark"), "spark");
        assert_eq!(safe_label("火花", "spark"), "spark");
        assert_eq!(safe_label("", "fireball"), "fireball");
        assert_eq!(safe_label("", ""), "?");
    }
}
