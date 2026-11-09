//! ToME4 的命中与四层伤害管线。
//!
//! ```text
//! 命中掷骰 → 暴击乘子 → 护甲（物理，平减+韧性）
//!          → 抗性（百分比，先扣穿透）→ 平减 DR → 亲和（转治疗）
//! ```
//!
//! 机制层提供了 `Contest` / `Chance` / `Factor` / `Value` / `Potency`；
//! 但**没有任何一层具体减伤规则**——顺序、上限、穿透都属于规则层。
//! 本文件就是把这套顺序明确写出来的地方。

use bevy_ecs::prelude::*;
use prototype::base::Final;
use prototype::combat::Contest;
use prototype::random::Chance;
use prototype::resource::{Max, PoolViewMut};
use prototype::value::{Factor, Value};
use rand::Rng;

use crate::actor::{
    Affinity, CombatStats, DamageReduction, DamageType, Dead, Health, HealthPool, Penetrations,
    Resistances,
};

/// 命中对抗：命中 vs 闪避，沿用 `prototype::combat::Contest` 的默认线性公式。
pub struct Hit;

impl Contest for Hit {
    type Offense = Value;
    type Defense = Value;
}

/// 抗性上限：最多 70% 减伤。
pub const MAX_RESIST_PERCENT: i32 = 70;
/// 易伤上限：最多 +50% 伤害。
pub const MAX_VULNERABILITY_PERCENT: i32 = 50;

/// 一次攻击的输入。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attack {
    pub damage: Value,
    pub kind: DamageType,
    pub crit_chance: Chance,
    pub crit_mult: Factor,
    pub armor_pen: Value,
    /// 强制命中/必中（`Some(Chance::FULL)` = 必中）。
    pub hit_override: Option<Chance>,
}

impl Attack {
    pub fn new(damage: Value, kind: DamageType) -> Self {
        Self {
            damage,
            kind,
            crit_chance: Chance::ZERO,
            crit_mult: Factor::BASE,
            armor_pen: Value::ZERO,
            hit_override: None,
        }
    }

    pub fn with_crit(mut self, chance: Chance, mult: Factor) -> Self {
        self.crit_chance = chance;
        self.crit_mult = mult;
        self
    }

    pub fn with_armor_pen(mut self, armor_pen: Value) -> Self {
        self.armor_pen = armor_pen;
        self
    }

    pub fn auto_hit(mut self) -> Self {
        self.hit_override = Some(Chance::FULL);
        self
    }
}

/// 一次攻击的结算结果（每一步的中间值都保留，便于 UI trace 与测试）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AttackOutcome {
    pub hit: bool,
    pub crit: bool,
    pub raw: Value,
    pub after_armor: Value,
    pub after_resist: Value,
    pub dealt: Value,
    pub converted: Value,
}

/// 护甲层：`cut = min(max(0, armor − pen), hardiness × damage)`。
pub fn apply_armor(damage: Value, armor: Value, penetration: Value, hardiness: Factor) -> Value {
    if damage.raw() <= 0 {
        return Value::ZERO;
    }
    let effective_armor = armor.raw().saturating_sub(penetration.raw()).max(0);
    let max_cut = hardiness.apply(damage.raw()).max(0);
    let cut = effective_armor.min(max_cut);
    Value::from_raw(damage.raw().saturating_sub(cut))
}

/// 抗性层：先把抗性夹到 `[-50%, +70%]`，再扣穿透；穿透不会把伤害抬到 100% 以上。
pub fn effective_resist_multiplier(resist: Factor, penetration: Factor) -> Factor {
    let resist_percent = 100 - resist.raw();
    let penetration = penetration.raw().max(0);

    if resist_percent >= 0 {
        let capped = resist_percent.min(MAX_RESIST_PERCENT);
        let effective = (capped - penetration).max(0);
        Factor::new(100 - effective)
    } else {
        let vulnerability = (-resist_percent).min(MAX_VULNERABILITY_PERCENT);
        Factor::new(100 + vulnerability)
    }
}

/// 平减层：最终伤害减去固定值，不低于 0。
pub fn apply_flat_reduction(damage: Value, reduction: Value) -> Value {
    Value::from_raw(damage.raw().saturating_sub(reduction.raw()).max(0))
}

