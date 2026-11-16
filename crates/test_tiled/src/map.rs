//! 地图：Tiled 地图加载 + 格子 ↔ 世界坐标换算。
//!
//! 地图由 `tools/tiled_pipeline.py` 生成；本模块只负责：
//! 1. 启动时 spawn 相机与地图；
//! 2. 地图资产加载完后，把 `TiledMapAsset` 里的几何信息缓存成 [`MapGeometry`]；
//! 3. 地图就绪后，把角色放到起始格（角色实体本身由 `character` 插件 spawn）。

use bevy::prelude::*;
use bevy_ecs_tiled::prelude::*;

use crate::DemoSet;
use crate::character::{CHARACTER_Z, Character};

/// 等距地图资源路径。
pub const MAP_PATH: &str = "tiled/maps/demo.tmx";

/// 相机缩放：等距 32×16 格子偏小，放大 2 倍看。
const CAMERA_SCALE: f32 = 0.5;

/// 等距地图的渲染设置：
/// - `y_sort` 按块排序，所以**块高度必须是 1 格**，否则前后遮挡会错序；
/// - 块宽度只影响 chunk 数量，官方示例取 64。
const RENDER_CHUNK_SIZE: UVec2 = UVec2::new(64, 1);

/// 地图资产句柄，等资产加载完成后换算出 [`MapGeometry`]。
#[derive(Resource)]
pub struct MapHandle(pub Handle<TiledMapAsset>);

/// 从 `TiledMapAsset` 缓存的几何信息，用于把 `TilePos` 换算成世界坐标。
#[derive(Resource)]
pub struct MapGeometry {
    map_size: TilemapSize,
    grid: TilemapGridSize,
    tile_size: TilemapTileSize,
    map_type: TilemapType,
}

impl MapGeometry {
    /// 格子中心的世界坐标（含 `TilemapAnchor::Center` 偏移）。
    pub fn tile_world(&self, tile: TilePos) -> Vec2 {
        tile.center_in_world(
            &self.map_size,
            &self.grid,
            &self.tile_size,
            &self.map_type,
            &TilemapAnchor::Center,
        )
    }

    /// 把格子坐标夹到地图范围内。
    pub fn clamp_tile(&self, tile: TilePos) -> TilePos {
        TilePos {
            x: tile.x.min(self.map_size.x.saturating_sub(1)),
            y: tile.y.min(self.map_size.y.saturating_sub(1)),
        }
    }
}

pub struct MapPlugin;

impl Plugin for MapPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, (spawn_camera, spawn_map).chain())
            .add_systems(
                Update,
                (cache_map_geometry, place_character_on_start_tile)
                    .chain()
                    .in_set(DemoSet::Input),
            );
    }
}

fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        Camera2d,
        Projection::Orthographic(OrthographicProjection {
            scale: CAMERA_SCALE,
            ..OrthographicProjection::default_2d()
        }),
    ));
}

fn spawn_map(mut commands: Commands, asset_server: Res<AssetServer>) {
    let map_handle: Handle<TiledMapAsset> = asset_server.load(MAP_PATH);
    commands.spawn((
        TiledMap(map_handle.clone()),
        TilemapAnchor::Center,
        TilemapRenderSettings {
            render_chunk_size: RENDER_CHUNK_SIZE,
            y_sort: true,
        },
    ));
    commands.insert_resource(MapHandle(map_handle));
}

/// 地图资产加载完成后，缓存格子 → 世界坐标所需的几何信息。
fn cache_map_geometry(
    map: Res<MapHandle>,
    assets: Res<Assets<TiledMapAsset>>,
    existing: Option<Res<MapGeometry>>,
    mut commands: Commands,
) {
    if existing.is_some() {
        return;
    }
    let Some(map_asset) = assets.get(&map.0) else {
        return;
    };
    commands.insert_resource(MapGeometry {
        map_size: map_asset.tilemap_size,
        grid: grid_size_from_map(&map_asset.map),
        tile_size: map_asset.largest_tile_size,
        map_type: tilemap_type_from_map(&map_asset.map),
    });
}

/// 地图几何就绪后，把角色根节点的世界坐标放到起始格中心。
fn place_character_on_start_tile(
    geometry: Option<Res<MapGeometry>>,
    mut characters: Query<(&mut Character, &mut Transform)>,
) {
    let Some(geometry) = geometry else {
        return;
    };
    let Ok((mut character, mut transform)) = characters.single_mut() else {
        return;
    };
    if character.started {
        return;
    }
    transform.translation = geometry.tile_world(character.tile).extend(CHARACTER_Z);
    character.started = true;
}
