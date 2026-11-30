//! 绝对时刻：到期时刻与就绪时刻。
//!
//! 动作、冷却都记录"到哪个时刻"，在第一个 `now >= at` 的固定步结算：
//! 比较是 O(1)，漏步 / 长帧不会累积漂移，暂停时绝对时刻天然冻结。
//! 因此这里不使用 `Timer`，也不存"剩余时间"——剩余量按需用 [`Deadline::remaining`] 现算。

use core::time::Duration;

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_time::{Fixed, Time};

/// 绝对到期时刻（`Time<Fixed>::elapsed()` 时间轴上）。
///
/// 一次性：到点结算后由上层移除或改写成下一个时刻。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Deadline {
    /// 到期时刻。
    pub at: Duration,
}

impl Deadline {
    /// 直接给一个绝对时刻。
    pub const fn at(at: Duration) -> Self {
        Self { at }
    }

    /// `now + delay`；饱和加法，不会 panic。
    pub fn after(now: Duration, delay: Duration) -> Self {
        Self {
            at: now.saturating_add(delay),
        }
    }

    /// 是否已到期：`now >= at`。
    pub fn is_due(&self, now: Duration) -> bool {
        now >= self.at
    }

    /// 距到期还剩多久；已到期返回 [`Duration::ZERO`]。
    pub fn remaining(&self, now: Duration) -> Duration {
        self.at.saturating_sub(now)
    }
}

/// [`Deadline`] 的 UI 视图：替 UI 把"绝对时刻"换算成剩余时间，UI 不自己碰 `elapsed()`。
///
/// ```text
/// for view in &deadlines {
///     bar.width = view.remaining(&time).as_secs_f32() / total;
/// }
/// ```
#[derive(QueryData)]
pub struct DeadlineView {
    pub deadline: &'static Deadline,
}

impl DeadlineViewItem<'_, '_> {
    /// 距到期还剩多久；已到期返回 [`Duration::ZERO`]。
    pub fn remaining(&self, time: &Time<Fixed>) -> Duration {
        self.deadline.remaining(time.elapsed())
    }

    /// 是否已到期。
    pub fn is_due(&self, time: &Time<Fixed>) -> bool {
        self.deadline.is_due(time.elapsed())
    }
}

/// 冷却：天赋/技能上的绝对就绪时刻。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReadyAt {
    /// 就绪时刻。
    pub at: Duration,
}

impl ReadyAt {
    /// 直接给一个绝对时刻。
    pub const fn at(at: Duration) -> Self {
        Self { at }
    }

    /// `now + cooldown`；饱和加法，不会 panic。
    pub fn after(now: Duration, cooldown: Duration) -> Self {
        Self {
            at: now.saturating_add(cooldown),
        }
    }

    /// 是否已就绪：`now >= at`。
    pub fn is_ready(&self, now: Duration) -> bool {
        now >= self.at
    }

    /// 距离就绪还剩多久；已就绪返回 [`Duration::ZERO`]。
    pub fn remaining(&self, now: Duration) -> Duration {
        self.at.saturating_sub(now)
    }
}

/// [`ReadyAt`] 的 UI 视图：替 UI 把"绝对时刻"换算成剩余冷却时间。
#[derive(QueryData)]
pub struct ReadyAtView {
    pub ready_at: &'static ReadyAt,
}

impl ReadyAtViewItem<'_, '_> {
    /// 距就绪还剩多久；已就绪返回 [`Duration::ZERO`]。
    pub fn remaining(&self, time: &Time<Fixed>) -> Duration {
        self.ready_at.remaining(time.elapsed())
    }

    /// 是否已就绪。
    pub fn is_ready(&self, time: &Time<Fixed>) -> bool {
        self.ready_at.is_ready(time.elapsed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadline_math() {
        let deadline = Deadline::after(Duration::from_secs(1), Duration::from_millis(500));
        assert_eq!(deadline.at, Duration::from_millis(1500));
        assert!(!deadline.is_due(Duration::from_millis(1499)));
        assert!(deadline.is_due(Duration::from_millis(1500)));
        assert_eq!(
            deadline.remaining(Duration::from_millis(1000)),
            Duration::from_millis(500)
        );
        assert_eq!(deadline.remaining(Duration::from_secs(2)), Duration::ZERO);
    }

    #[test]
    fn ready_at_math() {
        let ready = ReadyAt::after(Duration::from_secs(1), Duration::from_secs(2));
        assert_eq!(ready.at, Duration::from_secs(3));
        assert!(!ready.is_ready(Duration::from_secs(2)));
        assert!(ready.is_ready(Duration::from_secs(3)));
        assert_eq!(
            ready.remaining(Duration::from_secs(2)),
            Duration::from_secs(1)
        );
    }
}
