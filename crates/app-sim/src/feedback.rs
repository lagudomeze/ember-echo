//! 打击反馈：顿帧（hit stop）——命中瞬间冻结逻辑时间几十毫秒，让"打中了"有重量。
//!
//! 顿帧是**暂停理由**之一（与用户暂停/待决策/反制威胁并列，见
//! [`crate::flow::PauseReasons`]）：命中时把 [`HitStop::remaining`] 设成几十毫秒，
//! `flow::apply_pause` 暂停 `Time<Virtual>`；时间一到自动解除。
//!
//! ## 为什么用 `Time<Real>` 计时
//!
//! 顿帧期间 `Time<Virtual>` 被暂停，`Time<Fixed>` 不再推进——用模拟时间计时会
//! **永远醒不过来**。所以剩余时间按**真实时间**（`Time<Real>`）递减：
//! 窗口版跟着墙钟走，无头版由 `TimeUpdateStrategy` 驱动，行为一致且可复现。
//!
//! ## 数值口径（游戏手感）
//!
//! | 事件 | 顿帧 |
//! |---|---|
//! | 普通命中 | 45ms（约 3 帧） |
//! | 暴击 | 100ms（约 6 帧，强调） |
//! | 未命中（MISS） | 0（空挥不能有打击感） |
//!
//! 多次命中取**最大值**而不是累加：多段伤害同时结算时不会冻成幻灯片。

use bevy::prelude::*;
use combat_rules::combat::systems::DamageApplied;

/// 普通命中的顿帧时长（秒）。
pub const HIT_STOP_SECS: f32 = 0.045;
/// 暴击的顿帧时长（秒）。
pub const CRIT_HIT_STOP_SECS: f32 = 0.10;

/// 顿帧剩余时间（真实秒）。`remaining > 0` 时作为暂停理由生效。
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq)]
pub struct HitStop {
    /// 剩余真实秒数（0 = 不顿帧）。
    pub remaining: f32,
}

impl HitStop {
    /// 请求顿帧：取较大值（不累加，避免多段伤害把画面冻住）。
    pub fn trigger(&mut self, seconds: f32) {
        if seconds.is_finite() && seconds > 0.0 {
            self.remaining = self.remaining.max(seconds);
        }
    }

    /// 是否仍在顿帧中。
    pub fn active(self) -> bool {
        self.remaining > 0.0
    }
}

/// 顿帧的采集 / 计时 / 暂停理由（由 [`crate::flow::SimFlowPlugin`] 统一排进 `AppSet::Pause`）。
pub struct FeedbackPlugin;

impl Plugin for FeedbackPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HitStop>();
        // 排在 `apply_pause` 之前：同帧先采集顿帧/写理由，再统一应用暂停。
        app.add_systems(
            Update,
            (feed_hit_stop, tick_hit_stop, collect_hit_stop_pause)
                .chain()
                .in_set(crate::gameplay::AppSet::Pause)
                .before(crate::flow::apply_pause),
        );
    }
}

/// `DamageApplied` → 触发顿帧。未命中不触发；暴击更重。
pub(crate) fn feed_hit_stop(mut stop: ResMut<HitStop>, mut applied: MessageReader<DamageApplied>) {
    for event in applied.read() {
        if !event.hit {
            continue;
        }
        let seconds = if event.crit {
            CRIT_HIT_STOP_SECS
        } else {
            HIT_STOP_SECS
        };
        stop.trigger(seconds);
    }
}

/// 按真实时间递减剩余顿帧。
pub(crate) fn tick_hit_stop(real: Res<Time<Real>>, mut stop: ResMut<HitStop>) {
    if stop.remaining <= 0.0 {
        return;
    }
    stop.remaining = (stop.remaining - real.delta_secs()).max(0.0);
}

