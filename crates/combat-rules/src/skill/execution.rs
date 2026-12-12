//! Effect 组合器解释器（S4）：把 `talent::ExecutionNode` 树展开成一段 `Effect`。
//!
//! **纯逻辑**：不查 ECS、不碰时间，只消费调用方预先算好的快照（[`ExecutionContext`]）。
//! 这样组合器语义可以在没有窗口/没有资产的情况下单测；执行层（施法/投射物）只负责
//! 把"本次命中"的数值快照填进来。
//!
//! 树节点语义（与 `docs/design/半季时制-技能系统-v1.md` §五对齐）：
//!
//! | 节点 | 语义 |
//! |---|---|
//! | `Sequence` | 按顺序展开（有副作用时顺序重要） |
//! | `Parallel` | 同一瞬间展开（对瞬时 Effect 与 Sequence 结果相同，保留语义位） |
//! | `Conditional` | 按目标/自身生命百分比二选一 |
//! | `Repeat` | 重复 `times` 次（解释器夹到 [`MAX_REPEAT`] 防数据刷爆） |
//! | `Damage` | 本天赋伤害（调用方已算好等级/变体/形状衰减） |
//! | `ApplyStatus` | 施加状态效果 |
//! | `Heal` | 给目标回血（不超过上限） |
//! | `HealSelf` | 给自己回血（吸血/自愈） |
//!
//! **刻意不做**：不在这里推进时间。需要"等 0.5s 再爆炸"的，属于 Process（S2）范畴。

use bevy::asset::Handle;
use bevy::prelude::Entity;
use content_data::loaders::damage_loader::{DamageTypeAsset, PowerKind};
use value::Milli;

use crate::skill::effect::{
    CreateSurfaceEffect, DamageEffect, DisplaceEffect, DisplaceMode, Effect, HealEffect,
    StatusApply,
};
use spatial::TilePos;
use talent::{ExecutionCondition, ExecutionNode};

/// 一次命中的结算快照（执行树的输入）。
#[derive(Debug, Clone)]
pub struct ExecutionContext {
    /// 施法者/归属单位（冲锋位移的移动对象、撞墙伤害的来源）。
    pub actor: Entity,
    /// 本次结算的目标。
    pub target: Entity,
    /// 本天赋伤害：已含等级曲线/变体倍率/形状衰减（`Damage` 叶子直接用）。
    pub hit_damage: Milli,
    pub damage_type: Option<Handle<DamageTypeAsset>>,
    pub is_attack: bool,
    pub ignores_cover: bool,
    /// 施加状态用的强度/豁免系。
    pub power: Milli,
    pub save_kind: PowerKind,
    /// 目标生命百分比（0.0..=1.0，UI/条件用）。
    pub target_hp_percent: f32,
    /// 施法者自身生命百分比。
    pub self_hp_percent: f32,
    /// 本次结算的落点格（铺地表类叶子用；无落点时为 `None`）。
    pub target_pos: Option<TilePos>,
}

/// 重复上限：数据写太大也不会把一帧刷爆。
pub const MAX_REPEAT: u8 = 8;

/// 展开执行树（根节点），返回本次要结算的 Effect 序列。
pub fn execute_root(node: &ExecutionNode, ctx: &ExecutionContext) -> Vec<Effect> {
    let mut out = Vec::new();
    execute(node, ctx, &mut out);
    out
}

