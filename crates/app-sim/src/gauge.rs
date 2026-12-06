//! 行动槽（gauge）的运行时：行动单位按速度累积"行动力"，蓄满才能行动（M2 行动节奏）。
//!
//! ```text
//! Update:      ensure_action_gauges（所有带 Footprint 的单位挂槽，rate 由 CombatStats.speed 缩放）
//! FixedUpdate: current += rate × dt（暂停时不跑）→ 上限 1.0
//!              有 action 且槽满 → 消耗一格（一次行动消耗一次行动力）
//! 决策槽:      gauge 未满 → DecisionSlot 保持 busy（时间继续、敌人先动）
//!              gauge 蓄满且无 action → 槽空 → 暂停等玩家决策
//! ```
//!
//! 组件定义在 `combat-rules::action_gauge`（表现层 HUD 也读它，不必依赖本 crate）；
//! v1：固定 1s 蓄满（[`combat_rules::components::ActionGauge`] / `FILL_SECONDS`），
//! 速度机制正式接入后改成"按速度计算蓄满时间"。
//!
//! 本模块只管**节奏**，不含战斗结算。AI 在 `ai::ai_decide_system` 里按同一规则节流。

use app_core::{PERFECT_WINDOW_SECS, PerfectTiming};
use bevy::prelude::*;
use combat_rules::action::ActionOf;
use combat_rules::components::{ActionGauge, CombatStats};
use combat_rules::effects::Frozen;
use spatial::Footprint;
use value::Milli;

/// 行动槽插件：挂到 `LogicPlugin`（headless/窗口共用；暂停由 `Time<Fixed>` 自然停摆）。
pub struct GaugePlugin;

impl Plugin for GaugePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            ensure_action_gauges.in_set(crate::gameplay::AppSet::Input),
        )
        .add_systems(
            FixedUpdate,
            (tick_action_gauges, consume_gauges_on_action).chain(),
        )
        .init_resource::<GaugeTiming>()
        .add_message::<PerfectTiming>()
        .add_systems(Update, (stamp_player_ready, detect_perfect).chain());
    }
}

/// 给所有行动单位补一个 `ActionGauge`（玩家/敌人/召唤物都有 `Footprint`）。
fn ensure_action_gauges(
    mut commands: Commands,
    units: Query<
        (Entity, Option<&CombatStats>),
        (
            With<Footprint>,
            Without<ActionGauge>,
            Without<app_core::SnareTrap>,
        ),
    >,
) {
    for (entity, stats) in &units {
        let speed = stats.map_or(1.0, |stats| stats.speed);
        // 陷阱是"地面物件"不是行动单位；`try_insert` 兜底实体同帧被清理的情况。
        commands
            .entity(entity)
            .try_insert(ActionGauge::for_speed(speed));
    }
}

/// 按速度累积行动力；暂停（`Time<Virtual>`）时 FixedUpdate 不跑，因此自然冻结。
fn tick_action_gauges(time: Res<Time<Fixed>>, mut gauges: Query<(&mut ActionGauge, Has<Frozen>)>) {
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    for (mut gauge, frozen) in &mut gauges {
        // 冻结/控制中不累积行动力。
        if frozen {
            continue;
        }
        let gain = Milli::from_f32(gauge.rate.to_f32() * dt);
        gauge.current = (gauge.current + gain).min(Milli::ONE);
    }
}

