//! 玩家决策槽：把"一次玩家操作"变成一个可观测的 busy 窗口（M2 S3）。
//!
//! 目标（见 `docs/design/M2-action实体化-v1.md` S3）：**槽空 = 等玩家决策 → 暂停**；
//! 玩家下意图 → 填槽 → 继续推进，直到这次行动结束再清槽 → 重新暂停。
//!
//! ```text
//! Update:  决策槽 busy = 有 action | 本帧有意图 | 移动 busy 窗口未结束
//!          → flow::collect_slot_pause 读槽 → PauseReasons.pc_slot_empty → apply_pause
//! Fixed:   意图被 content 消费（移动/施法），施法生成 action 实体
//! ```
//!
//! ## 只装窗口版（`EmberEchoPlugin`）
//!
//! 这个插件**不放进 `LogicPlugin`**：headless smoke 和测试是"连续推进"驱动，
//! 没有"玩家空闲"概念；把它们也暂停会让 smoke 失去意义。窗口版由 `app` 组合根
//! 叠加本插件，人类玩家不按键时时间冻结，按键后才推进一步（半即时节奏）。
//!
//! ## M1 的移动没有 action 实体
//!
//! 移动仍走 `MoveRequest → apply_moves` 的即时一格；这里用一个常数 busy 窗口
//! （[`MOVE_ACTION_SECS`]）模拟"这次移动要花时间"，期间敌人可以行动。
//! 等 M2 把移动也做成 action 实体后，这个窗口会被真实 action 的 `ends_at` 取代。

use core::time::Duration;

use bevy::prelude::*;
use timeline::DecisionSlot;

use crate::flow::collect_slot_pause;
use crate::gameplay::{AppSet, Dead, MoveRequest, PlayerCastIntent};
use app_core::{ArenaState, Player};
use content::action::ActionOf;

/// 一次移动占用的逻辑时间（秒）：期间敌人可以行动，结束后重新等玩家决策。
///
/// v1 固定值；等行动槽/速度机制接入后改成按速度计算。
pub const MOVE_ACTION_SECS: f32 = 0.25;

/// 移动 busy 窗口（挂在玩家身上；到期后清槽暂停）。
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct MoveAction {
    /// 窗口结束的绝对模拟时刻。
    pub ends_at: Duration,
}

/// 窗口版专用的决策槽插件（见模块文档：不要加进 `LogicPlugin`）。
pub struct DecisionPausePlugin;

impl Plugin for DecisionPausePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            player_decision_slot_system
                .in_set(AppSet::Pause)
                .before(collect_slot_pause),
        );
    }
}

