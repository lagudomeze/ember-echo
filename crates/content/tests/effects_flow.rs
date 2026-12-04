//! 状态效果的运行时行为：实体化、到期、周期 tick、强度对抗、叠层。
//!
//! 这些测试锁的是**机制接线**：效果实体带 `ExpiresAt`（到期）与 `Deadline`
//! （周期），由 `expire_deadlines` / `collect_due` 驱动，不再有 `dt` 累加。

use std::time::Duration;

use bevy::asset::Handle;
use bevy::prelude::*;
use combat::time::Deadline;
use combat::time::{Expired, ExpiresAt};
use combat_rules::attributes::{
    Accuracy, Armor, Evasion, MindPower, MindSave, PhysicalPower, PhysicalSave, SpellPower,
    SpellSave,
};
use combat_rules::combat::systems::ApplyEffect;
use combat_rules::combat::{build_schedule, build_world, step, step_n};
use combat_rules::components::Faction;
use combat_rules::effects::{EffectInstance, EffectOf, Effects};
use combat_rules::vitals::{Health, fixed_health};
use content_data::loaders::damage_loader::{DamageTypeAsset, PowerKind};
use content_data::loaders::effect_loader::{AmountKind, EffectAsset, EffectTick, Stacking};
use recompute::Final;
use resource::Current;
use spatial::Footprint;

// ---------------------------------------------------------------------------
// 脚手架
// ---------------------------------------------------------------------------

fn fire_type() -> DamageTypeAsset {
    DamageTypeAsset {
        id: "fire".into(),
        name: "火".into(),
        power_kind: PowerKind::Spell,
        resist_key: Some("fire".into()),
        environmental: false,
    }
}

/// `amount% × 最大生命`，每秒一跳，持续 `duration` 秒。
fn dot_effect(id: &str, amount: i32, duration: f32, max_stacks: u8) -> EffectAsset {
    EffectAsset {
        id: id.into(),
        name: id.into(),
        tick: EffectTick::DamageOverTime {
            damage_type: Handle::default(),
            amount,
            amount_kind: AmountKind::MaxHpPct,
            interval: 1.0,
        },
        stacking: Stacking::Stack,
        max_stacks,
        duration,
        modifiers: vec![],
        consumed_by: None,
        resistible: true,
    }
}

/// 把效果资产的伤害类型句柄补成真实的 fire 资产。
fn bind_fire(world: &mut World, asset: EffectAsset) -> Handle<EffectAsset> {
    let fire = world
        .resource_mut::<Assets<DamageTypeAsset>>()
        .add(fire_type());
    let mut asset = asset;
    if let EffectTick::DamageOverTime { damage_type, .. } = &mut asset.tick {
        *damage_type = fire;
    }
    world.resource_mut::<Assets<EffectAsset>>().add(asset)
}

/// 最小九项派生值：`DerivedView` 要求九个 `Final` 同时存在；这里只关心三系豁免。
fn derived_saves(save: i32) -> impl Bundle + Clone {
    let save = value::Milli::from_int(save);
    (
        Final::<PhysicalSave>::new(save),
        Final::<SpellSave>::new(save),
        Final::<MindSave>::new(save),
        Final::<Accuracy>::new(value::Milli::ZERO),
        Final::<Evasion>::new(value::Milli::ZERO),
        Final::<Armor>::new(value::Milli::ZERO),
        Final::<PhysicalPower>::new(value::Milli::ZERO),
        Final::<SpellPower>::new(value::Milli::ZERO),
        Final::<MindPower>::new(value::Milli::ZERO),
    )
}

