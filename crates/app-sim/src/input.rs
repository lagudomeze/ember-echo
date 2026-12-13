//! 输入：键鼠 → app 本地意图消息（不做任何规则判定）。
//!
//! | 输入 | 意图 |
//! |---|---|
//! | WASD 按住 | `MoveRequest`（每 0.15s 一格，首按立即） |
//! | 数字键 1..9 / 0 | `ArmSkill{slot}`（`slot` = 10 格快捷栏下标，见 [`crate::loadout`]；瞄准态在 [`crate::aim`]） |
//! | B | `ToggleSkillBook`（技能书；只在决策点/波间生效，打开时接管键盘） |
//! | N | `ToggleBestiary`（图鉴；B 已让给技能书） |
//! | 鼠标左键 | 瞄准中确认施法（[`crate::aim`]）；Idle 点地面写 `MoveToRequest`（[`path_pointer_system`]） |
//! | 鼠标右键 | 瞄准中取消；Idle 无操作 |
//! | Tab | `SelectNearest` |
//! | 空格（反应窗口内） | content `ReactChoice` + `PlayerReactIntent`（解除暂停） |
//! | Esc | 取消瞄准；没有瞄准时 `TogglePause` |
//!
//! 输入插件在**无头模式不会运行**（没有 `ButtonInput` 资源，系统参数用 `Option<Res<..>>`
//! 守卫），headless 的按键脚本在 `headless::run` 里直接写同样的意图消息。
//!
//! **UI 捕获（UI-06）**：HUD 可交互/模态根节点带 `UiPointerBlocker`，picking 的 `Hovered`
//! 被折叠成 [`PointerState::over_ui`]。指针在 UI 上时 [`CursorTile`] 恒为 `None`，
//! 点击移动/瞄准确认/路径预览都先看它——点 UI 不会穿透到世界。

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use combat_rules::combat::react::{ReactChoice, ReactWindow};
use spatial::TilePos;

use crate::aim::{AimState, aim_pointer_system, arm_skill_system};
use crate::gameplay::{
    AppSet, ArmSkill, CancelPath, CycleColorVision, Dead, EventChoice, ExportResult, LoadRequest,
    MetaShopChoice, MoveRequest, MoveToRequest, PlayerReactIntent, RestartRequest,
    RewardChoiceRequest, SaveRequest, SelectNearest, ShopChoice, ToggleMute, TogglePause,
    UsePotion, VolumeDown, VolumeUp,
};
use app_core::{EventOffer, MetaShopOffer, Player, RewardOffer, ShopOffer, UiPointerBlocker};

// 鼠标瞄准只在窗口模式下有意义；逆投影复用 app_core 的唯一实现。
use app_core::world_to_tile_in;

/// 面板选择键（商店/事件最多 5 项）。
const CHOICE_KEYS: [KeyCode; 5] = [
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
];

/// 按住方向的连发间隔（秒）。
pub const MOVE_REPEAT_INTERVAL: f32 = 0.15;

/// 当前鼠标指向的格（窗口模式下才有值；HUD/施法桥接可读）。
///
/// 指针停在 HUD 上时恒为 `None`（UI-06 指针捕获）：世界侧的预览、点击移动、
/// 施法确认都只认这个资源，因此 UI 命中天然优先。
#[derive(Resource, Debug, Default)]
pub struct CursorTile(pub Option<TilePos>);

/// 指针是否被 UI 捕获（UI-06）。
///
/// `app-hud` 在可交互/模态 HUD 根节点上打 `UiPointerBlocker`，picking 维护 `Hovered`；
/// 本系统把它们折叠成一个布尔值，供棋面输入判断"这一下是点 UI，不是点世界"。
/// headless（没有 HUD / picking）时保持 `false`。
#[derive(Resource, Debug, Default)]
pub struct PointerState {
    /// 指针悬停在任何可交互/模态 HUD 节点（含其后代）上。
    pub over_ui: bool,
}

