//! 伤害五阶段、护甲板/九命落地、伤害打断。

use bevy::prelude::*;
use combat::{DerivedView, Health};
use resource::{PoolMut, PoolView};
use rng::{Chance, Random};
use spatial::Footprint;
use value::{Factor, Milli};

use crate::action::ActionOf;
use crate::combat::cast::{CastPhase, CastState};
use crate::combat::contest::{Accuracy, Evasion};
use crate::combat::interrupt::InterruptEvent;
use crate::combat::lethal_save::{LethalSave, LethalSaved};
use crate::components::{CombatStats, DamageReduction, Penetrations, Resistances};
use content_data::loaders::damage_loader::{DamageTypeAsset, PowerKind};

use super::{ApplyEffect, DamageApplied, DamageEvent};

/// 伤害阶段纯计算结果（命中/暴击的随机判定在 `damage_system` 完成，便于单测顺序）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DamageOutcome {
    pub amount: Milli,
    pub hit: bool,
    pub crit: bool,
}

/// 抗性倍率：正抗性最多 70%，负抗性视为易伤且最多 +50%；
/// 穿透只抵消正抗性，不会把伤害抬到 100% 以上（易伤时也不叠加穿透）。
fn resist_factor(resistance: f32, penetration: f32) -> Factor {
    let multiplier = if resistance >= 0.0 {
        let capped = resistance.min(0.70);
        let effective = (capped - penetration.max(0.0)).max(0.0);
        1.0 - effective
    } else {
        let vulnerability = (-resistance).min(0.50);
        1.0 + vulnerability
    };
    // 抗性本身是"倍率"语义：`0.7` → `-30%` 加成 → `Factor::percent_f32(-30.0)`。
    Factor::percent_f32((multiplier - 1.0) * 100.0)
}

/// 把定点伤害按浮点倍率缩放（只用于暴击/掩体/形状这类数据侧倍率）。
///
/// 结果仍以 [`Milli`] 保存；倍率来自内容/机制层时优先用 `Factor` 直接相乘。
pub(crate) fn scale_amount(amount: Milli, factor: f32) -> Milli {
    Milli::from_f32(amount.to_f32() * factor)
}

/// 伤害阶段的攻方数值：暴击倍率与护甲穿透都是**旋钮**（来自 [`CombatStats`]）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AttackProfile {
    /// 暴击倍率（1.6 = 160% 伤害）；`crit == false` 时不参与。
    pub crit_mult: f32,
    /// 护甲穿透（定点）。
    pub armor_pen: Milli,
}

/// 伤害阶段的守方数值：护甲来自 `Final<Armor>`，韧性是旋钮（来自 [`CombatStats`]）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DefenseProfile {
    /// 护甲（定点，来自 `Final<combat::Armor>`）。
    pub armor: Milli,
    /// 护甲韧性：最多吸收这一击的百分比（0.0..=1.0）。
    pub hardiness: f32,
}

