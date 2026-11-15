//! 等距地图 + 8 方向角色「按格移动」演示。
//!
//! 地图由 Tiled 规则集生成（见 `assets/tiled/` 与 `tools/tiled_pipeline.py`），
//! 角色用 smallscaleint 的 HD 8 方向角色包（`assets/characters/3wizard/`，
//! 每张图集 15 列 × 8 行、帧 128×128）。
//!
//! 操作：
//! - `WASD` / 方向键：**按一下走一格**（8 方向，按格吸附；按住不放不会连续走）
//! - `空格` / `J`：施法攻击（播放一次 CastSpell，期间不能走）
//! - `Tab`：自动演示开 / 关（默认开）
//!
//! 脚底是怎么对齐的：角色图集是「带阴影」版本，每个方向的影子在图块内的位置不同
//! （影子质心约在帧内 x=60..73、y=82..89，而帧中心是 64,64）。`ANCHORS` 表存的就是
//! 每个方向的影子质心，`anchor_translation` 把「脚底世界坐标」换算成「精灵中心世界坐标」，
//! 于是角色站在格子中心（菱形中心）时，影子正好落在格子上。
//!
//! 本文件只做表现层演示：不接战斗逻辑、不做地图碰撞、角色恒在地图上层。

use bevy::{prelude::*, window::WindowResolution};
use bevy_ecs_tiled::prelude::*;

const MAP_PATH: &str = "tiled/maps/demo.tmx";
const SHEET_FRAME: UVec2 = UVec2::new(128, 128);
const SHEET_COLS: u32 = 15;
const SHEET_ROWS: u32 = 8;
/// 默认按 1:1 原生像素显示：角色帧 128px、本体约 64px（≈2 个 32px 图格高），
/// 这样 1 美术像素 = 1 世界像素，和地图像素大小一致。`[` / `]` 可实时调。
const DEFAULT_SPRITE_SCALE: f32 = 1.0;
const SPRITE_SCALE_STEP: f32 = 0.25;
/// 走一格的时间（秒）
const STEP_SECONDS: f32 = 0.22;
const CAST_SECONDS: f32 = 15.0 / 18.0;

/// 图集行 = 屏幕方向，顺时针 0=E：`E / SE / S / SW / W / NW / N / NE`。
/// 这是把逐帧 PNG 与图集逐行做像素比对得到的，不要随意改。
///
/// 每个方向的脚底锚点（帧内像素坐标，= 影子质心；帧中心是 (64,64)）。顺序同上。
const ANCHORS: [Vec2; 8] = [
    Vec2::new(68.0, 88.0),
    Vec2::new(64.0, 89.0),
    Vec2::new(61.0, 88.0),
    Vec2::new(60.0, 88.0),
    Vec2::new(62.0, 84.0),
    Vec2::new(67.0, 82.0),
    Vec2::new(73.0, 88.0),
    Vec2::new(72.0, 87.0),
];

/// 8 个屏幕方向对应的 **bevy 网格坐标**增量（顺序同 `ANCHORS`）。
/// 推导：bevy 里 TilePos(a,b) 的世界坐标 = (16(a+b), 8(b-a))，屏幕 y 向下取反，
/// 所以「屏幕向东」= a+1、b-1，等等。
const STEPS: [(i32, i32); 8] = [
    (1, 1),   // E
    (1, 0),   // SE
    (1, -1),  // S
    (0, -1),  // SW
    (-1, -1), // W
    (-1, 0),  // NW
    (-1, 1),  // N
    (0, 1),   // NE
];

/// 自动演示的巡逻方向（行号），绕着走一圈。
const PATROL: [usize; 8] = [1, 2, 3, 4, 5, 6, 7, 0];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AnimKind {
    Idle,
    Walk,
    Cast,
}

impl AnimKind {
    fn fps(self) -> f32 {
        match self {
            Self::Idle => 10.0,
            Self::Walk => 15.0,
            Self::Cast => 18.0,
        }
    }

    fn loops(self) -> bool {
        !matches!(self, Self::Cast)
    }
}

#[derive(Resource)]
struct CharacterAssets {
    idle: Handle<Image>,
    walk: Handle<Image>,
    cast: Handle<Image>,
    layout: Handle<TextureAtlasLayout>,
}

impl CharacterAssets {
    fn image(&self, kind: AnimKind) -> Handle<Image> {
        match kind {
            AnimKind::Idle => self.idle.clone(),
            AnimKind::Walk => self.walk.clone(),
            AnimKind::Cast => self.cast.clone(),
        }
    }
}

