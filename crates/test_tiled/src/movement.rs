//! 按格移动：意图消息 → 位移 tween → 动画完成后落格。
//!
//! 一次移动由三步组成（都在 `Update` 里，靠 `DemoSet` 排序）：
//! 1. `controller` 写出 [`MoveRequest`]；
//! 2. [`begin_step`] 校验后给角色根节点挂 `TweenAnim`（`TransformPositionLens`）
//!    和 [`MoveState`]；
//! 3. 位移 tween 播完后，[`finish_step`] 消费 `AnimCompletedEvent`，把格子坐标落到目标格。

use std::time::Duration;

use bevy::prelude::*;
use bevy_ecs_tiled::prelude::TilePos;
use bevy_tweening::{
    AnimCompletedEvent, AnimTargetKind, Tween, TweenAnim, lens::TransformPositionLens,
};

use crate::DemoSet;
use crate::character::{CHARACTER_Z, Casting, Character};
use crate::map::MapGeometry;

/// 走一格的时间（秒）。
pub const STEP_SECONDS: f32 = 0.22;

/// 8 个屏幕方向对应的 **bevy 网格坐标**增量（顺序同图集行 E/SE/S/SW/W/NW/N/NE）。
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

/// 请求向某个屏幕方向走一格（行号 0..8，按图集行序）。
#[derive(Message, Clone, Copy)]
pub struct MoveRequest {
    pub row: usize,
}

/// 正在走的一格；存在期间不能再接移动/施法，动画状态为 Walk。
#[derive(Component)]
pub struct MoveState {
    pub target: TilePos,
}

pub struct MovementPlugin;

impl Plugin for MovementPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<MoveRequest>().add_systems(
            Update,
            (
                begin_step.in_set(DemoSet::Intent),
                finish_step.in_set(DemoSet::Completion),
            ),
        );
    }
}

/// 可以开始走一格的角色的查询（不在移动中、不在施法中）。
type ReadyToStep<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static mut Character, &'static Transform),
    (Without<MoveState>, Without<Casting>),
>;

/// 把移动意图变成一次位移动画（一格，`STEP_SECONDS` 秒，线性）。
fn begin_step(
    mut commands: Commands,
    geometry: Option<Res<MapGeometry>>,
    mut requests: MessageReader<MoveRequest>,
    mut characters: ReadyToStep,
) {
    let Some(geometry) = geometry else {
        return;
    };
    // 一帧只处理最后一次移动请求（连按不会排队，避免越走越多）
    let Some(request) = requests.read().last().copied() else {
        return;
    };
    let Ok((entity, mut character, transform)) = characters.single_mut() else {
        return;
    };

    let row = request.row % STEPS.len();
    let (da, db) = STEPS[row];
    let target = geometry.clamp_tile(TilePos {
        x: (character.tile.x as i32 + da).max(0) as u32,
        y: (character.tile.y as i32 + db).max(0) as u32,
    });
    if target == character.tile {
        return;
    }

    character.facing = row;
    let from = transform.translation;
    let to = geometry.tile_world(target).extend(CHARACTER_Z);
    let tween = Tween::new(
        EaseFunction::Linear,
        Duration::from_secs_f32(STEP_SECONDS),
        TransformPositionLens {
            start: from,
            end: to,
        },
    );
    commands
        .entity(entity)
        .insert((TweenAnim::new(tween), MoveState { target }));
}

/// 位移 tween 播放完成：把逻辑格子落到目标格（World 位置已由 tween 写入）。
fn finish_step(
    mut commands: Commands,
    mut completed: MessageReader<AnimCompletedEvent>,
    mut characters: Query<(&mut Character, &MoveState)>,
) {
    for event in completed.read() {
        let AnimTargetKind::Component { entity } = event.target else {
            continue;
        };
        let Ok((mut character, moving)) = characters.get_mut(entity) else {
            continue;
        };
        character.tile = moving.target;
        commands.entity(entity).remove::<MoveState>();
    }
}
