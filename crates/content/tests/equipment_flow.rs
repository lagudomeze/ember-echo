//! 装备生效：`Loadout` → 装备实体 → `Adjust<T>` → `Final<主属性>` → 派生值。
//!
//! 这条链把三个机制串起来：关系修正（`adjust::Adjust`）、
//! 属性派生（`attributes::recompute_systems`）与 `Final<...>` 派生值。

use bevy::prelude::*;
use combat_rules::attributes::{self, Accuracy, Armor, AttributesProps, Strength};
use combat_rules::combat::{build_schedule, build_world, step_n};
use combat_rules::components::{CombatStats, Loadout};
use content_data::loaders::object_loader::{
    EquipSlot, ModifierSpec, ObjectAsset, ObjectKind, ObjectModifierOp,
};
use recompute::Final as FinalValue;

fn stats() -> CombatStats {
    CombatStats::default()
}

/// 一把 +2 力量、+2 命中、+4 护甲的武器。
fn sword() -> ObjectAsset {
    ObjectAsset {
        id: "test_sword".into(),
        name: "测试剑".into(),
        kind: ObjectKind::Weapon,
        slot: EquipSlot::MainHand,
        tier: 1,
        requires_level: 1,
        damage: 11,
        armor: 4,
        accuracy: 2,
        evasion: 0,
        modifiers: vec![ModifierSpec {
            stat: "strength".into(),
            op: ObjectModifierOp::Add,
            value: 2.0,
        }],
        material_tag: None,
        quality: 1,
        magic_tag: None,
        description: String::new(),
    }
}

fn armor(world: &World, actor: Entity) -> i32 {
    world
        .get::<FinalValue<Armor>>(actor)
        .expect("Final<Armor>")
        .value()
        .to_int()
}

fn accuracy(world: &World, actor: Entity) -> i32 {
    world
        .get::<FinalValue<Accuracy>>(actor)
        .expect("Final<Accuracy>")
        .value()
        .to_int()
}

fn strength(world: &World, actor: Entity) -> i32 {
    world
        .get::<FinalValue<Strength>>(actor)
        .expect("Final<Strength>")
        .value()
        .to_int()
}

#[test]
fn equipping_an_item_changes_primary_and_derived_stats() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let actor = attributes::spawn_block(
        &mut world,
        AttributesProps {
            strength: 10,
            dexterity: 10,
            ..AttributesProps::default()
        },
        stats(),
    );
    step_n(&mut world, &mut schedule, 2);
    assert_eq!(strength(&world, actor), 10, "未装备时是原始值");

    let weapon = world.resource_mut::<Assets<ObjectAsset>>().add(sword());
    world.entity_mut(actor).insert(Loadout {
        weapon: Some(weapon),
        ..Loadout::default()
    });

    // 装备系统在 `ContentSet::Equipment`，属性链在它之后；两帧足够落定。
    step_n(&mut world, &mut schedule, 3);

    assert_eq!(
        strength(&world, actor),
        12,
        "词条 +2 力量进入 Final<Strength>"
    );
    // 护甲 = 0.3 × 12 + 4 = 7.6 → 四舍五入 8
    assert_eq!(armor(&world, actor), 8, "护甲同时吃到 STR 成长与 +4 装备");
    // 命中 = 15 + 0.6 × DEX + 2 = 23
    assert_eq!(accuracy(&world, actor), 23, "武器命中 +2");
}

#[test]
fn unequipping_reverts_the_adjustments() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let actor = attributes::spawn_block(
        &mut world,
        AttributesProps {
            strength: 10,
            ..AttributesProps::default()
        },
        stats(),
    );
    let weapon = world.resource_mut::<Assets<ObjectAsset>>().add(sword());
    world.entity_mut(actor).insert(Loadout {
        weapon: Some(weapon),
        ..Loadout::default()
    });
    step_n(&mut world, &mut schedule, 3);
    assert_eq!(strength(&world, actor), 12);

    world.entity_mut(actor).insert(Loadout::default());
    step_n(&mut world, &mut schedule, 3);
    assert_eq!(strength(&world, actor), 10, "卸下后回到原始值，没有残留");
}