/// 地图加载完成后缓存下来的几何信息，用于把 TilePos 换算成世界坐标。
#[derive(Resource)]
struct MapGeometry {
    map_size: TilemapSize,
    grid: TilemapGridSize,
    tile_size: TilemapTileSize,
    map_type: TilemapType,
}

impl MapGeometry {
    fn tile_world(&self, tile: TilePos) -> Vec2 {
        tile.center_in_world(
            &self.map_size,
            &self.grid,
            &self.tile_size,
            &self.map_type,
            &TilemapAnchor::Center,
        )
    }

    fn clamp_tile(&self, tile: TilePos) -> TilePos {
        TilePos {
            x: tile.x.min(self.map_size.x.saturating_sub(1)),
            y: tile.y.min(self.map_size.y.saturating_sub(1)),
        }
    }
}

#[derive(Resource)]
struct MapHandle(Handle<TiledMapAsset>);

struct Step {
    from: Vec2,
    to: Vec2,
    target: TilePos,
    elapsed: f32,
}

#[derive(Component)]
struct Player {
    tile: TilePos,
    /// 脚底世界坐标（移动中会插值，最终等于格子中心）
    pos: Vec2,
    /// 地图几何就绪后，把 pos 初始化到起始格
    started: bool,
    /// 精灵缩放（`[` / `]` 调整；1.0 = 原生像素，角色约 2 格高）
    scale: f32,
    step: Option<Step>,
    anim: AnimKind,
    row: usize,
    frame: u32,
    frame_timer: Timer,
    cast_left: f32,
}

#[derive(Resource)]
struct DemoMode {
    auto: bool,
    step: Timer,
    attack: Timer,
    cursor: usize,
}

fn main() {
    App::new()
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Ember Echo · 等距地图 + 8 方向角色（WASD 走一格 / 空格攻击 / Tab 自动演示）"
                            .into(),
                        resolution: WindowResolution::new(1280, 720),
                        ..default()
                    }),
                    ..default()
                })
                // 像素画必须最近邻采样
                .set(ImagePlugin::default_nearest()),
        )
        .add_plugins(TiledPlugin::default())
        .add_systems(
            Startup,
            setup,
        )
        .add_systems(Update, (cache_map_geometry, player_control, animate_player).chain())
        .run();
}

fn setup(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut atlas_layouts: ResMut<Assets<TextureAtlasLayout>>,
) {
    // 相机：等距 32x16 格子偏小，放大 2 倍看
    commands.spawn((
        Camera2d,
        Projection::Orthographic(OrthographicProjection {
            scale: 0.5,
            ..OrthographicProjection::default_2d()
        }),
    ));

    // 地图：Tiled 规则集生成的成品
    // 等距地图必须：y_sort + chunk 高度为 1 格（y_sort 以块为单位排序，高度>1 会错序）
    let map_handle: Handle<TiledMapAsset> = asset_server.load(MAP_PATH);
    commands.spawn((
        TiledMap(map_handle.clone()),
        TilemapAnchor::Center,
        TilemapRenderSettings {
            // y 必须为 1（块内不排序）；宽度只影响 chunk 数量，官方示例取 64
            render_chunk_size: UVec2::new(64, 1),
            y_sort: true,
        },
    ));
    commands.insert_resource(MapHandle(map_handle));

    // 角色：一张布局给三套图集共用（都是 15x8、128x128）
    let layout = atlas_layouts.add(TextureAtlasLayout::from_grid(
        SHEET_FRAME,
        SHEET_COLS,
        SHEET_ROWS,
        None,
        None,
    ));
    let assets = CharacterAssets {
        idle: asset_server.load("characters/3wizard/Idle.png"),
        walk: asset_server.load("characters/3wizard/Walk.png"),
        cast: asset_server.load("characters/3wizard/CastSpell.png"),
        layout,
    };
    // 初始朝南（面向镜头），站在地图中间附近的一格
    let row = 2;
    let anchor = ANCHORS[row];
    commands.spawn((
        Sprite::from_atlas_image(
            assets.image(AnimKind::Idle),
            TextureAtlas {
                layout: assets.layout.clone(),
                index: row * SHEET_COLS as usize,
            },
        ),
        Transform {
            translation: anchor_translation(Vec2::ZERO, anchor, DEFAULT_SPRITE_SCALE),
            scale: Vec3::splat(DEFAULT_SPRITE_SCALE),
            ..default()
        },
        Player {
            tile: TilePos { x: 10, y: 10 },
            pos: Vec2::ZERO,
            started: false,
            scale: DEFAULT_SPRITE_SCALE,
            step: None,
            anim: AnimKind::Idle,
            row,
            frame: 0,
            frame_timer: Timer::from_seconds(1.0 / AnimKind::Idle.fps(), TimerMode::Repeating),
            cast_left: 0.0,
        },
    ));
    commands.insert_resource(assets);

    commands.insert_resource(DemoMode {
        auto: true,
        step: Timer::from_seconds(0.8, TimerMode::Repeating),
        attack: Timer::from_seconds(3.2, TimerMode::Repeating),
        cursor: 0,
    });

    commands.spawn((
        Text::new(
            "WASD / Arrows : step one tile (8 dirs)\nSpace / J : cast attack\nTab : auto demo on / off\n[ / ] : sprite scale (default 1.0 = native pixels)",
        ),
        TextFont {
            font_size: 20.0.into(),
            ..default()
        },
        TextColor(Color::WHITE),
        Node {
            position_type: PositionType::Absolute,
            top: px(10),
            left: px(12),
            ..default()
        },
    ));
}

