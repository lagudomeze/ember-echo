use bevy::{prelude::*, window::WindowResolution};
use bevy_ecs_tilemap::prelude::*;
use noise::{NoiseFn, Perlin};
use rand::{RngExt, SeedableRng, rngs::StdRng};

// ---- 地图参数 ----
const MAP_SIZE_X: u32 = 5;
const MAP_SIZE_Y: u32 = 5;
const NOISE_SCALE: f64 = 0.1;
const SEED: u32 = 42;

// 根据实际图集调整索引（行号 * 13 + 列号）
const TILE_WATER: u32 = 121; // 示例: 第 11 行第 1 列
const TILE_SAND: u32 = 0; // 示例: 第 1 行第 1 列
const TILE_GRASS: u32 = 22; // 示例: 第 3 行第 1 列
const TILE_GRASS_DEC_MIN: u32 = 41;
const TILE_GRASS_DEC_MAX: u32 = 52;
const TILE_ROCK: u32 = 11; // 示例: 第 6 行第 1 列

#[derive(Component)]
pub struct DecorationLayer;

fn main() {
    App::new()
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Iso Noise Map Demo (Latest API)".into(),
                        resolution: WindowResolution::new(1024, 768),
                        ..default()
                    }),
                    ..default()
                })
                .set(ImagePlugin::default_nearest()), // 像素画必备
        )
        .add_plugins(TilemapPlugin)
        .add_systems(Startup, setup)
        .add_systems(Update, adjust_decoration_layer)
        .run();
}

fn setup(mut commands: Commands, asset_server: Res<AssetServer>) {
    // 1. 等距相机
    commands.spawn((
        Camera2d,
        Projection::Orthographic(OrthographicProjection {
            scale: 0.25, // 放大 2 倍
            ..OrthographicProjection::default_2d()
        }),
    ));

    // 2. 加载图集
    let texture_handle: Handle<Image> = asset_server.load("spritesheet.png");

    // 3. 初始化 Tilemap 状态
    let map_size = TilemapSize {
        x: MAP_SIZE_X,
        y: MAP_SIZE_Y,
    };
    let mut tile_storage = TileStorage::empty(map_size);
    let tilemap_entity = commands.spawn_empty().id();
    let tilemap_id = TilemapId(tilemap_entity);

    let mut tile_dec_storage = TileStorage::empty(map_size);
    let tilemap_dec_entity = commands.spawn_empty().id();
    let tilemap_dec_id = TilemapId(tilemap_dec_entity);

    let mut rng = StdRng::seed_from_u64(SEED as u64);

    // 4. Perlin 噪声生成地形
    let perlin = Perlin::new(SEED);

    for x in 0..MAP_SIZE_X {
        for y in 0..MAP_SIZE_Y {
            let nx = x as f64 * NOISE_SCALE;
            let ny = y as f64 * NOISE_SCALE;
            let height = perlin.get([nx, ny]);
            let tile_pos = TilePos { x, y };

            // 1. 决定地面类型并生成地面 Tile
            let ground_index = if height < -0.2 {
                TILE_WATER
            } else if height < 0.1 {
                TILE_SAND
            } else if height < 0.5 {
                TILE_GRASS
            } else {
                TILE_ROCK
            };

            let ground_texture_index = TileTextureIndex(ground_index);

            let ground_entity = commands
                .spawn(TileBundle {
                    position: tile_pos,
                    tilemap_id: tilemap_id,
                    texture_index: ground_texture_index,
                    ..Default::default()
                })
                .id();
            tile_storage.set(&tile_pos, ground_entity);

            // 2. 如果当前地块是草地，则有一定概率生成装饰物
            if x == 0 || y == 0 || x == MAP_SIZE_X - 1 || y == MAP_SIZE_Y - 1 {
                if rng.random_bool(0.3) {
                    // 30% 概率
                    // 随机选择装饰物索引（用 ..= 包含最大值）
                    let idx = rng.random_range(TILE_GRASS_DEC_MIN..=TILE_GRASS_DEC_MAX);

                    let tile_dec_pos = TilePos { x: x, y: y };
                    let dec_entity = commands
                        .spawn(TileBundle {
                            position: tile_dec_pos,
                            tilemap_id: tilemap_dec_id,
                            texture_index: TileTextureIndex(idx),
                            ..Default::default()
                        })
                        .id();
                    tile_dec_storage.set(&tile_dec_pos, dec_entity);
                }
            }
        }
    }

    // 5. 等距网格参数（32x32 图块通常对应 64x32 视觉尺寸）
    let tile_size = TilemapTileSize { x: 32.0, y: 32.0 };
    let grid_size: TilemapGridSize = TilemapGridSize { x: 32.0, y: 16.0 };
    let map_type = TilemapType::Isometric(IsoCoordSystem::Diamond);

    // 6. 插入 Tilemap 组件（直接 spawn 核心组件，无需 Bundle）
    commands.entity(tilemap_entity).insert(TilemapBundle {
        grid_size,
        size: map_size,
        storage: tile_storage,
        texture: TilemapTexture::Single(texture_handle.clone()),
        tile_size,
        map_type,
        transform: Transform::from_xyz(0.0, 0.0, 0.0),
        anchor: TilemapAnchor::Center,
        render_settings: TilemapRenderSettings {
            y_sort: true,
            render_chunk_size: UVec2::new(2, 1),
        },
        ..Default::default()
    });

    commands.entity(tilemap_dec_entity).insert((
        TilemapBundle {
            grid_size,
            size: map_size,
            storage: tile_dec_storage,
            texture: TilemapTexture::Single(texture_handle.clone()),
            tile_size,
            map_type,
            transform: Transform::from_xyz(0.0, 8.0, 1.0),
            anchor: TilemapAnchor::Center,
            render_settings: TilemapRenderSettings {
                y_sort: true,
                render_chunk_size: UVec2::new(2, 1),
            },
            ..Default::default()
        },
        DecorationLayer,
    ));
}

