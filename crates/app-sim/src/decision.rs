//! 玩家决策槽：把"一次玩家操作"变成一个可观测的 busy 窗口（M2 S3）。
//!
//! 目标（见 `docs/design/M2-action实体化-v1.md` S3）：**槽空 = 等玩家决策 → 暂停**；
//! 玩家下意图 → 填槽 → 继续推进，直到这次行动结束再清槽 → 重新暂停。
//!
//! ```text
//! Update:  决策槽 busy = 有 action | 本帧有意图
//!          → flow::collect_slot_pause 读槽 → PauseReasons.pc_slot_empty → apply_pause
//! Fixed:   意图被消费：移动/施法都由 `move_action` / content `cast_start` 生成 action 实体
//!          action 结束（despawn）→ 下一帧 Update 槽自动清空 → 暂停
//! ```
//!
//! ## 只装窗口版（`EmberEchoPlugin`）
//!
//! 这个插件**不放进 `LogicPlugin`**：headless smoke 和测试是"连续推进"驱动，
//! 没有"玩家空闲"概念；把它们也暂停会让 smoke 失去意义。窗口版由 `app` 组合根
//! 叠加本插件；headless 想验收半即时节奏时显式加 `--stg` 装它。
//!
//! 移动 action 由 [`crate::move_action`] 负责生成/回收，本模块只读 action 是否存在。

use bevy::prelude::*;
use combat::time::DecisionSlot;
use combat_rules::action::ActionOf;

