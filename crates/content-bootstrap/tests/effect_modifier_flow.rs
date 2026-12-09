//! 状态效果的**属性修正**：buff/debuff 走与装备同一条重算链（`Modifiers` → `Adjust<T>` → `Final<T>`）。
//!
//! 这些测试锁两件事：
//! 1. 效果资产里的 `modifiers` 真的会改 `Final<主属性/派生值>`，到期后还原；
//! 2. 战吼（`data/talents/warcry.talent.scn.json`）与它的效果（`data/effects/rally.effect.scn.json`）
//!    能被 loader 正常加载（数据文件不是死配置）。

use std::path::Path;
use std::time::{Duration, Instant};

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use bevy::scene::ScenePlugin;
use combat_rules::attributes::{self, Accuracy, Armor, AttributesProps, Strength};
use combat_rules::combat::cast::CastRequest;
use combat_rules::combat::systems::{
    ApplyEffect, DamageApplied, build_schedule, build_world, step, step_n,
};
use combat_rules::combat::talent_instance::spawn_talent_instance;
use combat_rules::components::CombatStats;
use combat_rules::effects::Effects;
use combat_rules::skill::trigger::{TriggerSpec, TriggerState, Triggers};
use content_data::loaders::damage_loader::PowerKind;
use content_data::loaders::effect_loader::{
    EffectAsset, EffectModifier, EffectTick, ModifierOp, Stacking,
};
use recompute::Final;
use talent::{
    CooldownFrom, DistanceMetric, EffectApply, InterruptClass, ResourceCost, TalentApplies,
    TalentCooldown, TalentCost, TalentKind, TalentKindComp, TalentTargeting, TalentTiming,
    TargetShape, Targeting, TargetingSpec,
};
use value::Milli;

fn final_int<T: Component>(world: &World, entity: Entity) -> i32 {
    world
        .get::<Final<T>>(entity)
        .expect("Final<属性>")
        .value()
        .to_int()
}

/// 一条只带属性修正、没有周期行为的效果：+2 力量、+3 护甲，持续 `duration` 秒。
fn rally_effect(duration: f32) -> EffectAsset {
    EffectAsset {
        id: "rally".into(),
        name: "战吼".into(),
        tick: EffectTick::None,
        stacking: Stacking::Refresh,
        max_stacks: 1,
        duration,
        modifiers: vec![
            EffectModifier {
                stat: "strength".into(),
                op: ModifierOp::Add,
                value: 2.0,
            },
            EffectModifier {
                stat: "armor".into(),
                op: ModifierOp::Add,
                value: 3.0,
            },
        ],
        consumed_by: None,
        resistible: true,
    }
}

#[test]
fn effect_modifiers_change_finals_until_expiry() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let unit = attributes::spawn_block(
        &mut world,
        AttributesProps::default(),
        CombatStats::default(),
    );
    world.entity_mut(unit).insert(Effects::default());
    step(&mut world, &mut schedule);

    let base_strength = final_int::<Strength>(&world, unit);
    let base_armor = final_int::<Armor>(&world, unit);
    assert_eq!(base_strength, 10, "默认力量 10");

    let handle = world
        .resource_mut::<Assets<EffectAsset>>()
        .add(rally_effect(5.0));
    world.write_message(ApplyEffect {
        target: unit,
        effect: handle,
        stacks: 1,
        power: Milli::ZERO,
        kind: PowerKind::Physical,
    });

    // 效果实体在 Status 阶段生成；修正同步在下一帧进入重算链。
    step_n(&mut world, &mut schedule, 2);
    assert_eq!(
        final_int::<Strength>(&world, unit),
        base_strength + 2,
        "战吼应 +2 力量"
    );
    assert!(
        final_int::<Armor>(&world, unit) >= base_armor + 3,
        "战吼应至少 +3 护甲（力量提升也会通过派生公式加护甲）"
    );

    // 持续 5s（强度 10000 vs 豁免 0 会被拉长）；到期后效果实体 despawn，修正随之移除。
    step_n(&mut world, &mut schedule, 330);
    assert_eq!(
        final_int::<Strength>(&world, unit),
        base_strength,
        "效果到期后力量应还原"
    );
    assert_eq!(
        final_int::<Armor>(&world, unit),
        base_armor,
        "效果到期后护甲应还原"
    );
}

