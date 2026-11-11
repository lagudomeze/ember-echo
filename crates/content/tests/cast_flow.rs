//! 施法管线集成测试：cast 状态机 / 等级 / 冷却 / 反应窗口 / 打断。
//!
//! 用裸 `World + Schedule`（与 `game` 的测试惯例一致），直接 spawn 天赋**定义实体**
//! （组件直接 insert，不走资产系统）；定义实体是共享的，技能书只持句柄。

use std::time::Duration;

use bevy::asset::Handle;
use bevy::prelude::*;
use bevy::scene::ScenePatch;
use content::attributes::Level;
use content::combat::cast::{CastPhase, CastRequest, CastState};
use content::combat::interrupt::{InterruptClass, InterruptEvent};
use content::combat::react::{ReactChoice, ReactKind, ReactWindow};
use content::combat::talent_book::{TalentBook, TalentLevelUp};
use content::combat::talent_defs::{TalentDefs, spawn_talent_entity};
use content::combat::{build_schedule, build_world, step, step_n};
use content::components::Faction;
use content::loaders::talent_loader::{
    CooldownFrom, ReactSpec, ResourceCost, ScalingCurve, TalentCooldown, TalentCost, TalentDamage,
    TalentKind, TalentKindComp, TalentLevels, TalentLevelsComp, TalentReact, TalentTargeting,
    TalentTiming, TargetingSpec,
};
use content::vitals::{Health, fixed_health};
use prototype::resource::Current;
use prototype::spatial::Footprint;

// ---------------------------------------------------------------------------
// 测试脚手架
// ---------------------------------------------------------------------------

/// 生成基础天赋定义实体（1 级伤害 20、0.2s 前摇、5s 冷却），返回共享句柄。
///
/// `configure` 用于覆盖个别组件（例如反应技的 `TalentReact`）；直接 insert 到定义实体，
/// 与生产路径写组件的方式一致。
fn add_talent(
    world: &mut World,
    id: &str,
    configure: impl FnOnce(&mut World, Entity),
) -> Handle<ScenePatch> {
    let (handle, definition) = spawn_talent_entity(
        world,
        id,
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
                recovery: 0.1,
            },
            TalentCooldown {
                seconds: 5.0,
                from: CooldownFrom::WindupStart,
                interrupt: 2.0,
                interrupt_class: InterruptClass::Magical,
            },
            TalentCost(ResourceCost::default()),
            TalentTargeting(TargetingSpec::default()),
            TalentLevelsComp(TalentLevels {
                max_level: 5,
                damage_curve: vec![1.0, 1.2, 1.4, 1.6, 1.8],
                cooldown_curve: vec![1.0; 5],
            }),
        ),
    );
    configure(world, definition);
    handle
}

/// 句柄 → 定义实体（注册表在 `spawn_talent_entity` 时同步登记）。
fn definition_of(world: &World, handle: &Handle<ScenePatch>) -> Entity {
    world
        .resource::<TalentDefs>()
        .entity(handle)
        .expect("定义实体应已登记")
}

fn spawn_caster(world: &mut World, talents: Vec<Handle<ScenePatch>>, faction: Faction) -> Entity {
    world
        .spawn((
            Level::default(),
            fixed_health(100),
            content::vitals::fixed_mana(100),
            content::vitals::fixed_stamina(100),
            TalentBook::from_handles(talents),
            faction,
            Footprint::single(prototype::spatial::TilePos::new(0, 0)),
        ))
        .id()
}

fn spawn_target(world: &mut World) -> Entity {
    world
        .spawn((
            fixed_health(100),
            Faction::Hostile,
            Footprint::single(prototype::spatial::TilePos::new(1, 0)),
        ))
        .id()
}

fn cast_state(world: &World, actor: Entity) -> Option<&CastState> {
    world.get::<CastState>(actor)
}

