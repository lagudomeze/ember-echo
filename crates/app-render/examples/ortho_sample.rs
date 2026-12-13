//! 正交俯视投影样张（D34 §10.2 / YT-16 首阶段样板）。
//!
//! 一条命令产出 1280×720 样张：
//!
//! ```powershell
//! cargo run -p app-render --example ortho_sample -- --out docs/screenshots/ortho_sample.png
//! ```
//!
//! 只回答**一个**问题：64×64 正方形网格 + 立面墙 + 遮挡淡出，在 1280×720 下
//! 是什么观感；现有 HD 8 向角色与 PixelForge 单位放进去尺寸对不对。
//!
//! 这是**样张**，不是游戏：不装玩法插件、不读存档、不碰 `app-render` 的主渲染路径。
//! 地形与墙是程序化生成的占位像素（冷色石地城），用来验证投影/排序/遮挡三件事；
//! 正式素材（0x72 / Kenney，CC0）在子单里替换。
//!
//! 样张里刻意放了四组对照：
//! 1. 完整墙圈：顶面 + 朝南立面，验证立面高度与接缝；
//! 2. 房间中部一段半透明矮墙：验证"遮挡变暗"规则（角色脚部被墙盖住仍能看见）；
//! 3. HD 骑士（128 源帧 → 128 世界像素，运行时 64 美术帧的同一比例）与 PixelForge
//!    法师（native 1:1）同屏：验证密度差；
//! 4. 一格红色危险方格：验证正交网格下 AoE/危险格是轴对齐方块。

use std::path::PathBuf;

use bevy::asset::{AssetPlugin, RenderAssetUsages};
use bevy::image::ImagePlugin;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::sprite::Anchor;

use app_visuals::{
    HD_COLUMNS, HD_FRAME_WORLD, HD_ROWS, HD_SOURCE_FRAME, direction_row, hd_frame_index,
};
use spatial::TilePos;

/// 一格 = 64 世界像素（32 美术像素 × 2，见 D34 §5）。
const TILE: f32 = 64.0;
/// 房间内区格数（不含四周墙格）。
const ROOM_COLS: i32 = 12;
const ROOM_ROWS: i32 = 8;
/// 地面美术单元（32×32 → 64×64 世界像素）。
const FLOOR_ART: u32 = 32;
/// 墙面（朝南立面）美术高度：40 美术像素 → 80 世界像素。
const WALL_FACE_ART: u32 = 56;
/// 墙顶面美术高度：8 美术像素 → 16 世界像素。
const WALL_CAP_ART: u32 = 8;
/// 墙的整张美术高度 = 立面 + 顶面（48 美术像素 → 96 世界像素，约 1.5 格）。
const WALL_ART_H: u32 = WALL_FACE_ART + WALL_CAP_ART;
/// 遮挡淡出：被墙挡住脚部的单位应当能透出轮廓。
const OCCLUDED_WALL_ALPHA: f32 = 0.66;

/// 截图前的稳定帧数（等 HD 图集真正加载完，再留一点时间让 wgpu 出图）。
const WARMUP_FRAMES: u32 = 90;
/// 截图后的退出等待帧数。
const EXIT_FRAMES: u32 = 30;

fn main() {
    let out = parse_out_path();

    App::new()
        .add_plugins(
            DefaultPlugins
                .set(bevy::log::LogPlugin {
                    filter: "wgpu=error,naga=warn".to_string(),
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Ember Echo - 正交俯视投影样张".to_string(),
                        resolution: (1280, 720).into(),
                        ..default()
                    }),
                    ..default()
                })
                .set(AssetPlugin {
                    file_path: app_core::data_dir_string(),
                    ..default()
                })
                .set(ImagePlugin::default_nearest()),
        )
        .insert_resource(ClearColor(Color::srgb(0.055, 0.102, 0.094)))
        .add_systems(Startup, setup_sample)
        .add_systems(Update, drive_capture)
        .insert_resource(SampleRig {
            out,
            frames: 0,
            captured: false,
            exit_frames: EXIT_FRAMES,
        })
        .run();
}