use bevy::input::keyboard::KeyCode;

fn adjust_decoration_layer(
    keys: Res<ButtonInput<KeyCode>>,
    mut query: Query<(&mut Transform, &mut TilemapAnchor), With<DecorationLayer>>,
) {
    // 如果找不到装饰层就直接返回
    let Ok((mut transform, mut anchor)) = query.single_mut() else {
        return;
    };

    let mut changed = false;
    let step = 1.0; // 每次按键移动 1 像素

    // --- 调整 X 轴 ---
    if keys.just_pressed(KeyCode::ArrowLeft) {
        transform.translation.x -= step;
        changed = true;
    }
    if keys.just_pressed(KeyCode::ArrowRight) {
        transform.translation.x += step;
        changed = true;
    }

    // --- 调整 Y 轴 (控制上下) ---
    if keys.just_pressed(KeyCode::ArrowUp) {
        transform.translation.y += step;
        changed = true;
    }
    if keys.just_pressed(KeyCode::ArrowDown) {
        transform.translation.y -= step;
        changed = true;
    }

    // --- 调整 Z 轴 ---
    if keys.just_pressed(KeyCode::PageUp) {
        transform.translation.z += 0.1;
        changed = true;
    }
    if keys.just_pressed(KeyCode::PageDown) {
        transform.translation.z -= 0.1;
        changed = true;
    }

    // --- 切换 Anchor (按 T 键) ---
    if keys.just_pressed(KeyCode::KeyT) {
        *anchor = match *anchor {
            TilemapAnchor::Center => TilemapAnchor::BottomLeft,
            TilemapAnchor::BottomLeft => TilemapAnchor::BottomCenter,
            TilemapAnchor::BottomCenter => TilemapAnchor::Center,
            _ => TilemapAnchor::Center,
        };
        info!("切换 Anchor 为: {:?}", *anchor);
        changed = true;
    }

    // 如果有变化，在控制台打印当前数值
    if changed {
        info!(
            "装饰层当前偏移 -> x: {:.1}, y: {:.1}, z: {:.1} | Anchor: {:?}",
            transform.translation.x, transform.translation.y, transform.translation.z, *anchor
        );
    }
}

// 在 main 里注册：
// .add_systems(Update, adjust_decoration_layer)
