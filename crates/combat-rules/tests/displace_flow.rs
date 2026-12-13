//! S5：位移结算（冲锋 / 击退 + 撞墙）集成测试。
//!
//! 直接构造内联体素世界（8×3 空地 + 可选墙），只跑统一结算系统 `settle_effects`：
//! - 冲锋：朝目标前进，停在相邻格，不踩目标格；
//! - 击退：把目标沿施法者反方向推开；
//! - 撞墙：目标原地不动，结算额外伤害/状态（`OnCollision` 的数据化表达）。

use std::collections::BTreeMap;

use bevy::ecs::message::MessageRegistry;
use bevy::prelude::*;
use spatial::{Footprint, TilePos};
use value::Milli;
use voxel::loader::{VoxelAsset, VoxelCellSpec, VoxelMaterial, VoxelMaterialClass, VoxelShape};
use voxel::query::VoxelWorld;

use combat_rules::combat::systems::{ApplyEffect, DamageEvent};
use combat_rules::skill::effect::{DisplaceEffect, DisplaceMode, Effect, settle_effects};

/// 内联测试世界：8×3 全草地，`walls` 里的格子换成实体墙。
fn arena(walls: &[(&str, &str)]) -> VoxelWorld {
    let mut materials = BTreeMap::new();
    materials.insert(
        "grass".to_string(),
        VoxelMaterial {
            class: VoxelMaterialClass::Passable,
            color: "#4a7c3f".to_string(),
            occluder: false,
            cover: 0.0,
            structure_hp: 10,
            height: None,
        },
    );
    materials.insert(
        "wall".to_string(),
        VoxelMaterial {
            class: VoxelMaterialClass::Solid,
            color: "#333333".to_string(),
            occluder: true,
            cover: 0.0,
            structure_hp: 100,
            height: None,
        },
    );
    let mut cells = Vec::new();
    for y in 0..3 {
        for x in 0..8 {
            let material = walls
                .iter()
                .find(|(pos, _)| *pos == format!("{x},{y}"))
                .map_or("grass", |(_, material)| *material);
            cells.push(VoxelCellSpec {
                pos: [x, y],
                material: material.to_string(),
            });
        }
    }
    let asset = VoxelAsset {
        id: "displace_test".to_string(),
        shape: VoxelShape::Chunk,
        origin: [0, 0],
        size: [8, 3],
        materials,
        cells,
        volumes: Vec::new(),
    };
    let mut world = VoxelWorld::new();
    world.install(&asset);
    world
}

/// 测试 App：actor 在 (0,0)，target 在 (2,0)。
fn test_app(walls: &[(&str, &str)]) -> (App, Entity, Entity) {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    let world = app.world_mut();
    MessageRegistry::register_message::<Effect>(world);
    MessageRegistry::register_message::<DamageEvent>(world);
    MessageRegistry::register_message::<ApplyEffect>(world);
    MessageRegistry::register_message::<combat_rules::skill::DisplacementApplied>(world);
    world.insert_resource(arena(walls));
    let actor = world.spawn(Footprint::single(TilePos::new(0, 0))).id();
    let target = world.spawn(Footprint::single(TilePos::new(2, 0))).id();
    app.add_systems(Update, settle_effects);
    (app, actor, target)
}

fn drain<M: Message>(app: &mut App) -> Vec<M> {
    app.world_mut()
        .resource_mut::<Messages<M>>()
        .drain()
        .collect::<Vec<_>>()
}

fn pos(app: &App, entity: Entity) -> TilePos {
    app.world()
        .get::<Footprint>(entity)
        .expect("Footprint")
        .origin
}

fn displace(
    mode: DisplaceMode,
    actor: Entity,
    target: Entity,
    anchor: Entity,
    tiles: u8,
    hit_damage: Option<Milli>,
) -> Effect {
    Effect::Displace(DisplaceEffect {
        actor,
        target,
        anchor,
        max_tiles: tiles,
        mode,
        collision_damage: None,
        collision_damage_type: None,
        collision_effect: None,
        hit_damage,
        hit_damage_type: None,
    })
}

#[test]
fn charge_moves_actor_adjacent_to_target() {
    let (mut app, actor, target) = test_app(&[]);
    app.world_mut().write_message(displace(
        DisplaceMode::ChargeToward,
        actor,
        actor,
        target,
        4,
        None,
    ));
    app.update();
    assert_eq!(
        pos(&app, actor),
        TilePos::new(1, 0),
        "冲锋应停在目标相邻格 (2,0) 左边"
    );
    assert_eq!(pos(&app, target), TilePos::new(2, 0), "目标不被冲锋移动");
}

#[test]
fn knockback_pushes_target_away() {
    let (mut app, actor, target) = test_app(&[]);
    app.world_mut().write_message(displace(
        DisplaceMode::PushAway,
        actor,
        target,
        actor,
        2,
        None,
    ));
    app.update();
    assert_eq!(
        pos(&app, target),
        TilePos::new(4, 0),
        "击退应把目标推开 2 格"
    );
    assert_eq!(pos(&app, actor), TilePos::new(0, 0), "施法者自身不动");
}