/// 样张截图状态。
#[derive(Resource)]
struct SampleRig {
    out: PathBuf,
    frames: u32,
    captured: bool,
    exit_frames: u32,
}

/// 程序化样张纹理（全部 1 美术像素 = 2 世界像素，最近邻放大）。
#[derive(Resource)]
struct SampleArt {
    floors: [Handle<Image>; 3],
    wall: Handle<Image>,
    wall_dark: Handle<Image>,
    glow: Handle<Image>,
    flame: Handle<Image>,
    shadow: Handle<Image>,
    danger: Handle<Image>,
    barrel: Handle<Image>,
    /// HD 骑士待机 sheet（15×8、帧 128）。
    knight: Handle<Image>,
    knight_layout: Handle<TextureAtlasLayout>,
    /// PixelForge 法师静态立绘（native 1:1）。
    pyromancer: Handle<Image>,
}

/// 格坐标 → 正交世界坐标：`world = (x*64, -y*64)`，`+y` 朝南（屏幕向下）。
///
/// 与现有 `app_core::tile_to_world`（`((x-y)*32, -(x+y)*16)`）是两套投影；
/// 样张里单独实现，正式迁移时由子单收进 `app-core` 并删掉等距版本。
fn ortho_world(tile: TilePos) -> Vec2 {
    Vec2::new(tile.x as f32 * TILE, -(tile.y as f32) * TILE)
}

/// 画家排序：`+y`（越靠南/越靠前）z 越大。
fn depth_z(tile_y: i32) -> f32 {
    tile_y as f32 * 0.01
}

fn setup_sample(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
    mut layouts: ResMut<Assets<TextureAtlasLayout>>,
) {
    let art = SampleArt {
        floors: [
            images.add(floor_image(0)),
            images.add(floor_image(1)),
            images.add(floor_image(2)),
        ],
        wall: images.add(wall_image(0)),
        wall_dark: images.add(wall_image(1)),
        glow: images.add(glow_image()),
        flame: images.add(flame_image()),
        shadow: images.add(shadow_image()),
        danger: images.add(danger_image()),
        barrel: images.add(barrel_image()),
        knight: asset_server.load("characters/knight/Idle.png"),
        knight_layout: layouts.add(TextureAtlasLayout::from_grid(
            UVec2::new(HD_SOURCE_FRAME, HD_SOURCE_FRAME),
            HD_COLUMNS,
            HD_ROWS,
            None,
            None,
        )),
        pyromancer: asset_server.load("visuals/units/player_pyromancer.png"),
    };

    // 相机：正交、1 世界像素 = 1 屏幕像素；取景对准房间中心。
    // 纵向略微上移，给 2 格高的北墙留出完整立面（1280×720 下房间约 12×8 格）。
    let center = Vec2::new(
        (ROOM_COLS as f32 - 1.0) * 0.5 * TILE,
        -(ROOM_ROWS as f32 - 1.0) * 0.5 * TILE + 24.0,
    );
    commands.spawn((
        Camera2d,
        Projection::Orthographic(OrthographicProjection {
            scale: 1.0,
            ..OrthographicProjection::default_2d()
        }),
        Transform::from_xyz(center.x, center.y, 0.0),
        Name::new("ortho_sample_camera"),
    ));

    spawn_floor(&mut commands, &art);
    spawn_walls(&mut commands, &art);
    spawn_torches(&mut commands, &art);
    spawn_props(&mut commands, &art);
    spawn_units(&mut commands, &art);

    commands.insert_resource(art);
}

/// 室内 12×8 格地面：三种变体按格 hash 选，接缝只有 1 美术像素。
fn spawn_floor(commands: &mut Commands, art: &SampleArt) {
    for y in 0..ROOM_ROWS {
        for x in 0..ROOM_COLS {
            let variant = (hash(x, y, 3) % 3) as usize;
            let tile = TilePos::new(x, y);
            let world = ortho_world(tile);
            commands.spawn((
                Sprite {
                    image: art.floors[variant].clone(),
                    custom_size: Some(Vec2::splat(TILE)),
                    ..default()
                },
                Transform::from_xyz(world.x, world.y, -10.0 + y as f32 * 0.001),
                Name::new("ortho_floor"),
            ));
        }
    }
}

