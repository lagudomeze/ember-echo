//! 世界空间状态标记：单位头顶一排小色块（燃烧/冻结/濡湿/专注…）。
//!
//! HUD 的状态行在角落里；战斗时更直观的是"场上这个人现在身上有什么"。
//! 本模块只读玩法数据（`Effects` + `EffectInstance` + 资产 id），只创建自己的展示实体。
//!
//! 约束：最多 [`MAX_GLYPHS`] 个标记（防刷屏）；状态消失/单位消失自动回收。

use std::collections::HashMap;

use bevy::prelude::*;
use combat::time::Expired;
use combat_rules::effects::{EffectInstance, Effects};
use content_data::loaders::effect_loader::EffectAsset;
use spatial::Footprint;

use app_core::{LIFT_STATUS_ICON, Projection, tile_to_world_in};

use crate::layer_z;

/// 头顶最多显示几个状态；超过的只在 HUD 状态行里看。
pub const MAX_GLYPHS: usize = 4;
/// 单个标记尺寸（像素）。
const GLYPH_SIZE: f32 = 4.0;
/// 标记间距（像素）。
const GLYPH_SPACING: f32 = 6.0;

/// 一个头顶状态标记（`unit` + 槽位决定唯一性）。
#[derive(Component, Debug, Clone, Copy)]
struct StatusGlyph {
    unit: Entity,
    slot: usize,
}

/// 状态 id → 标记颜色（纯函数；未知状态用中性白）。
pub fn status_glyph_color(effect_id: &str) -> Color {
    match effect_id {
        "burning" => Color::srgb(1.0, 0.52, 0.20),
        "bleed" => Color::srgb(0.92, 0.22, 0.22),
        "frozen" => Color::srgb(0.45, 0.85, 1.0),
        "wet" => Color::srgb(0.35, 0.62, 1.0),
        "focus" => Color::srgb(1.0, 0.86, 0.35),
        "stagger" => Color::srgb(0.85, 0.72, 0.45),
        "sundered" => Color::srgb(1.0, 0.40, 0.30),
        "weakness" => Color::srgb(0.78, 0.55, 1.0),
        "mark" => Color::srgb(1.0, 0.72, 0.25),
        "rally" => Color::srgb(1.0, 0.35, 0.30),
        _ => Color::srgb(0.88, 0.90, 0.92),
    }
}

/// 每帧同步：按单位当前状态列表重建/更新头顶标记。
fn sync_status_glyphs(
    mut commands: Commands,
    projection: Res<Projection>,
    units: Query<(Entity, &Footprint, &Effects)>,
    instances: Query<(&EffectInstance, Option<&Expired>)>,
    assets: Res<Assets<EffectAsset>>,
    mut glyphs: Query<(Entity, &StatusGlyph, &mut Sprite, &mut Transform)>,
) {
    // 期望出现的标记：(unit, slot) → (位置, 颜色)。
    let mut desired: HashMap<(Entity, usize), (Vec2, Color)> = HashMap::new();
    for (unit, footprint, effects) in &units {
        // 抬升按"格高"而不是 sprite 单元（P4）：图标落在头顶上沿，不压脸。
        let head =
            tile_to_world_in(footprint.origin, *projection) + Vec2::new(0.0, LIFT_STATUS_ICON);
        let active = effects
            .collection()
            .iter()
            .filter_map(|effect| {
                let (instance, expired) = instances.get(*effect).ok()?;
                if expired.is_some() {
                    return None;
                }
                let asset = assets.get(&instance.effect)?;
                Some(asset.id.clone())
            })
            .take(MAX_GLYPHS)
            .collect::<Vec<_>>();
        let count = active.len();
        for (slot, effect_id) in active.into_iter().enumerate() {
            let offset = (slot as f32 - (count.saturating_sub(1)) as f32 * 0.5) * GLYPH_SPACING;
            let pos = head + Vec2::new(offset, 0.0);
            desired.insert((unit, slot), (pos, status_glyph_color(&effect_id)));
        }
    }

    // 已存在的标记：能对上就更新，对不上就回收。
    for (entity, glyph, mut sprite, mut transform) in &mut glyphs {
        match desired.remove(&(glyph.unit, glyph.slot)) {
            Some((pos, color)) => {
                sprite.color = color;
                transform.translation = Vec3::new(pos.x, pos.y, layer_z(pos.y) + 0.002);
            }
            None => {
                commands.entity(entity).despawn();
            }
        }
    }
    // 新标记：补生成。
    for ((unit, slot), (pos, color)) in desired {
        commands.spawn((
            StatusGlyph { unit, slot },
            Sprite {
                color,
                custom_size: Some(Vec2::splat(GLYPH_SIZE)),
                ..default()
            },
            Transform::from_xyz(pos.x, pos.y, layer_z(pos.y) + 0.002),
            Name::new("status_glyph"),
        ));
    }
}

/// 世界空间状态标记插件（只挂窗口版）。
pub struct StatusGlyphsPlugin;

impl Plugin for StatusGlyphsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, sync_status_glyphs);
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::Color;

    use super::status_glyph_color;

    #[test]
    fn known_statuses_have_distinct_colors() {
        let burning = status_glyph_color("burning");
        let frozen = status_glyph_color("frozen");
        let wet = status_glyph_color("wet");
        assert_ne!(burning, frozen);
        assert_ne!(frozen, wet);
        assert_ne!(status_glyph_color("today_unknown"), Color::WHITE);
        // 同一 id 稳定。
        assert_eq!(status_glyph_color("focus"), status_glyph_color("focus"));
    }
}
