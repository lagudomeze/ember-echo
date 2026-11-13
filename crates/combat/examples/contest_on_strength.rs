//! 派生强度 → 对抗：`Final<T>` 的 `Milli` 包成语义 newtype，交给 combat 判定。
//!
//! `cargo run -p combat --example contest_on_strength`

use adjust::{Adjust, restore_empty};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::schedule::Schedule;
use combat::{Contest, Potency};
use rand::SeedableRng;
use rand::rngs::StdRng;
use recompute::{Computable, Final, NoParams, recompute_system};
use value::{Factor, Milli};

#[derive(Component)]
struct Attributes {
    strength: i32,
    agility: i32,
}

/// 强度：攻方数值（同时用作命中与物理强度）。
#[derive(Component)]
struct Power;

impl Computable for Power {
    type Input = &'static Attributes;
    type InputFilter = Changed<Attributes>;
    type Params = NoParams;

    fn compute_base<'w, 's>(
        input: &<Self::Input as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Milli {
        Milli::from_int(10 + input.strength * 2)
    }
}

/// 守备：守方数值（同时用作闪避与物理豁免）。
#[derive(Component)]
struct Guard;

impl Computable for Guard {
    type Input = &'static Attributes;
    type InputFilter = Changed<Attributes>;
    type Params = NoParams;

    fn compute_base<'w, 's>(
        input: &<Self::Input as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Milli {
        Milli::from_int(10 + input.agility * 2)
    }
}

// combat 只认 AsRef<Milli>，语义由上层 newtype 区分，避免把闪避当豁免传。
struct Accuracy(Milli);
struct Evasion(Milli);
struct PhysicalPower(Milli);
struct PhysicalSave(Milli);

impl AsRef<Milli> for Accuracy {
    fn as_ref(&self) -> &Milli {
        &self.0
    }
}

impl AsRef<Milli> for Evasion {
    fn as_ref(&self) -> &Milli {
        &self.0
    }
}

impl AsRef<Milli> for PhysicalPower {
    fn as_ref(&self) -> &Milli {
        &self.0
    }
}

impl AsRef<Milli> for PhysicalSave {
    fn as_ref(&self) -> &Milli {
        &self.0
    }
}

/// 命中：50% + 每点差值 1%，夹在 5%~95%。
struct Hit;

impl Contest for Hit {
    type Offense = Accuracy;
    type Defense = Evasion;
}

/// 物理：每点差值 +1% 效果，最多 ×2.5，最低等于完全抵抗。
struct Physical;

impl Potency for Physical {
    type Offense = PhysicalPower;
    type Defense = PhysicalSave;
}

#[derive(Component)]
#[relationship(relationship_target = Equipment)]
struct EquipOf(Entity);

#[derive(Component, Default)]
#[relationship_target(relationship = EquipOf)]
#[component(on_remove = restore_empty::<Equipment>)]
struct Equipment(Vec<Entity>);

fn main() {
    let mut world = World::new();
    world.insert_resource(NoParams);

    let attacker = world
        .spawn((
            Attributes {
                strength: 16,
                agility: 10,
            },
            Final::<Power>::default(),
            Final::<Guard>::default(),
            Equipment::default(),
        ))
        .id();
    let defender = world
        .spawn((
            Attributes {
                strength: 12,
                agility: 14,
            },
            Final::<Power>::default(),
            Final::<Guard>::default(),
            Equipment::default(),
        ))
        .id();

    // 攻方：剑 +4 强度、+10% 强度；守方：盾 +2 守备。
    world.spawn((EquipOf(attacker), Adjust::<Power>::flat(Milli::from_int(4))));
    world.spawn((
        EquipOf(attacker),
        Adjust::<Power>::incr(Factor::percent(10)),
    ));
    world.spawn((EquipOf(defender), Adjust::<Guard>::flat(Milli::from_int(2))));
    world.flush();

    let mut schedule = Schedule::default();
    schedule.add_systems((
        recompute_system::<Power, (Equipment,)>,
        recompute_system::<Guard, (Equipment,)>,
    ));

    schedule.run(&mut world);

    // 攻：10 + 16×2 = 42，+4 = 46，×1.1 = 50.6；守：10 + 14×2 = 38，+2 = 40
    let power = world.get::<Final<Power>>(attacker).unwrap().value();
    let guard = world.get::<Final<Guard>>(defender).unwrap().value();
    println!("攻方强度 = {power}   守方守备 = {guard}");

    let chance = Hit::chance(Accuracy(power), Evasion(guard));
    println!(
        "命中率 = {}%（差值 {} 点）",
        chance.display_percent(),
        power - guard
    );

    let factor = Physical::factor(PhysicalPower(power), PhysicalSave(guard));
    println!("物理效果倍率 = {factor}");

    let mut rng = StdRng::seed_from_u64(7);
    let hits = (0..10_000).filter(|_| chance.roll(&mut rng)).count();
    println!("10000 次判定命中 {hits} 次（期望约 6060）");

    let resisted = Physical::resisted(
        PhysicalPower(Milli::from_int(20)),
        PhysicalSave(Milli::from_int(120)),
    );
    println!("20 vs 120 能否完全抵抗：{resisted}");
}
