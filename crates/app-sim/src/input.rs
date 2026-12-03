//! 输入：键鼠 → app 本地意图消息（不做任何规则判定）。
//!
//! | 输入 | 意图 |
//! |---|---|
//! | WASD 按住 | `MoveRequest`（每 0.15s 一格，首按立即） |
//! | 数字键 1..9 / 0 / Q / E / R / T / Y / U | `PlayerCastIntent{slot}`（按 `TalentList` 顺序） |
//! | 鼠标左键 / 右键 | `PlayerCastIntent{slot 1 / slot 0, at: 光标格}` |
//! | Tab | `SelectNearest` |
//! | 空格（反应窗口内） | content `ReactChoice` + `PlayerReactIntent`（解除暂停） |
//! | Esc | `TogglePause` |
//!
//! 输入插件在**无头模式不会运行**（没有 `ButtonInput` 资源，系统参数用 `Option<Res<..>>`
//! 守卫），headless 的按键脚本在 `headless::run` 里直接写同样的意图消息。

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use combat_rules::combat::react::{ReactChoice, ReactWindow};
use spatial::TilePos;

use crate::gameplay::{
    AppSet, Dead, MoveRequest, PlayerCastIntent, PlayerReactIntent, RewardChoiceRequest,
    SelectNearest, ShopChoice, TogglePause,
};
use app_core::{Player, RewardOffer, ShopOffer};

// 鼠标瞄准只在窗口模式下有意义；世界格尺寸复用渲染层的唯一常量。
use app_core::TILE;

/// 按住方向的连发间隔（秒）。
pub const MOVE_REPEAT_INTERVAL: f32 = 0.15;

/// 当前鼠标指向的格（窗口模式下才有值；HUD/施法桥接可读）。
#[derive(Resource, Debug, Default)]
pub struct CursorTile(pub Option<TilePos>);

/// 按住移动的连发状态。
#[derive(Resource, Debug, Default)]
pub struct MoveRepeat {
    pub dir: TilePos,
    pub timer: f32,
}

pub struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CursorTile>()
            .init_resource::<MoveRepeat>()
            .add_systems(
                Update,
                (keyboard_intent_system, pointer_aim_system).in_set(AppSet::Input),
            );
    }
}

/// 技能键顺序 → `TalentList` 下标（…/detonate/scorch/fire_seed/conflagration/fire_wall）。
fn skill_keys() -> [KeyCode; 16] {
    [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
        KeyCode::Digit0,
        KeyCode::KeyQ,
        KeyCode::KeyE,
        KeyCode::KeyR,
        KeyCode::KeyT,
        KeyCode::KeyY,
        KeyCode::KeyU,
    ]
}

