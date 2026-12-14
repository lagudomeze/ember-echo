//! 暂停原因汇总 → 单点应用（`Time<Virtual>` / `SimFlow`）。
//!
//! 对应 `docs/design/调度与暂停规范-v1.md` §4.3：暂停不是"谁先调 `pause()` 谁赢"，
//! 而是把所有理由写成标志位（[`PauseReasons`]），**由一个系统统一决定**虚拟时间状态。
//! 这样用户暂停 / 玩家待决策 / 反制威胁等各类暂停不会互相覆盖：
//!
//! ```text
//! collect_pause_reasons（gameplay） → user / threat
//! collect_slot_pause（本文件）      → pc_slot_empty
//!                 ↓
//! apply_pause（本文件）             → Time<Virtual>::pause/unpause + SimFlow
//! ```
//!
//! ## 现阶段（M2）
//!
//! 窗口版由 `DecisionPausePlugin` 维护玩家 `DecisionSlot`：槽空 → `pc_slot_empty`
//! → 暂停等决策；填槽 → 继续。headless/测试不装该插件，槽位不存在时 `pc_slot_empty`
//! 恒为 `false`（连续推进语义）。

use bevy::prelude::*;
use combat::time::{DecisionSlot, SimFlow};

use crate::gameplay::AppSet;

/// 暂停理由：任一为真 → 逻辑时间冻结。
///
/// 每个字段由各自的采集系统**每帧重算/维护**；只有 [`apply_pause`] 允许调
/// `Time<Virtual>::pause/unpause`。
#[expect(
    clippy::struct_excessive_bools,
    reason = "暂停理由是彼此独立的正交标志位，任为真即冻结；合并成 enum 反而丢失「同时为真」的信息"
)]
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PauseReasons {
    /// 玩家手动暂停（Esc）。
    pub user: bool,
    /// 玩家行动槽空 → 等决策（`DecisionSlot` 为空）。
    pub pc_slot_empty: bool,
    /// 反制威胁窗口打开，等玩家选择。
    pub threat: bool,
    /// 命中顿帧（打击感：击中瞬间冻结几十毫秒，见 [`crate::feedback`]）。
    pub hit_stop: bool,
    /// 技能书面板打开（换装时要冻结逻辑时间）。
    pub skill_book: bool,
    /// 截图工具注入演示状态后冻结逻辑时间（不显示 `PAUSED` 覆盖层）。
    ///
    /// 截图是确定性回归基线：放逻辑继续跑会让战斗日志、成就 toast、敌方施法
    /// 条随墙钟漂移，同一场景两次重拍像素差异可超过容差。只由 `--screenshot`
    /// 工具在注入后置位，正常玩法始终为 `false`。
    pub screenshot: bool,
}

impl PauseReasons {
    /// 是否有任一暂停理由。
    pub fn any(&self) -> bool {
        self.user
            || self.pc_slot_empty
            || self.threat
            || self.hit_stop
            || self.skill_book
            || self.screenshot
    }
}

/// 决策槽 / 暂停原因插件（`LogicPlugin` 的一部分）。
pub struct SimFlowPlugin;

impl Plugin for SimFlowPlugin {
    fn build(&self, app: &mut App) {
        // `SimFlow` 是资源；`Time<Virtual>` 由 TimePlugin 提供。
        app.init_resource::<PauseReasons>()
            .init_resource::<SimFlow>();
        // 排在 gameplay 的原因采集之后：同帧先写理由，再统一应用。
        app.add_systems(
            Update,
            (collect_slot_pause, collect_skill_book_pause, apply_pause)
                .chain()
                .in_set(AppSet::Pause)
                .after(crate::gameplay::collect_pause_reasons),
        );
    }
}

/// 采集"玩家行动槽空"理由：世界里有空的 `DecisionSlot` 就暂停等决策。
///
/// 没有 `DecisionSlot` 实体时（headless/纯逻辑测试）恒为 `false`。
pub(crate) fn collect_slot_pause(mut reasons: ResMut<PauseReasons>, slots: Query<&DecisionSlot>) {
    reasons.pc_slot_empty = slots.iter().any(|slot| slot.is_empty());
}

