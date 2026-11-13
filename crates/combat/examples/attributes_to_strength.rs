//! 属性 → 强度 → 攻击力：`Computable` 链路 + 装备修正。
//!
//! `cargo run -p combat --example attributes_to_strength`

use adjust::{Adjust, restore_empty};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::schedule::Schedule;
use recompute::{Computable, Final, NoParams, recompute_system};
use value::{Factor, Milli};

/// 原始数据：只有这里写数值，其余全是派生。
#[derive(Component)]
struct Attributes {
    strength: i32,
}

/// 强度标记，结果落在 `Final<Strength>`。
#[derive(Component)]
struct Strength;

impl Computable for Strength {
    type Input = &'static Attributes;
    type InputFilter = Changed<Attributes>;
    type Params = NoParams;

    fn compute_base<'w, 's>(
        input: &<Self::Input as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Milli {
        Milli::from_int(input.strength * 10)
    }
}

/// 攻击力标记：输入是上游派生出来的 `Final<Strength>`。
#[derive(Component)]
struct Power;

impl Computable for Power {
    type Input = &'static Final<Strength>;
    type InputFilter = Changed<Final<Strength>>;
    type Params = NoParams;

    fn compute_base<'w, 's>(
        input: &<Self::Input as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Milli {
        // 10 + 0.8 × 强度
        Milli::from_int(10) + input.value() * Factor::from_percent(80)
    }
}

#[derive(Component)]
#[relationship(relationship_target = Equipment)]
struct EquipOf(Entity);

#[derive(Component, Default)]
#[relationship_target(relationship = EquipOf)]
#[component(on_remove = restore_empty::<Equipment>)]
struct Equipment(Vec<Entity>);

fn show(world: &World, hero: Entity) {
    let strength = world.get::<Final<Strength>>(hero).unwrap().value();
    let power = world.get::<Final<Power>>(hero).unwrap().value();
    println!("STR = {strength}   POW = {power}");
}

fn main() {
    let mut world = World::new();
    world.insert_resource(NoParams);

    let hero = world
        .spawn((
            Attributes { strength: 18 },
            Final::<Strength>::default(),
            Final::<Power>::default(),
            Equipment::default(),
        ))
        .id();

    // 一把 +3 强度的剑；一枚 +20% 攻击力的戒指。
    let sword = world
        .spawn((EquipOf(hero), Adjust::<Strength>::flat(Milli::from_int(3))))
        .id();
    world.spawn((EquipOf(hero), Adjust::<Power>::incr(Factor::percent(20))));
    world.flush();

    let mut schedule = Schedule::default();
    schedule.add_systems(
        (
            recompute_system::<Strength, (Equipment,)>,
            recompute_system::<Power, (Equipment,)>,
        )
            .chain(),
    );

    schedule.run(&mut world);
    // STR = 180 + 3 = 183；POW = 10 + 183 × 0.8 = 156.4，再 ×1.2 = 187.68
    println!("装备齐全：");
    show(&world, hero);

    // 摘下剑：关系目标变化 → 强度重算 → 攻击力跟着重算。
    world.despawn(sword);
    world.flush();
    schedule.run(&mut world);
    println!("摘下剑后：");
    show(&world, hero);
}