/// 按住移动的连发状态。
#[derive(Resource, Debug, Default)]
pub struct MoveRepeat {
    pub dir: TilePos,
    pub timer: f32,
}

/// 键盘意图输出通道（Bevy 单系统 16 参数上限，打包成一个 SystemParam）。
#[derive(SystemParam)]
struct IntentWriters<'w> {
    moves: MessageWriter<'w, MoveRequest>,
    cancels: MessageWriter<'w, CancelPath>,
    arm_skills: MessageWriter<'w, ArmSkill>,
    reacts: MessageWriter<'w, PlayerReactIntent>,
    react_choices: MessageWriter<'w, ReactChoice>,
    select: MessageWriter<'w, SelectNearest>,
    toggle_pause: MessageWriter<'w, TogglePause>,
    toggle_profile: MessageWriter<'w, crate::gameplay::ToggleProfile>,
    toggle_bestiary: MessageWriter<'w, app_core::ToggleBestiary>,
    toggle_skill_book: MessageWriter<'w, app_core::ToggleSkillBook>,
    reward_choices: MessageWriter<'w, RewardChoiceRequest>,
    shop_choices: MessageWriter<'w, ShopChoice>,
    saves: MessageWriter<'w, SaveRequest>,
    loads: MessageWriter<'w, LoadRequest>,
    meta_shop: MessageWriter<'w, MetaShopChoice>,
    event_choices: MessageWriter<'w, EventChoice>,
    use_potions: MessageWriter<'w, UsePotion>,
    fire_flasks: MessageWriter<'w, crate::gameplay::ThrowFireFlask>,
    traps: MessageWriter<'w, crate::gameplay::PlaceTrap>,
    restarts: MessageWriter<'w, RestartRequest>,
    mutes: MessageWriter<'w, ToggleMute>,
    colors: MessageWriter<'w, CycleColorVision>,
    volume_up: MessageWriter<'w, VolumeUp>,
    volume_down: MessageWriter<'w, VolumeDown>,
    exports: MessageWriter<'w, ExportResult>,
}

pub struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CursorTile>()
            .init_resource::<MoveRepeat>()
            .init_resource::<PointerState>()
            .init_resource::<AimState>()
            // 双轨投影开关：默认 Iso；窗口版由 `--projection` 覆盖。
            .init_resource::<app_core::Projection>()
            .init_resource::<app_core::SkillBookState>()
            .add_message::<app_core::ToggleSkillBook>()
            .add_message::<app_core::SkillBookAction>()
            .add_systems(
                Update,
                (
                    // 先补默认 preset 再投影：同帧按键就能命中槽位。
                    crate::loadout::init_skill_loadout,
                    crate::loadout::sync_active_skills,
                    update_pointer_state,
                    keyboard_intent_system,
                    pointer_aim_system,
                    arm_skill_system,
                    path_pointer_system,
                    aim_pointer_system,
                    // 技能书读同帧的 `B` / 点击消息，放在输入链末尾。
                    crate::loadout::skill_book_system,
                )
                    .chain()
                    .in_set(AppSet::Input),
            );
    }
}

/// 技能键顺序 → 10 格快捷栏下标（`1`..`9` / `0`；反应技走 `SPACE`，不占格）。
fn skill_keys() -> [KeyCode; app_core::MAX_ACTIVE_SKILLS] {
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
    ]
}