/// 存活的玩家实体及其当前反应窗口。
type PlayerWindows<'w, 's> =
    Query<'w, 's, (Entity, Option<&'static ReactWindow>), (With<Player>, Without<Dead>)>;

/// 键盘：移动 / 施法 / 选敌 / 反应 / 暂停。
#[expect(
    clippy::too_many_arguments,
    reason = "键盘意图系统要同时接多个消息通道，参数显式展开便于核对输入映射"
)]
fn keyboard_intent_system(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    time: Res<Time>,
    players: PlayerWindows,
    cursor: Res<CursorTile>,
    mut repeat: ResMut<MoveRepeat>,
    mut moves: MessageWriter<MoveRequest>,
    mut casts: MessageWriter<PlayerCastIntent>,
    mut reacts: MessageWriter<PlayerReactIntent>,
    mut choices: MessageWriter<ReactChoice>,
    mut select_nearest: MessageWriter<SelectNearest>,
    mut toggle_pause: MessageWriter<TogglePause>,
    reward: Res<RewardOffer>,
    shop: Res<ShopOffer>,
    mut reward_choices: MessageWriter<RewardChoiceRequest>,
    mut shop_choices: MessageWriter<ShopChoice>,
) {
    let Some(keys) = keys else {
        return;
    };
    let Ok((actor, react_window)) = players.single() else {
        return;
    };

    if keys.just_pressed(KeyCode::Escape) {
        toggle_pause.write(TogglePause);
    }

    // 清波奖励：数字键 1/2 选择；奖励期间不移动/施法（避免误触）。
    if reward.is_active() {
        if keys.just_pressed(KeyCode::Digit1) {
            reward_choices.write(RewardChoiceRequest { option: 0 });
        }
        if keys.just_pressed(KeyCode::Digit2) {
            reward_choices.write(RewardChoiceRequest { option: 1 });
        }
        if keys.just_pressed(KeyCode::Digit3) {
            reward_choices.write(RewardChoiceRequest { option: 2 });
        }
        if keys.just_pressed(KeyCode::Digit4) {
            reward_choices.write(RewardChoiceRequest { option: 3 });
        }
        return;
    }

    // 波间商店：1/2 购买，SPACE 跳过；期间不移动/施法。
    if shop.is_active() {
        if keys.just_pressed(KeyCode::Digit1) {
            shop_choices.write(ShopChoice { buy: Some(0) });
        }
        if keys.just_pressed(KeyCode::Digit2) {
            shop_choices.write(ShopChoice { buy: Some(1) });
        }
        if keys.just_pressed(KeyCode::Space) {
            shop_choices.write(ShopChoice { buy: None });
        }
        return;
    }

    // 反应窗口：空格提交 content 的 ReactChoice（暂停解除由 gameplay 统一处理）。
    if keys.just_pressed(KeyCode::Space)
        && let Some(window) = react_window
    {
        choices.write(ReactChoice {
            actor,
            kind: window.allowed,
        });
        reacts.write(PlayerReactIntent { actor });
    }

    if keys.just_pressed(KeyCode::Tab) {
        select_nearest.write(SelectNearest);
    }

    for (slot, key) in skill_keys().into_iter().enumerate() {
        if keys.just_pressed(key) {
            casts.write(PlayerCastIntent { slot, at: cursor.0 });
        }
    }

    // ---- 按住逐格移动（首按立即，之后每 0.15s 一格）----
    let dir = if keys.pressed(KeyCode::KeyW) {
        TilePos::new(0, -1)
    } else if keys.pressed(KeyCode::KeyS) {
        TilePos::new(0, 1)
    } else if keys.pressed(KeyCode::KeyA) {
        TilePos::new(-1, 0)
    } else if keys.pressed(KeyCode::KeyD) {
        TilePos::new(1, 0)
    } else {
        TilePos::new(0, 0)
    };
    if dir == TilePos::new(0, 0) {
        repeat.dir = TilePos::new(0, 0);
        repeat.timer = 0.0;
        return;
    }
    let pressed_now = keys.just_pressed(KeyCode::KeyW)
        || keys.just_pressed(KeyCode::KeyS)
        || keys.just_pressed(KeyCode::KeyA)
        || keys.just_pressed(KeyCode::KeyD);
    if pressed_now || repeat.dir != dir {
        repeat.dir = dir;
        repeat.timer = 0.0;
        moves.write(MoveRequest { actor, dir });
    } else {
        repeat.timer += time.delta_secs();
        if repeat.timer >= MOVE_REPEAT_INTERVAL {
            repeat.timer = 0.0;
            moves.write(MoveRequest { actor, dir });
        }
    }
}

/// 鼠标：屏幕光标 → 世界格；左右键施法（左=2 号火球/地面，右=1 号火花/单位）。
fn pointer_aim_system(
    windows: Query<&Window, With<PrimaryWindow>>,
    cameras: Query<(&Camera, &GlobalTransform)>,
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    mut cursor: ResMut<CursorTile>,
    mut casts: MessageWriter<PlayerCastIntent>,
) {
    let mut tile = None;
    if let (Ok(window), Some((camera, camera_transform))) =
        (windows.single(), cameras.iter().next())
        && let Some(screen_pos) = window.cursor_position()
        && let Ok(world_pos) = camera.viewport_to_world_2d(camera_transform, screen_pos)
    {
        // 世界坐标 = (tile.x * TILE, -tile.y * TILE)（M1 文档 §2 的 2.5D 规则）。
        tile = Some(TilePos::new(
            (world_pos.x / TILE).floor() as i32,
            (-world_pos.y / TILE).floor() as i32,
        ));
    }
    cursor.0 = tile;

    let Some(mouse) = mouse else {
        return;
    };
    if mouse.just_pressed(MouseButton::Left) {
        casts.write(PlayerCastIntent { slot: 1, at: tile });
    }
    if mouse.just_pressed(MouseButton::Right) {
        casts.write(PlayerCastIntent { slot: 0, at: tile });
    }
}
