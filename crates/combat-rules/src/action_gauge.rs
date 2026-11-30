//! 行动槽（gauge）的**数据定义**：行动单位按速度累积"行动力"，蓄满才能行动。
//!
//! 规则本体（tick / 消耗 / 决策槽接线）在 `app-sim::gauge`；这里只放组件与单位，
//! 让表现层（HUD）也能只读它，而不必依赖 `app-sim`。
//!
//! v1 口径：蓄满时间固定 1s（[`FILL_SECONDS`]），单位差异由 `CombatStats.speed` 缩放。

use value::Milli;

/// 行动槽蓄满所需的基准秒数（speed = 1.0 时）。
pub const FILL_SECONDS: f32 = 1.0;

/// 行动槽：`current` 0..=1（`Milli::ONE` = 满），`rate` = 每秒填充量（Milli）。
#[derive(bevy::prelude::Component, Debug, Clone, Copy, PartialEq)]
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

    /// 蓄满所需秒数（`rate = 0` 视为无穷慢）。由速度推导：`FILL_SECONDS / speed`。
    pub fn fill_seconds(self) -> f32 {
        if self.rate <= Milli::ZERO {
            f32::INFINITY
        } else {
            Milli::ONE.to_f32() / self.rate.to_f32()
        }
    }

    /// 距离蓄满还剩多少秒（已满 = 0）。
    pub fn remaining_seconds(self) -> f32 {
        let remaining = Milli::ONE - self.current;
        if remaining <= Milli::ZERO {
            return 0.0;
        }
        remaining.to_f32() / self.rate.to_f32().max(f32::EPSILON)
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

#[cfg(test)]
mod tests {
    use super::ActionGauge;
    use value::Milli;

    #[test]
    fn speed_scales_fill_rate() {
        let slow = ActionGauge::for_speed(0.5);
        let fast = ActionGauge::for_speed(2.0);
        assert_eq!(slow.rate, Milli::from_f32(0.5));
        assert_eq!(fast.rate, Milli::from_f32(2.0));
    }

    #[test]
    fn fill_seconds_is_inverse_of_speed() {
        assert_eq!(ActionGauge::for_speed(1.0).fill_seconds(), 1.0);
        assert!((ActionGauge::for_speed(2.0).fill_seconds() - 0.5).abs() < 1e-6);
        // 速度为 0 的桩子几乎不蓄力（有限速率），但不会除零。
        let dummy = ActionGauge::for_speed(0.0);
        assert!(dummy.fill_seconds() > 1_000.0);
        assert!(dummy.remaining_seconds().is_finite());
    }

    #[test]
    fn ready_threshold_is_one() {
        let mut gauge = ActionGauge::default();
        assert!(!gauge.ready());
        gauge.current = Milli::ONE;
        assert!(gauge.ready());
        gauge.consume();
        assert_eq!(gauge.current, Milli::ZERO);
    }
}