/// 结算一次攻击。**不修改世界**，只返回结果；随机数由调用方提供。
#[expect(clippy::too_many_arguments, reason = "伤害管线阶段显式展开，便于单测")]
pub fn resolve_attack(
    attacker: &CombatStats,
    defender: &CombatStats,
    attack: &Attack,
    resistances: &Resistances,
    penetrations: &Penetrations,
    reduction: &DamageReduction,
    affinity: &Affinity,
    rng: &mut impl Rng,
) -> AttackOutcome {
    let hit_chance = attack
        .hit_override
        .unwrap_or_else(|| Hit::chance(attacker.accuracy, defender.evasion));
    if !hit_chance.roll(rng) {
        return AttackOutcome::default();
    }

    let crit = attack.crit_chance.roll(rng);
    let raw = if crit {
        Value::from_raw(attack.crit_mult.apply(attack.damage.raw()))
    } else {
        attack.damage
    };

    let after_armor = if attack.kind == DamageType::Physical {
        apply_armor(raw, defender.armor, attack.armor_pen, defender.hardiness)
    } else {
        raw
    };

    let resist_mult =
        effective_resist_multiplier(resistances.get(attack.kind), penetrations.get(attack.kind));
    let after_resist = Value::from_raw(resist_mult.apply(after_armor.raw()));

    let after_dr = apply_flat_reduction(after_resist, reduction.get(attack.kind));

    let converted = Value::from_raw(
        affinity
            .get(attack.kind)
            .apply(after_dr.raw())
            .clamp(0, after_dr.raw().max(0)),
    );
    let dealt = Value::from_raw(after_dr.raw().saturating_sub(converted.raw()));

    AttackOutcome {
        hit: true,
        crit,
        raw,
        after_armor,
        after_resist,
        dealt,
        converted,
    }
}

/// 伤害落地的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DamageApplied {
    pub dealt: Value,
    pub healed: Value,
    pub killed: bool,
    pub max_hp: Value,
}

/// 把结算结果写进目标的生命值。
///
/// 只做“扣血 / 加血 / 标记死亡”；**打断动作、触发被动不在这里**——
/// 那属于上层流程（见 `talent` / `projectile`），免得机制层反过来依赖规则层。
pub fn apply_outcome(
    world: &mut World,
    target: Entity,
    outcome: &AttackOutcome,
) -> Option<DamageApplied> {
    if world.get::<Dead>(target).is_some() {
        return None;
    }

    let max_hp = world
        .get::<Final<Max<Health>>>(target)
        .map(|max| *max.val())
        .or_else(|| {
            world
                .get::<HealthPool>(target)
                .map(|health| health.current())
        })
        .unwrap_or(Value::ZERO);

    let (dealt, healed, killed) = {
        let mut query = world.query::<PoolViewMut<Health>>();
        let Ok(mut pool) = query.get_mut(world, target) else {
            return None;
        };
        let current = pool
            .current()
            .raw()
            .saturating_sub(outcome.dealt.raw())
            .saturating_add(outcome.converted.raw())
            .clamp(0, max_hp.raw().max(0));
        pool.set_current(Value::from_raw(current));

        (outcome.dealt, outcome.converted, pool.is_empty())
    };

    if killed {
        world.entity_mut(target).insert(Dead);
    }

    Some(DamageApplied {
        dealt,
        healed,
        killed,
        max_hp,
    })
}

