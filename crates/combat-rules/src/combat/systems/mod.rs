//! 施法/伤害/效果系统链：消息、系统集与按阶段拆分的实现。
//!
//! 顺序（因果靠系统顺序，不靠事件）：
//!
//! ```text
//! Equipment    装备/天赋同步
//! Recompute    主属性 -> 二级属性
//! Vitals       池上限重算 + 填满
//! TalentRuntime 天赋实例升级/反应解锁
//! CastStart    CastRequest -> CastState{Windup}
//! Due          收集本步到期 Deadline
//! React        开反应窗口
//! CastTick     推进施法相位
//! TalentEffect CastActivated -> 伤害/状态
//! Projectile   投射物飞行
//! Settle       执行树产出 -> 伤害/状态消息
//! Status       效果 tick / 到期
//! Damage       DamageEvent -> Health
//! Trigger      命中/击杀 -> 被动效果
//! ReactChoice  反应选择 -> 打断/反制
//! Interrupt    取消施法 + 惩罚冷却
//! Cooldown     冷却锚点与倒计时
//! ```

use bevy::asset::Handle;
use bevy::prelude::*;
use content_data::loaders::damage_loader::{DamageTypeAsset, PowerKind};
use content_data::loaders::effect_loader::EffectAsset;
use value::Milli;

mod cast;
mod cooldown;
mod damage;
mod effects;
mod reaction;
mod talent_effect;
mod testing;

pub use cast::{
    CastStartReads, cast_start_system, cast_tick_system, cleanup_expired_react_windows,
    react_system,
};
pub use cooldown::{cooldown_start_system, cooldown_tick_system, resource_regen_system};
pub(crate) use damage::scale_amount;
pub use damage::{
    AttackProfile, DAMAGE_INTERRUPT_PERCENT, DamageOutcome, DefenseProfile, PlateHooks,
    damage_interrupt_system, damage_stages, damage_system, hit_side,
};
pub use effects::{apply_effects_system, cleanup_expired_effects, tick_effects_system};
pub use reaction::react_choice_system;
pub use talent_effect::talent_effect_system;
pub use testing::{build_schedule, build_world, step, step_n};

/// 反应窗口的有效距离（格）。v1 固定值；以后可挪进 ai/talent 数据。
pub const REACT_RANGE_TILES: u32 = 10;

// ---------------------------------------------------------------------------
// 伤害/效果交接消息
// ---------------------------------------------------------------------------

/// 一次伤害结算请求。由天赋效果/环境写出，damage 系统消费。
///
/// `amount` 用定点数（[`Milli`]）：天赋成长曲线/百分比阶段可以直接传小数，
/// 到落地时才由生命池按 `Milli` 扣除。
#[derive(Message, Debug, Clone)]
pub struct DamageEvent {
    pub source: Option<Entity>,
    pub target: Entity,
    pub amount: Milli,
    pub damage_type: Option<Handle<DamageTypeAsset>>,
    /// 攻击类伤害：走命中/暴击/护甲；DoT/环境 = false（跳过命中/暴击/护甲，仍吃抗性/平减）。
    pub is_attack: bool,
    /// 忽略体素掩体（环境/持续伤害）。
    pub ignores_cover: bool,
}

/// 伤害结算完成（含未命中的观测）。飘字/HUD 消费。
#[derive(Message, Debug, Clone)]
pub struct DamageApplied {
    /// 伤害来源（DoT/环境可为 `None`）。
    pub source: Option<Entity>,
    pub target: Entity,
    /// 伤害类型（元素配色/反馈用；`None` = 无类型）。
    pub damage_type: Option<Handle<DamageTypeAsset>>,
    /// 实际落地伤害（定点数：`to_int()` 用于显示/阈值比较）。
    pub amount: Milli,
    pub hit: bool,
    pub crit: bool,
    /// 是否直接攻击（`DamageEvent.is_attack`）；触发器的 DirectOnly 靠它过滤。
    pub direct: bool,
}

/// 施加状态效果的请求。由 `apply_effects_system` 消费（效果域怎么 tick，别处不管）。
#[derive(Message, Debug, Clone)]
pub struct ApplyEffect {
    pub target: Entity,
    pub effect: Handle<EffectAsset>,
    pub stacks: u8,
    /// 施加者的强度（走 `Potency` 对抗目标该系豁免；定点，直接来自 [`CombatStats`]）。
    pub power: Milli,
    /// 该效果吃哪一系豁免。
    pub kind: PowerKind,
}

// ---------------------------------------------------------------------------
// 系统集
// ---------------------------------------------------------------------------

/// 内容层系统集：顺序显式声明，不依赖注册顺序。
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContentSet {
    /// 装备同步：`Loadout` 变化 → 重建装备实体（必须在属性重算之前）。
    Equipment,
    /// 收集本步到期的 `Deadline`（效果 tick / 到期；施法相位改由 `combat::Action` 调度）。
    Due,
    /// 属性派生链（必须在所有读取 `CombatStats` 的系统之前）。
    Recompute,
    /// 生命/耐力/法力池：上限重算 + 新池填满（必须在 `Recompute` 之后）。
    Vitals,
    /// 天赋实例的运行时状态（升级、反应解锁缓存）。
    TalentRuntime,
    CastStart,
    React,
    CastTick,
    TalentEffect,
    Projectile,
    /// 把执行层产出的 `Effect` 统一翻译成伤害/状态消息（必须在 `Status`/`Damage` 之前）。
    Settle,
    Status,
    Damage,
    /// 战斗事实 → Trigger 事件 → 被动效果（在 `Damage` 之后，看到本步的命中/击杀）。
    Trigger,
    ReactChoice,
    Interrupt,
    Cooldown,
    Messages,
}
