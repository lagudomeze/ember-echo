//! 端到端全链路：**吟唱 → 投射物飞行 → 落地 AoE → 上燃烧 → 周期 tick → 冷却**。
//!
//! 这是把 `combat-flows` 的 `fireball_channel_projectile_burn_flow` 搬到生产实现上：
//! 一条链上同时经过施法相位机、投射物、伤害管线、效果实体、资源/冷却五个子系统。
//! 任何一环的时序错了，这个测试都会红。

use bevy::asset::Handle;
use bevy::prelude::*;
use bevy::scene::ScenePatch;
use content::attributes::Level;
use content::combat::cast::{CastPhase, CastRequest, CastState};
use content::combat::talent_book::TalentBook;
use content::combat::talent_defs::spawn_talent;
use content::combat::{build_schedule, build_world, step, step_n};
use content::components::{CombatStats, Faction};
use content::effects::{EffectInstance, Effects};
use content::loaders::damage_loader::{DamageTypeAsset, PowerKind};
use content::loaders::effect_loader::{AmountKind, EffectAsset, EffectTick, Stacking};
use content::loaders::talent_loader::{
    CooldownFrom, EffectApply, InterruptClass, ProjectileBehavior, ProjectileSpec, ResourceCost,
    ResourceKind, ScalingCurve, TalentApplies, TalentCooldown, TalentCost, TalentDamage,
    TalentKind, TalentKindComp, TalentLevels, TalentLevelsComp, TalentProjectile, TalentTargeting,
    TalentTiming, TargetShape, Targeting, TargetingSpec,
};
use content::vitals::{Health, fixed_health, fixed_mana, fixed_stamina};
use prototype::resource::Current;
use prototype::spatial::{Footprint, TilePos};

// ---------------------------------------------------------------------------
// 场景
// ---------------------------------------------------------------------------

fn fire(world: &mut World) -> Handle<DamageTypeAsset> {
    world
        .resource_mut::<Assets<DamageTypeAsset>>()
        .add(DamageTypeAsset {
            id: "fire".into(),
            name: "火".into(),
            power_kind: PowerKind::Spell,
            resist_key: Some("fire".into()),
            environmental: false,
        })
}

/// 燃烧：每秒 3% 最大生命，持续 4 秒，最多 3 层。
fn burning(world: &mut World, fire: Handle<DamageTypeAsset>) -> Handle<EffectAsset> {
    world
        .resource_mut::<Assets<EffectAsset>>()
        .add(EffectAsset {
            id: "burning".into(),
            name: "燃烧".into(),
            tick: EffectTick::DamageOverTime {
                damage_type: fire,
                amount: 3,
                amount_kind: AmountKind::MaxHpPct,
                interval: 1.0,
            },
            stacking: Stacking::Stack,
            max_stacks: 3,
            duration: 4.0,
            modifiers: vec![],
            consumed_by: None,
        })
}

/// 火球：吟唱 0.6s + 飞行，地面圆形 AoE，命中后上 2 层燃烧。
fn fireball(
    world: &mut World,
    fire: Handle<DamageTypeAsset>,
    burn: Handle<EffectAsset>,
) -> Handle<ScenePatch> {
    spawn_talent(
        world,
        "fireball",
        (
            TalentKindComp(TalentKind::Channel),
            TalentDamage {
                damage_type: Some(fire),
                base: 20,
                scaling: ScalingCurve::None,
            },
            // 吟唱 0.6s：命中在动作末尾（Channel）。
            TalentTiming {
                windup: 0.6,
                active: 0.0,
                recovery: 0.0,
            },
            TalentCooldown {
                seconds: 5.0,
                from: CooldownFrom::WindupStart,
                interrupt: 2.5,
                interrupt_class: InterruptClass::Magical,
            },
            TalentCost(ResourceCost {
                kind: ResourceKind::Mana,
                base: 10,
                per_level: 0.0,
            }),
            TalentTargeting(TargetingSpec {
                mode: Targeting::Ground,
                shape: TargetShape::Circle { radius: 1 },
                range: 8,
                metric: Default::default(),
            }),
            TalentProjectile(ProjectileSpec {
                behavior: ProjectileBehavior::Lobbed,
                speed: 6.0,
            }),
            TalentApplies(vec![EffectApply {
                effect: burn,
                stacks: 2,
            }]),
            TalentLevelsComp(TalentLevels {
                max_level: 1,
                damage_curve: vec![1.0],
                cooldown_curve: vec![1.0],
            }),
        ),
    )
}

fn spawn_caster(world: &mut World, talent: Handle<ScenePatch>) -> Entity {
    world
        .spawn((
            Level::default(),
            CombatStats {
                // 强度高一点，保证燃烧豁免判定通过。
                spell_power: 200,
                ..CombatStats::default()
            },
            TalentBook::from_handles([talent]),
            fixed_health(100),
            fixed_mana(100),
            fixed_stamina(100),
            Faction::Player,
            Footprint::single(TilePos::new(0, 0)),
            Effects::default(),
        ))
        .id()
}

fn spawn_target(world: &mut World, tile: TilePos) -> Entity {
    world
        .spawn((
            // 不带 `CombatStats`：跳过命中掷骰，测试关心全链路而非随机命中。
            fixed_health(100),
            Faction::Hostile,
            Footprint::single(tile),
            Effects::default(),
        ))
        .id()
}

fn health(world: &World, entity: Entity) -> i32 {
    world
        .get::<Current<Health>>(entity)
        .expect("Health")
        .current()
        .to_int()
}