/// 房间四周墙格：`-1` / `ROOM_*` 各一圈，锚在格底边，立面朝南。
fn spawn_walls(commands: &mut Commands, art: &SampleArt) {
    let cells = (0..ROOM_COLS)
        .flat_map(|x| [TilePos::new(x, -1), TilePos::new(x, ROOM_ROWS)])
        .chain((0..ROOM_ROWS).flat_map(|y| [TilePos::new(-1, y), TilePos::new(ROOM_COLS, y)]))
        // 南墙留一个 2 格门洞：`6..=7`。
        .filter(|tile| !(tile.y == ROOM_ROWS && (6..=7).contains(&tile.x)));

    for tile in cells {
        let side = tile.x == -1 || tile.x == ROOM_COLS;
        let image = if side { &art.wall_dark } else { &art.wall };
        spawn_wall_sprite(commands, image, tile, 1.0);
    }

    // 房间中部一段矮墙（废墟隔断）：被它挡住的角色脚部应透出来。
    for x in 5..=7 {
        spawn_wall_sprite(commands, &art.wall, TilePos::new(x, 4), OCCLUDED_WALL_ALPHA);
    }
}

/// 单个墙格：sprite 底边对齐格底边，向上画 96 世界像素（48 美术像素）。
fn spawn_wall_sprite(commands: &mut Commands, image: &Handle<Image>, tile: TilePos, alpha: f32) {
    let world = ortho_world(tile);
    commands.spawn((
        Sprite {
            image: image.clone(),
            custom_size: Some(Vec2::new(TILE, WALL_ART_H as f32 * 2.0)),
            color: Color::srgba(1.0, 1.0, 1.0, alpha),
            ..default()
        },
        Anchor::BOTTOM_CENTER,
        Transform::from_xyz(world.x, world.y - TILE * 0.5, depth_z(tile.y) + 0.1),
        Name::new("ortho_wall"),
    ));
}

/// 北墙两盏壁灯：暖色火焰 + 光晕 + 地面光池（冷环境 + 暖余烬）。
fn spawn_torches(commands: &mut Commands, art: &SampleArt) {
    for x in [3, 8] {
        let wall = ortho_world(TilePos::new(x, -1));
        // 火焰贴在立面上半部。
        commands.spawn((
            Sprite {
                image: art.flame.clone(),
                custom_size: Some(Vec2::new(16.0, 24.0)),
                ..default()
            },
            Transform::from_xyz(wall.x, wall.y - 12.0, depth_z(-1) + 0.12),
            Name::new("ortho_torch_flame"),
        ));
        // 光晕（加性感的暖色，低 alpha 叠在墙上）。
        commands.spawn((
            Sprite {
                image: art.glow.clone(),
                custom_size: Some(Vec2::new(180.0, 180.0)),
                color: Color::srgba(1.0, 0.62, 0.28, 0.55),
                ..default()
            },
            Transform::from_xyz(wall.x, wall.y - 6.0, depth_z(-1) + 0.11),
            Name::new("ortho_torch_glow"),
        ));
        // 地面光池。
        commands.spawn((
            Sprite {
                image: art.glow.clone(),
                custom_size: Some(Vec2::new(260.0, 140.0)),
                color: Color::srgba(1.0, 0.55, 0.22, 0.22),
                ..default()
            },
            Transform::from_xyz(wall.x, wall.y - 72.0, -9.5 + 0.002),
            Name::new("ortho_torch_pool"),
        ));
    }
}

