//! 调试叠加层：每格边框 + 坐标标签（Tiled 坐标），以及角色当前格的 HUD。
//!
//! 用途：核对「格子坐标 ↔ 世界坐标」是否对齐。
//! - `G`：开关格子边框 + 坐标标签（默认开）；
//! - 边框：用 `Gizmos` 画每个格子的等距菱形（line_2d，叠在精灵上层）；
//! - 标签：每个格子中心一个 `Text2d`，显示 **Tiled 坐标** `x,y`（和 Tiled 编辑器里一致）；
//!   bevy 的 `TilePos.y` 是翻转的（`y = 地图高度 - 1 - tiled_y`），HUD 里两种坐标都会显示。
//! - 左下角 HUD：角色当前格的 bevy 坐标 + Tiled 坐标。

use bevy::prelude::*;
use bevy_ecs_tiled::prelude::TilePos;

use crate::DemoSet;
use crate::character::{
    Character, CharacterSprite, ROW_NAMES, SHEET_CELL, SHEET_FRAME, SPRITE_ANCHOR,
};
use crate::map::{MainCamera, MapGeometry};

/// 叠加层状态（`G` 切换）。
#[derive(Resource)]
pub struct OverlayState {
    /// 格子边框 + 坐标标签（G）。
    pub visible: bool,
    /// 角色 sprite 的帧边框 + 脚底标记（H）。
    pub sprite_frame: bool,
    /// 坐标标签根实体（地图几何就绪后 spawn 一次）。
    labels: Option<Entity>,
}

impl Default for OverlayState {
    fn default() -> Self {
        Self {
            visible: true,
            sprite_frame: true,
            labels: None,
        }
    }
}

/// 标签根实体标记。
#[derive(Component)]
struct OverlayRoot;

/// 左下角「角色当前格」文本标记。
#[derive(Component)]
struct TileInfoText;

pub struct DebugOverlayPlugin;

impl Plugin for DebugOverlayPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<OverlayState>()
            .add_systems(Startup, spawn_tile_info_text)
            .add_systems(
                Update,
                (
                    toggle_overlay.in_set(DemoSet::Input),
                    (spawn_tile_labels, sync_overlay_visibility)
                        .chain()
                        .in_set(DemoSet::Sync),
                    draw_tile_borders.in_set(DemoSet::Sync),
                    draw_sprite_frame.in_set(DemoSet::Sync),
                    update_tile_info.in_set(DemoSet::Sync),
                ),
            );
    }
}

fn toggle_overlay(keys: Res<ButtonInput<KeyCode>>, mut overlay: ResMut<OverlayState>) {
    if keys.just_pressed(KeyCode::KeyG) {
        overlay.visible = !overlay.visible;
    }
    if keys.just_pressed(KeyCode::KeyH) {
        overlay.sprite_frame = !overlay.sprite_frame;
    }
}

/// 地图几何就绪后，给每个格子 spawn 一个坐标标签（只 spawn 一次）。
fn spawn_tile_labels(
    mut commands: Commands,
    geometry: Option<Res<MapGeometry>>,
    mut overlay: ResMut<OverlayState>,
) {
    let Some(geometry) = geometry else {
        return;
    };
    if overlay.labels.is_some() {
        return;
    }
    let (width, height) = geometry.bounds();
    let root = commands
        .spawn((
            Name::new("TileCoordOverlay"),
            OverlayRoot,
            Transform::default(),
            Visibility::default(),
        ))
        .id();
    commands.entity(root).with_children(|parent| {
        for y in 0..height {
            for x in 0..width {
                let tile = TilePos { x, y };
                let (tx, ty) = geometry.tiled_coords(tile);
                let world = geometry.tile_world(tile);
                parent.spawn((
                    Text2d::new(format!("{tx},{ty}")),
                    TextFont {
                        font_size: 10.0.into(),
                        ..default()
                    },
                    TextColor(Color::srgba(1.0, 1.0, 1.0, 0.85)),
                    Transform::from_xyz(world.x, world.y, 200.0),
                ));
            }
        }
    });
    overlay.labels = Some(root);
}

/// 跟随 `G` 开关显示/隐藏标签。
fn sync_overlay_visibility(
    overlay: Res<OverlayState>,
    mut roots: Query<&mut Visibility, With<OverlayRoot>>,
) {
    let want = if overlay.visible {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    for mut visibility in &mut roots {
        if *visibility != want {
            *visibility = want;
        }
    }
}

/// 每个格子的菱形边框（`G` 开关）。
fn draw_tile_borders(
    mut gizmos: Gizmos,
    geometry: Option<Res<MapGeometry>>,
    overlay: Res<OverlayState>,
) {
    let Some(geometry) = geometry else {
        return;
    };
    if !overlay.visible {
        return;
    }
    let (width, height) = geometry.bounds();
    let half = geometry.tile_diamond() * 0.5;
    let line = Color::srgba(1.0, 1.0, 1.0, 0.35);
    for y in 0..height {
        for x in 0..width {
            let center = geometry.tile_world(TilePos { x, y });
            let top = center + Vec2::new(0.0, half.y);
            let right = center + Vec2::new(half.x, 0.0);
            let bottom = center - Vec2::new(0.0, half.y);
            let left = center - Vec2::new(half.x, 0.0);
            gizmos.line_2d(top, right, line);
            gizmos.line_2d(right, bottom, line);
            gizmos.line_2d(bottom, left, line);
            gizmos.line_2d(left, top, line);
        }
    }
}

/// 轴向对齐矩形的 5 个点（首尾闭合，给 `linestrip_2d` 用）。
fn rect_points(center: Vec2, half: Vec2) -> [Vec2; 5] {
    [
        center + Vec2::new(-half.x, -half.y),
        center + Vec2::new(half.x, -half.y),
        center + Vec2::new(half.x, half.y),
        center + Vec2::new(-half.x, half.y),
        center + Vec2::new(-half.x, -half.y),
    ]
}

/// 画一个轴向对齐矩形。gizmo 线宽是按屏幕像素的，放大后偏细，
/// 这里用 3 个 1px 偏移叠一条“粗线”，方便肉眼对照。
fn draw_rect(gizmos: &mut Gizmos, center: Vec2, half: Vec2, color: Color) {
    let points = rect_points(center, half);
    for offset in [Vec2::ZERO, Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0)] {
        gizmos.linestrip_2d(points.map(|p| p + offset), color);
    }
}

