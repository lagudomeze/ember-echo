//! 端到端场景：用完整调度串起“动作 → 投射物 → 状态 → 死亡 → 暂停”。

use core::time::Duration;

use bevy_ecs::prelude::*;
use combat_flows::actor::{attach_equipment, flat};
use combat_flows::prelude::*;
use prototype::action::DecisionSlot;
use prototype::prelude::{Fixed, Time, Virtual};
use prototype::resource::Pool;
use prototype::spatial::TilePos;
use prototype::value::Value;
use rand::SeedableRng;
use rand::rngs::StdRng;

fn advance(world: &mut World, schedule: &mut Schedule, player: Entity, target: Duration) {
    while world.resource::<Time<Fixed>>().elapsed() < target {
        if world.resource::<Time<Virtual>>().is_paused() {
            if world.get::<ActionInProgress>(player).is_some() {
                break;
            }
            // 暂停时用一个 Wait 占住决策槽，让时间继续为投射物/DoT 推进。
            if start_talent(world, player, None, TalentId::Wait, false).is_err() {
                break;
            }
        }
        tick(world, schedule);
    }
}

fn spawn_player(world: &mut World) -> Entity {
    spawn_actor(
        world,
        ActorConfig {
            faction: Faction::Player,
            position: TilePos::new(0, 0),
            ..Default::default()
        },
    )
}

fn spawn_monster(world: &mut World, position: TilePos) -> Entity {
    spawn_actor(
        world,
        ActorConfig {
            faction: Faction::Hostile,
            position,
            ..Default::default()
        },
    )
}

#[test]
fn fireball_channel_projectile_burn_flow() {
    let mut world = build_world(7);
    let mut schedule = build_schedule();

    let player = spawn_player(&mut world);
    let target = spawn_monster(&mut world, TilePos::new(5, 0));

    start_talent(&mut world, player, Some(target), TalentId::Fireball, false).unwrap();
    assert!(
        !world.resource::<Time<Virtual>>().is_paused(),
        "开始动作应恢复时间"
    );

    advance(&mut world, &mut schedule, player, Duration::from_secs(4));

    let hp = world.get::<Health>(target).unwrap().current();
    assert!(hp < Value::from_int(60), "火球应造成伤害，实际 {hp}");
    assert!(
        has_effect(&world, target, EffectKind::Burning),
        "命中后应挂上燃烧"
    );
    assert!(
        !world
            .get::<Cooldowns>(player)
            .unwrap()
            .is_ready(TalentId::Fireball, Duration::from_secs(4)),
        "火球仍在冷却中"
    );
}

#[test]
fn lethal_damage_marks_dead() {
    let mut world = build_world(7);
    let mut schedule = build_schedule();
    let target = spawn_monster(&mut world, TilePos::new(3, 0));

    let outcome = AttackOutcome {
        hit: true,
        dealt: Value::from_int(60),
        ..Default::default()
    };
    apply_outcome(&mut world, target, &outcome).unwrap();

    tick(&mut world, &mut schedule);
    assert!(world.get::<Dead>(target).is_some(), "生命归零应打死亡标记");
}

#[test]
fn player_idle_pauses_and_action_resumes() {
    let mut world = build_world(7);
    let mut schedule = build_schedule();
    let player = spawn_player(&mut world);

    tick(&mut world, &mut schedule);
    assert!(
        world.resource::<Time<Virtual>>().is_paused(),
        "空格位应暂停"
    );
    assert!(world.get::<DecisionSlot>(player).unwrap().is_empty());

    start_talent(&mut world, player, None, TalentId::Wait, false).unwrap();
    assert!(
        !world.resource::<Time<Virtual>>().is_paused(),
        "填上动作应恢复"
    );

    tick(&mut world, &mut schedule);
    assert!(world.get::<ActionInProgress>(player).is_some());
    assert!(world.resource::<Time<Fixed>>().elapsed() > Duration::ZERO);
}

#[test]
fn equipment_changes_accuracy_through_schedule() {
    let mut world = build_world(7);
    let mut schedule = build_schedule();
    let player = spawn_player(&mut world);

    // 先跑一步让 Recomputed 写入缓存。
    start_talent(&mut world, player, None, TalentId::Wait, false).unwrap();
    tick(&mut world, &mut schedule);
    let before = world.get::<CombatStats>(player).unwrap().accuracy;
    assert_eq!(before, Value::from_int(21), "15 + 0.6×10");

    let now = world.resource::<Time<Fixed>>().elapsed();
    interrupt_action(&mut world, player, now);

    attach_equipment(&mut world, player, flat::<Accuracy>(Value::from_int(10)));
    world.flush();

    start_talent(&mut world, player, None, TalentId::Wait, false).unwrap();
    tick(&mut world, &mut schedule);

    let after = world.get::<CombatStats>(player).unwrap().accuracy;
    assert_eq!(after, Value::from_int(31), "15 + 0.6×10 + 10");
}

#[test]
fn damage_interrupts_a_channel() {
    let mut world = build_world(7);
    let mut schedule = build_schedule();

    let player = spawn_player(&mut world);
    let attacker = spawn_monster(&mut world, TilePos::new(1, 0));

    start_talent(
        &mut world,
        player,
        Some(attacker),
        TalentId::Fireball,
        false,
    )
    .unwrap();
    advance(
        &mut world,
        &mut schedule,
        player,
        Duration::from_millis(500),
    );
    assert!(world.get::<ActionInProgress>(player).is_some());

    let source_stats = world.get::<CombatStats>(attacker).copied().unwrap();
    let target_stats = world.get::<CombatStats>(player).copied().unwrap();
    let mut rng = StdRng::seed_from_u64(1);
    let outcome = resolve_attack(
        &source_stats,
        &target_stats,
        &Attack::new(Value::from_int(10), DamageType::Physical).auto_hit(),
        &Resistances::default(),
        &Penetrations::default(),
        &DamageReduction::default(),
        &Affinity::default(),
        &mut rng,
    );
    let applied = apply_outcome(&mut world, player, &outcome).unwrap();
    assert!(
        applied.dealt.raw() >= applied.max_hp.raw() / 10,
        "这一下应达到 10% 打断阈值"
    );

    let now = world.resource::<Time<Fixed>>().elapsed();
    interrupt_action(&mut world, player, now);

    assert!(world.get::<ActionInProgress>(player).is_none());
    assert_eq!(
        world.query::<&Projectile>().iter(&world).count(),
        0,
        "被中断的吟唱不应生成投射物"
    );
    assert_eq!(
        world
            .get::<Cooldowns>(player)
            .unwrap()
            .get(TalentId::Fireball),
        now + Duration::from_millis(2_500),
        "打断进入半冷却"
    );
}
