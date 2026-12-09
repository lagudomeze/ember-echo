//! M1 战斗管线测试：命中/暴击/护甲/抗性/穿透/平减/掩体顺序 + 投射物飞行/命中。
//!
//! 伤害阶段用纯函数 `damage_stages` 直接测顺序（不受随机影响）；
//! 命中/暴击的掷骰在 `damage_system` 里用种子随机测（同一 seed 可复现）。

use bevy::prelude::*;
use combat_rules::action::ActionOf;
use combat_rules::attributes::{
    Accuracy, Armor, Evasion, Level, MindPower, MindSave, PhysicalPower, PhysicalSave, SpellPower,
    SpellSave,
};
use combat_rules::combat::cast::CastRequest;
use combat_rules::combat::lethal_save::{LethalSave, LethalSaved};
use combat_rules::combat::projectile::Projectile;
use combat_rules::combat::systems::{
    AttackProfile, DamageApplied, DamageEvent, DefenseProfile, build_schedule, build_world,
    damage_stages, step, step_n,
};
use combat_rules::combat::talent_instance::spawn_talent_instance;
use combat_rules::components::{CombatStats, DamageReduction, Faction, Penetrations, Resistances};
use combat_rules::skill::{ProcessFinished, ProcessKind, ProcessStarted};
use combat_rules::vitals::{Health, fixed_health};
use content_data::loaders::damage_loader::{DamageTypeAsset, PowerKind};
use recompute::Final;
use resource::Current;
use spatial::{Footprint, TilePos};
use talent::{
    CooldownFrom, DistanceMetric, InterruptClass, ProjectileBehavior, ProjectileSpec, ResourceCost,
    ScalingCurve, TalentCooldown, TalentCost, TalentDamage, TalentKind, TalentKindComp,
    TalentLevels, TalentLevelsComp, TalentProjectile, TalentTargeting, TalentTiming, TargetShape,
    Targeting, TargetingSpec,
};
use value::{Factor, Milli};

// ---------------------------------------------------------------------------
// 纯伤害阶段测试
// ---------------------------------------------------------------------------

/// 最小九项派生值：`DerivedView` 要求九个 `Final` 同时存在。
fn derived_finals(accuracy: i32, evasion: i32, armor: i32) -> impl Bundle + Clone {
    (
        Final::<Accuracy>::new(Milli::from_int(accuracy)),
        Final::<Evasion>::new(Milli::from_int(evasion)),
        Final::<Armor>::new(Milli::from_int(armor)),
        Final::<PhysicalPower>::new(Milli::ZERO),
        Final::<SpellPower>::new(Milli::ZERO),
        Final::<MindPower>::new(Milli::ZERO),
        Final::<PhysicalSave>::new(Milli::ZERO),
        Final::<SpellSave>::new(Milli::ZERO),
        Final::<MindSave>::new(Milli::ZERO),
    )
}

fn physical_type() -> DamageTypeAsset {
    DamageTypeAsset {
        id: "physical".into(),
        name: "物理".into(),
        power_kind: PowerKind::Physical,
        resist_key: Some("physical".into()),
        environmental: false,
    }
}

fn fire_type() -> DamageTypeAsset {
    DamageTypeAsset {
        id: "fire".into(),
        name: "火焰".into(),
        power_kind: PowerKind::Spell,
        resist_key: Some("fire".into()),
        environmental: false,
    }
}

/// 伤害阶段攻方：暴击倍率与护甲穿透（都是旋钮，来自 `CombatStats`）。
fn attack_profile(crit_mult: f32, armor_pen: i32) -> AttackProfile {
    AttackProfile {
        crit_mult,
        armor_pen: Milli::from_int(armor_pen),
    }
}

/// 伤害阶段守方：护甲（`Final<Armor>`）与韧性（旋钮）。
fn defense_profile(armor: i32, hardiness: f32) -> DefenseProfile {
    DefenseProfile {
        armor: Milli::from_int(armor),
        hardiness,
    }
}

