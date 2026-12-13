//! 世界空间伤害飘字：`DamageApplied` → 目标头顶 `Text2d`，上飘、淡出、TTL 清理。
//!
//! 只影响显示（`FloatingDamage`），不写玩法组件。

use bevy::prelude::*;

use combat_rules::combat::systems::DamageApplied;
use content_data::loaders::damage_loader::DamageTypeAsset;
use spatial::Footprint;

use app_core::{LIFT_FLOATING_TEXT, Projection, tile_to_world_in};

/// 世界空间飘字：TTL 内上飘 + 淡出（纯表现）。
#[derive(Component)]
pub(crate) struct FloatingDamage {
    age: f32,
    ttl: f32,
    rise: f32,
    base_color: Color,
}

/// `DamageApplied` → 目标头顶 `Text2d` 飘字（crit 黄色大字、miss 灰色）。
pub(crate) fn spawn_damage_texts(
    mut commands: Commands,
    mut messages: MessageReader<DamageApplied>,
    projection: Res<Projection>,
    footprints: Query<&Footprint>,
    damage_types: Res<Assets<DamageTypeAsset>>,
    vision: Option<Res<app_core::ColorMode>>,
    mut counter: Local<u32>,
) {
    for applied in messages.read() {
        let Ok(footprint) = footprints.get(applied.target) else {
            continue;
        };
        let world = tile_to_world_in(footprint.origin, *projection);
        *counter = counter.wrapping_add(1);
        // 同一目标连续受击时左右错开，避免数字完全重叠。
        let jitter = ((*counter % 5) as f32 - 2.0) * 5.0;
        // 元素配色：伤害类型资产 id → 颜色（暴击提亮 + 更大字号）。
        let element = applied
            .damage_type
            .as_ref()
            .and_then(|handle| damage_types.get(handle))
            .map(|asset| asset.id.as_str());
        let vision = vision
            .as_deref()
            .map_or(app_core::ColorVision::Default, |mode| mode.0);
        let (value, size, color) = if !applied.hit {
            ("MISS".to_string(), 18.0, Color::srgb(0.78, 0.78, 0.82))
        } else if applied.crit {
            (
                damage_number_text(vision, applied.amount.to_int(), element, true),
                30.0,
                damage_number_color_for(vision, element, true),
            )
        } else if applied.amount.to_int() <= 0 {
            // 护甲板全吸收：显示 BLOCK（不是 -0）。
            ("BLOCK".to_string(), 18.0, Color::srgb(0.72, 0.78, 0.86))
        } else {
            (
                format!(
                    "-{}",
                    damage_number_text(vision, applied.amount.to_int(), element, false)
                ),
                20.0,
                damage_number_color_for(vision, element, false),
            )
        };
        commands.spawn((
            Text2d::new(value),
            TextFont::from_font_size(size),
            TextColor(color),
            // 抬升按格高（P4）：整行字落在头顶之上，不压脸。
            Transform::from_xyz(world.x + jitter, world.y + LIFT_FLOATING_TEXT, 6.0),
            FloatingDamage {
                age: 0.0,
                ttl: 0.9,
                rise: 34.0,
                base_color: color,
            },
            Name::new("damage_text"),
        ));
    }
}

/// 飘字：上飘 + 淡出 + TTL despawn。
/// 伤害数字颜色（纯函数）：按元素分色；暴击整体提亮。
///
/// 元素 id 来自伤害类型资产（`fire`/`frost`/`shock`/...；`physical` 用暖白）。
pub fn damage_number_color(element: Option<&str>, crit: bool) -> Color {
    damage_number_color_for(app_core::ColorVision::Default, element, crit)
}

/// 伤害类型字母（色盲辅助用）：`12 F` 里的那个字母。
pub fn damage_type_letter(element: Option<&str>) -> &'static str {
    match element {
        Some("fire") => "F",
        Some("frost") => "I",
        Some("shock") => "S",
        Some("poison") => "N",
        Some("acid") => "A",
        Some("mental") => "M",
        Some("true") => "T",
        _ => "P",
    }
}

/// 伤害数字文案（纯函数）：色盲模式下追加类型字母，默认模式只显示数字。
pub fn damage_number_text(
    vision: app_core::ColorVision,
    amount: i32,
    element: Option<&str>,
    crit: bool,
) -> String {
    match (crit, vision.assist()) {
        (true, true) => format!("CRIT {amount}! {}", damage_type_letter(element)),
        (true, false) => format!("CRIT {amount}!"),
        (false, true) => format!("{amount} {}", damage_type_letter(element)),
        (false, false) => format!("{amount}"),
    }
}