/// 道具与地面标记：两只木桶 + 一格红色危险格。
fn spawn_props(commands: &mut Commands, art: &SampleArt) {
    for tile in [TilePos::new(1, 1), TilePos::new(10, 2)] {
        let world = ortho_world(tile);
        commands.spawn((
            Sprite {
                image: art.shadow.clone(),
                custom_size: Some(Vec2::new(36.0, 14.0)),
                color: Color::srgba(0.0, 0.0, 0.0, 0.35),
                ..default()
            },
            Transform::from_xyz(world.x, world.y - 26.0, depth_z(tile.y) + 0.05),
            Name::new("ortho_prop_shadow"),
        ));
        commands.spawn((
            Sprite {
                image: art.barrel.clone(),
                custom_size: Some(Vec2::new(32.0, 40.0)),
                ..default()
            },
            Anchor::BOTTOM_CENTER,
            Transform::from_xyz(world.x, world.y - 20.0, depth_z(tile.y) + 0.1),
            Name::new("ortho_barrel"),
        ));
    }

    // 危险格：轴对齐红色方块（等距下会是菱形；正交下必须一眼看出是方格）。
    let danger = ortho_world(TilePos::new(4, 6));
    commands.spawn((
        Sprite {
            image: art.danger.clone(),
            custom_size: Some(Vec2::splat(TILE)),
            ..default()
        },
        Transform::from_xyz(danger.x, danger.y, -9.6 + 0.004),
        Name::new("ortho_danger_tile"),
    ));
}

/// 两个单位对照：
/// - HD 骑士（源 128 帧，画成 128 世界像素 = 2 格）——现有已购素材的运行比例；
/// - PixelForge 法师（41×66 native）——现有生成素材。
///
/// 骑士站在中部矮墙北侧，脚部被墙盖住一部分；矮墙是半透明的，用来展示遮挡规则。
fn spawn_units(commands: &mut Commands, art: &SampleArt) {
    spawn_shadow(commands, art, TilePos::new(6, 3), Vec2::new(56.0, 18.0));
    // HD 骑士朝南（行 2），帧 0。
    let knight_feet = ortho_world(TilePos::new(6, 3));
    commands.spawn((
        Sprite {
            image: art.knight.clone(),
            texture_atlas: Some(TextureAtlas {
                layout: art.knight_layout.clone(),
                index: hd_frame_index(direction_row(0, 1), 0),
            }),
            custom_size: Some(Vec2::splat(HD_FRAME_WORLD)),
            ..default()
        },
        // 与运行时 `HD_ANCHOR` 一致：脚底在帧高的 0.84375 处。
        Anchor(Vec2::new(0.0, -0.34375)),
        Transform::from_xyz(knight_feet.x, knight_feet.y, depth_z(3) + 0.1),
        Name::new("ortho_unit_hd_knight"),
    ));

    spawn_shadow(commands, art, TilePos::new(9, 5), Vec2::new(34.0, 12.0));
    let mage_feet = ortho_world(TilePos::new(9, 5));
    commands.spawn((
        Sprite {
            image: art.pyromancer.clone(),
            custom_size: Some(Vec2::new(41.0, 66.0)),
            ..default()
        },
        Anchor::BOTTOM_CENTER,
        Transform::from_xyz(mage_feet.x, mage_feet.y, depth_z(5) + 0.1),
        Name::new("ortho_unit_pyromancer"),
    ));
}

fn spawn_shadow(commands: &mut Commands, art: &SampleArt, tile: TilePos, size: Vec2) {
    let world = ortho_world(tile);
    commands.spawn((
        Sprite {
            image: art.shadow.clone(),
            custom_size: Some(size),
            color: Color::srgba(0.0, 0.0, 0.0, 0.4),
            ..default()
        },
        Transform::from_xyz(world.x, world.y - 2.0, depth_z(tile.y) + 0.05),
        Name::new("ortho_unit_shadow"),
    ));
}

/// 等图集就绪且稳定若干帧后截主窗口，再退出。
fn drive_capture(
    mut rig: ResMut<SampleRig>,
    art: Res<SampleArt>,
    images: Res<Assets<Image>>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    rig.frames += 1;
    if rig.frames < WARMUP_FRAMES {
        return;
    }
    let knight_ready = images.get(&art.knight).is_some();
    let mage_ready = images.get(&art.pyromancer).is_some();
    if !knight_ready || !mage_ready {
        // 素材还没到就继续等，不截一张缺图的样张。
        return;
    }
    if !rig.captured {
        if let Some(parent) = rig.out.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            warn!("样张目录创建失败: {error}");
            let _ = exit.write(AppExit::Success);
            return;
        }
        info!("正交样张已就绪，截取到 {}", rig.out.display());
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(rig.out.clone()));
        rig.captured = true;
        return;
    }
    if rig.exit_frames > 0 {
        rig.exit_frames -= 1;
        return;
    }
    let _ = exit.write(AppExit::Success);
}