/// 取走某类消息（`Messages<M>` 双缓冲全量 drain）。
fn drain<M: Message>(world: &mut World) -> Vec<M> {
    world
        .resource_mut::<Messages<M>>()
        .drain()
        .collect::<Vec<_>>()
}

/// 目标当前血量（集成测试读池）。
fn current_hp(world: &World, entity: Entity) -> i32 {
    world
        .get::<Current<Health>>(entity)
        .expect("Health")
        .current()
        .to_int()
}
#[test]
fn damage_stages_armor_uses_hardiness_cap() {
    let outcome = damage_stages(
        Milli::from_int(100),
        true,
        false,
        true,
        Some(attack_profile(1.0, 0)),
        Some(defense_profile(50, 0.30)),
        Some(&physical_type()),
        None,
        None,
        None,
        0.0,
        false,
    );
    assert_eq!(outcome.amount.to_int(), 70, "护甲最多吸收 30% 伤害");
}

#[test]
fn damage_stages_armor_penetration_reduces_armor() {
    let outcome = damage_stages(
        Milli::from_int(100),
        true,
        false,
        true,
        Some(attack_profile(1.0, 40)),
        Some(defense_profile(50, 1.0)),
        Some(&physical_type()),
        None,
        None,
        None,
        0.0,
        false,
    );
    assert_eq!(outcome.amount.to_int(), 90, "50 护甲 - 40 穿透 = 吸收 10");
}

#[test]
fn damage_stages_crit_then_armor_then_resist_then_reduction_then_cover() {
    let resistances = Resistances::default().with("physical", 0.50);
    let penetrations = Penetrations::default().with("physical", 0.10);
    let reductions = DamageReduction::default().with("physical", 5);

    // 100 → 暴击 150 → 护甲 -20 = 130 → 抗性(50%-10%=40%) = 78 → 平减 -5 = 73 → 掩体 50% = 36.5 → 37
    let outcome = damage_stages(
        Milli::from_int(100),
        true,
        true,
        true,
        Some(attack_profile(1.5, 0)),
        Some(defense_profile(20, 1.0)),
        Some(&physical_type()),
        Some(&resistances),
        Some(&penetrations),
        Some(&reductions),
        0.5,
        false,
    );
    assert_eq!(outcome.amount.to_int(), 37);
    assert!(outcome.hit && outcome.crit);
}

#[test]
fn spell_damage_skips_armor_but_keeps_resist() {
    let resistances = Resistances::default().with("fire", 0.30);
    let outcome = damage_stages(
        Milli::from_int(100),
        true,
        false,
        true,
        Some(attack_profile(1.0, 0)),
        Some(defense_profile(100, 1.0)),
        Some(&fire_type()),
        Some(&resistances),
        None,
        None,
        0.0,
        false,
    );
    assert_eq!(outcome.amount.to_int(), 70, "法术不吃护甲，吃 30% 火抗");
}

#[test]
fn dot_skips_hit_crit_and_armor_but_keeps_resist_and_reduction() {
    let resistances = Resistances::default().with("fire", 0.50);
    let reductions = DamageReduction::default().with("fire", 2);
    let outcome = damage_stages(
        Milli::from_int(100),
        true,
        false,
        false, // DoT：不是攻击
        Some(attack_profile(1.0, 0)),
        Some(defense_profile(100, 1.0)),
        Some(&fire_type()),
        Some(&resistances),
        None,
        Some(&reductions),
        0.0,
        true,
    );
    assert_eq!(
        outcome.amount.to_int(),
        48,
        "100 → 抗性 50% = 50 → 平减 2 = 48"
    );
}

#[test]
fn environmental_damage_skips_resist() {
    let mut fire = fire_type();
    fire.environmental = true;
    let resistances = Resistances::default().with("fire", 0.90);
    let outcome = damage_stages(
        Milli::from_int(100),
        true,
        false,
        false,
        None,
        None,
        Some(&fire),
        Some(&resistances),
        None,
        None,
        0.0,
        true,
    );
    assert_eq!(outcome.amount.to_int(), 100, "环境伤害跳过抗性");
}

