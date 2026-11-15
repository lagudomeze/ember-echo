//! 等距地图 + 8 方向角色行走/施法演示。
//!
//! 地图由 Tiled 规则集生成（见 `assets/tiled/` 与 `tools/tiled_pipeline.py`），
//! 角色用 smallscaleint 的 HD 8 方向角色包：`assets/characters/3wizard/` 下是
//! `Idle / Walk / CastSpell` 三张图集（每张 15 列 × 8 行，帧 128×128）。
//!
//! 操作：
//! - `WASD` / 方向键：8 方向移动（按方向切换整行动画）
//! - `空格` / `J`：施法攻击（播放一次 Cast，期间锁移动）
//! - `Tab`：自动演示开 / 关（默认开）
//!
//! 本文件只做表现层演示：不接战斗逻辑、不做地图碰撞、角色恒在地图上层。

use bevy::{prelude::*, window::WindowResolution};
use bevy_ecs_tiled::prelude::*;

const MAP_PATH: &str = "tiled/maps/demo.tmx";
const SHEET_FRAME: UVec2 = UVec2::new(128, 128);
const SHEET_COLS: u32 = 15;
const SHEET_ROWS: u32 = 8;
const SPRITE_SCALE: f32 = 0.75;
const WALK_SPEED: f32 = 80.0;
const CAST_SECONDS: f32 = 15.0 / 18.0;
/// 角色脚底允许活动的范围（保持在小岛附近，纯演示用）。
const MOVE_BOUNDS: Vec2 = Vec2::new(96.0, 56.0);

/// 图集行 = 屏幕方向，顺时针 0=E：`E / SE / S / SW / W / NW / N / NE`。
/// 这是把逐帧 PNG 与图集逐行做像素比对得到的，不要随意改。
///
/// 每个方向的脚底锚点（帧内像素坐标，由影子质心算出），顺序同上。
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

/// 自动演示的巡逻方向（8 方向单位向量，顺序随便，转圈走就行）。
const PATROL: [Vec2; 8] = [
    Vec2::new(1.0, 0.0),
    Vec2::new(1.0, 1.0),
    Vec2::new(0.0, 1.0),
    Vec2::new(-1.0, 1.0),
    Vec2::new(-1.0, 0.0),
    Vec2::new(-1.0, -1.0),
    Vec2::new(0.0, -1.0),
    Vec2::new(1.0, -1.0),
];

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

#[derive(Component)]
struct Player {
    pos: Vec2,
    anim: AnimKind,
    row: usize,
    frame: u32,
    frame_timer: Timer,
    cast_left: f32,
}

#[derive(Resource)]
struct DemoMode {
    auto: bool,
    retarget: Timer,
    attack: Timer,
    heading: Vec2,
    cursor: usize,
}