/// `--out <path>`：样张落盘位置（相对仓库根）。
fn parse_out_path() -> PathBuf {
    let args: Vec<String> = std::env::args().collect();
    let mut iter = args.iter().skip(1);
    while let Some(arg) = iter.next() {
        if arg == "--out"
            && let Some(value) = iter.next()
        {
            return PathBuf::from(value);
        }
    }
    PathBuf::from("docs/screenshots/ortho_sample.png")
}

// ---------------------------------------------------------------------------
// 程序化像素纹理（占位素材；正式素材由子单替换为 0x72 / Kenney CC0）
// ---------------------------------------------------------------------------

/// 简单的 RGBA8 画布，坐标原点在左上。
struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Canvas {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; (width * height * 4) as usize],
        }
    }

    fn set(&mut self, x: i32, y: i32, rgba: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let index = ((y as u32 * self.width + x as u32) * 4) as usize;
        self.pixels[index..index + 4].copy_from_slice(&rgba);
    }

    fn into_image(self) -> Image {
        Image::new(
            Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            self.pixels,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        )
    }
}

/// 确定性 hash（不引入 RNG 依赖；同一变体每次出图一致）。
fn hash(x: i32, y: i32, salt: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B9)
        ^ (y as u32).wrapping_mul(0x85EB_CA6B)
        ^ salt.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h
}

fn shade(base: [u8; 3], delta: i32) -> [u8; 4] {
    let channel = |value: u8| (value as i32 + delta).clamp(0, 255) as u8;
    [channel(base[0]), channel(base[1]), channel(base[2]), 255]
}

/// 地城石地：冷灰蓝底、1 美术像素砖缝、少量碎石亮点。
fn floor_image(variant: u32) -> Image {
    let mut canvas = Canvas::new(FLOOR_ART, FLOOR_ART);
    let base = match variant {
        0 => [0x3B, 0x42, 0x48],
        1 => [0x37, 0x3E, 0x45],
        _ => [0x40, 0x47, 0x4D],
    };
    for y in 0..FLOOR_ART as i32 {
        for x in 0..FLOOR_ART as i32 {
            let noise = (hash(x, y, 17 + variant) % 9) as i32 - 4;
            let mut rgba = shade(base, noise);
            // 砖缝：每格左边/上边 1 美术像素（= 2 世界像素），形成 32 格砖缝。
            if x == 0 || y == 0 {
                rgba = shade(base, -16);
            }
            // 碎石：稀疏亮点，避免大面积纯色。
            if hash(x, y, 91).is_multiple_of(53) {
                rgba = shade(base, 14);
            }
            canvas.set(x, y, rgba);
        }
    }
    canvas.into_image()
}

/// 墙：上部 8 美术像素是顶面（亮），下部 40 美术像素是朝南立面（砖缝 + 底部接触阴影）。
///
/// `tone = 1` 是侧墙的暗色版（侧面受光少）。
fn wall_image(tone: u32) -> Image {
    let mut canvas = Canvas::new(FLOOR_ART, WALL_ART_H);
    let cap_base: [u8; 3] = if tone == 1 {
        [0x5A, 0x63, 0x6A]
    } else {
        [0x6A, 0x73, 0x7A]
    };
    let face_base: [u8; 3] = if tone == 1 {
        [0x3E, 0x45, 0x4B]
    } else {
        [0x4A, 0x52, 0x58]
    };

    for y in 0..WALL_CAP_ART as i32 {
        for x in 0..FLOOR_ART as i32 {
            let noise = (hash(x, y, 31) % 7) as i32 - 3;
            let mut rgba = shade(cap_base, noise);
            if y == WALL_CAP_ART as i32 - 1 {
                rgba = shade(cap_base, -18);
            }
            canvas.set(x, y, rgba);
        }
    }

    const BRICK_H: i32 = 8;
    for y in WALL_CAP_ART as i32..WALL_ART_H as i32 {
        let row = (y - WALL_CAP_ART as i32) / BRICK_H;
        for x in 0..FLOOR_ART as i32 {
            let offset = if row % 2 == 0 { 0 } else { 8 };
            let brick_x = (x + offset).rem_euclid(16);
            let mortar = (y - WALL_CAP_ART as i32) % BRICK_H == 0 || brick_x == 0;
            let noise = (hash(x, y, 47 + tone) % 9) as i32 - 4;
            let mut rgba = shade(face_base, noise);
            if mortar {
                rgba = shade(face_base, -22);
            }
            // 立面底部 3 美术像素压暗，做接地阴影（贴地感）。
            if y >= WALL_ART_H as i32 - 3 {
                rgba = shade(face_base, -30);
            }
            canvas.set(x, y, rgba);
        }
    }
    canvas.into_image()
}