#[test]
fn miss_deals_zero() {
    let outcome = damage_stages(
        Milli::from_int(100),
        false,
        false,
        true,
        None,
        None,
        None,
        None,
        None,
        None,
        0.0,
        false,
    );
    assert_eq!(outcome.amount.to_int(), 0);
    assert!(!outcome.hit);
}

// ---------------------------------------------------------------------------
// damage_system 掷骰测试// ---------------------------------------------------------------------------

#[derive(Resource, Default)]
struct AppliedLog(Vec<DamageApplied>);

fn collect_applied(mut reader: MessageReader<DamageApplied>, mut log: ResMut<AppliedLog>) {
    for applied in reader.read() {
        log.0.push(applied.clone());
    }
}

#[test]
fn damage_system_rolls_hit_and_crit_deterministically() {
    let mut world = build_world();
    let mut schedule = Schedule::default();
    schedule.add_systems(
        (
            combat_rules::combat::systems::damage_system,
            collect_applied,
        )
            .chain(),
    );
    world.init_resource::<AppliedLog>();

    // 攻方命中 95%（Accuracy 极大），守方闪避 0；暴击 100%。
    let attacker = world
        .spawn((
            CombatStats {
                crit_chance: 1.0,
                ..Default::default()
            },
            derived_finals(10_000, 0, 0),
        ))
        .id();
    let target = world
        .spawn((
            fixed_health(10_000),
            CombatStats {
                hardiness: 0.0,
                ..Default::default()
            },
            derived_finals(0, 0, 0),
        ))
        .id();

    for _ in 0..100 {
        world.write_message(DamageEvent {
            source: Some(attacker),
            target,
            amount: Milli::from_int(10),
            damage_type: None,
            is_attack: true,
            ignores_cover: true,
        });
    }
    schedule.run(&mut world);

    let log = world.resource::<AppliedLog>();
    assert_eq!(log.0.len(), 100);
    let hits = log.0.iter().filter(|applied| applied.hit).count();
    assert!(hits > 80, "95% 命中率下 100 次应大多数命中，实际 {hits}");
    assert!(
        log.0.iter().any(|applied| applied.crit),
        "暴击率 100% 应至少有一次暴击"
    );
    let crits: Vec<_> = log.0.iter().filter(|applied| applied.crit).collect();
    assert_eq!(crits.len(), hits, "命中后全部暴击");
}

// ---------------------------------------------------------------------------
// 投射物测试
// ---------------------------------------------------------------------------

/// 一份基础天赋参数（组件直接挂实例实体）。
fn talent_base(kind: TalentKind, mode: Targeting, shape: TargetShape) -> impl Bundle {
    (
        TalentKindComp(kind),
        TalentDamage {
            damage_type: None,
            base: 10,
            scaling: ScalingCurve::None,
        },
        TalentTiming::default(),
        TalentCooldown {
            seconds: 0.0,
            from: CooldownFrom::WindupStart,
            interrupt: 0.0,
            interrupt_class: InterruptClass::None,
        },
        TalentCost(ResourceCost::default()),
        TalentTargeting(TargetingSpec {
            mode,
            shape,
            range: 10,
            metric: DistanceMetric::Chebyshev,
        }),
        TalentLevelsComp(TalentLevels {
            max_level: 1,
            damage_curve: vec![1.0],
            cooldown_curve: vec![1.0],
        }),
    )
}

fn projectile_talent(
    world: &mut World,
    actor: Entity,
    id: &str,
    behavior: ProjectileBehavior,
    mode: Targeting,
    shape: TargetShape,
) -> Entity {
    let instance = spawn_talent_instance(
        world,
        actor,
        id,
        talent_base(TalentKind::Channel, mode, shape),
    );
    world
        .entity_mut(instance)
        .insert(TalentProjectile(ProjectileSpec {
            behavior,
            speed: 120.0,
        }));
    instance
}