fn burning_stacks(world: &World, target: Entity, burn: &Handle<EffectAsset>) -> u8 {
    let Some(list) = world.get::<Effects>(target) else {
        return 0;
    };
    list.collection()
        .iter()
        .filter_map(|entity| world.get::<EffectInstance>(*entity))
        .filter(|instance| instance.effect.id() == burn.id())
        .map(|instance| instance.stacks)
        .sum()
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[test]
fn fireball_channel_projectile_burn_flow() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let fire = fire(&mut world);
    let burn = burning(&mut world, fire.clone());
    let talent = fireball(&mut world, fire, burn.clone());

    let caster = spawn_caster(&mut world, talent.clone());
    let target = spawn_target(&mut world, TilePos::new(4, 0));

    world.write_message(CastRequest {
        actor: caster,
        talent: talent.clone(),
        target: Some(target),
        target_pos: Some(TilePos::new(4, 0)),
    });

    // ① 起手：进入前摇，扣蓝，冷却开始计时。
    step(&mut world, &mut schedule);
    let cast = world.get::<CastState>(caster).expect("CastState");
    assert_eq!(cast.phase, CastPhase::Windup, "吟唱技能应先进入前摇");
    assert_eq!(
        world
            .get::<Current<content::vitals::Mana>>(caster)
            .unwrap()
            .current()
            .to_int(),
        90,
        "扣 10 点法力"
    );
    let cooldown = world
        .get::<TalentBook>(caster)
        .unwrap()
        .entry(&talent)
        .unwrap()
        .cooldown_remaining;
    assert!((cooldown - 5.0).abs() < 0.1, "冷却 5s，实际 {cooldown}");

    // ② 吟唱中：还没伤害、没效果、没投射物（Channel 在动作末尾才发射）。
    step_n(&mut world, &mut schedule, 20);
    assert_eq!(health(&world, target), 100, "吟唱中不应结算伤害");
    assert_eq!(burning_stacks(&world, target, &burn), 0, "吟唱中不上状态");

    // ③ 吟唱结束：发射投射物。
    step_n(&mut world, &mut schedule, 20);
    let projectiles = world
        .query::<&content::combat::projectile::Projectile>()
        .iter(&world)
        .count();
    assert_eq!(projectiles, 1, "吟唱结束应发射一枚投射物");
    assert_eq!(health(&world, target), 100, "飞行中还没有伤害");

    // ④ 落地：投射物消失，伤害 + 燃烧。
    step_n(&mut world, &mut schedule, 60);
    assert_eq!(
        world
            .query::<&content::combat::projectile::Projectile>()
            .iter(&world)
            .count(),
        0,
        "落地后投射物应清理"
    );
    assert!(health(&world, target) < 100, "落地应造成伤害");
    assert_eq!(burning_stacks(&world, target, &burn), 2, "命中上 2 层燃烧");

    // ⑤ 周期 tick：燃烧每秒掉血。
    let after_impact = health(&world, target);
    step_n(&mut world, &mut schedule, 65);
    assert!(
        health(&world, target) < after_impact,
        "燃烧应持续掉血（{after_impact} → {}）",
        health(&world, target)
    );
}

#[test]
fn interrupt_during_windup_prevents_the_projectile() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let fire = fire(&mut world);
    let burn = burning(&mut world, fire.clone());
    let talent = fireball(&mut world, fire, burn);

    let caster = spawn_caster(&mut world, talent.clone());
    let target = spawn_target(&mut world, TilePos::new(4, 0));

    world.write_message(CastRequest {
        actor: caster,
        talent: talent.clone(),
        target: Some(target),
        target_pos: Some(TilePos::new(4, 0)),
    });
    step(&mut world, &mut schedule);

    // 吟唱中掉 15% 血（> 10% 阈值）→ 伤害打断。
    world.write_message(content::combat::systems::DamageEvent {
        source: None,
        target: caster,
        amount: 15,
        damage_type: None,
        is_attack: false,
        ignores_cover: true,
    });
    step(&mut world, &mut schedule);

    assert_eq!(
        world.get::<CastState>(caster).unwrap().phase,
        CastPhase::Idle,
        "超过 10% 的伤害应打断吟唱"
    );

    // 走到原本的命中时点之后：不该有投射物、不该有伤害。
    step_n(&mut world, &mut schedule, 60);
    assert_eq!(
        world
            .query::<&content::combat::projectile::Projectile>()
            .iter(&world)
            .count(),
        0,
        "被打断的吟唱不应生成投射物"
    );
    assert_eq!(health(&world, target), 100, "被打断就没有伤害");
    let cooldown = world
        .get::<TalentBook>(caster)
        .unwrap()
        .entry(&talent)
        .unwrap()
        .cooldown_remaining;
    assert!(cooldown > 0.0, "打断后应进入惩罚冷却");
}

/// 确认施法者在吟唱期间无法再次施法（忙状态）。
#[test]
fn busy_caster_rejects_a_second_cast() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let fire = fire(&mut world);
    let burn = burning(&mut world, fire.clone());
    let talent = fireball(&mut world, fire, burn);

    let caster = spawn_caster(&mut world, talent.clone());
    let target = spawn_target(&mut world, TilePos::new(4, 0));

    for _ in 0..2 {
        world.write_message(CastRequest {
            actor: caster,
            talent: talent.clone(),
            target: Some(target),
            target_pos: Some(TilePos::new(4, 0)),
        });
        step(&mut world, &mut schedule);
    }

    // 只扣一次蓝：第二次请求被"正在施法"挡掉。
    assert_eq!(
        world
            .get::<Current<content::vitals::Mana>>(caster)
            .unwrap()
            .current()
            .to_int(),
        90,
        "第二次请求不应再次扣蓝"
    );
}