/// 纯函数：按固定顺序算最终伤害：
/// 暴击倍率 → 护甲（仅物理且非环境，hardiness 封顶） → 抗性-穿透 → 平减 → 掩体。
///
/// - `is_attack == false`（DoT/环境）：跳过暴击/护甲；
/// - `damage_type.environmental == true`：跳过护甲与抗性阶段（只吃平减）；
/// - 掩体只在 `ignores_cover == false` 时乘；
/// - 全程定点（[`Milli`]）：不再在阶段之间取整，落地时才扣池；
/// - 攻守数值由调用方从 `Final<...>` / 旋钮现场取（[`AttackProfile`] / [`DefenseProfile`]），
///   不在组件里缓存派生值。
#[expect(clippy::too_many_arguments, reason = "伤害管线阶段显式展开，便于单测")]
pub fn damage_stages(
    base_amount: Milli,
    hit: bool,
    crit: bool,
    is_attack: bool,
    attack: Option<AttackProfile>,
    defense: Option<DefenseProfile>,
    damage_type: Option<&DamageTypeAsset>,
    resistances: Option<&Resistances>,
    penetrations: Option<&Penetrations>,
    reductions: Option<&DamageReduction>,
    cover: f32,
    ignores_cover: bool,
) -> DamageOutcome {
    if !hit {
        return DamageOutcome {
            amount: Milli::ZERO,
            hit: false,
            crit: false,
        };
    }

    let mut amount = base_amount.max(Milli::ZERO);

    // 环境/真实伤害跳过一切百分比减伤（护甲与抗性）。
    let environmental = damage_type.is_some_and(|damage_type| damage_type.environmental);

    // 暴击 + 护甲（攻击类且非环境伤害才走）。
    if is_attack && let (Some(attack), Some(defense)) = (attack, defense) {
        if crit {
            amount = scale_amount(amount, attack.crit_mult.max(1.0));
        }
        let physical = !environmental
            && damage_type.is_none_or(|damage_type| damage_type.power_kind == PowerKind::Physical);
        if physical {
            let armor = (defense.armor - attack.armor_pen).max(Milli::ZERO);
            let cap = scale_amount(amount, defense.hardiness.clamp(0.0, 1.0));
            amount = (amount - armor.min(cap)).max(Milli::ZERO);
        }
    }

    let resist_key = damage_type
        .and_then(|damage_type| damage_type.resist_key.as_deref())
        .unwrap_or("physical");

    // 抗性 - 穿透（环境/真实伤害跳过）。
    if !environmental {
        let resistance = resistances.map_or(0.0, |resistances| resistances.get(resist_key));
        let penetration = penetrations.map_or(0.0, |penetrations| penetrations.get(resist_key));
        amount *= resist_factor(resistance, penetration);
    }

    // 平减。
    let reduction = reductions.map_or(0, |reductions| reductions.get(resist_key));
    amount = (amount - Milli::from_int(reduction.max(0))).max(Milli::ZERO);

    // 掩体（战斗与体素的唯一交点由调用方查表后传入，本函数不碰体素类型）。
    if !ignores_cover {
        amount = scale_amount(amount, 1.0 - cover.clamp(0.0, 1.0));
    }

    DamageOutcome {
        amount,
        hit: true,
        crit,
    }
}