/// 采集"技能书打开"理由：换装面板冻结逻辑时间，避免边打边改配置。
fn collect_skill_book_pause(
    book: Option<Res<app_core::SkillBookState>>,
    mut reasons: ResMut<PauseReasons>,
) {
    reasons.skill_book = book
        .as_deref()
        .is_some_and(app_core::SkillBookState::is_open);
}

/// 唯一允许改虚拟时间/`SimFlow` 的系统：按汇总结果暂停或继续。
pub(crate) fn apply_pause(
    mut time: ResMut<Time<Virtual>>,
    mut flow: ResMut<SimFlow>,
    reasons: Res<PauseReasons>,
) {
    if reasons.any() {
        if !time.is_paused() {
            time.pause();
        }
        if flow.is_advancing() {
            *flow = SimFlow::Awaiting;
        }
    } else {
        if time.is_paused() {
            time.unpause();
        }
        if !flow.is_advancing() {
            *flow = SimFlow::Advancing;
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use combat::time::{DecisionSlot, SimFlow};

    use super::{PauseReasons, SimFlowPlugin};

    fn app_with_flow() -> App {
        let mut app = App::new();
        app.init_resource::<Time<Virtual>>();
        app.add_plugins(SimFlowPlugin);
        app
    }

    fn paused(app: &App) -> bool {
        app.world().resource::<Time<Virtual>>().is_paused()
    }

    #[test]
    fn empty_slot_pauses_virtual_time() {
        let mut app = app_with_flow();
        app.world_mut().spawn(DecisionSlot::empty());

        app.update();

        assert_eq!(
            *app.world().resource::<SimFlow>(),
            SimFlow::Awaiting,
            "槽位为空应进入等待玩家决策"
        );
        assert!(paused(&app), "槽位为空应暂停虚拟时间");
        assert!(
            app.world().resource::<PauseReasons>().pc_slot_empty,
            "应记录 pc_slot_empty 理由"
        );
    }

    #[test]
    fn busy_slot_keeps_advancing() {
        let mut app = app_with_flow();
        let action = app.world_mut().spawn_empty().id();
        app.world_mut().spawn(DecisionSlot::busy(action));

        app.update();

        assert_eq!(*app.world().resource::<SimFlow>(), SimFlow::Advancing);
        assert!(!paused(&app), "槽位被 action 占用时应继续推进");
    }

    #[test]
    fn filling_slot_resumes_without_manual_resume_call() {
        let mut app = app_with_flow();
        let action = app.world_mut().spawn_empty().id();
        let player = app.world_mut().spawn(DecisionSlot::empty()).id();

        app.update();
        assert!(paused(&app));

        // 玩家决定执行 action：填槽即可；`apply_pause` 自己会解除暂停。
        app.world_mut()
            .entity_mut(player)
            .insert(DecisionSlot::busy(action));

        app.update();
        assert_eq!(*app.world().resource::<SimFlow>(), SimFlow::Advancing);
        assert!(!paused(&app));
    }

    #[test]
    fn user_pause_survives_slot_filling() {
        let mut app = app_with_flow();
        let action = app.world_mut().spawn_empty().id();
        app.world_mut().spawn(DecisionSlot::busy(action));
        app.world_mut().resource_mut::<PauseReasons>().user = true;

        app.update();
        assert!(paused(&app), "用户暂停（Esc）不能因为槽非空被解除");
    }

    #[test]
    fn screenshot_reason_freezes_without_manual_pause() {
        let mut app = app_with_flow();
        app.world_mut().resource_mut::<PauseReasons>().screenshot = true;

        app.update();

        assert!(paused(&app), "截图冻结应暂停虚拟时间");
        assert!(
            !app.world().resource::<PauseReasons>().user,
            "截图冻结不能被当成玩家手动暂停（HUD 会误显示 PAUSED）"
        );
        assert!(
            app.world().resource::<PauseReasons>().screenshot,
            "截图冻结理由应保持置位"
        );
    }

    #[test]
    fn threat_reason_pauses_until_cleared() {
        let mut app = app_with_flow();
        let action = app.world_mut().spawn_empty().id();
        app.world_mut().spawn(DecisionSlot::busy(action));
        app.world_mut().resource_mut::<PauseReasons>().threat = true;

        app.update();
        assert!(paused(&app), "反制威胁应暂停");

        app.world_mut().resource_mut::<PauseReasons>().threat = false;
        app.update();
        assert!(!paused(&app), "威胁解除后应继续");
    }
}