/// 递归展开（`out` 按结算顺序追加）。
pub fn execute(node: &ExecutionNode, ctx: &ExecutionContext, out: &mut Vec<Effect>) {
    match node {
        ExecutionNode::Sequence(nodes) | ExecutionNode::Parallel(nodes) => {
            for child in nodes {
                execute(child, ctx, out);
            }
        }
        ExecutionNode::Conditional {
            condition,
            then_node,
            otherwise,
        } => {
            let branch = if condition_holds(condition, ctx) {
                Some(then_node.as_ref())
            } else {
                otherwise.as_deref()
            };
            if let Some(branch) = branch {
                execute(branch, ctx, out);
            }
        }
        ExecutionNode::Repeat { times, node } => {
            for _ in 0..(*times).clamp(1, MAX_REPEAT) {
                execute(node, ctx, out);
            }
        }
        ExecutionNode::Damage => {
            if ctx.hit_damage > Milli::ZERO {
                out.push(Effect::Damage(DamageEffect {
                    source: None,
                    target: ctx.target,
                    amount: ctx.hit_damage,
                    damage_type: ctx.damage_type.clone(),
                    is_attack: ctx.is_attack,
                    ignores_cover: ctx.ignores_cover,
                }));
            }
        }
        ExecutionNode::ApplyStatus { effect, stacks } => {
            out.push(Effect::ApplyStatus(StatusApply {
                target: ctx.target,
                power: ctx.power,
                kind: ctx.save_kind,
                effect: effect.clone(),
                stacks: (*stacks).max(1),
            }));
        }
        ExecutionNode::Heal { amount } => {
            if *amount > 0 {
                out.push(Effect::Heal(HealEffect {
                    source: Some(ctx.actor),
                    target: ctx.target,
                    amount: Milli::from_int(*amount),
                }));
            }
        }
        ExecutionNode::HealSelf { amount } => {
            if *amount > 0 {
                out.push(Effect::Heal(HealEffect {
                    source: Some(ctx.actor),
                    target: ctx.actor,
                    amount: Milli::from_int(*amount),
                }));
            }
        }
        ExecutionNode::Surface { surface, radius } => {
            if let Some(center) = ctx.target_pos {
                out.push(Effect::CreateSurface(CreateSurfaceEffect {
                    center,
                    surface: surface.clone(),
                    radius: *radius,
                }));
            }
        }
        ExecutionNode::Charge { max_tiles } => {
            // 冲锋：移动的是施法者自己，方向朝目标；撞墙额外结算由数据决定（当前无）。
            // 命中伤害随本次 `hit_damage`（等级曲线/形状衰减已在 ctx 里算好）走，
            // 由 `settle_displace` 在“到达锚点相邻”时结算，不再另发 `Damage` 叶子。
            out.push(Effect::Displace(DisplaceEffect {
                actor: ctx.actor,
                target: ctx.actor,
                anchor: ctx.target,
                max_tiles: *max_tiles,
                mode: DisplaceMode::ChargeToward,
                collision_damage: None,
                collision_damage_type: None,
                collision_effect: None,
                hit_damage: (ctx.hit_damage > Milli::ZERO).then_some(ctx.hit_damage),
                hit_damage_type: ctx.damage_type.clone(),
            }));
        }
        ExecutionNode::Knockback {
            tiles,
            collision_damage,
            collision_damage_type,
            collision_effect,
            collision_stacks,
        } => {
            // 击退：把目标从施法者方向推开；撞墙结算额外伤害/状态。
            out.push(Effect::Displace(DisplaceEffect {
                actor: ctx.actor,
                target: ctx.target,
                anchor: ctx.actor,
                max_tiles: *tiles,
                mode: DisplaceMode::PushAway,
                collision_damage: collision_damage.map(Milli::from_int),
                collision_damage_type: collision_damage_type.clone(),
                collision_effect: collision_effect
                    .clone()
                    .map(|handle| (handle, (*collision_stacks).max(1))),
                hit_damage: None,
                hit_damage_type: None,
            }));
        }
    }
}

/// 条件判定：**严格低于**阈值（浮点比较加 epsilon 容错，避免 0.299999 边界抖动）。
fn condition_holds(condition: &ExecutionCondition, ctx: &ExecutionContext) -> bool {
    const EPSILON: f32 = 1e-4;
    match condition {
        ExecutionCondition::TargetHpBelowPercent(percent) => {
            ctx.target_hp_percent < percent.max(0.0) - EPSILON
        }
        ExecutionCondition::SelfHpBelowPercent(percent) => {
            ctx.self_hp_percent < percent.max(0.0) - EPSILON
        }
    }
}

