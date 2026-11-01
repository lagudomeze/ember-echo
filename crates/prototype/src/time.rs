//! 时间：**连续推进 + 固定步长 + Bevy 原生时钟**。
//!
//! ## 为什么是连续推进
//!
//! 玩家/怪物/反制/反射可以在动作前摇的**任意时刻**打断（不能提前预测），
//! 所以时间不能"跳"到下一个已排期的事件——必须连续走，每步都检查有没有新的输入/触发。
//!
//! ## 三套时钟（Bevy 原生，语义按官方文档）
//!
//! | 时钟 | 用途 |
//! |---|---|
//! | `Time<Real>` | 现实时间：UI、动画（暂停时也继续走） |
//! | `Time<Virtual>` | 游戏时钟：**暂停 / 倍速**（`pause()` / `set_relative_speed()`） |
//! | `Time<Fixed>` | 模拟时钟：每个 `FixedUpdate` 推进一步，**确定性**来自这里 |
//!
//! 我们不自己造时钟：
//!
//! - 模拟只在 `FixedUpdate` 里跑，`Time<Fixed>` 保证同样的输入序列得到同样的结果；
//! - 暂停/加速交给 `Time<Virtual>`：暂停时固定步不推进，倍速时每帧多跑几步；
//! - 表现层用 `Time<Real>` 做插值。
//!
//! ## 本模块提供
//!
//! - [`ExpiresAt`]：效果在哪个**绝对模拟时刻**到期（`Duration`，纳秒精度）；
//! - [`Expired`]：到期标记（只标记，不销毁——销毁是游戏语义）；
//! - [`expire_deadlines`]：每步检查到期的系统。

use core::time::Duration;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::prelude::{Commands, Query, Res};
use bevy_time::{Fixed, Time};

/// 默认模拟频率：60 Hz（约 16.67ms 一步）。
pub const DEFAULT_SIM_HZ: f64 = 60.0;

/// 按默认频率创建一个 [`Time<Fixed>`] 时钟。
pub fn fixed_clock() -> Time<Fixed> {
    Time::<Fixed>::from_hz(DEFAULT_SIM_HZ)
}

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
    use bevy_ecs::prelude::*;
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
        world.insert_resource(fixed_clock());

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
        assert!(
            world.get::<Expired>(entity).is_none(),
            "83ms 时不该到期"
        );

        // 第 6 步 ≈ 100ms：到期
        step(&mut world, &mut schedule);
        assert!(world.get::<ExpiresAt>(entity).is_none());
        assert!(world.get::<Expired>(entity).is_some());
    }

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