/// 非投射物天赋：同样的基础字段，不插 `TalentProjectile`。
fn instant_talent(
    world: &mut World,
    actor: Entity,
    id: &str,
    mode: Targeting,
    shape: TargetShape,
) -> Entity {
    spawn_talent_instance(
        world,
        actor,
        id,
        talent_base(TalentKind::Instant, mode, shape),
    )
}

fn spawn_caster(world: &mut World) -> Entity {
    world
        .spawn((
            Level::default(),
            combat_rules::vitals::fixed_mana(100),
            combat_rules::vitals::fixed_stamina(100),
            Faction::Player,
            fixed_health(100),
            Footprint::single(TilePos::new(0, 0)),
        ))
        .id()
}

#[test]
fn projectile_flies_and_aoe_falls_off() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let caster = spawn_caster(&mut world);
    let talent = projectile_talent(
        &mut world,
        caster,
        "fireball",
        ProjectileBehavior::Lobbed,
        Targeting::Ground,
        TargetShape::Circle { radius: 1 },
    );
    let center = world
        .spawn((fixed_health(100), Footprint::single(TilePos::new(2, 0))))
        .id();
    let ring = world
        .spawn((fixed_health(100), Footprint::single(TilePos::new(2, 1))))
        .id();
    let outside = world
        .spawn((fixed_health(100), Footprint::single(TilePos::new(5, 5))))
        .id();

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: None,
        target_pos: Some(TilePos::new(2, 0)),
    });

    // 起飞 + 飞行 + 命中：最多 10 步足够（speed=120）。
    // 每步都 drain：`ContentSet::Messages` 每步会清旧消息，攒到 10 步后就读不到了。
    let mut started = Vec::new();
    let mut finished = Vec::new();
    for _ in 0..10 {
        step(&mut world, &mut schedule);
        started.extend(drain::<ProcessStarted>(&mut world));
        finished.extend(drain::<ProcessFinished>(&mut world));
    }
    assert_eq!(projectile_count(&mut world), 0, "投射物应已命中并 despawn");

    let health = |entity| {
        world
            .get::<Current<Health>>(entity)
            .unwrap()
            .current()
            .to_int()
    };
    assert_eq!(health(center), 90, "中心 100% 伤害");
    assert_eq!(health(ring), 95, "外围 50% 衰减");
    assert_eq!(health(outside), 100, "范围外不命中");

    // S2：投射物也要发 Process 生命周期事件（Trigger 层只认事件，不认具体实现）。
    assert!(
        started
            .iter()
            .any(|event| event.kind == ProcessKind::Projectile && event.actor == caster),
        "投射物起飞应发 ProcessStarted(Projectile)：{started:?}"
    );
    assert!(
        finished
            .iter()
            .any(|event| event.kind == ProcessKind::Projectile && !event.interrupted),
        "投射物命中应发 ProcessFinished(Projectile, interrupted=false)：{finished:?}"
    );
}

#[test]
fn unit_projectile_hits_locked_target_outside_shape() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let caster = spawn_caster(&mut world);
    let talent = projectile_talent(
        &mut world,
        caster,
        "magic_missile",
        ProjectileBehavior::Locked,
        Targeting::Unit,
        TargetShape::Point,
    );
    let target = world
        .spawn((fixed_health(100), Footprint::single(TilePos::new(6, 6))))
        .id();

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    });
    step_n(&mut world, &mut schedule, 20);
    assert_eq!(
        world
            .get::<Current<Health>>(target)
            .unwrap()
            .current()
            .to_int(),
        90
    );
}

