//! 固定步时钟：模拟只按固定步长推进，确定性来自这里。

use bevy_time::{Fixed, Time};

/// 默认模拟频率：60 Hz（约 16.67ms 一步）。
pub const DEFAULT_SIM_HZ: f64 = 60.0;

/// 按默认频率创建一个 [`Time<Fixed>`] 时钟。
///
/// 无头测试与 `App` 外的 `Schedule` 驱动需要自己放一个到 `World` 里；
/// 真实运行时由 Bevy 的 `TimePlugin` 提供。
pub fn fixed_clock() -> Time<Fixed> {
    Time::<Fixed>::from_hz(DEFAULT_SIM_HZ)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_clock_is_deterministic() {
        // 同样的步数 → 同样的 elapsed
        let mut a = fixed_clock();
        let mut b = fixed_clock();
        for _ in 0..10 {
            a.advance_by(a.timestep());
            b.advance_by(b.timestep());
        }
        assert_eq!(a.elapsed(), b.elapsed());
    }
}
