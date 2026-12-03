//! 地表覆盖层渲染（S6b）：把 `combat_rules::combat::surface::Surface` 画成淡色格块。
//!
//! 表现层只读玩法实体、只创建自己的展示实体；地表消失后由本模块回收展示实体。
//! 覆盖层压在地面之上、单位之下（`SURFACE_Z`）。

use std::collections::{HashMap, HashSet};

use bevy::prelude::*;
use combat_rules::combat::surface::Surface;
use content_data::loaders::surface_loader::SurfaceAsset;

use crate::{TILE, tile_to_world};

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

/// 每帧同步：新增地表铺覆盖层、地表消失回收覆盖层。
fn sync_surface_visuals(
    mut commands: Commands,
    mut state: ResMut<SurfaceVisuals>,
    surfaces: Query<(Entity, &Surface)>,
    assets: Res<Assets<SurfaceAsset>>,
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
        let world = tile_to_world(surface.pos);
        let visual = commands
            .spawn((
                Sprite {
                    color,
                    custom_size: Some(Vec2::splat(TILE * SURFACE_TILE_SCALE)),
                    ..default()
                },
                Transform::from_xyz(world.x, world.y, SURFACE_Z),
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

/// 地表渲染插件（只挂窗口版）。
pub struct SurfaceFxPlugin;

impl Plugin for SurfaceFxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SurfaceVisuals>()
            .add_systems(Update, sync_surface_visuals);
    }
}