/// 按色觉模式取伤害数字颜色（红绿色弱 / 蓝黄色弱各有一套可区分色板）。
pub fn damage_number_color_for(
    vision: app_core::ColorVision,
    element: Option<&str>,
    crit: bool,
) -> Color {
    use app_core::ColorVision;
    let base = match vision {
        ColorVision::Default => match element {
            Some("fire") => Color::srgb(1.0, 0.55, 0.22),
            Some("frost") => Color::srgb(0.55, 0.85, 1.0),
            Some("shock") => Color::srgb(0.78, 0.72, 1.0),
            Some("poison") => Color::srgb(0.62, 1.0, 0.45),
            Some("acid") => Color::srgb(0.78, 1.0, 0.30),
            Some("mental") => Color::srgb(1.0, 0.55, 0.85),
            Some("true") => Color::srgb(0.95, 0.95, 1.0),
            _ => Color::srgb(1.0, 0.62, 0.45),
        },
        // 红绿色弱：火光=亮橙（保留唯一暖色），冰/毒/酸/精神全部走蓝→青→白梯度。
        ColorVision::Deuteranopia => match element {
            Some("fire") => Color::srgb(1.0, 0.62, 0.15),
            Some("frost") => Color::srgb(0.65, 0.90, 1.0),
            Some("shock") => Color::srgb(0.85, 0.85, 1.0),
            Some("poison") => Color::srgb(0.55, 0.80, 1.0),
            Some("acid") => Color::srgb(0.70, 0.95, 1.0),
            Some("mental") => Color::srgb(0.92, 0.70, 1.0),
            Some("true") => Color::srgb(0.98, 0.98, 1.0),
            _ => Color::srgb(1.0, 0.80, 0.45),
        },
        // 蓝黄色弱：绿/蓝退成青灰，用红/橙/白梯度区分。
        ColorVision::Tritanopia => match element {
            Some("fire") => Color::srgb(1.0, 0.40, 0.30),
            Some("frost") => Color::srgb(0.95, 0.85, 0.95),
            Some("shock") => Color::srgb(1.0, 0.95, 0.80),
            Some("poison") => Color::srgb(1.0, 0.75, 0.55),
            Some("acid") => Color::srgb(1.0, 0.85, 0.40),
            Some("mental") => Color::srgb(1.0, 0.60, 0.75),
            Some("true") => Color::srgb(0.98, 0.98, 0.98),
            _ => Color::srgb(1.0, 0.70, 0.55),
        },
    };
    if crit {
        let srgb = base.to_srgba();
        Color::srgb(
            (srgb.red * 1.08).min(1.0),
            (srgb.green * 1.08).min(1.0),
            (srgb.blue * 1.08).min(1.0),
        )
    } else {
        base
    }
}

/// 飘字弹出动画时长（秒）：先放大再回到 1.0，砸出来的数字才有"劲"。
pub const DAMAGE_POP_SECS: f32 = 0.12;

/// 飘字弹出缩放（纯函数）：`t=0` 为 1.45 → 快速回落到 1.0。
pub fn damage_pop_scale(age: f32, pop: f32) -> f32 {
    let t = (age / pop.max(f32::EPSILON)).clamp(0.0, 1.0);
    // 缓出：前段变化快，后段贴合 1.0。
    let eased = 1.0 - (1.0 - t) * (1.0 - t);
    1.45 - 0.45 * eased
}

pub(crate) fn update_floating_texts(
    mut commands: Commands,
    time: Res<Time>,
    mut texts: Query<(Entity, &mut FloatingDamage, &mut Transform, &mut TextColor)>,
) {
    let dt = time.delta_secs();
    for (entity, mut floating, mut transform, mut color) in &mut texts {
        floating.age += dt;
        let t = (floating.age / floating.ttl).clamp(0.0, 1.0);
        transform.translation.y += floating.rise * dt;
        // 弹出缩放（只影响显示）。
        let scale = damage_pop_scale(floating.age, DAMAGE_POP_SECS);
        transform.scale = Vec3::splat(scale);
        let base = floating.base_color.to_srgba();
        color.0 = Color::srgba(base.red, base.green, base.blue, 1.0 - t);
        if floating.age >= floating.ttl {
            commands.entity(entity).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_number_pops_then_settles() {
        let start = damage_pop_scale(0.0, DAMAGE_POP_SECS);
        assert!((start - 1.45).abs() < 1e-3, "起手应放大到 1.45");
        let mid = damage_pop_scale(DAMAGE_POP_SECS * 0.5, DAMAGE_POP_SECS);
        assert!(mid < start && mid > 1.0, "中段应回落，实际 {mid}");
        let end = damage_pop_scale(DAMAGE_POP_SECS * 3.0, DAMAGE_POP_SECS);
        assert!((end - 1.0).abs() < 1e-3, "动画结束回到 1.0");
    }

    #[test]
    fn damage_number_colors_follow_element() {
        assert_ne!(
            damage_number_color(Some("fire"), false),
            damage_number_color(Some("frost"), false)
        );
        assert_ne!(
            damage_number_color(Some("shock"), false),
            damage_number_color(Some("poison"), false)
        );
        let crit = damage_number_color(Some("fire"), true);
        assert_ne!(crit, damage_number_color(Some("fire"), false), "暴击应更亮");
        // 未知/无类型有兜底颜色。
        assert_eq!(
            damage_number_color(None, false),
            damage_number_color(Some("unknown"), false)
        );
    }

    #[test]
    fn colorblind_palette_changes_and_marks_text() {
        use app_core::ColorVision;

        // 不同色觉模式下同一元素应换配色。
        for element in ["fire", "poison", "acid", "frost"] {
            assert_ne!(
                damage_number_color_for(ColorVision::Default, Some(element), false),
                damage_number_color_for(ColorVision::Deuteranopia, Some(element), false),
                "{element} 在红绿色弱下应换色"
            );
            assert_ne!(
                damage_number_color_for(ColorVision::Deuteranopia, Some(element), false),
                damage_number_color_for(ColorVision::Tritanopia, Some(element), false),
                "{element} 在两种色弱下应可区分"
            );
        }
        // 默认模式不加字母；色盲模式追加类型字母。
        assert_eq!(
            damage_number_text(ColorVision::Default, 12, Some("fire"), false),
            "12"
        );
        assert_eq!(
            damage_number_text(ColorVision::Deuteranopia, 12, Some("fire"), false),
            "12 F"
        );
        assert_eq!(
            damage_number_text(ColorVision::Tritanopia, 12, Some("poison"), true),
            "CRIT 12! N"
        );
        assert_eq!(damage_type_letter(Some("frost")), "I");
        assert_eq!(damage_type_letter(None), "P");
    }
}
