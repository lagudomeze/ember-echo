//! 时长缩放：基准时长 × 倍率，至少 1ms。

use core::time::Duration;

use bevy_ecs::prelude::*;
use bevy_time::{Fixed, Time};
use timeline::ExpiresAt;
use value::Factor;

/// 待换算的时长因子。施加效果时挂上，由 [`apply_scaled_durations`] 消费。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DurationFactor(pub Factor);

/// 时长缩放规则：具体效果类型定义基准时长。
///
/// 时长怎么算**不在机制层写死**——这里只给"默认算法"，具体类型可以覆盖
/// [`ScaledDuration::duration`]。
pub trait ScaledDuration {
    /// 基准时长。
    const BASE: Duration;
    /// 最短时长：即使倍率极小也保留一点时间，避免当帧立即过期。
    const MIN: Duration = Duration::from_millis(1);

    /// 默认算法：`BASE × 倍率`，至少 `MIN`。
    fn duration(factor: Factor) -> Duration {
        let permyriad = factor.to_permyriad().max(0) as u128;
        let nanos = Self::BASE.as_nanos().saturating_mul(permyriad) / 10_000;
        let nanos = nanos.max(Self::MIN.as_nanos());
        Duration::from_nanos(nanos.min(u128::from(u64::MAX)) as u64)
    }
}

/// 通用系统：把 [`DurationFactor`] 按 `D` 的规则换算成 [`ExpiresAt`]，然后移除因子。
///
/// 用法：`schedule.add_systems(apply_scaled_durations::<Burn>)`
pub fn apply_scaled_durations<D: ScaledDuration>(
    mut commands: Commands,
    now: Res<Time<Fixed>>,
    durations: Query<(Entity, &DurationFactor), Added<DurationFactor>>,
) {
    for (entity, factor) in &durations {
        let expires = ExpiresAt::after(now.elapsed(), D::duration(factor.0));
        commands.entity(entity).insert(expires);
        commands.entity(entity).remove::<DurationFactor>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Burn;
    impl ScaledDuration for Burn {
        const BASE: Duration = Duration::from_secs(4);
    }

    struct ShortShock;
    impl ScaledDuration for ShortShock {
        const BASE: Duration = Duration::from_millis(100);
    }

    #[test]
    fn default_scaling_is_linear() {
        assert_eq!(Burn::duration(Factor::ONE), Duration::from_secs(4));
        assert_eq!(
            Burn::duration(Factor::from_percent(150)),
            Duration::from_secs(6)
        );
        assert_eq!(
            Burn::duration(Factor::from_percent(50)),
            Duration::from_secs(2)
        );
    }

    #[test]
    fn has_a_one_millisecond_floor() {
        assert_eq!(
            Burn::duration(Factor::ZERO),
            Duration::from_millis(1),
            "倍率 0 也要保留 1ms"
        );
        assert_eq!(ShortShock::duration(Factor::ZERO), Duration::from_millis(1));
        // ×0.01 → 40ms
        assert_eq!(
            Burn::duration(Factor::from_percent(1)),
            Duration::from_millis(40)
        );
    }

    #[test]
    fn negative_factor_is_treated_as_zero_before_the_floor() {
        assert_eq!(
            Burn::duration(Factor::from_percent(-50)),
            Duration::from_millis(1)
        );
    }
}