/// 暖色光晕：径向 alpha 渐变（32×32 美术，最近邻放大后是块状像素光）。
fn glow_image() -> Image {
    let size = 32u32;
    let mut canvas = Canvas::new(size, size);
    let center = size as f32 * 0.5;
    for y in 0..size as i32 {
        for x in 0..size as i32 {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let distance = (dx * dx + dy * dy).sqrt() / center;
            let falloff = (1.0 - distance).clamp(0.0, 1.0);
            let alpha = (falloff * falloff * 210.0) as u8;
            canvas.set(x, y, [255, 196, 120, alpha]);
        }
    }
    canvas.into_image()
}

/// 火焰：8×12 美术像素的橙黄渐变。
fn flame_image() -> Image {
    let mut canvas = Canvas::new(8, 12);
    for y in 0..12i32 {
        for x in 0..8i32 {
            let dx = (x as f32 - 3.5) / 3.5;
            let dy = (y as f32 - 6.0) / 6.0;
            if dx * dx + dy * dy > 1.0 {
                continue;
            }
            let core = (1.0 - dy.abs()).clamp(0.0, 1.0);
            let rgba = if core > 0.55 {
                [255, 244, 196, 255]
            } else if core > 0.25 {
                [255, 170, 64, 255]
            } else {
                [214, 84, 36, 255]
            };
            canvas.set(x, y, rgba);
        }
    }
    canvas.into_image()
}

/// 椭圆贴地阴影（32×12 美术）。
fn shadow_image() -> Image {
    let mut canvas = Canvas::new(32, 12);
    for y in 0..12i32 {
        for x in 0..32i32 {
            let dx = (x as f32 - 15.5) / 15.5;
            let dy = (y as f32 - 5.5) / 5.5;
            let d = dx * dx + dy * dy;
            if d > 1.0 {
                continue;
            }
            let alpha = ((1.0 - d) * 150.0) as u8;
            canvas.set(x, y, [0, 0, 0, alpha]);
        }
    }
    canvas.into_image()
}

/// 危险格：2 美术像素红边 + 低 alpha 红底，轴对齐正方形。
fn danger_image() -> Image {
    let mut canvas = Canvas::new(FLOOR_ART, FLOOR_ART);
    for y in 0..FLOOR_ART as i32 {
        for x in 0..FLOOR_ART as i32 {
            let edge = x < 2 || y < 2 || x >= FLOOR_ART as i32 - 2 || y >= FLOOR_ART as i32 - 2;
            let rgba = if edge {
                [232, 72, 64, 235]
            } else {
                [190, 48, 40, 46]
            };
            canvas.set(x, y, rgba);
        }
    }
    canvas.into_image()
}

/// 木桶：16×20 美术（32×40 世界）。
fn barrel_image() -> Image {
    let mut canvas = Canvas::new(16, 20);
    for y in 0..20i32 {
        for x in 0..16i32 {
            let inset = if (4..12).contains(&y) { 1 } else { 2 };
            if x < inset || x >= 16 - inset {
                continue;
            }
            let plank = if x % 5 == 0 { -18 } else { 0 };
            let noise = (hash(x, y, 71) % 5) as i32 - 2;
            let mut rgba = shade([0x6B, 0x4C, 0x33], plank + noise);
            if y == 4 || y == 11 || y == 18 {
                rgba = [0x3E, 0x3A, 0x36, 255];
            }
            canvas.set(x, y, rgba);
        }
    }
    canvas.into_image()
}