/// 伤害系统：命中/暴击掷骰 → `damage_stages` → 落到 `Health` → 发 `DamageApplied`。
/// 命中方向：用攻击者相对目标的方位与目标朝向做点积判定。
///
/// - 目标没有 `Facing` 或攻击者没有位置（DoT/环境）→ 正面（不享受背刺）。
/// - 点积 > 0 = 正面，= 0 = 侧面，< 0 = 背面。
pub fn hit_side(
    source: Option<Entity>,
    target: Entity,
    footprints: &Query<&Footprint>,
    facings: &Query<&crate::components::Facing>,
) -> crate::combat::plates::HitSide {
    use crate::combat::plates::HitSide;
    let Ok(facing) = facings.get(target) else {
        return HitSide::Front;
    };
    let (Ok(target_footprint), Some(source)) = (footprints.get(target), source) else {
        return HitSide::Front;
    };
    let Ok(source_footprint) = footprints.get(source) else {
        return HitSide::Front;
    };
    let dx = source_footprint.origin.x - target_footprint.origin.x;
    let dy = source_footprint.origin.y - target_footprint.origin.y;
    let dot = dx * facing.dx + dy * facing.dy;
    if dot > 0 {
        HitSide::Front
    } else if dot == 0 {
        HitSide::Flank
    } else {
        HitSide::Back
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "伤害结算要同时读攻守双方与抗性/穿透/平减/体素，参数显式展开便于核对管线顺序"
)]
pub fn damage_system(
    mut events: MessageReader<DamageEvent>,
    damage_types: Res<Assets<DamageTypeAsset>>,
    fighters: Query<(DerivedView, &CombatStats)>,
    mut healths: Query<PoolMut<Health>>,
    resistances: Query<&Resistances>,
    penetrations: Query<&Penetrations>,
    reductions: Query<&DamageReduction>,
    footprints: Query<&Footprint>,
    voxel: Option<Res<voxel::query::VoxelWorld>>,
    mut random: Option<ResMut<Random>>,
    mut applied: MessageWriter<DamageApplied>,
    mut saves: Query<&mut LethalSave>,
    mut saved: MessageWriter<LethalSaved>,
    mut armor_hooks: PlateHooks,
    facings: Query<&crate::components::Facing>,
) {
    for event in events.read() {
        let damage_type = event
            .damage_type
            .as_ref()
            .and_then(|handle| damage_types.get(handle));

        // 命中/暴击/护甲需要的派生值从 `Final<...>` 现场读，旋钮从 [`CombatStats`] 读：
        // 攻守双方都只有"有派生值 + 有旋钮"时才掷骰（缺组件 = 测试木桩，跳过随机）。
        let attacker = event.source.and_then(|source| fighters.get(source).ok());
        let defender = fighters.get(event.target).ok();

        // ① 命中 / ② 暴击（只有攻击类伤害掷骰）。
        let mut hit = true;
        let mut crit = false;
        if event.is_attack
            && let (Some((attack_view, attack_knobs)), Some((defend_view, _))) =
                (attacker.as_ref(), defender.as_ref())
        {
            let hit_chance = Accuracy::new(attack_view.accuracy.value())
                .chance(Evasion::new(defend_view.evasion.value()));
            hit = match random.as_mut() {
                Some(rng) => hit_chance.roll(rng.rng()),
                None => true,
            };
            if hit {
                let crit_percent =
                    (attack_knobs.crit_chance.clamp(0.0, 1.0) * 100.0).round() as i32;
                let crit_chance = Chance::from_percent(crit_percent);
                crit = match random.as_mut() {
                    Some(rng) => crit_chance.roll(rng.rng()),
                    None => false,
                };
            }
        }

        if !hit {
            applied.write(DamageApplied {
                source: event.source,
                target: event.target,
                damage_type: event.damage_type.clone(),
                amount: Milli::ZERO,
                hit: false,
                crit: false,
                direct: event.is_attack,
            });
            continue;
        }

        // ⑥ 掩体查询（战斗与体素的唯一交点就在这里）。
        let cover = if event.ignores_cover {
            0.0
        } else {
            match (voxel.as_deref(), footprints.get(event.target)) {
                (Some(world), Ok(footprint)) => world.cover_at(footprint.origin),
                _ => 0.0,
            }
        };

        // ⑤.4 命中方向：按目标朝向判定正面 / 侧面 / 背面（背刺加成 + 绕盾）。
        let side = hit_side(event.source, event.target, &footprints, &facings);
        let side_multiplier: f32 = if event.is_attack {
            match side {
                crate::combat::plates::HitSide::Back => 1.25,
                crate::combat::plates::HitSide::Flank => 1.10,
                crate::combat::plates::HitSide::Front => 1.0,
            }
        } else {
            1.0
        };
        let incoming = if (side_multiplier - 1.0).abs() > f32::EPSILON {
            event.amount * Factor::from_percent((side_multiplier * 100.0).round() as i32)
        } else {
            event.amount
        };

        // 攻守数值现场组装成阶段输入（不落任何快照组件）。
        let attack = attacker.as_ref().map(|(_, knobs)| AttackProfile {
            crit_mult: knobs.crit_mult,
            armor_pen: knobs.armor_pen,
        });
        let defense = defender.as_ref().map(|(view, knobs)| DefenseProfile {
            armor: view.armor.value(),
            hardiness: knobs.hardiness,
        });
        let outcome = damage_stages(
            incoming,
            hit,
            crit,
            event.is_attack,
            attack,
            defense,
            damage_type,
            resistances.get(event.target).ok(),
            event.source.and_then(|s| penetrations.get(s).ok()),
            reductions.get(event.target).ok(),
            cover,
            event.ignores_cover,
        );
        // ⑤.5 护甲板（部位）吸收：先扣板子耐久，破板溢出才进生命。
        // 与九命同层内联——跨系统往返会出现"先掉血后破甲"的错序。
        let mut outcome_amount = outcome.amount;
        if outcome.hit
            && let Ok(mut armor) = armor_hooks.plates.get_mut(event.target)
        {
            let (overflow, broken_index) = armor.absorb(side, outcome_amount);
            if let Some(index) = broken_index {
                let plate = &armor.plates[index];
                armor_hooks
                    .broken
                    .write(crate::combat::plates::PlateBroken {
                        unit: event.target,
                        name: plate.name.clone(),
                    });
                // 破板施加状态（破甲/虚弱等）：走 Effect 管线统一结算。
                if let Some(effect) = plate.break_effect.clone() {
                    armor_hooks.effects.write(ApplyEffect {
                        target: event.target,
                        effect,
                        stacks: plate.break_stacks,
                        power: Milli::from_int(500),
                        kind: PowerKind::Physical,
                    });
                }
            }
            outcome_amount = overflow;
        }

        // 实际落地伤害直接扣定点池：`DamageApplied.amount` 就是池上的实际变化量，
        // 不再经过 `i32` 往返（`to_int()` 只用于显示/阈值比较）。
        let landed = match healths.get_mut(event.target) {
            Ok(mut health) => {
                let before = health.current();
                // 九命（S6a）：致命伤害先拦截，改写为守 1..=max 血。
                if outcome.hit
                    && let Ok(mut save) = saves.get_mut(event.target)
                    && let Some(remaining) = save.try_save(before, outcome_amount, &mut random)
                {
                    health.set_current(remaining);
                    let landed = before - remaining;
                    saved.write(LethalSaved {
                        unit: event.target,
                        remaining_hp: remaining,
                    });
                    applied.write(DamageApplied {
                        source: event.source,
                        target: event.target,
                        damage_type: event.damage_type.clone(),
                        amount: landed,
                        hit: true,
                        crit: outcome.crit,
                        direct: event.is_attack,
                    });
                    before - health.current()
                } else {
                    health.take(outcome_amount);
                    before - health.current()
                }
            }
            Err(_) => Milli::ZERO,
        };
        applied.write(DamageApplied {
            source: event.source,
            target: event.target,
            damage_type: event.damage_type.clone(),
            amount: landed,
            hit: outcome.hit,
            crit: outcome.crit,
            direct: event.is_attack,
        });
    }
}

