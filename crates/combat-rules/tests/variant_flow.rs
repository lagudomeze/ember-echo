//! 技能变体的运行时行为：按条件选变体、预扣除、伤害倍率、额外效果。
//!
//! 变体是独立资产（`data/variants/{id}.variant.scn.json`），天赋用 id 引用。
//! 规则见 `docs/design/战斗数值契约-v1.md` §6 与 `配置化内容层-v1.md` §2.9。

use bevy::asset::Handle;
use bevy::prelude::*;
use combat_rules::action::ActionOf;
use combat_rules::attributes::Level;
use combat_rules::combat::cast::{CastPhase, CastRequest, CastState};
use combat_rules::combat::interrupt::interrupt_event;
use combat_rules::combat::talent_instance::spawn_talent_instance;
use combat_rules::combat::{build_schedule, build_world, step, step_n};
use combat_rules::components::{CombatStats, Faction};
use combat_rules::effects::{EffectInstance, Effects};
use combat_rules::vitals::{Health, fixed_health};
use content_data::loaders::effect_loader::{AmountKind, EffectAsset, EffectTick, Stacking};
use content_data::loaders::variant_loader::VariantAsset;
use resource::Current;
use spatial::{Footprint, TilePos};
use talent::{
    CooldownFrom, InterruptClass, ResourceCost, ScalingCurve, TalentCooldown, TalentCost,
    TalentDamage, TalentKind, TalentKindComp, TalentLevels, TalentLevelsComp, TalentTargeting,
    TalentTiming, TalentVariants, TargetingSpec,
};

// ---------------------------------------------------------------------------
// 脚手架
// ---------------------------------------------------------------------------

fn stun_effect(world: &mut World) -> Handle<EffectAsset> {
    world
        .resource_mut::<Assets<EffectAsset>>()
        .add(EffectAsset {
            id: "stagger".into(),
            name: "踉跄".into(),
            tick: EffectTick::None,
            stacking: Stacking::Stack,
            max_stacks: 3,
            // 够长，保证测试期间不自然过期。
            duration: 60.0,
            modifiers: vec![],
            consumed_by: None,
            resistible: true,
        })
}

fn bleed_effect(world: &mut World) -> Handle<EffectAsset> {
    world
        .resource_mut::<Assets<EffectAsset>>()
        .add(EffectAsset {
            id: "bleed".into(),
            name: "流血".into(),
            tick: EffectTick::DamageOverTime {
                damage_type: Handle::default(),
                amount: 2,
                amount_kind: AmountKind::MaxHpPct,
                interval: 1.0,
            },
            stacking: Stacking::Stack,
            max_stacks: 5,
            duration: 6.0,
            modifiers: vec![],
            consumed_by: None,
            resistible: true,
        })
}

fn variant(
    world: &mut World,
    id: &str,
    requires: Option<(Handle<EffectAsset>, u8)>,
    damage_mult: f32,
) -> Handle<VariantAsset> {
    let consume = requires.is_some();
    world
        .resource_mut::<Assets<VariantAsset>>()
        .add(VariantAsset {
            id: id.into(),
            name: id.into(),
            requires: requires.map(|(effect, stacks)| {
                content_data::loaders::variant_loader::VariantRequirement { effect, stacks }
            }),
            consume,
            damage_mult,
            radius_bonus: 0,
            applies: vec![],
        })
}

/// 在角色身上 spawn 天赋实例：变体列表挂在 `TalentVariants` 组件上。
fn talent_with_variant(world: &mut World, actor: Entity, variant: Handle<VariantAsset>) -> Entity {
    spawn_talent_instance(
        world,
        actor,
        "execution",
        (
            TalentKindComp(TalentKind::Channel),
            TalentDamage {
                damage_type: None,
                base: 20,
                scaling: ScalingCurve::None,
            },
            TalentTiming {
                windup: 0.2,
                active: 0.0,
                recovery: 0.0,
            },
            TalentCooldown {
                seconds: 0.0,
                from: CooldownFrom::WindupStart,
                interrupt: 0.0,
                interrupt_class: InterruptClass::Magical,
            },
            TalentCost(ResourceCost::default()),
            TalentTargeting(TargetingSpec::default()),
            TalentLevelsComp(TalentLevels {
                max_level: 1,
                damage_curve: vec![1.0],
                cooldown_curve: vec![1.0],
            }),
            TalentVariants(vec![variant]),
        ),
    )
}

fn spawn_caster(world: &mut World) -> Entity {
    world
        .spawn((
            Level::default(),
            CombatStats::default(),
            combat_rules::vitals::fixed_mana(100),
            combat_rules::vitals::fixed_stamina(100),
            Faction::Player,
            Footprint::single(TilePos::new(0, 0)),
            Effects::default(),
        ))
        .id()
}