/// 伤害是否达到打断阈值（单次 ≥ 10% 最大生命）。
pub fn meets_interrupt_threshold(applied: &DamageApplied) -> bool {
    applied.dealt.raw() >= applied.max_hp.raw() / 10
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    fn value(n: i32) -> Value {
        Value::from_int(n)
    }

    fn rng() -> StdRng {
        StdRng::seed_from_u64(7)
    }

    fn pool(max: Value) -> (HealthPool, Max<Health>, Final<Max<Health>>) {
        (HealthPool::new(max), Max::default(), Final::from_value(max))
    }

    fn stats(accuracy: i32, evasion: i32) -> CombatStats {
        CombatStats {
            accuracy: value(accuracy),
            evasion: value(evasion),
            ..Default::default()
        }
    }

    #[test]
    fn hit_uses_contest_default_formula() {
        let defender = stats(0, 18);
        let attacker = stats(32, 0);
        // 50 + 32 - 18 = 64%
        assert_eq!(
            Hit::chance(attacker.accuracy, defender.evasion).display_percent(),
            64
        );
    }

    #[test]
    fn armor_is_capped_by_hardiness() {
        // 小伤害：护甲高也只吸收 hardiness × damage
        assert_eq!(
            apply_armor(value(10), value(100), Value::ZERO, Factor::new(50)),
            value(5)
        );
        // 大伤害：护甲平减
        assert_eq!(
            apply_armor(value(100), value(30), value(5), Factor::new(50)),
            value(75)
        );
        // 穿透吃满
        assert_eq!(
            apply_armor(value(100), value(20), value(20), Factor::new(50)),
            value(100)
        );
    }

    #[test]
    fn resistance_cap_and_penetration() {
        // 70% 抗性 + 20% 穿透 = 50% 抗性
        assert_eq!(
            effective_resist_multiplier(Factor::percent(-70), Factor::new(20)),
            Factor::new(50)
        );
        // 0% 抗性时穿透不会变成增伤
        assert_eq!(
            effective_resist_multiplier(Factor::BASE, Factor::new(20)),
            Factor::BASE
        );
        // 90% 抗性被夹到 70%
        assert_eq!(
            effective_resist_multiplier(Factor::percent(-90), Factor::ZERO),
            Factor::new(30)
        );
    }

    #[test]
    fn vulnerability_is_capped_at_fifty_percent() {
        assert_eq!(
            effective_resist_multiplier(Factor::percent(200), Factor::ZERO),
            Factor::new(150)
        );
    }

    #[test]
    fn full_pipeline_order() {
        let attacker = stats(100, 0);
        let defender = CombatStats {
            armor: value(30),
            hardiness: Factor::new(50),
            ..stats(0, 0)
        };
        let resist = Resistances::default().with_resist(DamageType::Physical, 50);
        let pen = Penetrations::default();
        let dr = DamageReduction::default().with(DamageType::Physical, value(10));
        let affinity = Affinity::default().with(DamageType::Physical, Factor::new(20));

        let attack = Attack::new(value(100), DamageType::Physical).auto_hit();
        let outcome = resolve_attack(
            &attacker,
            &defender,
            &attack,
            &resist,
            &pen,
            &dr,
            &affinity,
            &mut rng(),
        );

        // 100 → 护甲 cut min(30, 50) = 30 → 70
        assert_eq!(outcome.after_armor, value(70));
        // 50% 抗性 → 35
        assert_eq!(outcome.after_resist, value(35));
        // -10 平减 → 25；20% 亲和 → 转 5，实收 20
        assert_eq!(outcome.dealt, value(20));
        assert_eq!(outcome.converted, value(5));
    }

    #[test]
    fn crit_multiplies_before_layers() {
        let attacker = stats(100, 0);
        let defender = stats(0, 0);
        let attack = Attack::new(value(100), DamageType::Fire)
            .with_crit(Chance::FULL, Factor::new(160))
            .auto_hit();

        let outcome = resolve_attack(
            &attacker,
            &defender,
            &attack,
            &Resistances::default(),
            &Penetrations::default(),
            &DamageReduction::default(),
            &Affinity::default(),
            &mut rng(),
        );

        assert!(outcome.hit);
        assert!(outcome.crit);
        assert_eq!(outcome.raw, value(160));
        assert_eq!(outcome.dealt, value(160));
    }

    #[test]
    fn plain_attack_can_miss() {
        let attacker = stats(0, 0);
        let defender = stats(0, 0);
        let attack = Attack::new(value(100), DamageType::Physical);
        let mut rng = StdRng::seed_from_u64(1);

        let mut hits = 0;
        for _ in 0..1000 {
            let outcome = resolve_attack(
                &attacker,
                &defender,
                &attack,
                &Resistances::default(),
                &Penetrations::default(),
                &DamageReduction::default(),
                &Affinity::default(),
                &mut rng,
            );
            if outcome.hit {
                hits += 1;
            }
        }
        assert!((400..=600).contains(&hits), "50% 命中率，实际 {hits}");
    }

    #[test]
    fn apply_outcome_reduces_health_and_marks_death() {
        let mut world = World::new();
        let target = world.spawn(pool(value(100))).id();

        let outcome = AttackOutcome {
            hit: true,
            dealt: value(30),
            ..Default::default()
        };
        let applied = apply_outcome(&mut world, target, &outcome).unwrap();
        assert_eq!(
            world.get::<HealthPool>(target).unwrap().current(),
            value(70)
        );
        assert!(!applied.killed);
        assert!(world.get::<Dead>(target).is_none());

        let outcome = AttackOutcome {
            hit: true,
            dealt: value(70),
            ..Default::default()
        };
        let applied = apply_outcome(&mut world, target, &outcome).unwrap();
        assert_eq!(
            world.get::<HealthPool>(target).unwrap().current(),
            Value::ZERO
        );
        assert!(applied.killed);
        assert!(world.get::<Dead>(target).is_some());
    }

    #[test]
    fn affinity_heals_through_conversion() {
        let mut world = World::new();
        let target = world.spawn(pool(value(100))).id();
        let outcome = AttackOutcome {
            hit: true,
            dealt: value(70),
            converted: value(30),
            ..Default::default()
        };

        apply_outcome(&mut world, target, &outcome);
        assert_eq!(
            world.get::<HealthPool>(target).unwrap().current(),
            value(60)
        );
    }

    #[test]
    fn dead_target_ignores_damage() {
        let mut world = World::new();
        let target = world.spawn((pool(value(100)), Dead)).id();
        let outcome = AttackOutcome {
            hit: true,
            dealt: value(30),
            ..Default::default()
        };
        assert!(apply_outcome(&mut world, target, &outcome).is_none());
        assert_eq!(
            world.get::<HealthPool>(target).unwrap().current(),
            value(100)
        );
    }

    #[test]
    fn interrupt_threshold_is_ten_percent() {
        let applied = DamageApplied {
            dealt: value(10),
            healed: Value::ZERO,
            killed: false,
            max_hp: value(100),
        };
        assert!(meets_interrupt_threshold(&applied));

        let applied = DamageApplied {
            dealt: value(9),
            ..applied
        };
        assert!(!meets_interrupt_threshold(&applied));
    }
}
