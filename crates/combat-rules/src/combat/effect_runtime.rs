//! 效果运行时：纯函数部分（叠层翻译、数值换算、tick 事件）。
//!
//! 这个文件**属于效果域**：`EffectTick` / `Stacking` / `AmountKind` 的解释只允许出现在
//! `loaders/effect_loader.rs` + 这里（契约 §5）。系统接线在 `combat/systems.rs`。
//!
//! 时间推进已交给 `timeline`：到期用 `ExpiresAt`、周期用 `Deadline`，
//! 本文件不再有任何 `dt` 累加。
//!
//! 未实现（数据可写、运行时暂不解释）：`EffectTick::StatModifier` / `EffectTick::Control`。

use bevy::asset::Handle;
use contest::Potency;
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
        amount: i32,
    },
    /// 周期治疗（直接回池）。
    Heal { amount: i32 },
}

/// 把 `EffectAsset::stacking` 翻译成运行时规则（效果域内部 match）。
pub fn stack_rule(stacking: Stacking) -> StackRule {
    match stacking {
        Stacking::Refresh => StackRule::Refresh,
        Stacking::Stack => StackRule::Stack,
        Stacking::Replace => StackRule::Replace,
    }
}

/// 按 `amount_kind` 把资产里的整数换算成实际数值。
///
/// 只依赖 `(当前生命, 最大生命)` 两个整数，不认识生命池是怎么存的。
pub fn resolve_amount(amount: i32, amount_kind: AmountKind, current_hp: i32, max_hp: i32) -> i32 {
    match amount_kind {
        AmountKind::Flat => amount,
        AmountKind::MaxHpPct => ((max_hp as f32) * (amount as f32 / 100.0)).round() as i32,
        AmountKind::CurrentHpPct => {
            ((current_hp.max(0) as f32) * (amount as f32 / 100.0)).round() as i32
        }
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
    current_hp: i32,
    max_hp: i32,
) -> Option<StatusTickEvent> {
    match &asset.tick {
        EffectTick::DamageOverTime {
            damage_type,
            amount,
            amount_kind,
            interval,
        } if *interval > 0.0 => {
            let total = resolve_amount(*amount, *amount_kind, current_hp, max_hp)
                .saturating_mul(stacks as i32);
            (total > 0).then(|| StatusTickEvent::Damage {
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
                .saturating_mul(stacks as i32);
            (total > 0).then_some(StatusTickEvent::Heal { amount: total })
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// 强度对抗
// ---------------------------------------------------------------------------

/// 效果豁免：`Power` vs `Save`（`contest::Potency` 的具体规则）。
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
        assert_eq!(resolve_amount(3, AmountKind::Flat, 50, 100), 3);
        assert_eq!(resolve_amount(3, AmountKind::MaxHpPct, 50, 100), 3);
        assert_eq!(resolve_amount(10, AmountKind::CurrentHpPct, 50, 100), 5);
    }
}