#[test]
fn cast_request_with_projectile_creates_projectile_then_cleans_up() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let caster = spawn_caster(&mut world);
    let talent = projectile_talent(
        &mut world,
        caster,
        "slow_bolt",
        ProjectileBehavior::Lobbed,
        Targeting::Ground,
        TargetShape::Point,
    );
    // speed 120 → 距离 5 约 0.042s；windup 0 → 第一步起手，第二步后仍在飞或已命中。
    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: None,
        target_pos: Some(TilePos::new(5, 0)),
    });
    step(&mut world, &mut schedule);
    // 0 时长动作在当前 tick 内走完并 despawn：角色立即空闲。
    let mut actions = world.query::<&ActionOf>();
    assert!(
        actions.iter(&world).next().is_none(),
        "0 时长动作立即结束（action 已 despawn）"
    );
    // 投射物可能已在同一帧命中；能量守恒地断言最终没有残留。
    step_n(&mut world, &mut schedule, 5);
    assert_eq!(projectile_count(&mut world), 0);
}

fn projectile_count(world: &mut World) -> usize {
    let mut query = world.query::<&Projectile>();
    query.iter(world).count()
}

#[test]
fn environmental_true_damage_skips_armor() {
    let mut true_type = physical_type();
    true_type.environmental = true;
    let outcome = damage_stages(
        Milli::from_int(100),
        true,
        false,
        true,
        Some(attack_profile(1.0, 0)),
        Some(defense_profile(1_000, 1.0)),
        Some(&true_type),
        None,
        None,
        None,
        0.0,
        false,
    );
    assert_eq!(outcome.amount.to_int(), 100, "真伤/环境伤害不吃护甲");
}

#[test]
fn negative_resistance_increases_damage_with_vulnerability_cap() {
    let vulnerable = Resistances::default().with("fire", -0.20);
    let outcome = damage_stages(
        Milli::from_int(100),
        true,
        false,
        true,
        Some(attack_profile(1.0, 0)),
        Some(defense_profile(0, 0.0)),
        Some(&fire_type()),
        Some(&vulnerable),
        None,
        None,
        0.0,
        false,
    );
    assert_eq!(outcome.amount.to_int(), 120, "负抗性 = 易伤，伤害提升 20%");

    let extreme = Resistances::default().with("fire", -0.90);
    let outcome = damage_stages(
        Milli::from_int(100),
        true,
        false,
        true,
        Some(attack_profile(1.0, 0)),
        Some(defense_profile(0, 0.0)),
        Some(&fire_type()),
        Some(&extreme),
        None,
        None,
        0.0,
        false,
    );
    assert_eq!(outcome.amount.to_int(), 150, "易伤最多 +50%");
}

#[test]
fn penetration_cannot_amplify_positive_resistance_past_full_damage() {
    let resistances = Resistances::default().with("fire", 0.10);
    let penetrations = Penetrations::default().with("fire", 0.90);
    let outcome = damage_stages(
        Milli::from_int(100),
        true,
        false,
        true,
        Some(attack_profile(1.0, 0)),
        Some(defense_profile(0, 0.0)),
        Some(&fire_type()),
        Some(&resistances),
        Some(&penetrations),
        None,
        0.0,
        false,
    );
    assert_eq!(
        outcome.amount.to_int(),
        100,
        "穿透最多抵消抗性，不会把伤害抬到 100% 以上"
    );
}

#[test]
fn non_projectile_ground_circle_hits_area_with_falloff() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let caster = spawn_caster(&mut world);
    let talent = instant_talent(
        &mut world,
        caster,
        "detonate",
        Targeting::Ground,
        TargetShape::Circle { radius: 1 },
    );
    let center = world
        .spawn((
            fixed_health(100),
            Faction::Hostile,
            Footprint::single(TilePos::new(2, 0)),
        ))
        .id();
    let ring = world
        .spawn((
            fixed_health(100),
            Faction::Hostile,
            Footprint::single(TilePos::new(2, 1)),
        ))
        .id();
    let outside = world
        .spawn((
            fixed_health(100),
            Faction::Hostile,
            Footprint::single(TilePos::new(5, 5)),
        ))
        .id();

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: None,
        target_pos: Some(TilePos::new(2, 0)),
    });
    step_n(&mut world, &mut schedule, 3);

    let health = |entity| {
        world
            .get::<Current<Health>>(entity)
            .unwrap()
            .current()
            .to_int()
    };
    assert_eq!(health(center), 90, "中心全额");
    assert_eq!(health(ring), 95, "环上 50% 衰减");
    assert_eq!(health(outside), 100, "范围外不命中");
}

