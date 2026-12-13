//! 显式「瞄准态」：按技能键进入，左键确认/右键或 Esc 取消。
//!
//! 只负责把技能键与鼠标翻译成 [`PlayerCastIntent`]；真正能不能放（资源/冷却/射程）
//! 仍由 `gameplay::player_cast_intent_system` 与 content 的 `cast_start_system` 判定。
//!
//! | 状态 | 进入 | 左键 | 右键 | Esc |
//! |---|---|---|---|---|
//! | Idle | 默认 / 取消 | 点击移动（[`crate::input::path_pointer_system`]） | 无操作 | 手动暂停 |
//! | Aiming{slot} | 按技能键且是决策点 | 射程内确认施法；超距留在瞄准 | 取消 | 取消，不暂停 |
//!
//! SelfCast 技能不进入瞄准，按键即施放。

use bevy::prelude::*;
use combat::time::DecisionSlot;
use combat_rules::components::Faction;
use resource::PoolView;
use spatial::{Footprint, chebyshev};
use talent::{TalentParts, Targeting};

use crate::gameplay::{ArmSkill, CancelPath, Dead, PlayerCastIntent, hostile_alive};
use crate::input::{CursorTile, PointerState};
use app_core::{ActiveSkills, CombatLog, LogKind, Player, Selection};

/// 一次瞄准：锁定要施放的技能槽（10 格快捷栏下标，见 [`crate::loadout`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Aim {
    pub slot: usize,
}

/// 当前瞄准态；`None` = Idle。
#[derive(Resource, Debug, Default)]
pub struct AimState(pub Option<Aim>);

/// 技能键 → 瞄准态；SelfCast 技能直接写施法意图。
///
/// 只在玩家存活且 `DecisionSlot` 为空（决策点）时生效；行动执行中或技能参数未就绪则忽略。
pub(crate) fn arm_skill_system(
    mut armed: MessageReader<ArmSkill>,
    players: Query<(Entity, &ActiveSkills, &DecisionSlot), (With<Player>, Without<Dead>)>,
    instances: Query<TalentParts>,
    mut aim: ResMut<AimState>,
    mut casts: MessageWriter<PlayerCastIntent>,
    mut cancels: MessageWriter<CancelPath>,
) {
    for request in armed.read() {
        let Ok((actor, active, slot)) = players.single() else {
            continue;
        };
        if !slot.is_empty() {
            continue;
        }
        // 空槽没有实例：按下不产生任何意图（HUD 显示为暗格）。
        let Some(instance) = active.slot(request.slot) else {
            continue;
        };
        // 实例参数还没 apply 完时 `TalentParts` 不成立：忽略，下一帧可重试。
        let Ok(parts) = instances.get(instance) else {
            continue;
        };
        if parts.targeting_spec().mode == Targeting::SelfCast {
            casts.write(PlayerCastIntent {
                slot: request.slot,
                at: None,
            });
        } else {
            aim.0 = Some(Aim { slot: request.slot });
            // 进入瞄准即手动操作：取消正在跟随的点击移动路径。
            cancels.write(CancelPath { actor });
        }
    }
}

