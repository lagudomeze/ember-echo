//! 到期：`ExpiresAt` → `Expired` 的标记系统。
//!
//! 只做"标记"，不做销毁——状态过期和投射物到达的后果不同，由上层决定。

use core::time::Duration;

use bevy_ecs::prelude::*;
use bevy_time::{Fixed, Time};

/// 到期时刻：绝对模拟时间。
///
/// 用绝对时刻而不是倒计时，比较是 O(1)，也不会因为漏步累积误差。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExpiresAt(pub Duration);

impl ExpiresAt {
    /// `now + duration`。
    pub const fn after(now: Duration, duration: Duration) -> Self {
        Self(now.saturating_add(duration))
    }

    /// 距到期还剩多久（已到期返回 0）。
    pub const fn remaining(self, now: Duration) -> Duration {
        self.0.saturating_sub(now)
    }

    /// 是否已到期。
    pub fn is_expired(self, now: Duration) -> bool {
        now >= self.0
    }
}

/// 到期标记：由 [`expire_deadlines`] 写入，交给游戏层决定后果
/// （是销毁实体、还是只移除某个效果）。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expired;

/// 把到期的 [`ExpiresAt`] 换成 [`Expired`]。
///
/// 只做"标记"，不做销毁——状态过期和投射物到达后果不同。
pub fn expire_deadlines(
    mut commands: Commands,
    now: Res<Time<Fixed>>,
    deadlines: Query<(Entity, &ExpiresAt)>,
) {
    let now = now.elapsed();

    for (entity, expires_at) in &deadlines {
        if expires_at.is_expired(now) {
            let mut ec = commands.entity(entity);
            ec.remove::<ExpiresAt>();
            ec.insert(Expired);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::schedule::Schedule;

    fn step(world: &mut World, schedule: &mut Schedule) {
        let step = world.resource::<Time<Fixed>>().timestep();
        world.resource_mut::<Time<Fixed>>().advance_by(step);
        schedule.run(world);
    }

    #[test]
    fn deadline_math() {
        let expires = ExpiresAt::after(Duration::from_secs(1), Duration::from_millis(500));
        assert_eq!(expires.0, Duration::from_millis(1500));
        assert!(!expires.is_expired(Duration::from_millis(1499)));
        assert!(expires.is_expired(Duration::from_millis(1500)));
        assert_eq!(
            expires.remaining(Duration::from_millis(1000)),
            Duration::from_millis(500)
        );
        assert_eq!(expires.remaining(Duration::from_secs(2)), Duration::ZERO);
    }

    #[test]
    fn expiry_happens_on_its_fixed_step() {
        let mut world = World::new();
        world.insert_resource(crate::time::fixed_clock());

        // 100ms 后到期
        let entity = world
            .spawn(ExpiresAt::after(Duration::ZERO, Duration::from_millis(100)))
            .id();

        let mut schedule = Schedule::default();
        schedule.add_systems(expire_deadlines);

        // 5 步 ≈ 83ms：还没到
        for _ in 0..5 {
            step(&mut world, &mut schedule);
        }
        assert!(world.get::<Expired>(entity).is_none(), "83ms 时不该到期");

        // 第 6 步 ≈ 100ms：到期
        step(&mut world, &mut schedule);
        assert!(world.get::<ExpiresAt>(entity).is_none());
        assert!(world.get::<Expired>(entity).is_some());
    }
}
