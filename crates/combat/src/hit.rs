//! 闪避判定：由 `StatView` 提供数值，算法可替换。

use value::{Factor, Milli};

use crate::Chance;
use crate::stats::{StatViewItem, accuracy, evasion};

/// 闪避判定。
pub trait EvasionCheck {
    const BASE: Milli = Milli::from_percent(50);
    const SLOPE: Factor = Factor::from_percent(2);
    const MIN: Milli = Milli::from_percent(5);
    const MAX: Milli = Milli::from_percent(95);

    fn chance(attacker: &StatViewItem<'_, '_>, defender: &StatViewItem<'_, '_>) -> Chance;
}

/// 不闪避：法术、精神、环境、DoT。
#[derive(Debug, Clone, Copy, Default)]
pub struct NeverMiss;

impl EvasionCheck for NeverMiss {
    fn chance(_attacker: &StatViewItem<'_, '_>, _defender: &StatViewItem<'_, '_>) -> Chance {
        Chance::FULL
    }
}

/// 物理武器攻击：`accuracy vs evasion`。
#[derive(Debug, Clone, Copy, Default)]
pub struct AccuracyVsEvasion;

impl EvasionCheck for AccuracyVsEvasion {
    fn chance(attacker: &StatViewItem<'_, '_>, defender: &StatViewItem<'_, '_>) -> Chance {
        let accuracy = accuracy(attacker).unwrap_or(Milli::ZERO);
        let evasion = evasion(defender).unwrap_or(Milli::ZERO);
        let diff = accuracy - evasion;
        let ratio = (Self::BASE + diff * Self::SLOPE)
            .max(Self::MIN)
            .min(Self::MAX);
        Chance::from_ratio(ratio)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::{Accuracy, Evasion, StatView};
    use bevy_ecs::prelude::*;
    use recompute::Final;

    fn with_views(f: impl FnOnce(&StatViewItem<'_, '_>, &StatViewItem<'_, '_>)) {
        let mut world = World::new();
        let attacker = world
            .spawn(Final::<Accuracy>::new(Milli::from_int(32)))
            .id();
        let defender = world.spawn(Final::<Evasion>::new(Milli::from_int(18))).id();

        let mut query = world.query::<StatView>();
        let [attacker_view, defender_view] = query.get_many(&world, [attacker, defender]).unwrap();
        f(&attacker_view, &defender_view);
    }

    #[test]
    fn equal_values_give_base_chance() {
        let mut world = World::new();
        let attacker = world
            .spawn(Final::<Accuracy>::new(Milli::from_int(20)))
            .id();
        let defender = world.spawn(Final::<Evasion>::new(Milli::from_int(20))).id();
        let mut query = world.query::<StatView>();
        let [attacker_view, defender_view] = query.get_many(&world, [attacker, defender]).unwrap();
        assert_eq!(
            AccuracyVsEvasion::chance(&attacker_view, &defender_view).display_percent(),
            50
        );
    }

    #[test]
    fn every_point_is_two_percent() {
        with_views(|attacker, defender| {
            assert_eq!(
                AccuracyVsEvasion::chance(attacker, defender).display_percent(),
                78
            );
        });
    }

    #[test]
    fn never_miss_is_full() {
        with_views(|attacker, defender| {
            assert_eq!(NeverMiss::chance(attacker, defender), Chance::FULL);
        });
    }
}