/// 维护玩家 `DecisionSlot`：有"待执行/执行中"的工作就填槽，全部结束就清槽。
#[expect(
    clippy::too_many_arguments,
    reason = "决策槽要同时看玩家/行动/意图/竞技场状态，参数显式展开"
)]
fn player_decision_slot_system(
    mut commands: Commands,
    time: Res<Time<Fixed>>,
    arena: Res<ArenaState>,
    mut players: Query<(Entity, Option<&mut DecisionSlot>, Option<&mut MoveAction>), With<Player>>,
    dead: Query<(), With<Dead>>,
    actions: Query<(Entity, &ActionOf)>,
    mut moves: MessageReader<MoveRequest>,
    mut casts: MessageReader<PlayerCastIntent>,
) {
    let Ok((player, slot, move_action)) = players.single_mut() else {
        return;
    };
    let now = time.elapsed();

    // 首次看到玩家：挂空槽（本帧先不暂停，下一帧起生效）。
    let Some(mut slot) = slot else {
        commands.entity(player).insert(DecisionSlot::empty());
        return;
    };

    // 移动窗口过期就摘掉。
    let mut moving = false;
    if let Some(move_action) = move_action {
        if now < move_action.ends_at {
            moving = true;
        } else {
            commands.entity(player).remove::<MoveAction>();
        }
    }

    // 本帧玩家下了意图（移动/施法）。移动额外开一个 busy 窗口；
    // 施法交给 content 生成 action 实体，action 存在期间保持 busy。
    let move_intent = moves.read().next().is_some();
    let cast_intent = casts.read().next().is_some();
    if move_intent {
        commands.entity(player).insert(MoveAction {
            ends_at: now + Duration::from_secs_f32(MOVE_ACTION_SECS),
        });
    }

    let action = actions
        .iter()
        .find(|(_, action_of)| action_of.0 == player)
        .map(|(entity, _)| entity);
    let game_over = arena.cleared || arena.failed || dead.contains(player);
    let busy = !game_over && (action.is_some() || moving || move_intent || cast_intent);

    let next = if busy {
        // 槽里优先放真实 action 实体；没有（移动窗口/施法意图）就放玩家自己当占位。
        DecisionSlot::busy(action.unwrap_or(player))
    } else {
        DecisionSlot::empty()
    };
    if *slot != next {
        *slot = next;
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use timeline::DecisionSlot;

    use super::{DecisionPausePlugin, MOVE_ACTION_SECS};
    use crate::gameplay::{MoveRequest, PlayerCastIntent};
    use app_core::{ArenaState, Player};

    fn test_app() -> App {
        let mut app = App::new();
        app.init_resource::<Time<Virtual>>();
        app.insert_resource(Time::<Fixed>::from_hz(60.0));
        app.init_resource::<ArenaState>();
        app.add_message::<MoveRequest>();
        app.add_message::<PlayerCastIntent>();
        app.add_plugins(DecisionPausePlugin);
        app.world_mut().spawn((Player, DecisionSlot::empty()));
        app
    }

    fn slot_is_empty(app: &mut App) -> bool {
        let mut query = app.world_mut().query::<&DecisionSlot>();
        query
            .iter(app.world())
            .next()
            .is_some_and(|slot| slot.is_empty())
    }

    #[test]
    fn idle_player_stays_paused_after_settling() {
        let mut app = test_app();
        // 第一帧只挂槽；第二帧起空闲 → 清槽（flow 会据此暂停）。
        app.update();
        app.update();
        assert!(slot_is_empty(&mut app), "无意图/无 action 时应清槽等待决策");
    }

    #[test]
    fn move_intent_fills_slot_for_the_busy_window() {
        let mut app = test_app();
        app.update();
        app.update();

        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("player")
        };
        app.world_mut().write_message(MoveRequest {
            actor: player,
            dir: spatial::TilePos::new(1, 0),
        });
        app.update();
        assert!(!slot_is_empty(&mut app), "移动意图应填槽（继续推进）");

        // 窗口结束后重新清槽（推进超过 MOVE_ACTION_SECS）。
        let step = std::time::Duration::from_secs_f32(MOVE_ACTION_SECS)
            + std::time::Duration::from_millis(50);
        let mut fixed = app.world_mut().resource_mut::<Time<Fixed>>();
        fixed.advance_by(step);
        app.update();
        assert!(slot_is_empty(&mut app), "移动 busy 窗口结束后应清槽");
    }

    /// 与真实暂停链路联调：槽空 → 冻结；下意图 → 解除；窗口过完 → 再冻结。
    #[test]
    fn decision_slot_drives_pause_round_trip() {
        let mut app = test_app();
        app.add_plugins(crate::flow::SimFlowPlugin);
        app.update();
        app.update();
        assert!(
            app.world().resource::<Time<Virtual>>().is_paused(),
            "空闲时应由 pc_slot_empty 冻结逻辑时间"
        );

        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("player")
        };
        app.world_mut().write_message(MoveRequest {
            actor: player,
            dir: spatial::TilePos::new(1, 0),
        });
        app.update();
        assert!(
            !app.world().resource::<Time<Virtual>>().is_paused(),
            "下意图后应解除暂停推进"
        );

        // 推进超过移动 busy 窗口 → 重新冻结。
        let step = std::time::Duration::from_secs_f32(MOVE_ACTION_SECS)
            + std::time::Duration::from_millis(50);
        app.world_mut()
            .resource_mut::<Time<Fixed>>()
            .advance_by(step);
        app.update();
        assert!(
            app.world().resource::<Time<Virtual>>().is_paused(),
            "移动窗口结束后应重新等玩家决策"
        );
    }

    #[test]
    fn cast_intent_fills_slot_for_one_step() {
        let mut app = test_app();
        app.update();
        app.update();
        app.world_mut()
            .write_message(PlayerCastIntent { slot: 0, at: None });
        app.update();
        assert!(!slot_is_empty(&mut app), "施法意图应填槽");
        // 没有真实 action（本测试没装 content）→ 下一帧清槽。
        app.update();
        assert!(slot_is_empty(&mut app), "施法意图被消费后应清槽");
    }
}