fn health(world: &World, entity: Entity) -> i32 {
    world
        .get::<Current<Health>>(entity)
        .expect("Health")
        .current()
        .to_int()
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[test]
fn cast_windup_active_recovery_applies_damage_once() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let talent = add_talent(&mut world, "blast", |_, _| {});
    let caster = spawn_caster(&mut world, vec![talent.clone()], Faction::Player);
    let target = spawn_target(&mut world);

    world.write_message(CastRequest {
        actor: caster,
        talent: talent.clone(),
        target: Some(target),
        target_pos: None,
    });

    step(&mut world, &mut schedule);
    let state = cast_state(&world, caster).expect("CastState 应已写入");
    assert_eq!(state.phase, CastPhase::Windup);
    assert!(state.interruptible, "前摇期间可打断");
    assert_eq!(health(&world, target), 100, "前摇内不结算");

    // 0.2s 前摇 ≈ 12 步；再走一步保证过线。
    step_n(&mut world, &mut schedule, 12);
    let state = cast_state(&world, caster).expect("CastState");
    assert!(
        state.phase == CastPhase::Recovery || state.phase == CastPhase::Idle,
        "active=0 应在同一 tick 穿到 Recovery/Idle，实际 {:?}",
        state.phase
    );
    assert_eq!(health(&world, target), 80, "效果生效帧只结算一次 20 点伤害");

    // 走完后摇。
    step_n(&mut world, &mut schedule, 10);
    assert_eq!(cast_state(&world, caster).unwrap().phase, CastPhase::Idle);
    assert_eq!(health(&world, target), 80, "不重复结算");

    // 冷却已开始。
    let book = world.get::<TalentBook>(caster).unwrap();
    let entry = book.entry(&talent).unwrap();
    assert!(entry.cooldown_remaining > 4.0, "冷却应为 5s 左右");
}

#[test]
fn cooldown_blocks_recast_until_expired() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let talent = add_talent(&mut world, "blast", |_, _| {});
    let caster = spawn_caster(&mut world, vec![talent.clone()], Faction::Player);
    let target = spawn_target(&mut world);

    let request = CastRequest {
        actor: caster,
        talent: talent.clone(),
        target: Some(target),
        target_pos: None,
    };
    world.write_message(request.clone());
    step_n(&mut world, &mut schedule, 40);
    assert_eq!(cast_state(&world, caster).unwrap().phase, CastPhase::Idle);

    // 冷却中再次请求：不开始新施法。
    world.write_message(request.clone());
    step(&mut world, &mut schedule);
    assert_eq!(
        cast_state(&world, caster).unwrap().phase,
        CastPhase::Idle,
        "冷却中不能重新施法"
    );

    // 5s 冷却 ≈ 300 步。
    step_n(&mut world, &mut schedule, 280);
    world.write_message(request);
    step(&mut world, &mut schedule);
    assert_eq!(
        cast_state(&world, caster).unwrap().phase,
        CastPhase::Windup,
        "冷却结束后可再次施法"
    );
}

