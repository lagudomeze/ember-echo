//! 地表覆盖层渲染（S6b）：把 `combat_rules::combat::surface::Surface` 画成淡色格块。
//!
//! 表现层只读玩法实体、只创建自己的展示实体；地表消失后由本模块回收展示实体。
//! 覆盖层压在地面之上、单位之下（`SURFACE_Z`）。

use std::collections::{HashMap, HashSet};

use app_visuals::VisualAssets;
use bevy::prelude::*;
use combat::time::ExpiresAt;
use combat_rules::combat::surface::Surface;
use content_data::loaders::surface_loader::SurfaceAsset;

use app_core::{Projection, tile_to_world_in, tile_world_size};

use crate::ground_shape_image;

/// 地表覆盖层 z：地面 -10 / 危险格 -1 / 单位按 y 排序（≥0）。
const SURFACE_Z: f32 = -1.6;
/// 覆盖层透明度：既要看得见，又不能盖住地面细节。
const SURFACE_ALPHA: f32 = 0.42;
/// 覆盖层略小于一格，避免相邻地表糊成一片。
const SURFACE_TILE_SCALE: f32 = 0.92;

/// 地表 → 覆盖层实体映射（表现层本地状态）。
#[derive(Resource, Default)]
struct SurfaceVisuals {
    map: HashMap<Entity, Entity>,
}

/// 覆盖层自己的淡入/淡出时钟（挂在展示实体上）。
#[derive(Component, Debug, Clone, Copy)]
struct SurfaceVisual {
    surface: Entity,
    spawned_at: f32,
}

/// 每帧同步：新增地表铺覆盖层、地表消失回收覆盖层。
fn sync_surface_visuals(
    mut commands: Commands,
    mut state: ResMut<SurfaceVisuals>,
    surfaces: Query<(Entity, &Surface)>,
    assets: Res<Assets<SurfaceAsset>>,
    visuals: Res<VisualAssets>,
    projection: Res<Projection>,
    time: Res<Time<Fixed>>,
) {
    let mut alive: HashSet<Entity> = HashSet::new();
    for (entity, surface) in &surfaces {
        alive.insert(entity);
        if state.map.contains_key(&entity) {
            continue;
        }
        // 资产可能还在异步加载：下一帧再试（不注册失败结果）。
        let Some(asset) = assets.get(&surface.asset) else {
            continue;
        };
        let base = app_visuals::hex_color(&asset.color).to_srgba();
        let color = Color::srgba(base.red, base.green, base.blue, SURFACE_ALPHA);
        let world = tile_to_world_in(surface.pos, *projection);
        let visual = commands
            .spawn((
                Sprite {
                    image: ground_shape_image(&visuals, *projection),
                    color,
                    // 等距菱形 / 正交正方形，都略小于一格（避免相邻地表糊成一片）。
                    custom_size: Some(tile_world_size(*projection) * SURFACE_TILE_SCALE),
                    ..default()
                },
                Transform::from_xyz(world.x, world.y, SURFACE_Z),
                SurfaceVisual {
                    surface: entity,
                    spawned_at: time.elapsed_secs(),
                },
                Name::new("surface_overlay"),
            ))
            .id();
        state.map.insert(entity, visual);
    }
    // 回收：玩法实体已消失（到期/被替换）。
    let stale: Vec<Entity> = state
        .map
        .keys()
        .filter(|surface| !alive.contains(surface))
        .copied()
        .collect();
    for surface in stale {
        if let Some(visual) = state.map.remove(&surface) {
            commands.entity(visual).despawn();
        }
    }
}

/// 淡入/淡出（纯函数）：出现 0.2s 内渐显；到期前 0.6s 渐隐。
pub fn surface_fade(age: f32, remaining: Option<f32>) -> f32 {
    let fade_in = (age / 0.2).clamp(0.0, 1.0);
    let fade_out = remaining.map_or(1.0, |remaining| (remaining / 0.6).clamp(0.0, 1.0));
    fade_in * fade_out
}

/// 每帧推进覆盖层透明度：出现渐显、到期渐隐（与地表生命周期同步）。
fn update_surface_visuals(
    time: Res<Time<Fixed>>,
    surfaces: Query<Option<&ExpiresAt>>,
    mut overlays: Query<(&SurfaceVisual, &mut Sprite)>,
) {
    let extent = time.elapsed();
    let now = extent.as_secs_f32();
    for (visual, mut sprite) in &mut overlays {
        let Ok(expires) = surfaces.get(visual.surface) else {
            continue;
        };
        let age = (now - visual.spawned_at).max(0.0);
        let remaining = expires.map(|expires| expires.remaining(extent).as_secs_f32());
        sprite.color = sprite
            .color
            .with_alpha(surface_fade(age, remaining) * SURFACE_ALPHA);
    }
}

/// 地表渲染插件（只挂窗口版）。
pub struct SurfaceFxPlugin;

impl Plugin for SurfaceFxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SurfaceVisuals>()
            .add_systems(Update, (sync_surface_visuals, update_surface_visuals));
    }
}

#[cfg(test)]
mod tests {
    use super::surface_fade;

    #[test]
    fn surface_fades_in_and_out() {
        assert_eq!(surface_fade(0.0, None), 0.0);
        assert!(
            (surface_fade(0.2, None) - 1.0).abs() < 1e-6,
            "0.2s 后完全显示"
        );
        assert!(surface_fade(1.0, Some(0.0)) <= 1e-6, "到期瞬间完全淡出");
        assert!(
            (surface_fade(1.0, Some(0.6)) - 1.0).abs() < 1e-6,
            "剩余 0.6s 仍全亮"
        );
    }
}