/// 把「脚底世界坐标 + 帧内脚底锚点」换算成精灵中心的世界坐标。
///
/// 帧是 128×128（= 4×4 个 32px 图格），帧中心 (64,64) 不是脚底；脚底在
/// `anchor`（各方向的影子质心，y≈82..89）。缩放 `scale` 后：
/// `sprite_pos = feet + (anchor - 64) * scale`（注意美术 y 向下、世界 y 向上）。
fn anchor_translation(feet: Vec2, anchor: Vec2, scale: f32) -> Vec3 {
    Vec3::new(
        feet.x - (anchor.x - SHEET_FRAME.x as f32 / 2.0) * scale,
        feet.y + (anchor.y - SHEET_FRAME.y as f32 / 2.0) * scale,
        100.0,
    )
}

/// 移动方向（世界向量）-> 图集行号（0=E，顺时针每 45° 一行）。
fn row_from_heading(heading: Vec2) -> usize {
    // 屏幕 y 向下 = 图集里的“南”，Bevy 世界 y 向上，所以取 -y 再算角度。
    let angle = (-heading.y).atan2(heading.x).to_degrees().rem_euclid(360.0);
    ((angle / 45.0).round() as usize) % SHEET_ROWS as usize
}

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

fn player_control(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    assets: Res<CharacterAssets>,
    geometry: Option<Res<MapGeometry>>,
    mut demo: ResMut<DemoMode>,
    mut query: Query<(&mut Player, &mut Transform, &mut Sprite)>,
) {
    let Ok((mut player, mut transform, mut sprite)) = query.single_mut() else {
        return;
    };
    let Some(geometry) = geometry else {
        return;
    };
    let dt = time.delta_secs();

    // 地图资源就绪后，把角色放到起始格中心
    if !player.started {
        player.pos = geometry.tile_world(player.tile);
        player.started = true;
    }

    // ---- 施法计时 ----
    if player.cast_left > 0.0 {
        player.cast_left -= dt;
    }

    // ---- 手动输入：按一下走一格（just_pressed，按住不连续走）----
    let mut dir = Vec2::ZERO;
    if keys.any_pressed([KeyCode::KeyA, KeyCode::ArrowUp]) {
        dir.y += 1.0;
    }
    if keys.any_pressed([KeyCode::KeyD, KeyCode::ArrowDown]) {
        dir.y -= 1.0;
    }
    if keys.any_pressed([KeyCode::KeyW, KeyCode::ArrowLeft]) {
        dir.x -= 1.0;
    }
    if keys.any_pressed([KeyCode::KeyS, KeyCode::ArrowRight]) {
        dir.x += 1.0;
    }
    let moving_key = keys.any_just_pressed([
        KeyCode::KeyW,
        KeyCode::KeyA,
        KeyCode::KeyS,
        KeyCode::KeyD,
        KeyCode::ArrowUp,
        KeyCode::ArrowDown,
        KeyCode::ArrowLeft,
        KeyCode::ArrowRight,
    ]);
    let mut manual_row = None;
    if moving_key && dir != Vec2::ZERO {
        demo.auto = false;
        manual_row = Some(row_from_heading(dir.normalize_or_zero()));
    }
    if keys.just_pressed(KeyCode::BracketLeft) {
        player.scale = (player.scale - SPRITE_SCALE_STEP).max(SPRITE_SCALE_STEP);
        info!("sprite scale = {:.2}", player.scale);
    }
    if keys.just_pressed(KeyCode::BracketRight) {
        player.scale = (player.scale + SPRITE_SCALE_STEP).min(2.0);
        info!("sprite scale = {:.2}", player.scale);
    }
    if keys.just_pressed(KeyCode::Tab) {
        demo.auto = !demo.auto;
        demo.step.reset();
        demo.attack.reset();
    }
    let mut attack_request = keys.just_pressed(KeyCode::Space) || keys.just_pressed(KeyCode::KeyJ);

    // ---- 自动演示 ----
    let mut auto_row = None;
    if demo.auto {
        demo.step.tick(time.delta());
        demo.attack.tick(time.delta());
        if demo.step.just_finished() {
            demo.cursor = (demo.cursor + 1) % PATROL.len();
            // 每走三步停一下，像在巡逻
            if !demo.cursor.is_multiple_of(3) {
                auto_row = Some(PATROL[demo.cursor]);
            }
        }
        if demo.attack.just_finished() {
            attack_request = true;
        }
    }

    // ---- 施法：播完之前不能移动 ----
    if attack_request && player.cast_left <= 0.0 && player.step.is_none() {
        player.cast_left = CAST_SECONDS;
        switch_anim(&mut player, &mut sprite, &assets, AnimKind::Cast);
    }

    // ---- 起步：一次一格 ----
    if let Some(row) = manual_row.or(auto_row)
        && player.cast_left <= 0.0
        && player.step.is_none()
    {
        start_step(&mut player, &geometry, row);
    }

    // ---- 推进这一步的插值 ----
    if let Some(mut step) = player.step.take() {
        step.elapsed += dt;
        let t = (step.elapsed / STEP_SECONDS).clamp(0.0, 1.0);
        player.pos = step.from.lerp(step.to, t);
        if t >= 1.0 {
            player.tile = step.target;
            player.pos = step.to;
        } else {
            player.step = Some(step);
        }
    }

    // ---- 选择动画 ----
    let want = if player.cast_left > 0.0 {
        AnimKind::Cast
    } else if player.step.is_some() {
        AnimKind::Walk
    } else {
        AnimKind::Idle
    };
    if want != player.anim {
        switch_anim(&mut player, &mut sprite, &assets, want);
    }

    // ---- 落地位置 ----
    transform.translation = anchor_translation(player.pos, ANCHORS[player.row], player.scale);
    transform.scale = Vec3::splat(player.scale);
    if let Some(atlas) = &mut sprite.texture_atlas {
        atlas.index = player.row * SHEET_COLS as usize + player.frame as usize;
    }
}