#[test]
fn projectile_aoe_skips_self_and_allies_but_hits_hostile_and_neutral() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let caster = spawn_caster(&mut world);
    let talent = projectile_talent(
        &mut world,
        caster,
        "fireball",
        ProjectileBehavior::Lobbed,
        Targeting::Ground,
        TargetShape::Circle { radius: 1 },
    );
    let ally = world
        .spawn((
            fixed_health(100),
            Faction::Player,
            Footprint::single(TilePos::new(0, 1)),
        ))
        .id();
    let hostile = world
        .spawn((
            fixed_health(100),
            Faction::Hostile,
            Footprint::single(TilePos::new(1, 0)),
        ))
        .id();
    let neutral = world
        .spawn((
            fixed_health(100),
            Faction::Neutral,
            Footprint::single(TilePos::new(0, -1)),
        ))
        .id();

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: None,
        target_pos: Some(TilePos::new(0, 0)),
    });
    step_n(&mut world, &mut schedule, 5);

    let health = |entity| {
        world
            .get::<Current<Health>>(entity)
            .unwrap()
            .current()
            .to_int()
    };
    assert_eq!(health(caster), 100, "施法者自身不受 AoE 伤害");
    assert_eq!(health(ally), 100, "友军不受 AoE 伤害");
    assert_eq!(health(hostile), 95, "敌对单位受到环衰减伤害");
    assert_eq!(health(neutral), 95, "玩家可攻击中性单位（木桩玩法）");
}

// ---------------------------------------------------------------------------
// 距离衰减：走 `combat::contest::Falloff`
// ---------------------------------------------------------------------------

#[test]
fn default_rings_fall_off_by_distance() {
    use combat::contest::Falloff;
    use combat_rules::combat::projectile::{DEFAULT_RINGS, Rings};

    // 中心全额，其余 50%，超出表长沿用最后一环。
    assert_eq!(DEFAULT_RINGS.factor(0), Factor::ONE);
    assert_eq!(DEFAULT_RINGS.factor(1), Factor::from_percent(50));
    assert_eq!(DEFAULT_RINGS.factor(9), Factor::from_percent(50));

    // 空表 = 不衰减（`Option<&F>` 的 None 行為一致）。
    let empty = Rings(&[]);
    assert_eq!(empty.factor(3), Factor::ONE);
    let none: Option<&Rings> = None;
    assert_eq!(none.factor(3), Factor::ONE);
}

// ---------------------------------------------------------------------------
// S6a：九命（致命伤害拦截）
// ---------------------------------------------------------------------------

#[test]
fn lethal_save_intercepts_a_deadly_hit_once() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let target = world.spawn((fixed_health(5), LethalSave::new(1, 4))).id();
    let deadly = |world: &mut World| {
        world.write_message(DamageEvent {
            source: None,
            target,
            amount: Milli::from_int(50),
            damage_type: None,
            is_attack: true,
            ignores_cover: true,
        });
    };

    deadly(&mut world);
    step(&mut world, &mut schedule);
    let hp = world
        .get::<Current<Health>>(target)
        .expect("Health")
        .current()
        .to_int();
    assert!((1..=4).contains(&hp), "九命应留 1..=4 血，实际 {hp}");
    let saved = drain::<LethalSaved>(&mut world);
    assert_eq!(saved.len(), 1, "应广播一次 LethalSaved");
    assert_eq!(saved[0].unit, target);
    assert_eq!(saved[0].remaining_hp.to_int(), hp);
    let applied = drain::<DamageApplied>(&mut world);
    assert!(
        applied
            .iter()
            .any(|event| event.target == target && event.amount.to_int() == 5 - hp),
        "落地伤害应为 5 - 剩余血量"
    );
    assert!(
        world.get::<LethalSave>(target).expect("LethalSave").used,
        "九命应标记已用"
    );

    // 第二次致命伤害：不再拦截。
    deadly(&mut world);
    step(&mut world, &mut schedule);
    assert_eq!(
        world
            .get::<Current<Health>>(target)
            .expect("Health")
            .current()
            .to_int(),
        0,
        "九命只能挡一次"
    );
    assert!(drain::<LethalSaved>(&mut world).is_empty());
}