#[test]
fn knockback_into_wall_stops_and_deals_collision_damage() {
    // (3,0) 是墙：目标从 (2,0) 被推进墙 → 原地不动 + 撞墙伤害。
    let (mut app, actor, target) = test_app(&[("3,0", "wall")]);
    app.world_mut()
        .write_message(Effect::Displace(DisplaceEffect {
            actor,
            target,
            anchor: actor,
            max_tiles: 2,
            mode: DisplaceMode::PushAway,
            collision_damage: Some(Milli::from_int(8)),
            collision_damage_type: None,
            collision_effect: None,
            hit_damage: None,
            hit_damage_type: None,
        }));
    app.update();
    assert_eq!(pos(&app, target), TilePos::new(2, 0), "撞墙应停下");
    let damage = drain::<DamageEvent>(&mut app);
    assert!(
        damage
            .iter()
            .any(|event| event.target == target && event.amount.to_int() == 8),
        "撞墙应结算额外伤害，实际 {damage:?}"
    );
}

#[test]
fn charge_does_not_step_onto_target_tile() {
    // 目标就在隔壁：冲锋一步也不走（已相邻）。
    let (mut app, actor, target) = test_app(&[]);
    app.world_mut()
        .get_mut::<Footprint>(target)
        .expect("Footprint")
        .origin = TilePos::new(1, 0);
    app.world_mut().write_message(displace(
        DisplaceMode::ChargeToward,
        actor,
        actor,
        target,
        4,
        None,
    ));
    app.update();
    assert_eq!(pos(&app, actor), TilePos::new(0, 0), "已相邻时不再前进");
}

#[test]
fn charge_hit_lands_exactly_once_when_adjacent() {
    let (mut app, actor, target) = test_app(&[]);
    app.world_mut().write_message(displace(
        DisplaceMode::ChargeToward,
        actor,
        actor,
        target,
        4,
        Some(Milli::from_int(10)),
    ));
    app.update();
    assert_eq!(
        pos(&app, actor),
        TilePos::new(1, 0),
        "目标在 (2,0)，冲锋应停在相邻格"
    );
    let damage = drain::<DamageEvent>(&mut app);
    assert_eq!(damage.len(), 1, "一次冲锋只结算一条伤害，实际 {damage:?}");
    let hit = &damage[0];
    assert_eq!(
        hit.target, target,
        "伤害应落在锚点（锁定目标），实际 {hit:?}"
    );
    assert_eq!(
        hit.amount.to_int(),
        10,
        "伤害数量取 hit_damage，实际 {hit:?}"
    );
    assert_eq!(hit.source, None, "与旧 Damage 叶子对齐，实际 {hit:?}");
    assert!(hit.is_attack, "冲锋是物理攻击（走命中/护甲），实际 {hit:?}");
    assert!(!hit.ignores_cover, "不吃掩体忽略，实际 {hit:?}");
}

#[test]
fn charge_short_of_max_tiles_deals_no_damage() {
    // 目标在 6 格外：max_tiles 4 只够走到 (4,0)，停不到锚点相邻。
    let (mut app, actor, target) = test_app(&[]);
    app.world_mut()
        .get_mut::<Footprint>(target)
        .expect("Footprint")
        .origin = TilePos::new(6, 0);
    app.world_mut().write_message(displace(
        DisplaceMode::ChargeToward,
        actor,
        actor,
        target,
        4,
        Some(Milli::from_int(10)),
    ));
    app.update();
    assert_eq!(
        pos(&app, actor),
        TilePos::new(4, 0),
        "max_tiles 4 只走到 (4,0)"
    );
    let damage = drain::<DamageEvent>(&mut app);
    assert!(
        damage.is_empty(),
        "未到达锚点相邻不应结算伤害，实际 {damage:?}"
    );
}

#[test]
fn charge_blocked_by_wall_deals_no_damage() {
    // (2,0) 是墙，目标在 (4,0)：撞墙停在 (1,0)，与锚点不相邻。
    let (mut app, actor, target) = test_app(&[("2,0", "wall")]);
    app.world_mut()
        .get_mut::<Footprint>(target)
        .expect("Footprint")
        .origin = TilePos::new(4, 0);
    app.world_mut().write_message(displace(
        DisplaceMode::ChargeToward,
        actor,
        actor,
        target,
        4,
        Some(Milli::from_int(10)),
    ));
    app.update();
    assert_eq!(pos(&app, actor), TilePos::new(1, 0), "墙前停下");
    let damage = drain::<DamageEvent>(&mut app);
    assert!(
        damage.is_empty(),
        "撞墙不是到达，不应结算伤害，实际 {damage:?}"
    );
}

