//! 行动槽（gauge）：行动单位按速度累积"行动力"，蓄满才进入决策/出手（M2 行动节奏）。
//!
//! ```text
//! FixedUpdate: current += rate × dt（暂停时不跑）→ 上限 1.0
//! 有 action 时：蓄满 → 清空（一次行动消耗一格）
//! 玩家决策：gauge 未满 → DecisionSlot 保持 busy（时间继续，敌人先动）；
//!          蓄满且无 action → 槽空 → 暂停等玩家决策
//! ```
//!
//! v1 口径：蓄满时间固定 1s（[`FILL_SECONDS`]），单位差异由 `CombatStats.speed` 缩放
//! （speed=1.0 → 1s 一格）。速度机制正式接入后改成"按速度计算蓄满时间"。
//!
//! 本模块只管**节奏**，不含战斗结算；AI 暂不按 gauge 节流（见模块测试后的说明）。

use bevy::prelude::*;
use content::action::ActionOf;
use content::components::CombatStats;
use spatial::Footprint;
use value::Milli;

/// 行动槽蓄满所需的基准秒数（speed = 1.0 时）。
pub const FILL_SECONDS: f32 = 1.0;

/// 行动槽：`current` 0..=1（`Milli::ONE` = 满），`rate` = 每秒填充量（Milli）。
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct ActionGauge {
    pub current: Milli,
    /// 每秒填充量；speed=1.0 → `Milli::ONE`（1 秒蓄满）。
    pub rate: Milli,
}

impl Default for ActionGauge {
    fn default() -> Self {
        Self {
            current: Milli::ZERO,
            rate: Milli::ONE,
        }
    }
}

impl ActionGauge {
    /// 按速度构造：speed=1.0 → 1 秒蓄满；速度 ≤ 0 按最小正速率处理（避免永远不动）。
    pub fn for_speed(speed: f32) -> Self {
        let speed = if speed.is_finite() && speed > 0.0 {
            speed
        } else {
            f32::EPSILON
        };
        Self {
            current: Milli::ZERO,
            rate: Milli::from_f32(speed / FILL_SECONDS),
        }
    }

    /// 是否蓄满（可以行动）。
    pub fn ready(self) -> bool {
        self.current >= Milli::ONE
    }

    /// 消耗一格（回到 0）。
    pub fn consume(&mut self) {
        self.current = Milli::ZERO;
    }
}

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
        );
    }
}

/// 给所有行动单位补一个 `ActionGauge`（玩家/敌人/召唤物都有 `Footprint`）。
fn ensure_action_gauges(
    mut commands: Commands,
    units: Query<(Entity, Option<&CombatStats>), (With<Footprint>, Without<ActionGauge>)>,
) {
    for (entity, stats) in &units {
        let speed = stats.map_or(1.0, |stats| stats.speed);
        commands
            .entity(entity)
            .insert(ActionGauge::for_speed(speed));
    }
}

/// 按速度累积行动力；暂停（`Time<Virtual>`）时 FixedUpdate 不跑，因此自然冻结。
fn tick_action_gauges(time: Res<Time<Fixed>>, mut gauges: Query<&mut ActionGauge>) {
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    for mut gauge in &mut gauges {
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
    use value::Milli;

    use super::{ActionGauge, GaugePlugin};

    fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.insert_resource(Time::<Fixed>::from_hz(60.0));
        app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_secs_f64(1.0 / 60.0),
        ));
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
        app.world_mut().spawn(content::action::ActionOf(unit));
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
}