fn spawn_target(world: &mut World, hp: i32, save: i32) -> Entity {
    world
        .spawn((
            fixed_health(hp),
            derived_saves(save),
            Faction::Hostile,
            Footprint::single(spatial::TilePos::new(1, 0)),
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

/// 目标身上挂着的效果实体。
fn effects_of(world: &World, target: Entity) -> Vec<Entity> {
    let Some(effects) = world.get::<Effects>(target) else {
        return Vec::new();
    };
    effects
        .collection()
        .iter()
        .copied()
        .filter(|entity| world.get_entity(*entity).is_ok())
        .filter(|entity| world.get::<Expired>(*entity).is_none())
        .collect()
}

fn apply(world: &mut World, target: Entity, effect: Handle<EffectAsset>, power: i32) {
    world.write_message(ApplyEffect {
        target,
        effect,
        stacks: 1,
        power: value::Milli::from_int(power),
        kind: PowerKind::Spell,
    });
}

// ---------------------------------------------------------------------------
// 1. 实体化 + 到期
// ---------------------------------------------------------------------------

#[test]
fn applying_an_effect_spawns_an_entity_with_expiry() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let effect = bind_fire(&mut world, dot_effect("burning", 3, 4.0, 3));
    let target = spawn_target(&mut world, 100, 0);

    apply(&mut world, target, effect, 100);
    step(&mut world, &mut schedule);

    let effects = effects_of(&world, target);
    assert_eq!(effects.len(), 1, "应生成一个效果实体");
    let entity = effects[0];
    assert!(world.get::<ExpiresAt>(entity).is_some(), "到期用 ExpiresAt");
    assert!(world.get::<Deadline>(entity).is_some(), "周期用 Deadline");
    assert_eq!(world.get::<EffectOf>(entity).map(|of| of.0), Some(target));
    assert!(world.get::<Effects>(target).is_some(), "目标带关系目标组件");
}

#[test]
fn effect_expires_and_is_despawned() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    // 强度 100 vs 豁免 0 → 倍率 2.0，4s 基准 → 8s 实际时长。
    let effect = bind_fire(&mut world, dot_effect("burning", 3, 4.0, 3));
    let target = spawn_target(&mut world, 10_000, 0);

    apply(&mut world, target, effect, 100);
    step(&mut world, &mut schedule);
    let entity = effects_of(&world, target)[0];
    // 施加发生在第 1 步之后，所以到期 = 当前时刻 + 8s（容许一步误差）。
    let expires = world.get::<ExpiresAt>(entity).unwrap().0;
    assert!(
        expires >= Duration::from_secs(8) && expires <= Duration::from_millis(8_100),
        "4s × 2.0 = 8s，实际 {expires:?}"
    );

    // 4s（240 步）时还在。
    step_n(&mut world, &mut schedule, 240);
    assert!(world.get_entity(entity).is_ok(), "8s 之前不应消失");

    // 再走 4.5s 后到期并 despawn。
    step_n(&mut world, &mut schedule, 270);
    assert!(world.get_entity(entity).is_err(), "到期后应 despawn");
}

// ---------------------------------------------------------------------------
// 2. 周期 tick
// ---------------------------------------------------------------------------

#[test]
fn dot_ticks_once_per_interval() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    // 100 血的 3%/s：每 tick 3 点。强度 100 vs 豁免 0 → 倍率 2.0（只影响时长）。
    let effect = bind_fire(&mut world, dot_effect("burning", 3, 4.0, 3));
    let target = spawn_target(&mut world, 100, 0);

    apply(&mut world, target, effect, 100);
    step(&mut world, &mut schedule);

    // 1s = 60 步：跳一次。
    step_n(&mut world, &mut schedule, 60);
    assert_eq!(health(&world, target), 97, "1s 后扣 3 点");

    // 再 1s：再跳一次。
    step_n(&mut world, &mut schedule, 60);
    assert_eq!(health(&world, target), 94, "2s 后扣 6 点");
}

// ---------------------------------------------------------------------------
// 3. 强度对抗
// ---------------------------------------------------------------------------

#[test]
fn high_save_fully_resists() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let effect = bind_fire(&mut world, dot_effect("burning", 3, 4.0, 3));
    // 强度 10 vs 豁免 200 → 倍率 0 → 完全抵抗。
    let target = spawn_target(&mut world, 100, 200);

    apply(&mut world, target, effect, 10);
    step(&mut world, &mut schedule);

    assert!(
        effects_of(&world, target).is_empty(),
        "完全抵抗时不创建效果实体"
    );
    step_n(&mut world, &mut schedule, 120);
    assert_eq!(health(&world, target), 100, "抵抗后一滴血不掉");
}

// ---------------------------------------------------------------------------
// 4. 叠层
// ---------------------------------------------------------------------------

#[test]
fn stacking_merges_into_one_entity() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let effect = bind_fire(&mut world, dot_effect("burning", 3, 4.0, 3));
    let target = spawn_target(&mut world, 10_000, 0);

    for _ in 0..5 {
        apply(&mut world, target, effect.clone(), 50);
        step(&mut world, &mut schedule);
    }

    let effects = effects_of(&world, target);
    assert_eq!(effects.len(), 1, "同类效果只有一个实体");
    assert_eq!(
        world.get::<EffectInstance>(effects[0]).unwrap().stacks,
        3,
        "叠层封顶 max_stacks"
    );
}

#[test]
fn stacks_scale_the_tick() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let effect = bind_fire(&mut world, dot_effect("burning", 3, 4.0, 3));
    let target = spawn_target(&mut world, 100, 0);

    // 施加 2 层：每 tick 3 × 2 = 6 点。
    world.write_message(ApplyEffect {
        target,
        effect,
        stacks: 2,
        power: value::Milli::from_int(100),
        kind: PowerKind::Spell,
    });
    step(&mut world, &mut schedule);
    step_n(&mut world, &mut schedule, 60);

    assert_eq!(health(&world, target), 94, "2 层 → 每 tick 6 点");
}
