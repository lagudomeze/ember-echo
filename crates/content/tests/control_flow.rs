//! 控制类效果（`tick.control = "frozen"`）：宿主被冻结后不能开始新的 action。
//!
//! 口径（v1）：冻结只拦**新 action**（施法/移动），不打断已在进行的 action；
//! 到期/移除后自动恢复（标记由 `effects::sync_control_effects` 每步重建）。

use bevy::prelude::*;
use combat_rules::action::ActionOf;
use combat_rules::attributes::{self, AttributesProps};
use combat_rules::combat::cast::{CastRequest, CastState};
use combat_rules::combat::systems::ApplyEffect;
use combat_rules::combat::talent_instance::spawn_talent_instance;
use combat_rules::combat::{build_schedule, build_world, step, step_n};
use combat_rules::components::CombatStats;
use combat_rules::effects::{Effects, Frozen};
use content_data::loaders::damage_loader::PowerKind;
use content_data::loaders::effect_loader::{EffectAsset, EffectTick, Stacking};
use spatial::{Footprint, TilePos};
use talent::{
    CooldownFrom, DistanceMetric, InterruptClass, ResourceCost, TalentCooldown, TalentCost,
    TalentKind, TalentKindComp, TalentTargeting, TalentTiming, TargetShape, Targeting,
    TargetingSpec,
};
use value::Milli;

fn frozen_effect(duration: f32) -> EffectAsset {
    EffectAsset {
        id: "frozen".into(),
        name: "冻结".into(),
        tick: EffectTick::Control {
            control: "frozen".into(),
        },
        stacking: Stacking::Refresh,
        max_stacks: 1,
        duration,
        modifiers: vec![],
        consumed_by: None,
        resistible: true,
    }
}

fn simple_talent(world: &mut World, actor: Entity) -> Entity {
    spawn_talent_instance(
        world,
        actor,
        "spark",
        (
            TalentKindComp(TalentKind::Instant),
            TalentTiming {
                windup: 0.0,
                active: 0.0,
                recovery: 0.0,
            },
            TalentCooldown {
                seconds: 0.0,
                from: CooldownFrom::WindupStart,
                interrupt: 0.0,
                interrupt_class: InterruptClass::None,
            },
            TalentCost(ResourceCost::default()),
            TalentTargeting(TargetingSpec {
                mode: Targeting::Unit,
                shape: TargetShape::Point,
                range: 1,
                metric: DistanceMetric::Chebyshev,
            }),
        ),
    )
}

fn has_action(world: &mut World, owner: Entity) -> bool {
    let mut query = world.query::<&ActionOf>();
    query.iter(world).any(|action_of| action_of.0 == owner)
}

#[test]
fn frozen_blocks_new_casts_until_expiry() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let unit = attributes::spawn_block(
        &mut world,
        AttributesProps::default(),
        CombatStats::default(),
    );
    world.entity_mut(unit).insert((
        Effects::default(),
        Footprint::single(TilePos::new(0, 0)),
        combat_rules::vitals::fixed_mana(100),
        combat_rules::vitals::fixed_stamina(100),
    ));
    let talent = simple_talent(&mut world, unit);
    step(&mut world, &mut schedule);

    // 施加冻结（2s）。
    let frozen = world
        .resource_mut::<Assets<EffectAsset>>()
        .add(frozen_effect(2.0));
    world.write_message(ApplyEffect {
        target: unit,
        effect: frozen,
        stacks: 1,
        power: Milli::from_int(10_000),
        kind: PowerKind::Physical,
    });
    step(&mut world, &mut schedule);
    assert!(
        world.get::<Frozen>(unit).is_some(),
        "冻结效果应给宿主挂 Frozen"
    );

    // 冻结期间请求施法：被权威侧拒绝，不生成 action。
    world.write_message(CastRequest {
        actor: unit,
        talent,
        target: Some(unit),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    assert!(!has_action(&mut world, unit), "冻结中不能开始施法");
    assert!(
        world.get::<CastState>(unit).is_none(),
        "施法状态不应写到角色身上（执行在 action 实体）"
    );

    // 2s 约 120 步，到期后恢复。
    step_n(&mut world, &mut schedule, 400);
    // despawn 命令在本步结束才应用：再走一步让控制标记按新状态重建。
    step(&mut world, &mut schedule);
    assert!(world.get::<Frozen>(unit).is_none(), "冻结到期后应解除控制");
    assert!(
        world
            .get::<Effects>(unit)
            .is_none_or(|effects| effects.collection().is_empty()),
        "效果实体应已清理"
    );
}
