//! 键盘输入 + 自动演示：只产出意图消息，不做规则判定。
//!
//! | 输入 | 意图 |
//! |---|---|
//! | `WASD` / 方向键（按一下） | [`MoveRequest`]（8 方向，一次一格） |
//! | `空格` / `J` | [`CastRequest`] |
//! | `Tab` | 自动演示开 / 关 |
//! | `[` / `]` | 调整角色精灵缩放 |
//!
//! 自动演示就是一个"假玩家"：按计时器轮流发同样的意图消息，因此移动/施法规则
//! 与手动操作完全一致。

use bevy::prelude::*;

use crate::DemoSet;
use crate::character::{
    CastRequest, Character, MAX_SPRITE_SCALE, MIN_SPRITE_SCALE, SPRITE_SCALE_STEP, row_from_heading,
};
use crate::movement::MoveRequest;
use crate::viewer::ViewerState;

/// 自动演示的巡逻方向（图集行号），绕着走一圈。
const PATROL: [usize; 8] = [1, 2, 3, 4, 5, 6, 7, 0];

/// 自动演示状态。默认开启。
#[derive(Resource)]
pub struct DemoMode {
    pub auto: bool,
    step: Timer,
    attack: Timer,
    cursor: usize,
}

impl Default for DemoMode {
    fn default() -> Self {
        Self {
            auto: true,
            step: Timer::from_seconds(0.8, TimerMode::Repeating),
            attack: Timer::from_seconds(3.2, TimerMode::Repeating),
            cursor: 0,
        }
    }
}

pub struct ControllerPlugin;

impl Plugin for ControllerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DemoMode>()
            .add_systems(Update, (read_keyboard, autopilot).in_set(DemoSet::Input));
    }
}

/// 键盘：移动 / 施法 / 开关自动演示 / 调缩放。
fn read_keyboard(
    keys: Res<ButtonInput<KeyCode>>,
    mut demo: ResMut<DemoMode>,
    mut moves: MessageWriter<MoveRequest>,
    mut casts: MessageWriter<CastRequest>,
    mut characters: Query<&mut Character>,
    viewer: Res<ViewerState>,
) {
    // 方向输入：WASD / 方向键都是屏幕方向（A 左、D 右、W 上、S 下）。
    // 按住不放不会连续走：只响应 just_pressed。
    let mut dir = Vec2::ZERO;
    if keys.any_pressed([KeyCode::KeyA, KeyCode::ArrowUp]) {
        dir.x -= 1.0;
    }
    if keys.any_pressed([KeyCode::KeyD, KeyCode::ArrowDown]) {
        dir.x += 1.0;
    }
    if keys.any_pressed([KeyCode::KeyW, KeyCode::ArrowLeft]) {
        dir.y += 1.0;
    }
    if keys.any_pressed([KeyCode::KeyS, KeyCode::ArrowRight]) {
        dir.y -= 1.0;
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
    if !viewer.active {
        if moving_key && dir != Vec2::ZERO {
            demo.auto = false;
            moves.write(MoveRequest {
                row: row_from_heading(dir.normalize_or_zero()),
            });
        }

        if keys.just_pressed(KeyCode::Space) || keys.just_pressed(KeyCode::KeyJ) {
            casts.write(CastRequest);
        }

        if keys.just_pressed(KeyCode::Tab) {
            demo.auto = !demo.auto;
            demo.step.reset();
            demo.attack.reset();
        }
    }

    let scale_delta = if keys.just_pressed(KeyCode::BracketLeft) {
        -SPRITE_SCALE_STEP
    } else if keys.just_pressed(KeyCode::BracketRight) {
        SPRITE_SCALE_STEP
    } else {
        0.0
    };
    if scale_delta != 0.0
        && let Ok(mut character) = characters.single_mut()
    {
        character.scale = (character.scale + scale_delta).clamp(MIN_SPRITE_SCALE, MAX_SPRITE_SCALE);
        info!("sprite scale = {:.2}", character.scale);
    }
}

/// 自动演示：按计时器轮流发移动 / 施法意图。
fn autopilot(
    time: Res<Time>,
    mut demo: ResMut<DemoMode>,
    mut moves: MessageWriter<MoveRequest>,
    mut casts: MessageWriter<CastRequest>,
    viewer: Res<ViewerState>,
) {
    if !demo.auto || viewer.active {
        return;
    }
    demo.step.tick(time.delta());
    demo.attack.tick(time.delta());

    if demo.step.just_finished() {
        demo.cursor = (demo.cursor + 1) % PATROL.len();
        // 每走三步停一下，像在巡逻
        if !demo.cursor.is_multiple_of(3) {
            moves.write(MoveRequest {
                row: PATROL[demo.cursor],
            });
        }
    }
    if demo.attack.just_finished() {
        casts.write(CastRequest);
    }
}
