//! 减伤：从 `StatView` 读取护甲/抗性，算法可替换。

use value::{Factor, Milli};

use crate::stats::{StatViewItem, armor, resist};

/// 减伤算法。
pub trait DamageReduction {
    /// 护甲最多能吃掉原始伤害的百分比。
    const HARDINESS: Factor = Factor::from_percent(50);
    /// 护甲穿透（v0 固定 0）。
    const ARMOR_PENETRATION: Milli = Milli::ZERO;

    fn reduce(
        damage: Milli,
        attacker: &StatViewItem<'_, '_>,
        defender: &StatViewItem<'_, '_>,
    ) -> Milli;
}

fn resist_of(defender: &StatViewItem<'_, '_>) -> Factor {
    resist(defender)
        .map(Factor::from_ratio)
        .unwrap_or(Factor::ONE)
}

/// 真实伤害：不经过任何减伤。
#[derive(Debug, Clone, Copy, Default)]
pub struct NoReduction;

impl DamageReduction for NoReduction {
    fn reduce(
        damage: Milli,
        _attacker: &StatViewItem<'_, '_>,
        _defender: &StatViewItem<'_, '_>,
    ) -> Milli {
        damage
    }
}

/// 法术/精神：只吃抗性，护甲不参与。
#[derive(Debug, Clone, Copy, Default)]
pub struct ResistanceOnly;

impl DamageReduction for ResistanceOnly {
    fn reduce(
        damage: Milli,
        _attacker: &StatViewItem<'_, '_>,
        defender: &StatViewItem<'_, '_>,
    ) -> Milli {
        (damage * resist_of(defender)).max(Milli::ZERO)
    }
}

/// 物理：护甲平减（受 hardiness 封顶）+ 抗性。
#[derive(Debug, Clone, Copy, Default)]
pub struct ArmorThenResistance;

impl DamageReduction for ArmorThenResistance {
    fn reduce(
        damage: Milli,
        _attacker: &StatViewItem<'_, '_>,
        defender: &StatViewItem<'_, '_>,
    ) -> Milli {
        let armor = armor(defender).unwrap_or(Milli::ZERO).max(Milli::ZERO);
        let armor = (armor - Self::ARMOR_PENETRATION).max(Milli::ZERO);
        let cap = damage * Self::HARDINESS;
        let flat = armor.min(cap);
        ((damage - flat) * resist_of(defender)).max(Milli::ZERO)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::{Armor, Resist, StatView};
    use bevy_ecs::prelude::*;
    use recompute::Final;

    fn with_view(f: impl FnOnce(&StatViewItem<'_, '_>)) {
        let mut world = World::new();
        let entity = world
            .spawn((
                Final::<Armor>::new(Milli::from_int(10)),
                Final::<Resist>::new(Milli::from_f32(0.8)),
            ))
            .id();
        let mut query = world.query::<StatView>();
        let view = query.get(&world, entity).unwrap();
        f(&view);
    }

    #[test]
    fn armor_is_capped_by_hardiness_then_resist() {
        with_view(|target| {
            // (40 - min(10, 40 × 0.5)) × 0.8 = 24
            assert_eq!(
                ArmorThenResistance::reduce(Milli::from_int(40), target, target),
                Milli::from_int(24)
            );
        });
    }

    #[test]
    fn resistance_only_ignores_armor() {
        with_view(|target| {
            // 40 × 0.8 = 32
            assert_eq!(
                ResistanceOnly::reduce(Milli::from_int(40), target, target),
                Milli::from_int(32)
            );
        });
    }

    #[test]
    fn no_reduction_is_identity() {
        with_view(|target| {
            assert_eq!(
                NoReduction::reduce(Milli::from_int(40), target, target),
                Milli::from_int(40)
            );
        });
    }
}