fn data_dir() -> String {
    // `crates/content-bootstrap` → 上一级 `crates` → 上一级仓库根。
    let content_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    content_dir
        .ancestors()
        .nth(2)
        .expect("workspace root")
        .join("data")
        .to_string_lossy()
        .into_owned()
}

/// 数据文件能被真实 loader 加载：战吼天赋 + 战吼效果。
#[test]
fn warcry_data_loads() {
    use bevy::asset::{AssetServer, Assets};
    use bevy::scene::ScenePatch;
    use content_data::loaders::effect_loader::EffectAsset;

    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: data_dir(),
            ..default()
        },
        ScenePlugin,
        content_bootstrap::ContentPlugin,
    ));
    app.finish();
    app.cleanup();

    let server = app.world().resource::<AssetServer>().clone();
    let effect: Handle<EffectAsset> = server.load("effects/rally.effect.scn.json");
    let talent: Handle<ScenePatch> = server.load("talents/warcry.talent.scn.json");

    let started = Instant::now();
    while !(server.is_loaded_with_dependencies(&effect)
        && server.is_loaded_with_dependencies(&talent))
    {
        app.update();
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "战吼资产加载超时 effect_loaded={} talent_loaded={}",
            server.is_loaded_with_dependencies(&effect),
            server.is_loaded_with_dependencies(&talent),
        );
        std::thread::sleep(Duration::from_millis(2));
    }

    let effects = app.world().resource::<Assets<EffectAsset>>();
    let rally = effects.get(&effect).expect("rally effect 应已加载");
    assert_eq!(rally.modifiers.len(), 2, "战吼效果应有两条属性修正");
    assert_eq!(rally.modifiers[0].stat, "strength");

    // 破甲用 `tick.kind = stat_modifier` 表达（单一修正型效果）。
    let sunder: Handle<EffectAsset> = server.load("effects/sunder.effect.scn.json");
    let started = Instant::now();
    while !server.is_loaded_with_dependencies(&sunder) {
        app.update();
        assert!(started.elapsed() < Duration::from_secs(10), "破甲加载超时");
        std::thread::sleep(Duration::from_millis(2));
    }
    let sunder = app
        .world()
        .resource::<Assets<EffectAsset>>()
        .get(&sunder)
        .expect("sunder effect 应已加载");
    match &sunder.tick {
        EffectTick::StatModifier { stat, op, value } => {
            assert_eq!(stat, "armor");
            assert_eq!(*op, ModifierOp::Mul);
            assert!((*value - 0.75).abs() < 1e-6);
        }
        other => panic!("破甲应是 StatModifier tick，实际 {other:?}"),
    }
}

/// 自施法链路：`CastRequest` → talent `self` 目标 → 施加 rally → 属性修正生效。
#[test]
fn self_cast_warcry_buffs_caster_end_to_end() {
    use spatial::{Footprint, TilePos};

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
    step(&mut world, &mut schedule);
    let base_strength = final_int::<Strength>(&world, unit);

    let rally = world
        .resource_mut::<Assets<EffectAsset>>()
        .add(rally_effect(5.0));
    let talent = spawn_talent_instance(
        &mut world,
        unit,
        "warcry",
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
                mode: Targeting::SelfCast,
                shape: TargetShape::Point,
                range: 0,
                metric: DistanceMetric::Chebyshev,
            }),
            TalentApplies(vec![EffectApply {
                effect: rally,
                stacks: 1,
            }]),
        ),
    );
    world.write_message(CastRequest {
        actor: unit,
        talent,
        target: Some(unit),
        target_pos: None,
    });

    // 起手（0 前摇）→ 激活 → 施加效果；下一帧修正进入重算链。
    step_n(&mut world, &mut schedule, 2);
    assert!(
        !world
            .get::<Effects>(unit)
            .expect("Effects")
            .collection()
            .is_empty(),
        "自施法应给施法者挂上 rally 效果实体"
    );
    assert_eq!(
        final_int::<Strength>(&world, unit),
        base_strength + 2,
        "战吼应立刻 +2 力量"
    );
}