/// 把"是否顿帧中"写进暂停理由（`apply_pause` 是唯一执行点）。
pub(crate) fn collect_hit_stop_pause(
    mut reasons: ResMut<crate::flow::PauseReasons>,
    stop: Res<HitStop>,
) {
    reasons.hit_stop = stop.active();
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use bevy::time::TimeUpdateStrategy;
    use combat_rules::combat::systems::{DamageApplied, build_world};
    use value::Milli;

    use super::{CRIT_HIT_STOP_SECS, FeedbackPlugin, HIT_STOP_SECS, HitStop};

    fn app_with_hit_stop() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.insert_resource(Time::<Fixed>::from_hz(60.0));
        app.insert_resource(TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_secs_f64(1.0 / 60.0),
        ));
        app.init_resource::<crate::flow::PauseReasons>();
        app.add_message::<DamageApplied>();
        app.add_plugins(FeedbackPlugin);
        app
    }

    #[test]
    fn trigger_takes_max_not_sum() {
        let mut stop = HitStop::default();
        stop.trigger(HIT_STOP_SECS);
        stop.trigger(CRIT_HIT_STOP_SECS);
        assert_eq!(stop.remaining, CRIT_HIT_STOP_SECS, "多段命中取最大值");
        stop.trigger(0.0);
        assert_eq!(stop.remaining, CRIT_HIT_STOP_SECS, "0 秒不应改变");
        stop.trigger(f32::NAN);
        assert_eq!(stop.remaining, CRIT_HIT_STOP_SECS, "非有限值应忽略");
    }

    #[test]
    fn hit_stop_expires_in_real_time() {
        let mut app = app_with_hit_stop();
        app.world_mut()
            .resource_mut::<HitStop>()
            .trigger(HIT_STOP_SECS);

        // 45ms ≈ 3 帧；走 4 帧后必须归零（否则会永久冻结）。
        for _ in 0..4 {
            app.update();
        }
        assert_eq!(
            app.world().resource::<HitStop>().remaining,
            0.0,
            "顿帧应在真实时间内走完"
        );
        assert!(!app.world().resource::<HitStop>().active());
        assert!(
            !app.world().resource::<crate::flow::PauseReasons>().hit_stop,
            "顿帧结束后暂停理由应清除"
        );
    }

    #[test]
    fn hit_stop_sets_pause_reason_while_active() {
        let mut app = app_with_hit_stop();
        app.world_mut()
            .resource_mut::<HitStop>()
            .trigger(CRIT_HIT_STOP_SECS);
        app.update();
        assert!(
            app.world().resource::<crate::flow::PauseReasons>().hit_stop,
            "顿帧期间应写入暂停理由（由 apply_pause 冻结逻辑时间）"
        );
    }

    #[test]
    fn feed_reads_damage_events() {
        let mut world = build_world();
        world.init_resource::<HitStop>();
        let mut schedule = Schedule::default();
        schedule.add_systems(super::feed_hit_stop);
        let target = world.spawn_empty().id();

        world.write_message(DamageApplied {
            source: None,
            damage_type: None,
            target,
            amount: Milli::from_int(10),
            hit: true,
            crit: false,
            direct: true,
        });
        schedule.run(&mut world);
        assert_eq!(world.resource::<HitStop>().remaining, HIT_STOP_SECS);

        // 暴击更重。
        world.write_message(DamageApplied {
            source: None,
            damage_type: None,
            target,
            amount: Milli::from_int(30),
            hit: true,
            crit: true,
            direct: true,
        });
        schedule.run(&mut world);
        assert_eq!(world.resource::<HitStop>().remaining, CRIT_HIT_STOP_SECS);

        // 未命中不触发（数值不变）。
        world.resource_mut::<HitStop>().remaining = 0.0;
        world.write_message(DamageApplied {
            source: None,
            damage_type: None,
            target,
            amount: Milli::ZERO,
            hit: false,
            crit: false,
            direct: true,
        });
        schedule.run(&mut world);
        assert_eq!(world.resource::<HitStop>().remaining, 0.0, "MISS 不应顿帧");
    }
}
