//! 效果运行时：纯函数部分（叠层翻译、数值换算、tick 事件）。
//!
//! 这个文件**属于效果域**：`EffectTick` / `Stacking` / `AmountKind` 的解释只允许出现在
//! `loaders/effect_loader.rs` + 这里（契约 §5）。系统接线在 `combat/systems.rs`。
//!
//! 时间推进已交给 `timeline`：到期用 `ExpiresAt`、周期用 `Deadline`，
//! 本文件不再有任何 `dt` 累加。
//!
//! `EffectTick::StatModifier` **已实现**：与 `EffectAsset.modifiers` 等价——效果存续期内由
//! `effects::sync_effect_modifiers` 挂 `Adjust<T>` 进属性重算链（`mul/more` 按层复合）。
//! `EffectTick::Control` **已实现**（v1 解释 `frozen`）：`effects::sync_control_effects` 给宿主挂
//! [`crate::effects::Frozen`]，`cast_start` / 移动 / AI / 行动槽都会跳过被冻结单位。
//! 注意区分：`EffectAsset.modifiers`（持续期属性修正）**已实现**——效果实体挂
//! `ModifierOf` + `Adjust<T>` 进属性重算链（见 `effects::sync_effect_modifiers`）；
//! 效果变体家族（None / DoT / HoT / StatModifier / Control）现已全部有运行时解释。

use bevy::asset::Handle;
use combat::contest::Potency;
use value::{Factor, Milli};

use crate::effects::StackRule;
use content_data::loaders::damage_loader::DamageTypeAsset;
use content_data::loaders::effect_loader::{AmountKind, EffectAsset, EffectTick, Stacking};

/// 一次状态 tick 产生的结果。
#[derive(Debug, Clone)]
pub enum StatusTickEvent {
    /// 周期伤害（走伤害消息，享受抗性/平减等统一规则）。
    Damage {
        damage_type: Handle<DamageTypeAsset>,
        amount: Milli,
    },
    /// 周期治疗（直接回池）。
    Heal { amount: Milli },
}

/// 把 `EffectAsset::stacking` 翻译成运行时规则（效果域内部 match）。
pub fn stack_rule(stacking: Stacking) -> StackRule {
    match stacking {
        Stacking::Refresh => StackRule::Refresh,
        Stacking::Stack => StackRule::Stack,
        Stacking::Replace => StackRule::Replace,
    }
}

/// 按 `amount_kind` 把资产里的**整数配置**换算成定点的实际数值。
///
/// 配置里写整数（`Flat` = 点数、`*Pct` = 百分比），运行时统一产出 [`Milli`]：
/// 百分比走 `Factor::from_percent`，不再经 `f32` 中转。
pub fn resolve_amount(
    amount: i32,
    amount_kind: AmountKind,
    current_hp: Milli,
    max_hp: Milli,
) -> Milli {
    match amount_kind {
        AmountKind::Flat => Milli::from_int(amount),
        AmountKind::MaxHpPct => max_hp * Factor::from_percent(amount),
        AmountKind::CurrentHpPct => current_hp.max(Milli::ZERO) * Factor::from_percent(amount),
    }
}

/// 效果的 tick 间隔（秒）；`0` 表示没有周期行为。
pub fn interval_of(asset: &EffectAsset) -> f32 {
    match &asset.tick {
        EffectTick::DamageOverTime { interval, .. } | EffectTick::HealOverTime { interval, .. }
            if *interval > 0.0 =>
        {
            *interval
        }
        _ => 0.0,
    }
}