/// `tick.kind = stat_modifier`：单一修正型效果，存续期内提供 `Adjust<T>`。
#[test]
fn stat_modifier_tick_changes_finals_until_expiry() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let unit = attributes::spawn_block(
        &mut world,
        AttributesProps::default(),
        CombatStats::default(),
    );
    world.entity_mut(unit).insert(Effects::default());
    step(&mut world, &mut schedule);
    let base_armor = final_int::<Armor>(&world, unit);

    // 破甲：×0.75 护甲，叠加两层 = ×0.5625（按层复合，不是线性 ×1.5）。
    let sunder = world
        .resource_mut::<Assets<EffectAsset>>()
        .add(EffectAsset {
            id: "sunder".into(),
            name: "破甲".into(),
            tick: EffectTick::StatModifier {
                stat: "armor".into(),
                op: ModifierOp::Mul,
                value: 0.75,
            },
            stacking: Stacking::Stack,
            max_stacks: 3,
            duration: 4.0,
            modifiers: vec![],
            consumed_by: None,
            resistible: true,
        });
    world.write_message(ApplyEffect {
        target: unit,
        effect: sunder,
        stacks: 2,
        power: Milli::from_int(10_000),
        kind: PowerKind::Physical,
    });
    step_n(&mut world, &mut schedule, 2);

    let expected = (base_armor as f32 * 0.75 * 0.75) as i32;
    let actual = final_int::<Armor>(&world, unit);
    assert!(
        (actual - expected).abs() <= 1,
        "两层破甲应 ×0.5625（期望约 {expected}，实际 {actual}）"
    );
    assert!(actual < base_armor, "破甲应降低护甲");

    // 到期还原（强度 10000 vs 豁免 0 会把时长拉长，多走一些步数）。
    step_n(&mut world, &mut schedule, 900);
    step(&mut world, &mut schedule);
    assert_eq!(
        final_int::<Armor>(&world, unit),
        base_armor,
        "到期后护甲应还原"
    );
}

// ---------------------------------------------------------------------------
// S3：Trigger 层端到端（真实 Effect 资产通路 + 派生值重算）
// ---------------------------------------------------------------------------

/// 只加命中（accuracy +2）、没有周期行为的效果。
fn focus_effect() -> EffectAsset {
    EffectAsset {
        id: "focus".into(),
        name: "专注".into(),
        tick: EffectTick::None,
        stacking: Stacking::Refresh,
        max_stacks: 1,
        duration: 10.0,
        modifiers: vec![EffectModifier {
            stat: "accuracy".into(),
            op: ModifierOp::Add,
            value: 2.0,
        }],
        consumed_by: None,
        resistible: true,
    }
}

#[test]
fn on_miss_trigger_applies_focus_and_on_hit_removes_it() {
    use combat_rules::vitals::fixed_health;

    let mut world = build_world();
    let mut schedule = build_schedule();
    let unit = attributes::spawn_block(
        &mut world,
        AttributesProps::default(),
        CombatStats::default(),
    );
    let focus = world
        .resource_mut::<Assets<EffectAsset>>()
        .add(focus_effect());
    world.entity_mut(unit).insert((
        Effects::default(),
        Triggers::new(vec![
            TriggerSpec::self_on_miss(focus.clone(), false),
            TriggerSpec::self_remove_on_hit(focus),
        ]),
        TriggerState::default(),
    ));
    let enemy = world.spawn(fixed_health(100)).id();
    step(&mut world, &mut schedule);

    let base_accuracy = final_int::<Accuracy>(&world, unit);

    // 闪避：OnMiss → 给自身上 focus（Trigger 写 Effect → 下一帧 settle/apply）。
    world.write_message(DamageApplied {
        source: Some(unit),
        damage_type: None,
        target: enemy,
        amount: Milli::ZERO,
        hit: false,
        crit: false,
        direct: true,
    });
    step_n(&mut world, &mut schedule, 3);
    assert_eq!(
        final_int::<Accuracy>(&world, unit),
        base_accuracy + 2,
        "未命中应通过 focus 提升 2 点命中"
    );

    // 命中：OnHit → 移除 focus，派生值还原。
    world.write_message(DamageApplied {
        source: Some(unit),
        damage_type: None,
        target: enemy,
        amount: Milli::from_int(1),
        hit: true,
        crit: false,
        direct: true,
    });
    step_n(&mut world, &mut schedule, 3);
    assert_eq!(
        final_int::<Accuracy>(&world, unit),
        base_accuracy,
        "命中应移除 focus（重置未命中惩罚）"
    );
}