/// 生命百分比（0.0..=1.0；`max <= 0` 视为 0）。
pub fn hp_percent(current: i32, max: i32) -> f32 {
    if max <= 0 || current <= 0 {
        return 0.0;
    }
    (current as f32 / max as f32).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::{ExecutionContext, execute_root, hp_percent};
    use crate::skill::Effect;
    use bevy::prelude::Entity;
    use content_data::loaders::damage_loader::PowerKind;
    use spatial::TilePos;
    use talent::{ExecutionCondition, ExecutionNode};
    use value::Milli;

    fn handle() -> bevy::asset::Handle<content_data::loaders::effect_loader::EffectAsset> {
        bevy::asset::Handle::default()
    }

    fn ctx(target_hp: f32, self_hp: f32) -> ExecutionContext {
        ExecutionContext {
            actor: Entity::PLACEHOLDER,
            target: Entity::PLACEHOLDER,
            hit_damage: Milli::from_int(10),
            damage_type: None,
            is_attack: true,
            ignores_cover: false,
            power: Milli::from_int(100),
            save_kind: PowerKind::Spell,
            target_hp_percent: target_hp,
            self_hp_percent: self_hp,
            target_pos: Some(TilePos::new(3, 4)),
        }
    }

    #[test]
    fn sequence_and_parallel_expand_in_order() {
        let tree = ExecutionNode::Sequence(vec![
            ExecutionNode::Damage,
            ExecutionNode::ApplyStatus {
                effect: handle(),
                stacks: 2,
            },
        ]);
        let effects = execute_root(&tree, &ctx(1.0, 1.0));
        assert_eq!(effects.len(), 2);
        assert!(matches!(effects[0], Effect::Damage(_)), "先伤害");
        assert!(
            matches!(effects[1], Effect::ApplyStatus(ref apply) if apply.stacks == 2),
            "后施加状态"
        );

        let parallel = ExecutionNode::Parallel(vec![
            ExecutionNode::ApplyStatus {
                effect: handle(),
                stacks: 1,
            },
            ExecutionNode::Damage,
        ]);
        assert_eq!(execute_root(&parallel, &ctx(1.0, 1.0)).len(), 2);
    }

    #[test]
    fn conditional_picks_branch_on_target_hp() {
        let tree = ExecutionNode::Conditional {
            condition: ExecutionCondition::TargetHpBelowPercent(0.3),
            then_node: Box::new(ExecutionNode::ApplyStatus {
                effect: handle(),
                stacks: 1,
            }),
            otherwise: Some(Box::new(ExecutionNode::Damage)),
        };
        // 目标 80% 血 → 走 otherwise（伤害）。
        let healthy = execute_root(&tree, &ctx(0.8, 1.0));
        assert!(matches!(healthy[0], Effect::Damage(_)));
        // 目标 20% 血 → 走 then（处决效果）。
        let low = execute_root(&tree, &ctx(0.2, 1.0));
        assert!(matches!(low[0], Effect::ApplyStatus(_)));
    }

    #[test]
    fn conditional_uses_self_hp_percent() {
        let tree = ExecutionNode::Conditional {
            condition: ExecutionCondition::SelfHpBelowPercent(0.5),
            then_node: Box::new(ExecutionNode::Damage),
            otherwise: None,
        };
        assert_eq!(
            execute_root(&tree, &ctx(1.0, 0.9)).len(),
            0,
            "自己健康不触发"
        );
        assert_eq!(execute_root(&tree, &ctx(1.0, 0.2)).len(), 1, "自己低血触发");
    }

    #[test]
    fn repeat_is_clamped_and_zero_damage_skips_damage_leaf() {
        let repeat = ExecutionNode::Repeat {
            times: 200,
            node: Box::new(ExecutionNode::ApplyStatus {
                effect: handle(),
                stacks: 1,
            }),
        };
        assert_eq!(
            execute_root(&repeat, &ctx(1.0, 1.0)).len(),
            super::MAX_REPEAT as usize
        );
        let mut zero = ctx(1.0, 1.0);
        zero.hit_damage = Milli::ZERO;
        assert!(
            execute_root(&ExecutionNode::Damage, &zero).is_empty(),
            "0 伤害不应产生结算"
        );
    }

    #[test]
    fn surface_leaf_uses_target_tile() {
        use crate::skill::effect::Effect;
        use content_data::loaders::surface_loader::SurfaceAsset;
        use talent::ExecutionNode;

        let tree = ExecutionNode::Surface {
            surface: bevy::asset::Handle::<SurfaceAsset>::default(),
            radius: 1,
        };
        let effects = execute_root(&tree, &ctx(1.0, 1.0));
        assert!(matches!(
            effects.first(),
            Some(Effect::CreateSurface(create)) if create.radius == 1 && create.center == TilePos::new(3, 4)
        ));
    }

    #[test]
    fn charge_and_knockback_emit_displace_effects() {
        use crate::skill::effect::{DisplaceMode, Effect};
        use talent::ExecutionNode;

        let charge = ExecutionNode::Charge { max_tiles: 3 };
        let effects = execute_root(&charge, &ctx(1.0, 1.0));
        assert!(matches!(
            effects.first(),
            Some(Effect::Displace(displace))
                if displace.mode == DisplaceMode::ChargeToward
                    && displace.max_tiles == 3
                    && displace.hit_damage == Some(Milli::from_int(10))
                    && displace.hit_damage_type.is_none()
        ));

        let kick = ExecutionNode::Knockback {
            tiles: 2,
            collision_damage: Some(5),
            collision_damage_type: None,
            collision_effect: Some(handle()),
            collision_stacks: 1,
        };
        let effects = execute_root(&kick, &ctx(1.0, 1.0));
        assert!(matches!(
            effects.first(),
            Some(Effect::Displace(displace))
                if displace.mode == DisplaceMode::PushAway
                    && displace.max_tiles == 2
                    && displace.collision_damage == Some(Milli::from_int(5))
                    && displace.collision_effect.is_some()
                    && displace.hit_damage.is_none()
        ));
    }

    #[test]
    fn hp_percent_is_bounded() {
        assert_eq!(hp_percent(0, 0), 0.0);
        assert_eq!(hp_percent(-5, 100), 0.0);
        assert_eq!(hp_percent(50, 100), 0.5);
        assert_eq!(hp_percent(200, 100), 1.0);
    }
}