#[test]
fn cast_request_is_rejected_while_busy() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let talent = add_talent(&mut world, "blast", |_, _| {});
    let caster = spawn_caster(&mut world, vec![talent.clone()], Faction::Player);
    let target = spawn_target(&mut world);

    world.write_message(CastRequest {
        actor: caster,
        talent: talent.clone(),
        target: Some(target),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    let started_before = cast_state(&world, caster).unwrap().started_at;

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    let state = cast_state(&world, caster).unwrap();
    assert_eq!(state.phase, CastPhase::Windup);
    assert_eq!(
        state.started_at, started_before,
        "施法中重复请求不应把状态机重置"
    );
}

#[test]
fn high_level_react_opens_window_and_interrupts() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let fireball = add_talent(&mut world, "fireball", |world, entity| {
        world.entity_mut(entity).insert(TalentTiming {
            windup: 1.0,
            active: 0.2,
            recovery: 0.0,
        });
    });

    let block = add_talent(&mut world, "block", |world, entity| {
        // 打断类别来自反应技自身：必须与被反应法术（fireball 的 magical）匹配。
        world.entity_mut(entity).insert((
            TalentKindComp(TalentKind::Reaction),
            TalentReact(ReactSpec {
                kind: ReactKind::Interrupt,
                unlock_level: 2,
                window: 0.5,
                cost: ResourceCost::default(),
                cooldown: 3.0,
            }),
        ));
    });

    let caster = spawn_caster(&mut world, vec![fireball.clone()], Faction::Hostile);
    let reactor = spawn_caster(&mut world, vec![block.clone()], Faction::Player);

    // 反应技升到 2 级 → 解锁。
    world.write_message(TalentLevelUp {
        actor: reactor,
        talent: block.clone(),
        levels: 1,
    });
    step(&mut world, &mut schedule);
    assert!(
        world
            .get::<TalentBook>(reactor)
            .unwrap()
            .entry(&block)
            .unwrap()
            .react_ready,
        "2 级应解锁反应能力"
    );

    // 敌人开始吟唱 → react_system 开窗口。
    world.write_message(CastRequest {
        actor: caster,
        talent: fireball.clone(),
        target: Some(reactor),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    assert!(
        world.get::<ReactWindow>(reactor).is_some(),
        "附近敌人施法应打开反应窗口"
    );

    // 玩家触发打断反应。
    world.write_message(ReactChoice {
        actor: reactor,
        kind: ReactKind::Interrupt,
    });
    step(&mut world, &mut schedule);

    let state = cast_state(&world, caster).expect("CastState");
    assert_eq!(state.phase, CastPhase::Idle, "施法应被取消");
    assert!(state.talent.is_none());
    let book = world.get::<TalentBook>(caster).unwrap();
    assert!(
        book.entry(&fireball).unwrap().cooldown_remaining > 0.0,
        "打断应进入惩罚冷却"
    );
    assert!(
        world.get::<ReactWindow>(reactor).is_none(),
        "窗口触发后应移除"
    );
    assert!(
        world
            .get::<TalentBook>(reactor)
            .unwrap()
            .entry(&block)
            .unwrap()
            .cooldown_remaining
            > 0.0,
        "反应技自身进入冷却"
    );
}

#[test]
fn react_does_not_unlock_below_level() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let fireball = add_talent(&mut world, "fireball", |world, entity| {
        world.entity_mut(entity).insert(TalentTiming {
            windup: 1.0,
            ..Default::default()
        });
    });

    let block = add_talent(&mut world, "block", |world, entity| {
        world.entity_mut(entity).insert((
            TalentKindComp(TalentKind::Reaction),
            TalentReact(ReactSpec {
                kind: ReactKind::Interrupt,
                unlock_level: 2,
                window: 0.5,
                cost: ResourceCost::default(),
                cooldown: 3.0,
            }),
        ));
    });
    let caster = spawn_caster(&mut world, vec![fireball.clone()], Faction::Hostile);
    let reactor = spawn_caster(&mut world, vec![block], Faction::Player);

    world.write_message(CastRequest {
        actor: caster,
        talent: fireball,
        target: Some(reactor),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    assert!(
        world.get::<ReactWindow>(reactor).is_none(),
        "1 级反应技未解锁，不应开窗口"
    );
}

#[test]
fn interrupt_class_must_match() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let fireball = add_talent(&mut world, "fireball", |world, entity| {
        world.entity_mut(entity).insert(TalentTiming {
            windup: 1.0,
            ..Default::default()
        });
    });
    let caster = spawn_caster(&mut world, vec![fireball.clone()], Faction::Hostile);

    world.write_message(CastRequest {
        actor: caster,
        talent: fireball,
        target: None,
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    assert_eq!(cast_state(&world, caster).unwrap().phase, CastPhase::Windup);

    // 物理打断打不断法术。
    world.write_message(InterruptEvent {
        target: caster,
        class: InterruptClass::Physical,
        power: 3,
        ignore_class: false,
    });
    step(&mut world, &mut schedule);
    assert_eq!(
        cast_state(&world, caster).unwrap().phase,
        CastPhase::Windup,
        "类别不匹配不应打断"
    );

    // 法术打断可以。
    world.write_message(InterruptEvent {
        target: caster,
        class: InterruptClass::Magical,
        power: 3,
        ignore_class: false,
    });
    step(&mut world, &mut schedule);
    assert_eq!(cast_state(&world, caster).unwrap().phase, CastPhase::Idle);
}

#[test]
fn level_up_only_changes_book_not_asset() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let talent = add_talent(&mut world, "blast", |_, _| {});
    let caster = spawn_caster(&mut world, vec![talent.clone()], Faction::Player);

    world.write_message(TalentLevelUp {
        actor: caster,
        talent: talent.clone(),
        levels: 3,
    });
    step(&mut world, &mut schedule);

    let level = world
        .get::<TalentBook>(caster)
        .unwrap()
        .entry(&talent)
        .unwrap()
        .level;
    assert_eq!(level, 4, "1 + 3 = 4，且不超过 max_level=5");

    // 定义实体只提供曲线；等级是技能书里的运行时状态。
    let levels = world
        .get::<TalentLevelsComp>(definition_of(&world, &talent))
        .expect("TalentLevelsComp");
    assert_eq!(levels.0.max_level, 5);
}

#[test]
fn duration_fields_match_contract() {
    // 定义实体的 windup/active/recovery 之和就是动作总时长；CastState 快照一致。
    let mut world = build_world();
    let talent = add_talent(&mut world, "blast", |_, _| {});
    let timing = world
        .get::<TalentTiming>(definition_of(&world, &talent))
        .expect("TalentTiming");
    assert!((timing.windup + timing.active + timing.recovery - 0.3).abs() < 1e-6);
    assert!((timing.windup + timing.active - 0.2).abs() < 1e-6);

    // Tick 量化参考：0.2s @60Hz = 12 tick。
    let ticks = (0.2_f64 * 60.0).ceil() as u32;
    assert_eq!(ticks, 12);
    let _ = Duration::ZERO;
}

fn spawn_at(world: &mut World, x: i32, faction: Faction) -> Entity {
    world
        .spawn((
            fixed_health(100),
            faction,
            Footprint::single(prototype::spatial::TilePos::new(x, 0)),
        ))
        .id()
}

#[test]
fn react_window_expires_and_same_unit_can_open_another() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let fireball = add_talent(&mut world, "fireball", |world, entity| {
        world.entity_mut(entity).insert(TalentTiming {
            windup: 2.0,
            ..Default::default()
        });
    });

    let block = add_talent(&mut world, "block", |world, entity| {
        world.entity_mut(entity).insert((
            TalentKindComp(TalentKind::Reaction),
            TalentReact(ReactSpec {
                kind: ReactKind::Interrupt,
                unlock_level: 1,
                window: 0.5,
                cost: ResourceCost::default(),
                cooldown: 3.0,
            }),
        ));
    });

    let first_caster = spawn_caster(&mut world, vec![fireball.clone()], Faction::Hostile);
    let reactor = spawn_caster(&mut world, vec![block], Faction::Player);

    world.write_message(CastRequest {
        actor: first_caster,
        talent: fireball.clone(),
        target: Some(reactor),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    assert!(world.get::<ReactWindow>(reactor).is_some(), "首帧应开窗口");

    // 窗口 0.5s；施法前摇 2s，过期后施法仍在进行。
    step_n(&mut world, &mut schedule, 40);
    assert!(
        world.get::<ReactWindow>(reactor).is_none(),
        "过期窗口应被移除"
    );

    let second_caster = spawn_caster(&mut world, vec![fireball.clone()], Faction::Hostile);
    world.write_message(CastRequest {
        actor: second_caster,
        talent: fireball,
        target: Some(reactor),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    assert!(
        world.get::<ReactWindow>(reactor).is_some(),
        "窗口过期后同一单位应能再次获得新窗口"
    );
}

#[test]
fn cast_request_out_of_range_is_rejected() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let talent = add_talent(&mut world, "blast", |_, _| {});
    let caster = spawn_caster(&mut world, vec![talent.clone()], Faction::Player);
    let target = spawn_at(&mut world, 5, Faction::Hostile);

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    });
    step(&mut world, &mut schedule);

    assert!(
        cast_state(&world, caster).is_none(),
        "超距请求不应产生 CastState"
    );
    assert_eq!(health(&world, target), 100);
}

#[test]
fn cast_request_at_exact_range_is_accepted() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let talent = add_talent(&mut world, "blast", |_, _| {});
    let caster = spawn_caster(&mut world, vec![talent.clone()], Faction::Player);
    let target = spawn_at(&mut world, 1, Faction::Hostile);

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    });
    step(&mut world, &mut schedule);

    assert_eq!(
        cast_state(&world, caster).map(|state| state.phase),
        Some(CastPhase::Windup),
        "临界距离（range = 1）应允许施法"
    );
}

