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
        curse: None,
        plate: None,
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

#[test]
fn cursed_equipment_applies_bonuses_and_penalties_together() {
    use combat_rules::attributes::Evasion;
    use content_data::loaders::object_loader::CurseSpec;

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
    // 诅咒戒指：+4 力量（正词条），诅咒 -2 力量 / -3 闪避。
    let cursed = ObjectAsset {
        id: "test_curse_ring".into(),
        name: "测试诅咒戒指".into(),
        kind: ObjectKind::Accessory,
        slot: EquipSlot::Ring,
        tier: 2,
        requires_level: 1,
        damage: 0,
        armor: 0,
        accuracy: 0,
        evasion: 0,
        modifiers: vec![ModifierSpec {
            stat: "strength".into(),
            op: ObjectModifierOp::Add,
            value: 4.0,
        }],
        material_tag: None,
        quality: 2,
        magic_tag: None,
        description: String::new(),
        plate: None,
        curse: Some(CurseSpec {
            name: "血誓".into(),
            modifiers: vec![
                ModifierSpec {
                    stat: "strength".into(),
                    op: ObjectModifierOp::Add,
                    value: -2.0,
                },
                ModifierSpec {
                    stat: "evasion".into(),
                    op: ObjectModifierOp::Add,
                    value: -3.0,
                },
            ],
        }),
    };
    let handle = world.resource_mut::<Assets<ObjectAsset>>().add(cursed);
    // 先跑两拍把初始 `Final<...>` 派生出来，再取基线。
    step_n(&mut world, &mut schedule, 2);
    let evasion_now = |world: &World| {
        world
            .get::<FinalValue<Evasion>>(actor)
            .expect("Final<Evasion>")
            .value()
            .to_int()
    };
    let evasion_before = evasion_now(&world);
    let strength_before = strength(&world, actor);
    world.entity_mut(actor).insert(Loadout {
        weapon: None,
        offhand: None,
        armor: None,
        accessory: Some(handle),
    });
    step_n(&mut world, &mut schedule, 2);
    // +4 与 -2 同时生效 → 净 +2。
    assert_eq!(
        strength(&world, actor),
        strength_before + 2,
        "正词条与诅咒应叠加"
    );
    assert_eq!(evasion_now(&world), evasion_before - 3, "诅咒应扣闪避");
    // 装备实体标记 cursed（HUD/日志用）。
    let mut query = world.query::<&combat_rules::equipment::EquippedItem>();
    let items: Vec<bool> = query.iter(&world).map(|item| item.cursed).collect();
    assert_eq!(items, vec![true], "装备实体应标记诅咒");
}

#[test]
fn shield_equipment_grants_front_armor_plate() {
    use combat_rules::combat::plates::{ArmorPlates, HitSide, PlateSide};
    use content_data::loaders::object_loader::{PlateSideSpec, PlateSpec};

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
    let shield = ObjectAsset {
        id: "test_buckler".into(),
        name: "测试小盾".into(),
        kind: ObjectKind::Shield,
        slot: EquipSlot::OffHand,
        tier: 1,
        requires_level: 1,
        damage: 0,
        armor: 2,
        accuracy: 0,
        evasion: 0,
        modifiers: Vec::new(),
        material_tag: None,
        quality: 1,
        magic_tag: None,
        description: String::new(),
        curse: None,
        plate: Some(PlateSpec {
            name: "小盾".into(),
            hp: 15,
            break_gold: 5,
            side: PlateSideSpec::Front,
        }),
    };
    let handle = world.resource_mut::<Assets<ObjectAsset>>().add(shield);
    step_n(&mut world, &mut schedule, 2);
    assert!(
        world.get::<ArmorPlates>(actor).is_none(),
        "未装备时没有护甲板"
    );

    world.entity_mut(actor).insert(Loadout {
        weapon: None,
        offhand: Some(handle),
        armor: None,
        accessory: None,
    });
    step_n(&mut world, &mut schedule, 3);
    let plates = world
        .get::<ArmorPlates>(actor)
        .expect("装备盾牌后应有护甲板");
    assert_eq!(plates.plates.len(), 1, "当前只支持一块盾牌护甲板");
    let plate = &plates.plates[0];
    assert_eq!(plate.name, "小盾");
    assert_eq!(plate.hp, value::Milli::from_int(15));
    assert_eq!(plate.side, PlateSide::Front, "盾牌只挡正面");
    assert_eq!(plate.break_gold, 5);
    assert!(!plate.broken);
    // 正面吸收、背面绕过。
    let mut probe = plates.clone();
    let (through_front, broken) = probe.absorb(HitSide::Front, value::Milli::from_int(5));
    assert_eq!(through_front, value::Milli::ZERO, "正面伤害应被盾吸收");
    assert!(broken.is_none(), "5 < 15 不应破板");
    let mut probe = plates.clone();
    let (through_back, broken) = probe.absorb(HitSide::Back, value::Milli::from_int(5));
    assert_eq!(through_back, value::Milli::from_int(5), "背面应绕过盾牌");
    assert!(broken.is_none());

    // 卸下盾牌：护甲板移除。
    world.entity_mut(actor).insert(Loadout::default());
    step_n(&mut world, &mut schedule, 3);
    assert!(
        world.get::<ArmorPlates>(actor).is_none(),
        "卸下盾牌后护甲板应移除"
    );
}
