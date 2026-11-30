//! 决策槽 → 模拟推进状态（`timeline::SimFlow`）接线路。
//!
//! 暂停不是排出来的，而是由状态推导：玩家身上挂 [`timeline::DecisionSlot`]，
//! **槽位为空 = 需要玩家决策 → `Time<Virtual>` 暂停**；action 开始后填槽 → 继续推进。
//!
//! ## M1 现状
//!
//! M1 还没有 action 实体化，玩家实体**不挂** `DecisionSlot`，所以本插件对现有关卡是
//! 空操作（不会暂停）。它先把机制接到 `App` 上并由单测覆盖：
//!
//! - 槽空 → `SimFlow::Awaiting` + `Time<Virtual>` 暂停；
//! - 填槽 + `timeline::resume` → 恢复推进。
//!
//! M2 接入 action 实体后，只需在玩家生成时插 [`timeline::DecisionSlot::empty()`]，
//! 并在 action 开始/结束时填/清槽——不需要再改这里的调度。
//!
//! ## 与反应窗口暂停的关系
//!
//! 反应窗口（`gameplay::pause_for_react_window`）自己调用 `Time<Virtual>::pause/unpause`，
//! 与 `SimFlow` 是两条独立通道；M1 没有 `DecisionSlot` 实体，两者不会互相覆盖。
//! M2 接 action 时要把两条通道合并成"任一理由暂停"的单一状态，避免一方 unpause 覆盖另一方。

use bevy::prelude::*;
use timeline::SimFlow;

use crate::gameplay::AppSet;

/// 决策槽 / 模拟推进状态插件（`LogicPlugin` 的一部分）。
pub struct SimFlowPlugin;

impl Plugin for SimFlowPlugin {
    fn build(&self, app: &mut App) {
        // `SimFlow` 是资源；`Time<Virtual>` 由 `DefaultPlugins`/`MinimalPlugins` 的 TimePlugin 提供。
        app.init_resource::<SimFlow>();
        // 排在 `AppSet::Pause`（Input 之后）：同一帧玩家意图可以先填槽，再决定是否暂停。
        app.add_systems(
            Update,
            timeline::pause_when_slot_empty.in_set(AppSet::Pause),
        );
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use timeline::{DecisionSlot, SimFlow, pause_when_slot_empty, resume};

    use super::SimFlowPlugin;

    fn app_with_flow() -> App {
        let mut app = App::new();
        app.init_resource::<Time<Virtual>>();
        app.add_plugins(SimFlowPlugin);
        app
    }

    #[test]
    fn empty_slot_pauses_virtual_time() {
        let mut app = app_with_flow();
        let action = app.world_mut().spawn_empty().id();
        let player = app.world_mut().spawn(DecisionSlot::empty()).id();

        app.update();

        assert_eq!(
            *app.world().resource::<SimFlow>(),
            SimFlow::Awaiting,
            "槽位为空应进入等待玩家决策"
        );
        assert!(
            app.world().resource::<Time<Virtual>>().is_paused(),
            "槽位为空应暂停虚拟时间"
        );
        // 引用实体避免未使用变量；也确认槽语义是"等某个 action"。
        assert_eq!(DecisionSlot::busy(action).action(), Some(action));
        let _ = player;
    }

    #[test]
    fn busy_slot_keeps_advancing() {
        let mut app = app_with_flow();
        let action = app.world_mut().spawn_empty().id();
        app.world_mut().spawn(DecisionSlot::busy(action));
        assert!(!app.world().resource::<Time<Virtual>>().is_paused());

        app.update();

        assert_eq!(*app.world().resource::<SimFlow>(), SimFlow::Advancing);
        assert!(
            !app.world().resource::<Time<Virtual>>().is_paused(),
            "槽位被 action 占用时应继续推进"
        );
    }

    #[test]
    fn resume_after_filling_slot_continues() {
        let mut app = app_with_flow();
        app.add_systems(Update, pause_when_slot_empty);
        let action = app.world_mut().spawn_empty().id();
        let player = app.world_mut().spawn(DecisionSlot::empty()).id();

        app.update();
        assert!(app.world().resource::<Time<Virtual>>().is_paused());

        // 玩家决定执行 action：填槽 + 恢复推进。
        app.world_mut()
            .entity_mut(player)
            .insert(DecisionSlot::busy(action));
        app.world_mut()
            .resource_scope::<SimFlow, _>(|world, mut flow| {
                let mut time = world.resource_mut::<Time<Virtual>>();
                resume(&mut flow, &mut time);
            });

        app.update();
        assert_eq!(*app.world().resource::<SimFlow>(), SimFlow::Advancing);
        assert!(!app.world().resource::<Time<Virtual>>().is_paused());
    }
}