fn main() {
    App::new()
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Ember Echo · Tiled 等距地图 + 8 方向角色（WASD 移动 / 空格攻击 / Tab 自动演示）"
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
        .add_systems(Startup, setup)
        .add_systems(Update, (player_control, animate_player).chain())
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
    // 等距地图必须开 y-sort + 小 chunk，否则前后遮挡顺序错乱（地形会出现"条纹"）。
    commands.spawn((
        TiledMap(asset_server.load(MAP_PATH)),
        TilemapAnchor::Center,
        TilemapRenderSettings {
            // y_sort 以「块」为单位排序，所以块高度必须是 1 格；宽度随意（官方示例取 64，
            // 每行一块，20x20 地图只有 20 个块）。
            render_chunk_size: UVec2::new(64, 1),
            y_sort: true,
        },
    ));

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
    // 初始朝南（面向镜头）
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
            translation: anchor_translation(Vec2::ZERO, anchor),
            scale: Vec3::splat(SPRITE_SCALE),
            ..default()
        },
        Player {
            pos: Vec2::ZERO,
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
        retarget: Timer::from_seconds(1.6, TimerMode::Repeating),
        attack: Timer::from_seconds(3.4, TimerMode::Repeating),
        heading: Vec2::new(1.0, 0.0),
        cursor: 0,
    });

    commands.spawn((
        Text::new(
            "WASD / Arrows : move (8 dirs)\nSpace / J : cast attack\nTab : auto demo on / off",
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

/// 把「脚底世界坐标 + 帧内锚点」换算成精灵中心的世界坐标。
fn anchor_translation(feet: Vec2, anchor: Vec2) -> Vec3 {
    Vec3::new(
        feet.x - (anchor.x - SHEET_FRAME.x as f32 / 2.0) * SPRITE_SCALE,
        feet.y + (anchor.y - SHEET_FRAME.y as f32 / 2.0) * SPRITE_SCALE,
        100.0,
    )
}

/// 移动方向 -> 图集行号（0=E，顺时针每 45° 一行）。
fn row_from_heading(heading: Vec2) -> usize {
    // 屏幕 y 向下 = 图集里的“南”，Bevy 世界 y 向上，所以取 -y 再算角度。
    let angle = (-heading.y).atan2(heading.x).to_degrees().rem_euclid(360.0);
    ((angle / 45.0).round() as usize) % SHEET_ROWS as usize
}

fn player_control(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    assets: Res<CharacterAssets>,
    mut demo: ResMut<DemoMode>,
    mut query: Query<(&mut Player, &mut Transform, &mut Sprite)>,
) {
    let Ok((mut player, mut transform, mut sprite)) = query.single_mut() else {
        return;
    };
    let dt = time.delta_secs();

    // ---- 手动输入 ----
    let mut heading = Vec2::ZERO;
    if keys.pressed(KeyCode::KeyW) || keys.pressed(KeyCode::ArrowUp) {
        heading.y += 1.0;
    }
    if keys.pressed(KeyCode::KeyS) || keys.pressed(KeyCode::ArrowDown) {
        heading.y -= 1.0;
    }
    if keys.pressed(KeyCode::KeyA) || keys.pressed(KeyCode::ArrowLeft) {
        heading.x -= 1.0;
    }
    if keys.pressed(KeyCode::KeyD) || keys.pressed(KeyCode::ArrowRight) {
        heading.x += 1.0;
    }
    let manual_heading = heading.normalize_or_zero();
    if manual_heading != Vec2::ZERO {
        demo.auto = false;
        demo.heading = manual_heading;
    }
    if keys.just_pressed(KeyCode::Tab) {
        demo.auto = !demo.auto;
        demo.retarget.reset();
        demo.attack.reset();
    }
    let attack_pressed = keys.just_pressed(KeyCode::Space) || keys.just_pressed(KeyCode::KeyJ);

    // ---- 自动演示 ----
    let mut attack_request = attack_pressed;
    if demo.auto {
        demo.retarget.tick(time.delta());
        demo.attack.tick(time.delta());
        if demo.retarget.just_finished() {
            demo.cursor = (demo.cursor + 1) % PATROL.len();
            // 每走三步停一下，观感更像在巡逻
            demo.heading = if demo.cursor.is_multiple_of(3) {
                Vec2::ZERO
            } else {
                PATROL[demo.cursor].normalize()
            };
        }
        if demo.attack.just_finished() {
            attack_request = true;
        }
    }
    let move_heading = if demo.auto {
        demo.heading
    } else {
        manual_heading
    };

    // ---- 施法：按一次播完整段，期间锁移动 ----
    if attack_request && player.cast_left <= 0.0 && player.anim != AnimKind::Cast {
        player.cast_left = CAST_SECONDS;
        switch_anim(&mut player, &mut sprite, &assets, AnimKind::Cast);
    }
    if player.cast_left > 0.0 {
        player.cast_left -= dt;
    }

    // ---- 移动与朝向 ----
    if player.cast_left <= 0.0 && move_heading != Vec2::ZERO {
        player.pos = (player.pos + move_heading * WALK_SPEED * dt).clamp(-MOVE_BOUNDS, MOVE_BOUNDS);
        let row = row_from_heading(move_heading);
        if row != player.row {
            player.row = row;
        }
    }

    // ---- 选择动画 ----
    let want = if player.cast_left > 0.0 {
        AnimKind::Cast
    } else if move_heading != Vec2::ZERO {
        AnimKind::Walk
    } else {
        AnimKind::Idle
    };
    if want != player.anim {
        switch_anim(&mut player, &mut sprite, &assets, want);
    }

    // ---- 落地位置 ----
    transform.translation = anchor_translation(player.pos, ANCHORS[player.row]);
    if let Some(atlas) = &mut sprite.texture_atlas {
        atlas.index = player.row * SHEET_COLS as usize + player.frame as usize;
    }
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