/// 有 action 且槽满 → 消耗一格（一次行动消耗一次行动力）。
fn consume_gauges_on_action(actions: Query<&ActionOf>, mut gauges: Query<&mut ActionGauge>) {
    for action_of in &actions {
        let Ok(mut gauge) = gauges.get_mut(action_of.0) else {
            continue;
        };
        if gauge.ready() {
            gauge.consume();
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use combat_rules::components::ActionGauge;
    use value::Milli;

    use super::GaugePlugin;

    fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.insert_resource(Time::<Fixed>::from_hz(60.0));
        app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_secs_f64(1.0 / 60.0),
        ));
        // `detect_perfect` 读这两条消息；无头测试 App 里要显式注册。
        app.add_message::<combat_rules::combat::cast::CastStarted>()
            .add_message::<crate::gameplay::MoveRequest>();
        app.add_plugins(GaugePlugin);
        app
    }

    #[test]
    fn gauge_fills_to_full_within_fill_seconds() {
        let mut app = test_app();
        let unit = app
            .world_mut()
            .spawn((
                spatial::Footprint::single(spatial::TilePos::new(0, 0)),
                ActionGauge::default(),
            ))
            .id();
        // 60 步 ≈ 1s → 蓄满。
        for _ in 0..61 {
            app.update();
        }
        let gauge = app.world().get::<ActionGauge>(unit).expect("gauge");
        assert!(gauge.ready(), "1 秒后应蓄满，实际 {:?}", gauge.current);
    }

    #[test]
    fn action_consumes_full_gauge() {
        let mut app = test_app();
        app.update(); // 预热：让固定步调度器开始累积时间
        let unit = app
            .world_mut()
            .spawn((
                spatial::Footprint::single(spatial::TilePos::new(0, 0)),
                ActionGauge {
                    current: Milli::ONE,
                    rate: Milli::ONE,
                },
            ))
            .id();
        app.world_mut().spawn(combat_rules::action::ActionOf(unit));
        app.update();
        let gauge = app.world().get::<ActionGauge>(unit).expect("gauge");
        assert_eq!(gauge.current, Milli::ZERO, "行动应消耗一整格");
    }

    #[test]
    fn ensure_system_attaches_gauge_to_units() {
        let mut app = test_app();
        app.world_mut()
            .spawn(spatial::Footprint::single(spatial::TilePos::new(0, 0)));
        app.update();
        let mut query = app.world_mut().query::<&ActionGauge>();
        assert_eq!(query.iter(app.world()).count(), 1, "单位应自动挂行动槽");
    }

    #[test]
    fn frozen_unit_gauge_does_not_fill() {
        let mut app = test_app();
        let unit = app
            .world_mut()
            .spawn((
                spatial::Footprint::single(spatial::TilePos::new(0, 0)),
                ActionGauge::default(),
                combat_rules::effects::Frozen,
            ))
            .id();
        for _ in 0..61 {
            app.update();
        }
        let gauge = app.world().get::<ActionGauge>(unit).expect("gauge");
        assert_eq!(gauge.current, Milli::ZERO, "冻结中不应累积行动槽");
    }

    #[test]
    fn faster_unit_fills_sooner() {
        let mut app = test_app();
        let fast = app
            .world_mut()
            .spawn((
                spatial::Footprint::single(spatial::TilePos::new(0, 0)),
                ActionGauge::for_speed(2.0),
            ))
            .id();
        let slow = app
            .world_mut()
            .spawn((
                spatial::Footprint::single(spatial::TilePos::new(1, 0)),
                ActionGauge::for_speed(0.5),
            ))
            .id();
        // 0.6s ≈ 37 步：速度 2 已蓄满，速度 0.5 只到 30%。
        for _ in 0..37 {
            app.update();
        }
        let fast_gauge = app.world().get::<ActionGauge>(fast).expect("fast gauge");
        let slow_gauge = app.world().get::<ActionGauge>(slow).expect("slow gauge");
        assert!(fast_gauge.ready(), "速度 2 应在 0.5s 蓄满");
        assert!(!slow_gauge.ready(), "速度 0.5 需要 2s 才满");
        assert!(
            fast_gauge.current > slow_gauge.current,
            "速度快的单位行动槽应更满"
        );
    }
}

/// 玩家行动槽"刚蓄满"的（真实）时刻，用于判定 PERFECT 出手。
#[derive(Resource, Debug, Default)]
pub struct GaugeTiming {
    /// 蓄满时刻（`Time<Real>` 秒）；`None` = 还没蓄满过/已奖励过。
    pub player_ready_at: Option<f64>,
}

/// 检测玩家行动槽从"未满"到"蓄满"的上升沿，记录时刻。
fn stamp_player_ready(
    real: Res<Time<Real>>,
    mut timing: ResMut<GaugeTiming>,
    players: Query<&ActionGauge, With<app_core::Player>>,
) {
    let Ok(gauge) = players.single() else {
        return;
    };
    if gauge.ready() {
        if timing.player_ready_at.is_none() {
            timing.player_ready_at = Some(real.elapsed_secs_f64());
        }
    } else {
        // 掉出蓄满（刚出手/被消耗）：下一次蓄满重新计时。
        timing.player_ready_at = None;
    }
}

/// 蓄满后 `PERFECT_WINDOW_SECS` 内起手 → 发 `PerfectTiming`（一次蓄满只奖励一次）。
fn detect_perfect(
    real: Res<Time<Real>>,
    mut timing: ResMut<GaugeTiming>,
    players: Query<Entity, With<app_core::Player>>,
    mut started: MessageReader<combat_rules::combat::cast::CastStarted>,
    mut perfect: MessageWriter<PerfectTiming>,
    mut moves: MessageReader<crate::gameplay::MoveRequest>,
) {
    let Ok(player) = players.single() else {
        return;
    };
    // 移动也算"出手"（半即时里移动同样消耗行动力）。
    let acted = started.read().any(|event| event.actor == player)
        || moves.read().any(|event| event.actor == player);
    if !acted {
        return;
    }
    let Some(ready_at) = timing.player_ready_at else {
        return;
    };
    if real.elapsed_secs_f64() - ready_at <= f64::from(PERFECT_WINDOW_SECS) {
        perfect.write(PerfectTiming);
        timing.player_ready_at = None;
    }
}
