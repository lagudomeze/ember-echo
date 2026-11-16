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
use crate::character::{Character, CharacterSprite, SHEET_FRAME};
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

/// 角色 sprite 的 128×128 帧边框 + 脚底标记（H 开关）。
fn draw_sprite_frame(
    mut gizmos: Gizmos,
    overlay: Res<OverlayState>,
    characters: Query<&GlobalTransform, (With<Character>, Without<CharacterSprite>)>,
    sprites: Query<&GlobalTransform, With<CharacterSprite>>,
) {
    if !overlay.sprite_frame {
        return;
    }
    let (Ok(feet), Ok(sprite)) = (characters.single(), sprites.single()) else {
        return;
    };
    let feet = feet.translation().truncate();
    let center = sprite.translation().truncate();
    let scale = sprite.scale().x;
    let half = SHEET_FRAME.as_vec2() * scale * 0.5;
    let frame = Color::srgba(1.0, 0.95, 0.2, 0.9);
    let corners = [
        center + Vec2::new(-half.x, half.y),
        center + Vec2::new(half.x, half.y),
        center + Vec2::new(half.x, -half.y),
        center + Vec2::new(-half.x, -half.y),
        center + Vec2::new(-half.x, half.y),
    ];
    gizmos.linestrip_2d(corners, frame);

    // 脚底（= 格子菱形中心）画一个红色十字
    let cross = 6.0;
    let foot_color = Color::srgb(1.0, 0.2, 0.2);
    gizmos.line_2d(
        feet + Vec2::new(-cross, 0.0),
        feet + Vec2::new(cross, 0.0),
        foot_color,
    );
    gizmos.line_2d(
        feet + Vec2::new(0.0, -cross),
        feet + Vec2::new(0.0, cross),
        foot_color,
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
        "tile  bevy=({}, {})   tiled=({}, {})   zoom={:.1}x   [G] grid  [H] sprite frame  [- =] (Z / X) zoom",
        character.tile.x, character.tile.y, tx, ty, zoom
    );
}