/// 朝 `row` 方向走一格（目标格被地图边界裁掉时就不动）。
fn start_step(player: &mut Player, geometry: &MapGeometry, row: usize) {
    let (da, db) = STEPS[row];
    let target = geometry.clamp_tile(TilePos {
        x: (player.tile.x as i32 + da).max(0) as u32,
        y: (player.tile.y as i32 + db).max(0) as u32,
    });
    if target == player.tile {
        return;
    }
    player.row = row;
    player.step = Some(Step {
        from: player.pos,
        to: geometry.tile_world(target),
        target,
        elapsed: 0.0,
    });
}

fn switch_anim(player: &mut Player, sprite: &mut Sprite, assets: &CharacterAssets, kind: AnimKind) {
    player.anim = kind;
    player.frame = 0;
    player.frame_timer = Timer::from_seconds(1.0 / kind.fps(), TimerMode::Repeating);
    sprite.image = assets.image(kind);
    if let Some(atlas) = &mut sprite.texture_atlas {
        atlas.layout = assets.layout.clone();
        atlas.index = player.row * SHEET_COLS as usize;
    }
}

fn animate_player(time: Res<Time>, mut query: Query<(&mut Player, &mut Sprite)>) {
    let Ok((mut player, mut sprite)) = query.single_mut() else {
        return;
    };
    player.frame_timer.tick(time.delta());
    if player.frame_timer.just_finished() {
        player.frame = if player.anim.loops() {
            (player.frame + 1) % SHEET_COLS
        } else {
            (player.frame + 1).min(SHEET_COLS - 1)
        };
    }
    if let Some(atlas) = &mut sprite.texture_atlas {
        atlas.index = player.row * SHEET_COLS as usize + player.frame as usize;
    }
}
