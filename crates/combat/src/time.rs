//! 时间与动作调度：绝对时刻 + 固定步 + Bevy 原生时钟。
//!
//! ## 时钟只有 `Time<Fixed>`
//!
//! 模拟只在固定步（`FixedUpdate`）里跑，`Time<Fixed>::elapsed()` 每步只增加一个
//! `timestep()`，是唯一可复现的逻辑时间。暂停 / 倍速由上层
//! `Time<Virtual>::pause()` / `set_relative_speed()` 完成（Virtual 停下时 Fixed
//! 不再推进），本模块**不自己维护时钟，也不维护暂停状态**。
//!
//! 规范来源：`docs/design/调度与暂停规范-v1.md`。
//!
//! ## 为什么是绝对时刻，不是 `Timer` / 倒计时
//!
//! 动作、冷却都记录“到哪个时刻”，在第一个 `now >= deadline` 的固定步结算：
//! 比较是 O(1)，漏步 / 长帧不会累积漂移，暂停时绝对时刻天然冻结。因此这里不使用
//! `Timer`，也不存“剩余时间”——剩余量按需用 [`Deadline::remaining`] 现算。
//!
//! ## 为什么没有统一的 `Due` 资源
//!
//! [`Deadline`] 是一次性的：到点结算后立刻移除（重复类动作用“改写下一次 deadline”
//! 表达），所以不存在需要维护 / 去重的排期队列。每个消费者直接查
//! `(Entity, &自己的组件, &Deadline)`，每步扫一遍即可——**扫描量正比于“带 deadline
//! 的动作数”，与实体总数无关**。
//!
//! 不共享 `Due` 的收益：
//!
//! - 没有“collector 必须先跑”的隐性顺序依赖（漏排练就是读旧值）；
//! - 没有每步 `clear + 全量排序` 一份全局列表的开销。
//!
//! 代价是：同一个系统内若一步有多个到期事件，顺序需要自己保证。做法是只对
//! **本次到点子集**按 `(deadline, entity)` 排序（通常 0～2 个），让结算顺序不依赖
//! ECS 的迭代顺序（确定性回放的前提）。

use core::time::Duration;

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_time::{Fixed, Time};

/// 绝对到期时刻（`Time<Fixed>::elapsed()` 时间轴上）。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Deadline {
    pub at: Duration,
}

impl Deadline {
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

/// [`Deadline`] 的 UI 视图：替 UI 把“绝对时刻”换算成剩余时间，UI 不自己碰 `elapsed()`。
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
    /// 距到期还剩多久；已到期返回 `Duration::ZERO`。
    pub fn remaining(&self, time: &Time<Fixed>) -> Duration {
        self.deadline.remaining(time.elapsed())
    }

    /// 是否已到期。
    pub fn is_due(&self, time: &Time<Fixed>) -> bool {
        self.deadline.is_due(time.elapsed())
    }
}

/// 冷却：天赋上的绝对就绪时刻。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReadyAt {
    pub at: Duration,
}

impl ReadyAt {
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

/// [`ReadyAt`] 的 UI 视图：替 UI 把“绝对时刻”换算成剩余冷却时间。
#[derive(QueryData)]
pub struct ReadyAtView {
    pub ready_at: &'static ReadyAt,
}

impl ReadyAtViewItem<'_, '_> {
    /// 距就绪还剩多久；已就绪返回 `Duration::ZERO`。
    pub fn remaining(&self, time: &Time<Fixed>) -> Duration {
        self.ready_at.remaining(time.elapsed())
    }

    /// 是否已就绪。
    pub fn is_ready(&self, time: &Time<Fixed>) -> bool {
        self.ready_at.is_ready(time.elapsed())
    }
}