/// 目标**不带** `CombatStats`：这样伤害管线跳过命中掷骰（必中），
/// 测试关心的是变体，不是随机命中率。
fn spawn_target(world: &mut World) -> Entity {
    world
        .spawn((
            fixed_health(100),
            Faction::Hostile,
            Footprint::single(TilePos::new(1, 0)),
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

/// 目标身上某效果的层数。
fn stacks_of(world: &World, target: Entity, effect: &Handle<EffectAsset>) -> u8 {
    let Some(list) = world.get::<Effects>(target) else {
        return 0;
    };
    list.collection()
        .iter()
        .filter_map(|entity| world.get::<EffectInstance>(*entity))
        .filter(|instance| instance.effect.id() == effect.id())
        .map(|instance| instance.stacks)
        .sum()
}

fn give_stacks(world: &mut World, target: Entity, effect: Handle<EffectAsset>, stacks: u8) {
    world.spawn((
        EffectInstance { effect, stacks },
        combat_rules::effects::EffectOf(target),
    ));
    world.flush();
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[test]
fn variant_needs_the_required_stacks() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let stagger = stun_effect(&mut world);
    let variant = variant(&mut world, "decapitation", Some((stagger, 1)), 2.0);
    let caster = spawn_caster(&mut world);
    let talent = talent_with_variant(&mut world, caster, variant);
    let target = spawn_target(&mut world);

    // 目标没有踉跄：按普通形态施法（伤害 20，不消耗任何东西）。
    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    assert!(
        cast_state_variant(&mut world, caster).is_none(),
        "条件不满足时不应选到变体"
    );
    step_n(&mut world, &mut schedule, 12);
    assert_eq!(health(&world, target), 80, "普通形态：20 点伤害");
}

#[test]
fn variant_consumes_stacks_and_doubles_damage() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let stagger = stun_effect(&mut world);
    let variant = variant(&mut world, "decapitation", Some((stagger.clone(), 1)), 2.0);
    let caster = spawn_caster(&mut world);
    let talent = talent_with_variant(&mut world, caster, variant);
    let target = spawn_target(&mut world);
    give_stacks(&mut world, target, stagger.clone(), 2);

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    });
    step(&mut world, &mut schedule);

    assert!(
        cast_state_variant(&mut world, caster).is_some(),
        "满足条件时应选到变体"
    );
    assert_eq!(stacks_of(&world, target, &stagger), 1, "施放时预扣除 1 层");

    step_n(&mut world, &mut schedule, 12);
    assert_eq!(health(&world, target), 60, "变体 ×2 → 40 点伤害");
}

#[test]
fn interrupted_cast_does_not_refund_consumed_stacks() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let stagger = stun_effect(&mut world);
    let variant = variant(&mut world, "decapitation", Some((stagger.clone(), 1)), 2.0);
    let caster = spawn_caster(&mut world);
    let talent = talent_with_variant(&mut world, caster, variant);
    let target = spawn_target(&mut world);
    give_stacks(&mut world, target, stagger.clone(), 1);

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    assert_eq!(stacks_of(&world, target, &stagger), 0, "预扣除");

    // 打断（法术对法术）。
    world.write_message(interrupt_event(
        caster,
        InterruptClass::Magical,
        value::Milli::from_int(3),
    ));
    step(&mut world, &mut schedule);

    assert!(
        cast_state_phase(&mut world, caster).is_none(),
        "应被打断（action 已 despawn）"
    );
    assert_eq!(
        stacks_of(&world, target, &stagger),
        0,
        "打断不返还已消耗的层数"
    );
    assert_eq!(health(&world, target), 100, "打断了就没有伤害");
}

#[test]
fn variant_can_apply_extra_effects() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let bleed = bleed_effect(&mut world);
    let mut asset = VariantAsset {
        id: "decapitation".into(),
        name: "斩首".into(),
        requires: None,
        consume: false,
        damage_mult: 1.0,
        radius_bonus: 0,
        applies: vec![content_data::loaders::variant_loader::VariantApply {
            effect: bleed.clone(),
            stacks: 2,
        }],
    };
    asset.requires = None;
    let variant = world.resource_mut::<Assets<VariantAsset>>().add(asset);
    let caster = spawn_caster(&mut world);
    let talent = talent_with_variant(&mut world, caster, variant);
    let target = spawn_target(&mut world);

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    step_n(&mut world, &mut schedule, 12);

    assert_eq!(
        stacks_of(&world, target, &bleed),
        2,
        "变体额外施加 2 层流血"
    );
}

// ---------------------------------------------------------------------------
// 辅助
// ---------------------------------------------------------------------------

/// 取执行者的当前 action 状态（执行落在 action 实体上，M2 S1）。
fn active_cast(world: &mut World, actor: Entity) -> Option<CastState> {
    let mut query = world.query::<(&ActionOf, &CastState)>();
    query
        .iter(world)
        .find(|(action_of, _)| action_of.0 == actor)
        .map(|(_, cast)| cast.clone())
}

fn cast_state_phase(world: &mut World, actor: Entity) -> Option<CastPhase> {
    active_cast(world, actor).map(|cast| cast.phase)
}

fn cast_state_variant(world: &mut World, actor: Entity) -> Option<Handle<VariantAsset>> {
    active_cast(world, actor).and_then(|cast| cast.variant)
}
