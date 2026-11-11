//! 施法状态机：所有施法者共用。
//!
//! 资产只给 `windup / active / recovery` 时长；`CastPhase` 是纯运行时状态，**绝不出现在资产里**。
//! 施法管线独立于伤害管线：这里只推进相位、发观测消息，伤害由 `talent_effect_system`
//! 走 `DamageEvent`（或先发射 `Projectile`）。

use core::time::Duration;

use bevy::asset::Handle;
use bevy::prelude::*;
use bevy::scene::ScenePatch;
use prototype::spatial::TilePos;

use crate::loaders::talent_loader::{InterruptClass, TalentPartsItem};
use crate::loaders::variant_loader::VariantAsset;

/// 施法相位。
///
/// `Cooldown` 仅作为语义占位：v1 的冷却记在 `TalentBook` 条目上，`CastState` 到 `Idle` 即结束。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CastPhase {
    #[default]
    Idle,
    Windup,
    Active,
    Recovery,
    Cooldown,
}

/// 施法状态机（挂在施法者实体上）。
///
/// **时间用绝对时刻，不用倒计时**：`started_at` / `hit_at` / `ends_at` 都是
/// `Time<Fixed>` 的累计时刻，配合 `Deadline` 由 `collect_due` 统一排队。
/// 这样漏一步不会累积误差，也不需要每步 `elapsed += dt`。
///
/// 相位推进由 `cast_tick_system` 消费 `Due` 完成；`Deadline` 挂在施法者身上，
/// 一个单位同时只有一次施法，所以不会与别的 deadline 冲突。
#[derive(Component, Debug, Clone)]
pub struct CastState {
    pub phase: CastPhase,
    pub talent: Option<Handle<ScenePatch>>,
    /// 本次施法的目标实体（单位目标技能）。
    pub target: Option<Entity>,
    /// 本次施法的地面目标格（地面目标/投射物落点）。
    pub target_pos: Option<TilePos>,
    /// 施法开始时刻。
    pub started_at: Duration,
    /// 前摇结束（发 `CastActivated`）的绝对时刻。
    pub hit_at: Duration,
    /// 后摇结束（回 `Idle`）的绝对时刻。
    pub ends_at: Duration,
    /// 前摇长度（表现层画进度条用）。
    pub windup: Duration,
    pub interrupt_class: InterruptClass,
    /// 前摇期间为 true（可打断窗口）。
    pub interruptible: bool,
    /// 本次施法用到的变体（施放时按目标状态选定；`None` = 普通形态）。
    pub variant: Option<Handle<VariantAsset>>,
}

impl CastState {
    /// 从定义实体的参数快照出一次施法（参数拷贝进运行时，施法过程不再查定义实体）。
    pub fn from_talent(
        talent: &TalentPartsItem<'_, '_>,
        handle: Handle<ScenePatch>,
        target: Option<Entity>,
        target_pos: Option<TilePos>,
        now: Duration,
    ) -> Self {
        let timing = talent.timing();
        let windup = duration_of(timing.windup);
        let active = duration_of(timing.active);
        let recovery = duration_of(timing.recovery);
        Self {
            phase: CastPhase::Windup,
            talent: Some(handle),
            target,
            target_pos,
            started_at: now,
            hit_at: now.saturating_add(windup).saturating_add(active),
            ends_at: now
                .saturating_add(windup)
                .saturating_add(active)
                .saturating_add(recovery),
            windup,
            interrupt_class: talent.interrupt_class(),
            interruptible: true,
            variant: None,
        }
    }

    /// 前摇进度 `0.0..=1.0`（表现层用）。
    pub fn windup_progress(&self, now: Duration) -> f32 {
        if self.windup.is_zero() {
            return 1.0;
        }
        let elapsed = now.saturating_sub(self.started_at).as_secs_f32();
        (elapsed / self.windup.as_secs_f32()).clamp(0.0, 1.0)
    }

    pub fn is_busy(&self) -> bool {
        self.phase != CastPhase::Idle
    }
}

/// 资产里的秒（f32）→ `Duration`；负数与 NaN 当 0。
fn duration_of(seconds: f32) -> Duration {
    if !seconds.is_finite() || seconds <= 0.0 {
        return Duration::ZERO;
    }
    Duration::from_secs_f32(seconds)
}

// ---------------------------------------------------------------------------
// 消息（只观测 / 只做系统间交接，不承载因果）
// ---------------------------------------------------------------------------

/// 输入意图：请求开始一次施法。
#[derive(Message, Debug, Clone)]
pub struct CastRequest {
    pub actor: Entity,
    pub talent: Handle<ScenePatch>,
    /// 单位目标（锁定型技能）。
    pub target: Option<Entity>,
    /// 地面目标格（地面目标/落点型技能）；`None` = 跟随单位目标位置。
    pub target_pos: Option<TilePos>,
}

/// 施法开始（react_system 消费它给附近单位开反应窗口）。
#[derive(Message, Debug, Clone)]
pub struct CastStarted {
    pub actor: Entity,
    pub talent: Handle<ScenePatch>,
    pub target: Option<Entity>,
    pub target_pos: Option<TilePos>,
}

/// 效果生效帧（talent_effect_system 消费它结算伤害/状态/发射投射物）。
#[derive(Message, Debug, Clone)]
pub struct CastActivated {
    pub actor: Entity,
    pub talent: Handle<ScenePatch>,
    pub target: Option<Entity>,
    pub target_pos: Option<TilePos>,
    /// 本次生效使用的变体（施放时已选定并预扣除）。
    pub variant: Option<Handle<VariantAsset>>,
}

/// 施法完整结束（后摇结束，冷却锚点之一）。
#[derive(Message, Debug, Clone)]
pub struct CastFinished {
    pub actor: Entity,
    pub talent: Handle<ScenePatch>,
}

/// 施法被打断。
#[derive(Message, Debug, Clone)]
pub struct CastInterrupted {
    pub actor: Entity,
    pub talent: Handle<ScenePatch>,
    pub class: InterruptClass,
}

/// 把 `Time<Fixed>` 的累计时长换成秒（资产/组件用 f32 秒）。
pub fn now_secs(time: &Time<Fixed>) -> f32 {
    time.elapsed().as_secs_f32()
}

/// 把秒数换成 `Duration`（给后续绝对时刻调度留的桥）。
pub fn secs(value: f32) -> Duration {
    Duration::from_secs_f32(value.max(0.0))
}