/// 瞄准中的鼠标：左键确认（写施法意图），右键取消。
///
/// 指针在 HUD 上时整帧忽略鼠标：点技能格/面板既不能确认施法，也不顺手取消瞄准（UI-06）。
pub(crate) fn aim_pointer_system(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    cursor: Res<CursorTile>,
    pointer: Res<PointerState>,
    mut aim: ResMut<AimState>,
    mut selection: ResMut<Selection>,
    players: Query<(&ActiveSkills, &Footprint), (With<Player>, Without<Dead>)>,
    instances: Query<TalentParts>,
    hostiles: Query<(Entity, &Faction, &Footprint, PoolView<combat::Health>)>,
    mut casts: MessageWriter<PlayerCastIntent>,
    mut log: ResMut<CombatLog>,
) {
    let Some(aimed) = aim.0 else {
        return;
    };
    let Some(mouse) = mouse else {
        return;
    };
    if pointer.over_ui {
        return;
    }
    if mouse.just_pressed(MouseButton::Right) {
        aim.0 = None;
        return;
    }
    if !mouse.just_pressed(MouseButton::Left) {
        return;
    }
    let Ok((active, footprint)) = players.single() else {
        return;
    };
    let Some(cursor_pos) = cursor.0 else {
        return;
    };
    let Some(instance) = active.slot(aimed.slot) else {
        return;
    };
    let Ok(parts) = instances.get(instance) else {
        return;
    };
    if chebyshev(footprint.origin, cursor_pos) > parts.targeting_spec().range {
        log.push(LogKind::Info, "Out of range");
        return;
    }
    // 光标格上的敌对单位写进 Selection：确认时"点谁打谁"，而不是回退到最近敌人。
    for (entity, faction, target_footprint, health) in &hostiles {
        if target_footprint.origin == cursor_pos && hostile_alive(faction, &health) {
            selection.selected = Some(entity);
            break;
        }
    }
    casts.write(PlayerCastIntent {
        slot: aimed.slot,
        at: Some(cursor_pos),
    });
    aim.0 = None;
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use combat::time::DecisionSlot;
    use combat_rules::components::Faction;
    use combat_rules::vitals::fixed_health;
    use spatial::{Footprint, TilePos};
    use talent::{TalentTargeting, Targeting, TargetingSpec};

    use super::{AimState, aim_pointer_system, arm_skill_system};
    use crate::gameplay::{ArmSkill, CancelPath, PlayerCastIntent};
    use crate::input::{CursorTile, PointerState};
    use app_core::{ActiveSkills, CombatLog, Player, Selection};

    fn test_app(mode: Targeting, range: u32) -> App {
        let mut app = App::new();
        app.init_resource::<AimState>()
            .init_resource::<CursorTile>()
            .init_resource::<PointerState>()
            .init_resource::<Selection>()
            .init_resource::<CombatLog>()
            .insert_resource(ButtonInput::<MouseButton>::default())
            .add_message::<ArmSkill>()
            .add_message::<CancelPath>()
            .add_message::<PlayerCastIntent>()
            .add_systems(Update, (arm_skill_system, aim_pointer_system).chain());
        let player = app
            .world_mut()
            .spawn((
                Player,
                DecisionSlot::empty(),
                Footprint::single(TilePos::new(0, 0)),
            ))
            .id();
        let first = combat_rules::combat::spawn_talent_instance(
            app.world_mut(),
            player,
            "test_skill",
            TalentTargeting(TargetingSpec {
                mode,
                range,
                ..Default::default()
            }),
        );
        let second = combat_rules::combat::spawn_talent_instance(
            app.world_mut(),
            player,
            "second_skill",
            TalentTargeting(TargetingSpec {
                mode,
                range,
                ..Default::default()
            }),
        );
        let mut slots = [None; app_core::MAX_ACTIVE_SKILLS];
        slots[0] = Some(first);
        slots[1] = Some(second);
        app.world_mut()
            .entity_mut(player)
            .insert(ActiveSkills::new(slots));
        app
    }

    fn aim_slot(app: &App) -> Option<usize> {
        app.world().resource::<AimState>().0.map(|aim| aim.slot)
    }

    fn drain_casts(app: &mut App) -> Vec<PlayerCastIntent> {
        app.world_mut()
            .resource_mut::<Messages<PlayerCastIntent>>()
            .drain()
            .collect()
    }

    fn press(app: &mut App, button: MouseButton) {
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(button);
    }

    fn set_cursor(app: &mut App, at: TilePos) {
        app.world_mut().resource_mut::<CursorTile>().0 = Some(at);
    }

    #[test]
    fn skill_key_enters_aim_without_casting() {
        let mut app = test_app(Targeting::Unit, 3);
        app.world_mut().write_message(ArmSkill { slot: 0 });
        app.update();
        assert_eq!(aim_slot(&app), Some(0), "技能键应进入瞄准态");
        assert!(drain_casts(&mut app).is_empty(), "进入瞄准不应产生施法意图");
    }

    #[test]
    fn left_click_confirms_and_clears_aim() {
        let mut app = test_app(Targeting::Ground, 3);
        app.world_mut().write_message(ArmSkill { slot: 0 });
        app.update();
        set_cursor(&mut app, TilePos::new(2, 0));
        press(&mut app, MouseButton::Left);
        app.update();
        assert_eq!(
            drain_casts(&mut app),
            vec![PlayerCastIntent {
                slot: 0,
                at: Some(TilePos::new(2, 0)),
            }],
            "左键应确认施法"
        );
        assert_eq!(aim_slot(&app), None, "确认后应清空瞄准态");
    }

    #[test]
    fn left_click_selects_enemy_under_cursor() {
        let mut app = test_app(Targeting::Unit, 3);
        let enemy = app
            .world_mut()
            .spawn((
                Faction::Hostile,
                fixed_health(10),
                Footprint::single(TilePos::new(2, 0)),
            ))
            .id();
        app.world_mut().write_message(ArmSkill { slot: 0 });
        app.update();
        set_cursor(&mut app, TilePos::new(2, 0));
        press(&mut app, MouseButton::Left);
        app.update();
        assert_eq!(
            app.world().resource::<Selection>().selected,
            Some(enemy),
            "光标下的敌人应写进 Selection"
        );
    }

    #[test]
    fn right_click_cancels_without_casting() {
        let mut app = test_app(Targeting::Unit, 3);
        app.world_mut().write_message(ArmSkill { slot: 0 });
        app.update();
        press(&mut app, MouseButton::Right);
        app.update();
        assert_eq!(aim_slot(&app), None, "右键应取消瞄准");
        assert!(drain_casts(&mut app).is_empty(), "取消不应产生施法意图");
    }

    #[test]
    fn arcane_click_out_of_range_stays_aiming() {
        let mut app = test_app(Targeting::Ground, 3);
        app.world_mut().write_message(ArmSkill { slot: 0 });
        app.update();
        set_cursor(&mut app, TilePos::new(5, 0));
        press(&mut app, MouseButton::Left);
        app.update();
        assert_eq!(aim_slot(&app), Some(0), "超距应留在瞄准态");
        assert!(drain_casts(&mut app).is_empty(), "超距不应施法");
        assert!(
            app.world()
                .resource::<CombatLog>()
                .lines
                .iter()
                .any(|line| line.text == "Out of range"),
            "超距应提示 Out of range"
        );
    }

    #[test]
    fn self_cast_fires_directly_without_aiming() {
        let mut app = test_app(Targeting::SelfCast, 1);
        app.world_mut().write_message(ArmSkill { slot: 0 });
        app.update();
        assert_eq!(aim_slot(&app), None, "SelfCast 不进入瞄准");
        assert_eq!(
            drain_casts(&mut app),
            vec![PlayerCastIntent { slot: 0, at: None }],
            "SelfCast 按键即施放"
        );
    }

    #[test]
    fn click_on_ui_does_not_confirm_or_cancel_aim() {
        let mut app = test_app(Targeting::Ground, 3);
        app.world_mut().write_message(ArmSkill { slot: 0 });
        app.update();
        set_cursor(&mut app, TilePos::new(2, 0));
        app.world_mut().resource_mut::<PointerState>().over_ui = true;
        press(&mut app, MouseButton::Left);
        app.update();
        assert!(drain_casts(&mut app).is_empty(), "点 UI 不得产生施法意图");
        assert_eq!(aim_slot(&app), Some(0), "点 UI 不应确认瞄准");

        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .release(MouseButton::Left);
        press(&mut app, MouseButton::Right);
        app.update();
        assert_eq!(aim_slot(&app), Some(0), "点 UI 也不应顺手取消瞄准");
    }

    #[test]
    fn aiming_switches_slot_without_casting() {
        let mut app = test_app(Targeting::Unit, 3);
        app.world_mut().write_message(ArmSkill { slot: 0 });
        app.update();
        app.world_mut().write_message(ArmSkill { slot: 1 });
        app.update();
        assert_eq!(aim_slot(&app), Some(1), "瞄准中按另一个技能键应切换槽位");
        assert!(drain_casts(&mut app).is_empty(), "切换瞄准不施法");
    }

    #[test]
    fn empty_slot_arms_nothing() {
        let mut app = test_app(Targeting::Unit, 3);
        // 2 号格以后是空槽（默认投影不足 10 条时也合法）。
        app.world_mut().write_message(ArmSkill { slot: 5 });
        app.update();
        assert_eq!(aim_slot(&app), None, "空槽按键不应进入瞄准");
        assert!(drain_casts(&mut app).is_empty(), "空槽按键不应施法");
    }
}