/// 存活的玩家实体及其当前反应窗口。
type PlayerWindows<'w, 's> =
    Query<'w, 's, (Entity, Option<&'static ReactWindow>), (With<Player>, Without<Dead>)>;

/// 键盘：移动 / 施法 / 选敌 / 反应 / 暂停。
fn keyboard_intent_system(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    time: Res<Time>,
    players: PlayerWindows,
    cursor: Res<CursorTile>,
    mut aim: ResMut<AimState>,
    mut repeat: ResMut<MoveRepeat>,
    reward: Res<RewardOffer>,
    shop: Res<ShopOffer>,
    meta_shop: Res<MetaShopOffer>,
    event: Res<EventOffer>,
    book: Option<Res<app_core::SkillBookState>>,
    mut out: IntentWriters,
) {
    let Some(keys) = keys else {
        return;
    };
    let Ok((actor, react_window)) = players.single() else {
        return;
    };

    // 技能书打开时接管全部键盘：只认关闭（B / Esc），其余输入不产生意图。
    if book
        .as_deref()
        .is_some_and(app_core::SkillBookState::is_open)
    {
        if keys.just_pressed(KeyCode::KeyB) || keys.just_pressed(KeyCode::Escape) {
            out.toggle_skill_book.write(app_core::ToggleSkillBook);
        }
        return;
    }

    if keys.just_pressed(KeyCode::Escape) {
        // 瞄准中 Esc 只取消瞄准，不切换暂停。
        if aim.0.take().is_none() {
            out.toggle_pause.write(TogglePause);
        }
    }

    // F5 存档 / F9 读档（奖励/商店期间由存档系统拒绝并提示）。
    if keys.just_pressed(KeyCode::F5) {
        out.saves.write(SaveRequest);
    }
    if keys.just_pressed(KeyCode::F9) {
        out.loads.write(LoadRequest);
    }

    // B：技能书（决策点/波间都可开；是否允许由 `app-sim` 判定）。
    // 放在奖励/商店的提前 return 之前：波间正是换装的主要时机。
    if keys.just_pressed(KeyCode::KeyB) {
        out.toggle_skill_book.write(app_core::ToggleSkillBook);
    }

    // 清波奖励：数字键 1/2 选择；奖励期间不移动/施法（避免误触）。
    if reward.is_active() {
        if keys.just_pressed(KeyCode::Digit1) {
            out.reward_choices.write(RewardChoiceRequest { option: 0 });
        }
        if keys.just_pressed(KeyCode::Digit2) {
            out.reward_choices.write(RewardChoiceRequest { option: 1 });
        }
        if keys.just_pressed(KeyCode::Digit3) {
            out.reward_choices.write(RewardChoiceRequest { option: 2 });
        }
        if keys.just_pressed(KeyCode::Digit4) {
            out.reward_choices.write(RewardChoiceRequest { option: 3 });
        }
        return;
    }

    // 波间商店：1-5 购买（最多 5 件商品），SPACE 跳过；期间不移动/施法。
    if shop.is_active() {
        for (index, key) in CHOICE_KEYS.iter().enumerate() {
            if keys.just_pressed(*key) {
                out.shop_choices.write(ShopChoice { buy: Some(index) });
            }
        }
        if keys.just_pressed(KeyCode::Space) {
            out.shop_choices.write(ShopChoice { buy: None });
        }
        return;
    }

    // 幕间随机事件：1-5 选择（最多 5 个选项），SPACE 跳过。
    if event.is_active() {
        for (index, key) in CHOICE_KEYS.iter().enumerate() {
            if keys.just_pressed(*key) {
                out.event_choices.write(EventChoice {
                    choose: Some(index),
                });
            }
        }
        if keys.just_pressed(KeyCode::Space) {
            out.event_choices.write(EventChoice { choose: None });
        }
        return;
    }

    // 幕间 meta 商店：1/2/3 购买，SPACE 继续进入下一幕。
    if meta_shop.is_active() {
        if keys.just_pressed(KeyCode::Digit1) {
            out.meta_shop.write(MetaShopChoice { buy: Some(0) });
        }
        if keys.just_pressed(KeyCode::Digit2) {
            out.meta_shop.write(MetaShopChoice { buy: Some(1) });
        }
        if keys.just_pressed(KeyCode::Digit3) {
            out.meta_shop.write(MetaShopChoice { buy: Some(2) });
        }
        if keys.just_pressed(KeyCode::Space) {
            out.meta_shop.write(MetaShopChoice { buy: None });
        }
        return;
    }

    // F：饮用药水（随时可用，不打断其它输入）。
    if keys.just_pressed(KeyCode::KeyF) {
        out.use_potions.write(UsePotion);
    }
    // G：投掷火焰瓶（准星格；没有准星就落在脚下）。
    if keys.just_pressed(KeyCode::KeyG) {
        out.fire_flasks
            .write(crate::gameplay::ThrowFireFlask { at: cursor.0 });
    }
    // V：放置束缚陷阱（准星格；没有准星就放在脚下）。
    if keys.just_pressed(KeyCode::KeyV) {
        out.traps.write(crate::gameplay::PlaceTrap { at: cursor.0 });
    }
    // C：色觉模式循环（跨局记住）。
    if keys.just_pressed(KeyCode::KeyC) {
        out.colors.write(CycleColorVision);
    }
    // M：静音开关（跨局记住）。
    if keys.just_pressed(KeyCode::KeyM) {
        out.mutes.write(ToggleMute);
    }
    // [ / ]：音量 -10% / +10%（跨局记住）。
    if keys.just_pressed(KeyCode::BracketLeft) {
        out.volume_down.write(VolumeDown);
    }
    if keys.just_pressed(KeyCode::BracketRight) {
        out.volume_up.write(VolumeUp);
    }
    // K：结算后导出战绩卡（`target/last_result.txt`）。
    if keys.just_pressed(KeyCode::KeyK) {
        out.exports.write(ExportResult);
    }
    // P：跨局档案/成就面板（只读，不暂停）。
    if keys.just_pressed(KeyCode::KeyP) {
        out.toggle_profile.write(crate::gameplay::ToggleProfile);
    }
    // N：敌人/Boss 图鉴面板（只读，不暂停；B 已让给技能书）。
    if keys.just_pressed(KeyCode::KeyN) {
        out.toggle_bestiary.write(app_core::ToggleBestiary);
    }
    // R：重开一局（结算后/任何时候）。
    if keys.just_pressed(KeyCode::KeyR) && !shop.is_active() && !reward.is_active() {
        out.restarts.write(RestartRequest);
    }

    // 反应窗口：空格提交 content 的 ReactChoice（暂停解除由 gameplay 统一处理）。
    if keys.just_pressed(KeyCode::Space)
        && let Some(window) = react_window
    {
        out.react_choices.write(ReactChoice {
            actor,
            kind: window.allowed,
        });
        out.reacts.write(PlayerReactIntent { actor });
    }

    if keys.just_pressed(KeyCode::Tab) {
        out.select.write(SelectNearest);
    }

    for (slot, key) in skill_keys().into_iter().enumerate() {
        if keys.just_pressed(key) {
            out.arm_skills.write(ArmSkill { slot });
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
    // 手动移动接管：取消正在跟随的路径。每帧重复写，消费方幂等移除。
    out.cancels.write(CancelPath { actor });
    let pressed_now = keys.just_pressed(KeyCode::KeyW)
        || keys.just_pressed(KeyCode::KeyS)
        || keys.just_pressed(KeyCode::KeyA)
        || keys.just_pressed(KeyCode::KeyD);
    if pressed_now || repeat.dir != dir {
        repeat.dir = dir;
        repeat.timer = 0.0;
        out.moves.write(MoveRequest { actor, dir });
    } else {
        repeat.timer += time.delta_secs();
        if repeat.timer >= MOVE_REPEAT_INTERVAL {
            repeat.timer = 0.0;
            out.moves.write(MoveRequest { actor, dir });
        }
    }
}

/// 把 HUD 的 picking 悬停状态折叠成 [`PointerState`]。
///
/// 只认带 [`UiPointerBlocker`] 的节点：技能格/面板/模态遮罩由 `app-hud` 打标，
/// 世界实体即使有 `Hovered` 也不会被当成 UI。
fn update_pointer_state(
    hovers: Query<&Hovered, With<UiPointerBlocker>>,
    mut pointer: ResMut<PointerState>,
) {
    let over_ui = hovers.iter().any(|hovered| hovered.get());
    if pointer.over_ui != over_ui {
        pointer.over_ui = over_ui;
    }
}

/// 鼠标：屏幕光标 → 世界格（施法判定在 [`crate::aim`]）。
///
/// 指针在 HUD 上时写 `None`：预览、点击移动、施法确认都因此自动让位给 UI（UI-06）。
fn pointer_aim_system(
    windows: Query<&Window, With<PrimaryWindow>>,
    cameras: Query<(&Camera, &GlobalTransform)>,
    pointer: Res<PointerState>,
    projection: Res<app_core::Projection>,
    mut cursor: ResMut<CursorTile>,
) {
    if pointer.over_ui {
        cursor.0 = None;
        return;
    }
    let mut tile = None;
    if let (Ok(window), Some((camera, camera_transform))) =
        (windows.single(), cameras.iter().next())
        && let Some(screen_pos) = window.cursor_position()
        && let Ok(world_pos) = camera.viewport_to_world_2d(camera_transform, screen_pos)
    {
        // 逆投影跟随 `Projection` 资源：与 `app_core::tile_to_world_in` 共用同一套公式。
        tile = Some(world_to_tile_in(world_pos, *projection));
    }
    cursor.0 = tile;
}

/// 自由态左键点地面：写 [`MoveToRequest`] 走向光标格（瞄准态的左键由 [`crate::aim`] 确认施法）。
///
/// 顺序是硬要求：排在 `arm_skill_system` 之后（同帧按技能键进入瞄准时不能再触发移动），
/// 排在 `aim_pointer_system` 之前（确认施法会清空 [`AimState`]，排在后面会被误判成自由态）。
fn path_pointer_system(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    aim: Res<AimState>,
    cursor: Res<CursorTile>,
    pointer: Res<PointerState>,
    players: Query<Entity, (With<Player>, Without<Dead>)>,
    mut moves: MessageWriter<MoveToRequest>,
) {
    let Some(mouse) = mouse else {
        return;
    };
    // UI 命中优先：这一下是点面板/技能格，不产生移动意图（UI-06）。
    if pointer.over_ui || aim.0.is_some() || !mouse.just_pressed(MouseButton::Left) {
        return;
    }
    let Some(target) = cursor.0 else {
        return;
    };
    let Ok(actor) = players.single() else {
        return;
    };
    moves.write(MoveToRequest { actor, target });
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use combat::time::DecisionSlot;
    use combat_rules::combat::react::ReactChoice;
    use spatial::TilePos;
    use talent::{TalentTargeting, Targeting, TargetingSpec};

    use super::{
        CursorTile, InputPlugin, MoveRepeat, PointerState, keyboard_intent_system,
        path_pointer_system, update_pointer_state,
    };
    use crate::aim::{Aim, AimState, arm_skill_system};
    use crate::gameplay::{
        ArmSkill, CancelPath, CycleColorVision, EventChoice, ExportResult, LoadRequest,
        MetaShopChoice, MoveRequest, MoveToRequest, PlaceTrap, PlayerCastIntent, PlayerReactIntent,
        RestartRequest, RewardChoiceRequest, SaveRequest, SelectNearest, ShopChoice,
        ThrowFireFlask, ToggleMute, TogglePause, ToggleProfile, UsePotion, VolumeDown, VolumeUp,
    };
    use app_core::{
        CombatLog, EventOffer, MetaShopOffer, Player, RewardOffer, Selection, ShopOffer,
    };

    fn test_app(aim: Option<Aim>) -> (App, Entity) {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Time>()
            .init_resource::<CursorTile>()
            .init_resource::<PointerState>()
            .init_resource::<MoveRepeat>()
            .init_resource::<RewardOffer>()
            .init_resource::<ShopOffer>()
            .init_resource::<MetaShopOffer>()
            .init_resource::<EventOffer>()
            .insert_resource(AimState(aim))
            .add_message::<MoveRequest>()
            .add_message::<MoveToRequest>()
            .add_message::<CancelPath>()
            .add_message::<PlayerCastIntent>()
            .add_message::<ArmSkill>()
            .add_message::<PlayerReactIntent>()
            .add_message::<ReactChoice>()
            .add_message::<SelectNearest>()
            .add_message::<TogglePause>()
            .add_message::<ToggleProfile>()
            .add_message::<app_core::ToggleBestiary>()
            .add_message::<app_core::ToggleSkillBook>()
            .add_message::<RewardChoiceRequest>()
            .add_message::<ShopChoice>()
            .add_message::<EventChoice>()
            .add_message::<MetaShopChoice>()
            .add_message::<UsePotion>()
            .add_message::<RestartRequest>()
            .add_message::<ThrowFireFlask>()
            .add_message::<PlaceTrap>()
            .add_message::<SaveRequest>()
            .add_message::<LoadRequest>()
            .add_message::<ToggleMute>()
            .add_message::<CycleColorVision>()
            .add_message::<VolumeUp>()
            .add_message::<VolumeDown>()
            .add_message::<ExportResult>()
            .add_systems(Update, (keyboard_intent_system, arm_skill_system).chain());
        let player = app.world_mut().spawn((Player, DecisionSlot::empty())).id();
        let instance = combat_rules::combat::spawn_talent_instance(
            app.world_mut(),
            player,
            "test_skill",
            TalentTargeting(TargetingSpec {
                mode: Targeting::Unit,
                range: 3,
                ..Default::default()
            }),
        );
        // 10 格都要有实例：0 号测数字键，9 号测 `0` 键。
        let tenth = combat_rules::combat::spawn_talent_instance(
            app.world_mut(),
            player,
            "tenth_skill",
            TalentTargeting(TargetingSpec {
                mode: Targeting::Unit,
                range: 3,
                ..Default::default()
            }),
        );
        let mut slots = [None; app_core::MAX_ACTIVE_SKILLS];
        slots[0] = Some(instance);
        slots[app_core::MAX_ACTIVE_SKILLS - 1] = Some(tenth);
        app.world_mut()
            .entity_mut(player)
            .insert(app_core::ActiveSkills::new(slots));
        (app, player)
    }

    fn drain<M: Message>(app: &mut App) -> Vec<M> {
        app.world_mut()
            .resource_mut::<Messages<M>>()
            .drain()
            .collect()
    }

    #[test]
    fn skill_key_enters_aim_state_without_cast() {
        let (mut app, _) = test_app(None);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Digit1);
        app.update();
        assert_eq!(
            app.world().resource::<AimState>().0,
            Some(Aim { slot: 0 }),
            "技能键应进入瞄准态"
        );
        assert!(
            drain::<PlayerCastIntent>(&mut app).is_empty(),
            "不应直接施法"
        );
    }

    #[test]
    fn digit_keys_cover_ten_slots_and_letters_no_longer_arm() {
        let keys = super::skill_keys();
        assert_eq!(keys.len(), app_core::MAX_ACTIVE_SKILLS, "技能键固定 10 个");
        assert_eq!(keys[0], KeyCode::Digit1);
        assert_eq!(keys[8], KeyCode::Digit9);
        assert_eq!(keys[9], KeyCode::Digit0, "0 键是第 10 格");

        let (mut app, _) = test_app(None);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Digit0);
        app.update();
        assert_eq!(
            app.world().resource::<AimState>().0,
            Some(Aim { slot: 9 }),
            "0 键应命中第 10 格"
        );

        // 旧 18 格方案的字母键已释放给其它功能，不再进瞄准。
        for key in [KeyCode::KeyQ, KeyCode::KeyE] {
            let (mut app, _) = test_app(None);
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(key);
            app.update();
            assert_eq!(
                app.world().resource::<AimState>().0,
                None,
                "{key:?} 不应再触发技能格"
            );
        }
    }

    #[test]
    fn b_opens_skill_book_and_n_opens_bestiary() {
        let (mut app, _) = test_app(None);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyB);
        app.update();
        assert_eq!(
            drain::<app_core::ToggleSkillBook>(&mut app).len(),
            1,
            "B 应打开技能书"
        );
        assert!(
            drain::<app_core::ToggleBestiary>(&mut app).is_empty(),
            "B 不再开图鉴"
        );

        let (mut app, _) = test_app(None);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyN);
        app.update();
        assert_eq!(
            drain::<app_core::ToggleBestiary>(&mut app).len(),
            1,
            "N 应打开图鉴"
        );
    }

    #[test]
    fn open_skill_book_swallows_skill_keys_and_closes_on_escape() {
        let (mut app, _) = test_app(None);
        app.insert_resource(app_core::SkillBookState {
            open: true,
            selected: None,
            message: String::new(),
        });
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Digit1);
        app.update();
        assert!(
            drain::<ArmSkill>(&mut app).is_empty(),
            "面板打开时不吃技能键"
        );
        assert_eq!(app.world().resource::<AimState>().0, None);

        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Escape);
        app.update();
        assert_eq!(
            drain::<app_core::ToggleSkillBook>(&mut app).len(),
            1,
            "Esc 应关闭技能书"
        );
        assert!(
            drain::<TogglePause>(&mut app).is_empty(),
            "关闭技能书的 Esc 不应顺手暂停"
        );
    }

    #[test]
    fn escape_cancels_aim_without_pausing() {
        let (mut app, _) = test_app(Some(Aim { slot: 0 }));
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Escape);
        app.update();
        assert_eq!(app.world().resource::<AimState>().0, None, "Esc 应取消瞄准");
        assert!(
            drain::<TogglePause>(&mut app).is_empty(),
            "取消瞄准时 Esc 不应触发暂停"
        );
    }

    #[test]
    fn escape_pauses_when_not_aiming() {
        let (mut app, _) = test_app(None);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Escape);
        app.update();
        assert_eq!(
            drain::<TogglePause>(&mut app).len(),
            1,
            "Idle 时 Esc 仍切暂停"
        );
    }

    /// 点击移动的最小 App：只有鼠标、光标、瞄准态与玩家。
    fn path_app(aim: Option<Aim>) -> (App, Entity) {
        let mut app = App::new();
        app.init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<CursorTile>()
            .init_resource::<PointerState>()
            .insert_resource(AimState(aim))
            .add_message::<MoveToRequest>()
            .add_systems(Update, path_pointer_system);
        let player = app.world_mut().spawn(Player).id();
        (app, player)
    }

    fn set_cursor(app: &mut App, at: TilePos) {
        app.world_mut().resource_mut::<CursorTile>().0 = Some(at);
    }

    fn left_click(app: &mut App) {
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
    }

    #[test]
    fn free_left_click_writes_move_to_cursor_tile() {
        let (mut app, actor) = path_app(None);
        set_cursor(&mut app, TilePos::new(3, -2));
        left_click(&mut app);
        app.update();
        assert_eq!(
            drain::<MoveToRequest>(&mut app),
            vec![MoveToRequest {
                actor,
                target: TilePos::new(3, -2),
            }],
            "自由态左键应写 MoveToRequest，目标 = 光标格"
        );
    }

    #[test]
    fn aiming_left_click_does_not_write_move_to() {
        let (mut app, _) = path_app(Some(Aim { slot: 0 }));
        set_cursor(&mut app, TilePos::new(3, -2));
        left_click(&mut app);
        app.update();
        assert!(
            drain::<MoveToRequest>(&mut app).is_empty(),
            "瞄准态左键由 aim 系统确认施法，不得触发点击移动"
        );
    }

    #[test]
    fn wasd_writes_cancel_path() {
        let (mut app, actor) = test_app(None);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyW);
        app.update();
        assert_eq!(
            drain::<CancelPath>(&mut app),
            vec![CancelPath { actor }],
            "WASD 手动移动应取消路径"
        );
    }

    #[test]
    fn entering_aim_writes_cancel_path() {
        let (mut app, actor) = test_app(None);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Digit1);
        app.update();
        assert_eq!(
            app.world().resource::<AimState>().0,
            Some(Aim { slot: 0 }),
            "技能键应进入瞄准态"
        );
        assert_eq!(
            drain::<CancelPath>(&mut app),
            vec![CancelPath { actor }],
            "进入瞄准应取消路径"
        );
    }

    #[test]
    fn click_over_ui_writes_no_move_to() {
        let (mut app, _) = path_app(None);
        set_cursor(&mut app, TilePos::new(3, -2));
        app.world_mut().resource_mut::<PointerState>().over_ui = true;
        left_click(&mut app);
        app.update();
        assert!(
            drain::<MoveToRequest>(&mut app).is_empty(),
            "点 HUD 不应穿透成点击移动"
        );
    }

    #[test]
    fn pointer_state_tracks_hud_hover_only() {
        use bevy::picking::hover::Hovered;

        let mut app = App::new();
        app.init_resource::<PointerState>()
            .add_systems(Update, update_pointer_state);
        let hud = app
            .world_mut()
            .spawn((Hovered(true), app_core::UiPointerBlocker))
            .id();
        // 没有标记的 `Hovered`（未来世界实体）不算 UI。
        let world_entity = app.world_mut().spawn(Hovered(true)).id();

        app.update();
        assert!(
            app.world().resource::<PointerState>().over_ui,
            "悬停 HUD 节点时应捕获指针"
        );

        app.world_mut().entity_mut(hud).insert(Hovered(false));
        app.update();
        assert!(
            !app.world().resource::<PointerState>().over_ui,
            "离开 HUD 后应释放指针（未标记的 Hovered 不参与）"
        );
        assert!(app.world().get::<Hovered>(world_entity).is_some());
    }

    /// 插件冒烟：完整 `InputPlugin` 在最小 App 上连跑两帧，验证系统参数/消息注册齐全。
    #[test]
    fn input_plugin_runs_two_updates_without_panicking() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<RewardOffer>()
            .init_resource::<ShopOffer>()
            .init_resource::<MetaShopOffer>()
            .init_resource::<EventOffer>()
            .init_resource::<CombatLog>()
            .init_resource::<Selection>()
            .add_message::<MoveRequest>()
            .add_message::<MoveToRequest>()
            .add_message::<CancelPath>()
            .add_message::<PlayerCastIntent>()
            .add_message::<ArmSkill>()
            .add_message::<PlayerReactIntent>()
            .add_message::<ReactChoice>()
            .add_message::<SelectNearest>()
            .add_message::<TogglePause>()
            .add_message::<ToggleProfile>()
            .add_message::<app_core::ToggleBestiary>()
            .add_message::<app_core::ToggleSkillBook>()
            .add_message::<RewardChoiceRequest>()
            .add_message::<ShopChoice>()
            .add_message::<EventChoice>()
            .add_message::<MetaShopChoice>()
            .add_message::<UsePotion>()
            .add_message::<RestartRequest>()
            .add_message::<ThrowFireFlask>()
            .add_message::<PlaceTrap>()
            .add_message::<SaveRequest>()
            .add_message::<LoadRequest>()
            .add_message::<ToggleMute>()
            .add_message::<CycleColorVision>()
            .add_message::<VolumeUp>()
            .add_message::<VolumeDown>()
            .add_message::<ExportResult>()
            .add_plugins(InputPlugin);
        app.world_mut().spawn((Player, DecisionSlot::empty()));
        app.update();
        app.update();
    }
}
