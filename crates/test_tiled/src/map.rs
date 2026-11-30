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

/// 地图放大倍数：图块是 32px 美术，放大到 64px 世界像素。
///
/// 这样 128×128 帧、本体约 64px 的角色（`character` 插件里 `scale = 1.0`）
/// 正好「本体 = 1 格高、帧 = 2×2 格」。
///
/// 实现方式是缩放地图根实体的 `Transform`（渲染层：chunk 的 GlobalTransform 会跟着缩），
/// 所以**所有「格子 → 世界坐标」都必须乘这个系数**（见 [`MapGeometry::tile_world`]）。
/// 忘记乘就会出现「角色只走到半格 / 差半张地图」的现象。
pub const MAP_SCALE: f32 = 2.0;

/// 相机缩放：`scale` 越小画面越大（屏幕像素 = 世界像素 / scale）。
///
/// 世界坐标/角色比例由 `MAP_SCALE` 决定，屏幕上的整体大小由相机 zoom 决定——
/// 想「全部放大 2 倍」只调这里，坐标换算完全不用动。
/// 默认 0.5：屏幕再放大 2 倍（1 世界像素 = 2 屏幕像素），`-` / `=` 可实时调。
const DEFAULT_CAMERA_SCALE: f32 = 0.5;
const MIN_CAMERA_SCALE: f32 = 0.2;
const MAX_CAMERA_SCALE: f32 = 2.0;
const CAMERA_ZOOM_STEP: f32 = 0.1;

/// 主相机标记（zoom 系统只改它）。
#[derive(Component)]
pub struct MainCamera;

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
    /// 地图根实体的缩放（格子局部坐标 → 世界坐标）。
    world_scale: f32,
}

impl MapGeometry {
    /// 格子中心的世界坐标。
    ///
    /// `center_in_world()` 返回的是「地图局部坐标」（已含 `TilemapAnchor::Center` 的偏移）；
    /// 地图根实体在渲染时还会整体缩放 `world_scale` 倍，所以这里乘回去。
    /// 实测：地图实体 `Transform::from_scale(2.0)` 时，anchor 偏移也会被一起放大，
    /// 因此直接 `center_in_world * world_scale` 与渲染出来的位置完全一致。
    pub fn tile_world(&self, tile: TilePos) -> Vec2 {
        tile.center_in_world(
            &self.map_size,
            &self.grid,
            &self.tile_size,
            &self.map_type,
            &TilemapAnchor::Center,
        ) * self.world_scale
    }

    /// 地图尺寸（宽、高，单位：格）。
    pub fn bounds(&self) -> (u32, u32) {
        (self.map_size.x, self.map_size.y)
    }

    /// 一个格子的等距菱形尺寸（世界像素，已乘 world_scale）。
    pub fn tile_diamond(&self) -> Vec2 {
        Vec2::new(self.grid.x, self.grid.y) * self.world_scale
    }

    /// bevy 的 TilePos -> Tiled 坐标（bevy_ecs_tiled 会翻转 y 轴）。
    pub fn tiled_coords(&self, tile: TilePos) -> (u32, u32) {
        (
            tile.x,
            self.map_size.y.saturating_sub(1).saturating_sub(tile.y),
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
                (
                    (cache_map_geometry, place_character_on_start_tile)
                        .chain()
                        .in_set(DemoSet::Input),
                    zoom_camera.in_set(DemoSet::Input),
                ),
            );
    }
}

fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        Camera2d,
        MainCamera,
        Projection::Orthographic(OrthographicProjection {
            scale: DEFAULT_CAMERA_SCALE,
            ..OrthographicProjection::default_2d()
        }),
    ));
}

/// `-` 缩小 / `=` 放大相机 zoom（屏幕整体放大 = `scale` 变小）。
fn zoom_camera(
    keys: Res<ButtonInput<KeyCode>>,
    mut cameras: Query<&mut Projection, With<MainCamera>>,
) {
    let mut delta = 0.0;
    if keys.just_pressed(KeyCode::Minus)
        || keys.just_pressed(KeyCode::NumpadSubtract)
        || keys.just_pressed(KeyCode::KeyZ)
    {
        delta += CAMERA_ZOOM_STEP;
    }
    if keys.just_pressed(KeyCode::Equal)
        || keys.just_pressed(KeyCode::NumpadAdd)
        || keys.just_pressed(KeyCode::KeyX)
    {
        delta -= CAMERA_ZOOM_STEP;
    }
    if delta == 0.0 {
        return;
    }
    let Ok(mut projection) = cameras.single_mut() else {
        return;
    };
    if let Projection::Orthographic(orthographic) = &mut *projection {
        orthographic.scale = (orthographic.scale + delta).clamp(MIN_CAMERA_SCALE, MAX_CAMERA_SCALE);
        info!(
            "camera zoom = {:.2}× (scale {:.2})",
            1.0 / orthographic.scale,
            orthographic.scale
        );
    }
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
        // 地图整体放大：32px 图块 → 64px 世界像素（坐标换算见 MapGeometry::tile_world）
        Transform::from_scale(Vec3::splat(MAP_SCALE)),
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
        world_scale: MAP_SCALE,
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