#[test]
fn charge_blocked_by_unit_deals_no_damage() {
    let (mut app, actor, target) = test_app(&[]);
    app.world_mut()
        .get_mut::<Footprint>(target)
        .expect("Footprint")
        .origin = TilePos::new(4, 0);
    let _blocker = app
        .world_mut()
        .spawn(Footprint::single(TilePos::new(2, 0)))
        .id();
    app.world_mut().write_message(displace(
        DisplaceMode::ChargeToward,
        actor,
        actor,
        target,
        4,
        Some(Milli::from_int(10)),
    ));
    app.update();
    assert_eq!(pos(&app, actor), TilePos::new(1, 0), "被单位挡住停下");
    let damage = drain::<DamageEvent>(&mut app);
    assert!(
        damage.is_empty(),
        "被单位挡住不是到达，不应结算伤害，实际 {damage:?}"
    );
}

#[test]
fn displace_without_voxel_world_is_noop() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    MessageRegistry::register_message::<Effect>(app.world_mut());
    MessageRegistry::register_message::<DamageEvent>(app.world_mut());
    MessageRegistry::register_message::<ApplyEffect>(app.world_mut());
    MessageRegistry::register_message::<combat_rules::skill::DisplacementApplied>(app.world_mut());
    let actor = app
        .world_mut()
        .spawn(Footprint::single(TilePos::new(0, 0)))
        .id();
    let target = app
        .world_mut()
        .spawn(Footprint::single(TilePos::new(2, 0)))
        .id();
    app.add_systems(Update, settle_effects);
    app.world_mut().write_message(displace(
        DisplaceMode::PushAway,
        actor,
        target,
        actor,
        3,
        None,
    ));
    app.update();
    assert_eq!(pos(&app, target), TilePos::new(2, 0), "无体素世界时不搬迁");
}
// ---------------------------------------------------------------------------
// 端到端：真实施法管线里的冲锋（执行树 → Effect::Displace → 位移 → 伤害）
// ---------------------------------------------------------------------------

#[test]
fn charge_talent_moves_caster_and_hits_via_full_pipeline() {
    use combat_rules::attributes::Level;
    use combat_rules::combat::cast::CastRequest;
    use combat_rules::combat::systems::{build_schedule, build_world, step_n};
    use combat_rules::combat::talent_instance::spawn_talent_instance;
    use combat_rules::components::Faction;
    use combat_rules::vitals::{fixed_health, fixed_mana, fixed_stamina};
    use resource::Current;
    use talent::{
        ExecutionNode, ResourceCost, ScalingCurve, TalentCost, TalentDamage, TalentExecution,
        TalentKind, TalentKindComp, TalentLevels, TalentLevelsComp, TalentTargeting, TalentTiming,
        TargetShape, Targeting, TargetingSpec,
    };

    let mut world = build_world();
    let mut schedule = build_schedule();
    world.insert_resource(arena(&[]));

    let caster = world
        .spawn((
            Level::default(),
            fixed_health(100),
            fixed_mana(100),
            fixed_stamina(100),
            Faction::Player,
            Footprint::single(TilePos::new(0, 0)),
        ))
        .id();
    let target = world
        .spawn((
            fixed_health(100),
            Faction::Hostile,
            Footprint::single(TilePos::new(5, 0)),
        ))
        .id();
    let talent = spawn_talent_instance(
        &mut world,
        caster,
        "charge_test",
        (
            TalentKindComp(TalentKind::Instant),
            TalentDamage {
                damage_type: None,
                base: 10,
                scaling: ScalingCurve::None,
            },
            TalentTiming::default(),
            talent::TalentCooldown {
                seconds: 0.0,
                from: talent::CooldownFrom::WindupStart,
                interrupt: 0.0,
                interrupt_class: talent::InterruptClass::None,
            },
            TalentCost(ResourceCost::default()),
            TalentTargeting(TargetingSpec {
                mode: Targeting::Unit,
                shape: TargetShape::Point,
                range: 6,
                metric: talent::DistanceMetric::Chebyshev,
            }),
            TalentLevelsComp(TalentLevels {
                max_level: 1,
                damage_curve: vec![1.0],
                cooldown_curve: vec![1.0],
            }),
            TalentExecution(ExecutionNode::Charge { max_tiles: 4 }),
        ),
    );

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    });
    step_n(&mut world, &mut schedule, 4);

    let caster_pos = world
        .get::<Footprint>(caster)
        .expect("caster Footprint")
        .origin;
    assert_eq!(
        caster_pos,
        TilePos::new(4, 0),
        "冲锋应把施法者移到目标 (5,0) 的相邻格"
    );
    let health = world
        .get::<Current<combat::Health>>(target)
        .expect("目标 Health")
        .current()
        .to_int();
    assert_eq!(health, 90, "冲锋执行树应同时结算 10 点伤害");
}