/// 伤害结算里的护甲板相关访问（板子耐久 / 破板消息 / 破板效果）。
///
/// 打包成 `SystemParam` 只为把 `damage_system` 的参数压回 Bevy 的 16 上限；
/// 这三个访问总是一起用，语义上也是一件事。
#[derive(bevy::ecs::system::SystemParam)]
pub struct PlateHooks<'w, 's> {
    plates: Query<'w, 's, &'static mut crate::combat::plates::ArmorPlates>,
    broken: MessageWriter<'w, crate::combat::plates::PlateBroken>,
    effects: MessageWriter<'w, ApplyEffect>,
}

/// 单次伤害达到目标最大生命的一定比例就打断其施法（"够痛就打断"）。
pub const DAMAGE_INTERRUPT_PERCENT: i32 = 10;

/// 伤害打断：读 `DamageApplied`，对正在前摇且可打断的目标发 `InterruptEvent`。
///
/// 直接作用在**实际落地伤害**上（不是结算前的数值），所以抗性/护甲会削弱打断能力。
/// 忽略类别匹配——伤害打断不看伤害系别，只看疼不疼。
pub fn damage_interrupt_system(
    mut applied: MessageReader<DamageApplied>,
    actions: Query<(&ActionOf, &CastState)>,
    pools: Query<PoolView<Health>>,
    mut interrupts: MessageWriter<InterruptEvent>,
) {
    for event in applied.read() {
        if !event.hit || event.amount <= Milli::ZERO {
            continue;
        }
        let Some((_, cast)) = actions
            .iter()
            .find(|(action_of, _)| action_of.0 == event.target)
        else {
            continue;
        };
        if cast.phase != CastPhase::Windup || !cast.interruptible {
            continue;
        }
        let Ok(health) = pools.get(event.target) else {
            continue;
        };
        let threshold =
            Milli::from_int((health.max().to_int() * DAMAGE_INTERRUPT_PERCENT / 100).max(1));
        if event.amount >= threshold {
            interrupts.write(InterruptEvent {
                target: event.target,
                class: cast.interrupt_class,
                power: event.amount,
                ignore_class: true,
            });
        }
    }
}