#[test]
fn reaction_interrupt_class_comes_from_reaction_talent() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let fireball = add_talent(&mut world, "fireball", |world, entity| {
        world.entity_mut(entity).insert(TalentTiming {
            windup: 1.0,
            ..Default::default()
        });
    });

    let block = add_talent(&mut world, "block", |world, entity| {
        // 物理反应技打不断法术：类别来自反应技自身，而非目标施法。
        world.entity_mut(entity).insert((
            TalentKindComp(TalentKind::Reaction),
            TalentReact(ReactSpec {
                kind: ReactKind::Interrupt,
                unlock_level: 1,
                window: 0.5,
                cost: ResourceCost::default(),
                cooldown: 3.0,
            }),
            TalentCooldown {
                seconds: 5.0,
                from: CooldownFrom::WindupStart,
                interrupt: 2.0,
                interrupt_class: InterruptClass::Physical,
            },
        ));
    });

    let caster = spawn_caster(&mut world, vec![fireball.clone()], Faction::Hostile);
    let reactor = spawn_caster(&mut world, vec![block], Faction::Player);

    world.write_message(CastRequest {
        actor: caster,
        talent: fireball,
        target: Some(reactor),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    assert!(world.get::<ReactWindow>(reactor).is_some());

    world.write_message(ReactChoice {
        actor: reactor,
        kind: ReactKind::Interrupt,
    });
    step(&mut world, &mut schedule);

    assert_eq!(
        cast_state(&world, caster).map(|state| state.phase),
        Some(CastPhase::Windup),
        "物理打断不应打断法术前摇"
    );
    assert!(
        world.get::<ReactWindow>(reactor).is_none(),
        "反应选择已消费，窗口应移除"
    );
}

// ---------------------------------------------------------------------------
// 伤害打断阈值（单次实际伤害 ≥ 10% 最大生命）
// ---------------------------------------------------------------------------

/// 长前摇技能，方便在窗口内打击。
fn long_channel_talent(world: &mut World) -> Handle<ScenePatch> {
    add_talent(world, "long_channel", |world, entity| {
        world.entity_mut(entity).insert((
            TalentTiming {
                windup: 2.0,
                ..Default::default()
            },
            TalentCooldown {
                seconds: 5.0,
                from: CooldownFrom::WindupStart,
                interrupt: 2.0,
                interrupt_class: InterruptClass::Physical,
            },
        ));
    })
}

fn interrupt_with_damage(world: &mut World, schedule: &mut Schedule, target: Entity, amount: i32) {
    world.write_message(content::combat::systems::DamageEvent {
        source: None,
        target,
        amount,
        damage_type: None,
        is_attack: false,
        ignores_cover: true,
    });
    step(world, schedule);
}

#[test]
fn damage_above_ten_percent_interrupts_a_channel() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let talent = long_channel_talent(&mut world);
    let caster = spawn_caster(&mut world, vec![talent.clone()], Faction::Player);
    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: None,
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    assert_eq!(cast_state(&world, caster).unwrap().phase, CastPhase::Windup);

    // 目标 100 血，阈值 10 点；打 15 点。
    interrupt_with_damage(&mut world, &mut schedule, caster, 15);
    assert_eq!(
        cast_state(&world, caster).unwrap().phase,
        CastPhase::Idle,
        "超过 10% 的伤害应打断施法"
    );
}

#[test]
fn damage_below_ten_percent_does_not_interrupt() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let talent = long_channel_talent(&mut world);
    let caster = spawn_caster(&mut world, vec![talent.clone()], Faction::Player);
    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: None,
        target_pos: None,
    });
    step(&mut world, &mut schedule);

    // 9 点 < 阈值 10 点。
    interrupt_with_damage(&mut world, &mut schedule, caster, 9);
    assert_eq!(
        cast_state(&world, caster).unwrap().phase,
        CastPhase::Windup,
        "不足 10% 的伤害不该打断"
    );
}
