//! 伤害效果集成测试：`ActionTriggered` → effect 自己算 → 结果消息 → 落地。
//!
//! 只断言可观测结果（血量、`Dead`），不依赖内部消息。

mod common;

use bevy_ecs::prelude::*;
use bevy_ecs::schedule::Schedule;
use recompute::Final;
use resource::{Current, Pool};
use value::Milli;

use combat::{
    Accuracy, ActionTriggered, Armor, DamageTriggered, Dead, Evasion, FireDamage, Health,
    MindPower, MindSave, OnComplete, PhysicalDamage, PhysicalPower, PhysicalSave, Random,
    SpellPower, SpellSave, TargetIntent, damage_apply_system, trigger_on_complete,
};

/// 九项派生值齐全的实体（`DerivedView` 要求组件齐全）。
fn spawn_actor(
    world: &mut World,
    accuracy: i32,
    evasion: i32,
    armor: i32,
    physical_power_value: i32,
    spell_power_value: i32,
) -> Entity {
    world
        .spawn((
            Final::<Accuracy>::new(Milli::from_int(accuracy)),
            Final::<Evasion>::new(Milli::from_int(evasion)),
            Final::<Armor>::new(Milli::from_int(armor)),
            Final::<PhysicalPower>::new(Milli::from_int(physical_power_value)),
            Final::<SpellPower>::new(Milli::from_int(spell_power_value)),
            Final::<MindPower>::new(Milli::ZERO),
            Final::<PhysicalSave>::new(Milli::ZERO),
            Final::<SpellSave>::new(Milli::ZERO),
            Final::<MindSave>::new(Milli::ZERO),
            Health::bundle(Milli::from_int(100)),
        ))
        .id()
}

fn spawn_payload<T: Component>(world: &mut World, effect: T) -> Entity {
    world.spawn((OnComplete, effect)).id()
}

fn complete_action(world: &mut World, actor: Entity, payload: Entity, target: Option<Entity>) {
    world
        .resource_mut::<Messages<ActionTriggered>>()
        .write(ActionTriggered {
            actor,
            payload,
            targeting: match target {
                Some(target) => TargetIntent::Unit(target),
                None => TargetIntent::SelfOnly,
            },
        });
}

fn world_with_systems() -> (World, Schedule) {
    let mut world = World::new();
    world.insert_resource(Random::from_seed(7));
    world.init_resource::<Messages<ActionTriggered>>();
    world.init_resource::<Messages<DamageTriggered>>();

    let mut schedule = Schedule::default();
    schedule.add_systems(
        (
            trigger_on_complete::<FireDamage>,
            trigger_on_complete::<PhysicalDamage>,
            damage_apply_system,
        )
            .chain(),
    );
    (world, schedule)
}

fn health_of(world: &World, entity: Entity) -> Milli {
    world
        .get::<Current<Health>>(entity)
        .expect("测试夹具 spawn 的角色一定带 Health 池")
        .current()
}

#[test]
fn fire_damage_is_never_miss_and_ignores_armor() {
    let (mut world, mut schedule) = world_with_systems();
    let source = spawn_actor(&mut world, 0, 0, 0, 0, 42);
    let target = spawn_actor(&mut world, 0, 0, 10, 0, 0);

    let fire = spawn_payload(
        &mut world,
        FireDamage {
            base: Milli::from_int(10),
            hits: 1,
        },
    );
    complete_action(&mut world, source, fire, Some(target));
    schedule.run(&mut world);

    // 必中、不吃护甲：10 + 42 × 0.8 = 43.6
    assert_eq!(health_of(&world, target), Milli::from_f32(56.4));
}

#[test]
fn physical_damage_rolls_hit_then_armor() {
    let (mut world, mut schedule) = world_with_systems();
    // 命中远高于闪避 → 夹到 95%；目标 5 点护甲。
    let source = spawn_actor(&mut world, 100, 0, 0, 0, 0);
    let target = spawn_actor(&mut world, 0, 0, 5, 0, 0);
    // 血池拉大，避免多段伤害打死导致“已死跳过”干扰断言。
    world
        .entity_mut(target)
        .insert(Health::bundle(Milli::from_int(1000)));

    let physical = spawn_payload(
        &mut world,
        PhysicalDamage {
            base: Milli::from_int(40),
            hits: 20,
        },
    );
    complete_action(&mut world, source, physical, Some(target));
    schedule.run(&mut world);

    // 每段：40 − min(5, 40 × 50%) = 35；固定种子下命中次数确定。
    let lost = Milli::from_int(1000) - health_of(&world, target);
    let hits = lost.to_f32_for_display() / 35.0;
    assert!((1.0..=20.0).contains(&hits), "命中段数 = {hits}");
}

#[test]
fn lethal_damage_marks_dead_and_stops_further_damage() {
    let (mut world, mut schedule) = world_with_systems();
    let source = spawn_actor(&mut world, 0, 0, 0, 0, 0);
    let target = spawn_actor(&mut world, 0, 0, 0, 0, 0);
    world
        .entity_mut(target)
        .insert(Health::bundle(Milli::from_int(10)));

    let fire = spawn_payload(
        &mut world,
        FireDamage {
            base: Milli::from_int(30),
            hits: 1,
        },
    );
    complete_action(&mut world, source, fire, Some(target));
    schedule.run(&mut world);

    assert!(world.get::<Dead>(target).is_some());
    assert_eq!(health_of(&world, target), Milli::ZERO);

    // 已死目标再触发：血量不再变化。
    complete_action(&mut world, source, fire, Some(target));
    schedule.run(&mut world);
    assert_eq!(health_of(&world, target), Milli::ZERO);
}