use crate::flow::{PauseReasons, collect_slot_pause};
use crate::gameplay::{AppSet, Dead, MoveRequest, MoveToRequest, PlayerCastIntent};
use app_core::{ArenaState, Player};
use combat_rules::components::ActionGauge;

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
    arena: Res<ArenaState>,
    ready: Res<crate::scene::SceneReady>,
    mut players: Query<(Entity, Option<&mut DecisionSlot>), With<Player>>,
    dead: Query<(), With<Dead>>,
    actions: Query<(Entity, &ActionOf)>,
    gauges: Query<&ActionGauge>,
    mut moves: MessageReader<MoveRequest>,
    mut move_tos: MessageReader<MoveToRequest>,
    mut casts: MessageReader<PlayerCastIntent>,
    mut reasons: ResMut<PauseReasons>,
) {
    let Ok((player, slot)) = players.single_mut() else {
        return;
    };

    // 首次看到玩家：挂空槽（本帧先不暂停，下一帧起生效）。
    let Some(mut slot) = slot else {
        commands.entity(player).insert(DecisionSlot::empty());
        return;
    };

    // 场景未就绪（资产/场景 patch 还在 FixedUpdate 里补齐）时不能暂停：
    // 否则池子初始化、NPC 组件补齐都会卡住，形成"暂停等就绪、就绪等暂停"的死锁。
    if !ready.ready {
        *slot = DecisionSlot::busy(player);
        return;
    }

    // 本帧玩家下了意图（移动/路径移动/施法）：立刻填槽，让 FixedUpdate 有机会消费意图。
    // `MoveToRequest` 也必须算：槽空 → 暂停 → FixedUpdate 不跑 → 路径永远起不来。
    let intent = moves.read().next().is_some()
        || move_tos.read().next().is_some()
        || casts.read().next().is_some();
    // 战术暂停：暂停中下达移动/技能后自动恢复，行动结束再由槽空暂停。
    // 这样暂停只用于“看清再决定”，不会变成额外的操作窗口。
    if intent {
        reasons.user = false;
    }

    // 执行中：action 实体存在（移动/施法都算）。
    let action = actions
        .iter()
        .find(|(_, action_of)| action_of.0 == player)
        .map(|(entity, _)| entity);
    // 行动槽未满：时间继续推进（敌人先动），玩家还不能决策 → 填槽保持不暂停。
    let gauge_ready = gauges.get(player).map_or(true, |gauge| gauge.ready());
    let game_over = arena.cleared || arena.failed || dead.contains(player);
    // 游戏结束：填槽避免暂停；否则 action / 意图 / gauge 未满都算 busy。
    let busy = game_over || action.is_some() || intent || !gauge_ready;

    let next = if busy {
        // 槽里优先放真实 action 实体；只有意图时用玩家自己当占位。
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
    use combat::time::DecisionSlot;
    use combat_rules::action::ActionOf;

    use super::DecisionPausePlugin;
    use crate::gameplay::{MoveRequest, MoveToRequest, PlayerCastIntent};
    use crate::scene::SceneReady;
    use app_core::{ArenaState, Player};
    use combat_rules::components::ActionGauge;

    fn test_app() -> App {
        let mut app = App::new();
        app.init_resource::<Time<Virtual>>();
        app.insert_resource(Time::<Fixed>::from_hz(60.0));
        app.init_resource::<ArenaState>();
        app.init_resource::<crate::flow::PauseReasons>();
        app.insert_resource(SceneReady { ready: true });
        app.add_message::<MoveRequest>();
        app.add_message::<MoveToRequest>();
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

    fn player(app: &mut App) -> Entity {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("player")
    }

    #[test]
    fn idle_player_clears_slot() {
        let mut app = test_app();
        // 第一帧只挂槽；第二帧起空闲 → 清槽（flow 会据此暂停）。
        app.update();
        app.update();
        assert!(slot_is_empty(&mut app), "无意图/无 action 时应清槽等待决策");
    }

    #[test]
    fn move_intent_fills_slot_for_one_frame() {
        let mut app = test_app();
        app.update();
        app.update();
        let owner = player(&mut app);
        app.world_mut().write_message(MoveRequest {
            actor: owner,
            dir: spatial::TilePos::new(1, 0),
        });
        app.update();
        assert!(!slot_is_empty(&mut app), "移动意图应填槽（继续推进）");
        // 本测试没装 move_action 系统 → 没有真实 action，下一帧清槽。
        app.update();
        assert!(slot_is_empty(&mut app), "意图消费后应清槽");
    }

    #[test]
    fn move_to_intent_fills_slot_on_the_same_frame() {
        let mut app = test_app();
        app.update();
        app.update();
        let owner = player(&mut app);
        app.world_mut().write_message(MoveToRequest {
            actor: owner,
            target: spatial::TilePos::new(2, 0),
        });
        // 同一帧：Update 里就能看到意图；否则槽空 → 暂停 → FixedUpdate 不跑。
        app.update();
        assert!(
            !slot_is_empty(&mut app),
            "MoveToRequest 应与 MoveRequest 一样填槽，路径才能在 FixedUpdate 启动"
        );
    }

    #[test]
    fn existing_action_keeps_slot_busy() {
        let mut app = test_app();
        app.update();
        app.update();
        let owner = player(&mut app);
        let action = app.world_mut().spawn(ActionOf(owner)).id();

        app.update();
        assert!(!slot_is_empty(&mut app), "有执行中的 action 时应保持 busy");

        app.world_mut().entity_mut(action).despawn();
        app.update();
        assert!(slot_is_empty(&mut app), "action 结束应清槽");
    }

    #[test]
    fn gauge_not_ready_keeps_slot_busy() {
        let mut app = test_app();
        let owner = player(&mut app);
        app.world_mut().entity_mut(owner).insert(ActionGauge {
            current: value::Milli::ZERO,
            rate: value::Milli::ONE,
        });
        app.update();
        app.update();
        assert!(
            !slot_is_empty(&mut app),
            "行动槽未满时不能进入决策（时间继续）"
        );

        app.world_mut().entity_mut(owner).insert(ActionGauge {
            current: value::Milli::ONE,
            rate: value::Milli::ONE,
        });
        app.update();
        assert!(slot_is_empty(&mut app), "蓄满后应清槽等玩家决策");
    }

    #[test]
    fn tactical_pause_resumes_on_intent() {
        let mut app = test_app();
        app.update();
        app.update();
        let owner = player(&mut app);
        app.world_mut()
            .resource_mut::<crate::flow::PauseReasons>()
            .user = true;

        app.world_mut().write_message(MoveRequest {
            actor: owner,
            dir: spatial::TilePos::new(1, 0),
        });
        app.update();

        assert!(
            !app.world().resource::<crate::flow::PauseReasons>().user,
            "暂停中下达移动意图应解除用户暂停"
        );
        assert!(!slot_is_empty(&mut app), "意图应填槽，让逻辑继续");
    }

    /// 与真实暂停链路联调：槽空 → 冻结；下意图 → 解除；行动结束 → 再冻结。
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

        let owner = player(&mut app);
        let action = app.world_mut().spawn(ActionOf(owner)).id();
        app.update();
        assert!(
            !app.world().resource::<Time<Virtual>>().is_paused(),
            "有 action（推进中）时不应暂停"
        );

        app.world_mut().entity_mut(action).despawn();
        app.update();
        assert!(
            app.world().resource::<Time<Virtual>>().is_paused(),
            "action 结束后应重新等玩家决策"
        );
    }
}