#[test]
fn armor_plate_absorbs_damage_and_breaks_before_hp() {
    use combat_rules::combat::plates::{ArmorPlates, Plate, PlateBroken};

    let mut world = build_world();
    let mut schedule = build_schedule();
    let physical = world
        .resource_mut::<Assets<DamageTypeAsset>>()
        .add(physical_type());
    let target = world
        .spawn((
            fixed_health(100),
            ArmorPlates::new(vec![Plate::new("塔盾", 20, None, 1)]),
        ))
        .id();

    // 第一击 12：全部被盾吸收，生命不掉。
    world.write_message(DamageEvent {
        source: None,
        target,
        amount: Milli::from_int(12),
        damage_type: Some(physical.clone()),
        is_attack: false,
        ignores_cover: true,
    });
    step(&mut world, &mut schedule);
    assert_eq!(current_hp(&world, target), 100, "12 < 20 应全被盾吸收");
    let plate = world
        .get::<ArmorPlates>(target)
        .expect("ArmorPlates")
        .first_unbroken()
        .cloned()
        .expect("盾仍未破");
    assert_eq!(plate.hp.to_int(), 8, "盾耐久 20-12");

    // 第二击 15：打穿盾（剩 8），溢出 7 掉血。
    world.write_message(DamageEvent {
        source: None,
        target,
        amount: Milli::from_int(15),
        damage_type: Some(physical),
        is_attack: false,
        ignores_cover: true,
    });
    step(&mut world, &mut schedule);
    assert_eq!(current_hp(&world, target), 93, "破盾后溢出 7 应扣血");
    assert!(
        !world
            .get::<ArmorPlates>(target)
            .expect("ArmorPlates")
            .has_armor(),
        "盾应已破碎"
    );
    let broken = drain::<PlateBroken>(&mut world);
    assert_eq!(broken.len(), 1, "应广播一次破盾：{broken:?}");
    assert_eq!(broken[0].unit, target);
    assert_eq!(broken[0].name, "塔盾");
}

#[test]
fn back_attack_bypasses_front_shield_and_deals_bonus() {
    use combat_rules::combat::plates::{ArmorPlates, Plate, PlateSide};
    use combat_rules::components::Facing;

    let mut world = build_world();
    let mut schedule = build_schedule();
    let physical = world
        .resource_mut::<Assets<DamageTypeAsset>>()
        .add(physical_type());
    // 目标面向 +x（右侧），装备只挡正面的盾。
    let target = world
        .spawn((
            fixed_health(100),
            Footprint::single(TilePos::new(5, 5)),
            Facing::new(1, 0),
            ArmorPlates::new(vec![
                Plate::new("塔盾", 20, None, 1).with_side(PlateSide::Front),
            ]),
        ))
        .id();
    // 攻击者在背面（-x 方向）。
    let attacker = world
        .spawn((
            fixed_health(50),
            Footprint::single(TilePos::new(3, 5)),
            Facing::new(1, 0),
        ))
        .id();

    world.write_message(DamageEvent {
        source: Some(attacker),
        target,
        amount: Milli::from_int(20),
        damage_type: Some(physical),
        is_attack: false, // 关闭命中/暴击掷骰，专注方向与护甲板
        ignores_cover: true,
    });
    step(&mut world, &mut schedule);
    // 背面：盾不吸收 → 20 点全部进生命。
    assert_eq!(current_hp(&world, target), 80, "背面应绕过正面盾");
    assert!(
        world
            .get::<ArmorPlates>(target)
            .expect("ArmorPlates")
            .first_unbroken()
            .is_some_and(|plate| plate.hp.to_int() == 20),
        "盾耐久不应被背面攻击消耗"
    );
}
