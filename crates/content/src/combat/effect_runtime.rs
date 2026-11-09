//! 效果运行时：`status_system` 的辅助函数。
//!
//! 这个文件**属于效果域**：`EffectTick` / `Stacking` 的解释只允许出现在
//! `loaders/effect_loader.rs` + 这里（契约 §5）。战斗层只消费「效果造成了什么」。
//!
//! v1 已实现：周期伤害 / 周期治疗 / 到期 / 叠层规则。
//! 未实现（数据可写、运行时暂不解释，后面接属性系统再加）：
//! `EffectTick::StatModifier` / `EffectTick::Control`。

use bevy::asset::{Assets, Handle};

use crate::components::{StackRule, StatusEffects};
use crate::loaders::damage_loader::DamageTypeAsset;
use crate::loaders::effect_loader::{AmountKind, EffectAsset, EffectTick, Stacking};

/// 一次状态 tick 产生的结果。由 `status_system` 消费成 `DamageEvent` / 治疗。
#[derive(Debug, Clone)]
pub enum StatusTickEvent {
    /// 周期伤害（走伤害消息，享受体素掩体等统一规则）。
    Damage {
        damage_type: Handle<DamageTypeAsset>,
        amount: i32,
    },
    /// 周期治疗（直接回血）。
    Heal { amount: i32 },
}

/// 把 `EffectAsset::stacking` 翻译成运行时叠层规则（效果域内部 match）。
fn stack_rule(stacking: Stacking) -> StackRule {
    match stacking {
        Stacking::Refresh => StackRule::Refresh,
        Stacking::Stack => StackRule::Stack,
        Stacking::Replace => StackRule::Replace,
    }
}

/// 按 `amount_kind` 把资产里的整数换算成实际数值。
///
/// 只依赖 `(当前生命, 最大生命)` 两个整数，不认识生命池是怎么存的。
fn resolve_amount(amount: i32, amount_kind: AmountKind, current_hp: i32, max_hp: i32) -> i32 {
    match amount_kind {
        AmountKind::Flat => amount,
        AmountKind::MaxHpPct => ((max_hp as f32) * (amount as f32 / 100.0)).round() as i32,
        AmountKind::CurrentHpPct => {
            ((current_hp.max(0) as f32) * (amount as f32 / 100.0)).round() as i32
        }
    }
}

/// 施加/叠加一条效果：刷新持续时间、按 `stacking` 合并层数。
pub fn apply_effect(
    statuses: &mut StatusEffects,
    handle: &Handle<EffectAsset>,
    asset: &EffectAsset,
    stacks: u8,
) {
    statuses.apply(
        handle.clone(),
        stacks,
        stack_rule(asset.stacking),
        asset.max_stacks,
    );
    if let Some(entry) = statuses
        .entries
        .iter_mut()
        .find(|entry| entry.effect.id() == handle.id())
    {
        entry.remaining = asset.duration;
    }
}

/// 推进所有状态：到期移除；到 tick 间隔就产生 `StatusTickEvent`。
pub fn tick_effects(
    statuses: &mut StatusEffects,
    assets: &Assets<EffectAsset>,
    dt: f32,
    current_hp: i32,
    max_hp: i32,
) -> Vec<StatusTickEvent> {
    let mut events = Vec::new();
    statuses.entries.retain_mut(|entry| {
        entry.remaining = (entry.remaining - dt).max(0.0);
        if entry.remaining <= 0.0 {
            return false;
        }
        let Some(asset) = assets.get(&entry.effect) else {
            return true;
        };
        match &asset.tick {
            EffectTick::None | EffectTick::StatModifier { .. } | EffectTick::Control { .. } => true,
            EffectTick::DamageOverTime {
                damage_type,
                amount,
                amount_kind,
                interval,
            } => {
                if *interval <= 0.0 {
                    return true;
                }
                entry.tick_accum += dt;
                while entry.tick_accum >= *interval {
                    entry.tick_accum -= *interval;
                    let total = resolve_amount(*amount, *amount_kind, current_hp, max_hp)
                        * entry.stacks as i32;
                    if total > 0 {
                        events.push(StatusTickEvent::Damage {
                            damage_type: damage_type.clone(),
                            amount: total,
                        });
                    }
                }
                true
            }
            EffectTick::HealOverTime {
                amount,
                amount_kind,
                interval,
            } => {
                if *interval <= 0.0 {
                    return true;
                }
                entry.tick_accum += dt;
                while entry.tick_accum >= *interval {
                    entry.tick_accum -= *interval;
                    let total = resolve_amount(*amount, *amount_kind, current_hp, max_hp)
                        * entry.stacks as i32;
                    if total > 0 {
                        events.push(StatusTickEvent::Heal { amount: total });
                    }
                }
                true
            }
        }
    });
    events
}