/// 角色 sprite 的结构框（`H` 开关）：
/// - 黄：128×128 帧框；
/// - 白细线：4×4 个 32px 小格；
/// - 洋红：中间 4 格（中央 2×2，64×64）；
/// - 青：脚底两格（中间 4 格的下方两格，64×32）——它的中心就是结构锚点；
/// - 红：角色当前所在格子的等距菱形。
///
/// 红菱形正好内切于青色 footprint 框 = 结构锚点对齐了地图格。
fn draw_sprite_frame(
    mut gizmos: Gizmos,
    overlay: Res<OverlayState>,
    geometry: Option<Res<MapGeometry>>,
    characters: Query<&Character>,
    sprites: Query<&GlobalTransform, With<CharacterSprite>>,
) {
    if !overlay.sprite_frame {
        return;
    }
    let (Ok(character), Ok(sprite), Some(geometry)) =
        (characters.single(), sprites.single(), geometry.as_deref())
    else {
        return;
    };
    let center = sprite.translation().truncate();
    let scale = sprite.scale().x;
    let frame_half = SHEET_FRAME.as_vec2() * scale * 0.5;
    let cell = SHEET_CELL * scale;

    // 128×128 帧框（黄）
    draw_rect(
        &mut gizmos,
        center,
        frame_half,
        Color::srgba(1.0, 0.95, 0.2, 0.95),
    );

    // 4×4 个 32px 小格（灰细线）
    let grid_color = Color::srgba(1.0, 1.0, 1.0, 0.25);
    for i in 1..4 {
        let offset = cell * i as f32;
        let x = center.x - frame_half.x + offset;
        let y = center.y - frame_half.y + offset;
        gizmos.line_2d(
            Vec2::new(x, center.y - frame_half.y),
            Vec2::new(x, center.y + frame_half.y),
            grid_color,
        );
        gizmos.line_2d(
            Vec2::new(center.x - frame_half.x, y),
            Vec2::new(center.x + frame_half.x, y),
            grid_color,
        );
    }

    // 中间 4 格（中央 2×2，64×64，洋红）
    draw_rect(
        &mut gizmos,
        center,
        Vec2::splat(cell),
        Color::srgb(1.0, 0.2, 1.0),
    );

    // 脚底两格（中间 4 格的下方两格，64×32，绿）：中心 = 结构锚点
    let footprint_center = Vec2::new(center.x, center.y - cell * 0.5);
    let footprint_half = Vec2::new(cell, cell * 0.5);
    draw_rect(
        &mut gizmos,
        footprint_center,
        footprint_half,
        Color::srgb(0.2, 1.0, 1.0),
    );

    // 当前格：等距菱形 + 外接矩形（红）
    let tile_center = geometry.tile_world(character.tile);
    let diamond = geometry.tile_diamond() * 0.5;
    let red = Color::srgb(1.0, 0.25, 0.25);
    gizmos.linestrip_2d(
        [
            tile_center + Vec2::new(0.0, diamond.y),
            tile_center + Vec2::new(diamond.x, 0.0),
            tile_center + Vec2::new(0.0, -diamond.y),
            tile_center + Vec2::new(-diamond.x, 0.0),
            tile_center + Vec2::new(0.0, diamond.y),
        ],
        red,
    );
}

fn spawn_tile_info_text(mut commands: Commands) {
    commands.spawn((
        Text::new(""),
        TextFont {
            font_size: 16.0.into(),
            ..default()
        },
        TextColor(Color::WHITE),
        Node {
            position_type: PositionType::Absolute,
            bottom: px(10),
            left: px(12),
            ..default()
        },
        TileInfoText,
    ));
}

/// 左下角显示角色当前格：bevy `TilePos` + Tiled 坐标（两者 y 是翻转的）。
fn update_tile_info(
    geometry: Option<Res<MapGeometry>>,
    characters: Query<&Character>,
    cameras: Query<&Projection, With<MainCamera>>,
    mut texts: Query<&mut Text, With<TileInfoText>>,
) {
    let Some(geometry) = geometry else {
        return;
    };
    let Ok(character) = characters.single() else {
        return;
    };
    let Ok(mut text) = texts.single_mut() else {
        return;
    };
    let (tx, ty) = geometry.tiled_coords(character.tile);
    let zoom = match cameras.single() {
        Ok(Projection::Orthographic(orthographic)) => 1.0 / orthographic.scale,
        _ => 1.0,
    };
    text.0 = format!(
        "tile  bevy=({}, {})   tiled=({}, {})   facing={}   anchor=({:.0},{:.0})   zoom={:.1}x   [G] grid  [H] sprite  [- =] zoom",
        character.tile.x,
        character.tile.y,
        tx,
        ty,
        ROW_NAMES[character.facing % ROW_NAMES.len()],
        SPRITE_ANCHOR.x,
        SPRITE_ANCHOR.y,
        zoom
    );
}