/// 结算一次 tick（按层数放大）；没有周期行为时返回 `None`。
pub fn tick_event(
    asset: &EffectAsset,
    stacks: u8,
    current_hp: Milli,
    max_hp: Milli,
) -> Option<StatusTickEvent> {
    match &asset.tick {
        EffectTick::DamageOverTime {
            damage_type,
            amount,
            amount_kind,
            interval,
        } if *interval > 0.0 => {
            let total = resolve_amount(*amount, *amount_kind, current_hp, max_hp)
                * Factor::from_percent(i32::from(stacks) * 100);
            (total > Milli::ZERO).then(|| StatusTickEvent::Damage {
                damage_type: damage_type.clone(),
                amount: total,
            })
        }
        EffectTick::HealOverTime {
            amount,
            amount_kind,
            interval,
        } if *interval > 0.0 => {
            let total = resolve_amount(*amount, *amount_kind, current_hp, max_hp)
                * Factor::from_percent(i32::from(stacks) * 100);
            (total > Milli::ZERO).then_some(StatusTickEvent::Heal { amount: total })
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// 强度对抗
// ---------------------------------------------------------------------------

/// 效果豁免：`Power` vs `Save`（`combat::contest::Potency` 的具体规则）。
///
/// 倍率 = 1.0 + (强度 − 豁免) × 1%，夹在 `0..=2.5`；`0` 表示完全抵抗。
pub struct SaveCheck;

impl Potency for SaveCheck {
    type Offense = Milli;
    type Defense = Milli;
}

/// 把基准时长按倍率缩放（`Factor::ONE` = 原时长）。只给仍用 f32 秒数的旧管线用。
pub fn scale_seconds(base: f32, factor: Factor) -> f32 {
    if base <= 0.0 {
        return 0.0;
    }
    (base * factor.to_ratio_f32()).max(0.0)
}

/// 把「单一修正型效果」（`tick.kind = stat_modifier`）翻译成一条修正。
///
/// 返回 `(属性名, 运算, 值)`；非 StatModifier 的 tick 返回 `None`。
/// 这是 `EffectTick` 的解释点之一（另一个是 `tick_event` / `sync_control_effects` 的控制标签），
/// 其它模块不得直接 match 该领域 enum（工程约束 §3）。
pub fn tick_stat_modifier(
    tick: &EffectTick,
) -> Option<(&str, content_data::loaders::effect_loader::ModifierOp, f32)> {
    match tick {
        EffectTick::StatModifier { stat, op, value } => Some((stat.as_str(), *op, *value)),
        _ => None,
    }
}
/// 把「控制类效果」（`tick.kind = control`）翻译成行为标签。
///
/// 返回 `Some("frozen")` 等标签；非 Control 的 tick 返回 `None`。
pub fn tick_control_label(tick: &EffectTick) -> Option<&str> {
    match tick {
        EffectTick::Control { control } => Some(control.as_str()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn potency_is_neutral_at_equal_power_and_save() {
        let factor = SaveCheck::factor(Milli::from_int(50), Milli::from_int(50));
        assert_eq!(factor, Factor::ONE);
        assert!(!SaveCheck::resisted(
            Milli::from_int(50),
            Milli::from_int(50)
        ));
    }

    #[test]
    fn high_save_fully_resists() {
        assert!(SaveCheck::resisted(
            Milli::from_int(10),
            Milli::from_int(200)
        ));
    }

    #[test]
    fn duration_scales_with_potency() {
        assert_eq!(scale_seconds(4.0, Factor::ONE), 4.0);
        assert_eq!(scale_seconds(4.0, Factor::from_percent(150)), 6.0);
        assert_eq!(scale_seconds(4.0, Factor::from_percent(50)), 2.0);
        assert_eq!(scale_seconds(4.0, Factor::ZERO), 0.0);
    }

    #[test]
    fn amount_kinds_resolve() {
        let (hp, max) = (Milli::from_int(50), Milli::from_int(100));
        assert_eq!(resolve_amount(3, AmountKind::Flat, hp, max).to_int(), 3);
        assert_eq!(resolve_amount(3, AmountKind::MaxHpPct, hp, max).to_int(), 3);
        assert_eq!(
            resolve_amount(10, AmountKind::CurrentHpPct, hp, max).to_int(),
            5
        );
    }
}
