//! 天赋实例的针对性测试：增量同步、等级/冷却写实例、施法消息携带实例 `Entity`。
//!
//! 这些点都是"每角色一份实例"迁移的核心不变式：
//! - 学会新技能时**保留**旧实例（等级/冷却不能因重载丢失）；
//! - 运行时状态写在实例上，不写共享资产；
//! - 消息交接只用实例实体，不回到句柄/定义实体。

use bevy::prelude::*;
use combat_rules::combat::cast::{
    CastActivated, CastFinished, CastInterrupted, CastRequest, CastStarted,
};
use combat_rules::combat::interrupt::InterruptEvent;
use combat_rules::combat::talent_instance::{
    CooldownRemaining, TalentLevel, TalentLevelUp, TalentList, TalentLoadout, TalentSource,
    spawn_talent_instance, synthetic_talent_handle,
};
use combat_rules::combat::{ContentSet, InterruptClass, build_schedule, build_world, step, step_n};
use combat_rules::components::Faction;
use combat_rules::vitals::{fixed_health, fixed_mana, fixed_stamina};
use spatial::{Footprint, TilePos};
use talent::{
    CooldownFrom, ResourceCost, ScalingCurve, TalentCooldown, TalentCost, TalentDamage, TalentKind,
    TalentKindComp, TalentLevels, TalentLevelsComp, TalentTargeting, TalentTiming, TargetingSpec,
};

// ---------------------------------------------------------------------------
// 脚手架
// ---------------------------------------------------------------------------

fn spawn_caster(world: &mut World) -> Entity {
    world
        .spawn((
            combat_rules::attributes::Level::default(),
            fixed_health(100),
            fixed_mana(100),
            fixed_stamina(100),
            Faction::Player,
            Footprint::single(TilePos::new(0, 0)),
        ))
        .id()
}

/// 在角色身上生成一条天赋实例；`windup`/`recovery`/`cooldown` 供时序测试调参。
fn add_talent(
    world: &mut World,
    actor: Entity,
    id: &str,
    windup: f32,
    recovery: f32,
    cooldown: f32,
) -> Entity {
    spawn_talent_instance(
        world,
        actor,
        id,
        (
            TalentKindComp(TalentKind::Channel),
            TalentDamage {
                damage_type: None,
                base: 20,
                scaling: ScalingCurve::None,
            },
            TalentTiming {
                windup,
                active: 0.0,
                recovery,
            },
            TalentCooldown {
                seconds: cooldown,
                from: CooldownFrom::WindupStart,
                interrupt: 0.0,
                interrupt_class: InterruptClass::Magical,
            },
            TalentCost(ResourceCost::default()),
            TalentTargeting(TargetingSpec::default()),
            TalentLevelsComp(TalentLevels {
                max_level: 5,
                damage_curve: vec![1.0; 5],
                cooldown_curve: vec![1.0; 5],
            }),
        ),
    )
}

fn talent_list(world: &World, actor: Entity) -> Vec<Entity> {
    world
        .get::<TalentList>(actor)
        .map(|list| list.collection().to_vec())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// ① 增量同步：学新技能保留旧实例的等级/冷却
// ---------------------------------------------------------------------------

#[test]
fn learning_a_new_skill_keeps_existing_instance_state() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let alpha = synthetic_talent_handle("alpha");
    let beta = synthetic_talent_handle("beta");
    let actor = world.spawn(TalentLoadout::new([alpha.clone()])).id();

    // 首次同步：spawn 出 alpha 实例。
    step(&mut world, &mut schedule);
    let first_pass = talent_list(&world, actor);
    assert_eq!(first_pass.len(), 1, "loadout 里一条技能应生成一个实例");
    let alpha_instance = first_pass[0];
    assert_eq!(
        world.get::<TalentSource>(alpha_instance).unwrap().0.id(),
        alpha.id()
    );

    // 玩家把这条技能练到 4 级，并处于冷却中。
    world.get_mut::<TalentLevel>(alpha_instance).unwrap().0 = 4;
    world
        .get_mut::<CooldownRemaining>(alpha_instance)
        .unwrap()
        .0 = 2.5;

    // 学会新技能：触发增量同步。
    world
        .get_mut::<TalentLoadout>(actor)
        .unwrap()
        .learn(beta.clone());
    step(&mut world, &mut schedule);

    let after_learn = talent_list(&world, actor);
    assert_eq!(after_learn.len(), 2, "新技能应新增实例，旧实例保留");
    assert!(
        after_learn.contains(&alpha_instance),
        "同一句柄必须复用原实例实体"
    );
    assert_eq!(
        world.get::<TalentLevel>(alpha_instance).unwrap().0,
        4,
        "增量同步不能重置旧实例等级"
    );
    // 同步那一步冷却会正常倒计时一帧（1/60s），只要没被重置为 0 就说明实例被保留。
    let preserved_cooldown = world.get::<CooldownRemaining>(alpha_instance).unwrap().0;
    assert!(
        (2.4..=2.5).contains(&preserved_cooldown),
        "增量同步不能重置旧实例冷却，实际 {preserved_cooldown}"
    );

    let beta_instance = after_learn
        .iter()
        .copied()
        .find(|&entity| entity != alpha_instance)
        .expect("新技能实例");
    assert_eq!(
        world.get::<TalentSource>(beta_instance).unwrap().0.id(),
        beta.id()
    );
    assert_eq!(world.get::<TalentLevel>(beta_instance).unwrap().0, 1);
    assert_eq!(
        world.get::<CooldownRemaining>(beta_instance).unwrap().0,
        0.0
    );

    // 反过来：移除 alpha 时只 despawn 它的实例。
    *world.get_mut::<TalentLoadout>(actor).unwrap() = TalentLoadout::new([beta]);
    step(&mut world, &mut schedule);
    assert!(
        world.get_entity(alpha_instance).is_err(),
        "不再学会的技能实例应被清理"
    );
    assert_eq!(
        talent_list(&world, actor),
        vec![beta_instance],
        "保留的实例不应被重建"
    );
}

// ---------------------------------------------------------------------------
// ② 升级写实例（并夹到 max_level）
// ---------------------------------------------------------------------------

#[test]
fn level_up_writes_the_instance_and_clamps_to_max_level() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let caster = spawn_caster(&mut world);
    let talent = add_talent(&mut world, caster, "blast", 0.0, 0.0, 0.0);
    // 把 max_level 收到 3，方便验证夹取。
    world
        .entity_mut(talent)
        .insert(TalentLevelsComp(TalentLevels {
            max_level: 3,
            damage_curve: vec![1.0; 3],
            cooldown_curve: vec![1.0; 3],
        }));

    world.write_message(TalentLevelUp {
        actor: caster,
        talent,
        levels: 10,
    });
    step(&mut world, &mut schedule);
    assert_eq!(
        world.get::<TalentLevel>(talent).unwrap().0,
        3,
        "升级应写在实例上并夹到 max_level"
    );

    // 参数组件还没 apply 的实例：保守跳过，不把等级写坏。
    let pending = spawn_talent_instance(&mut world, caster, "pending", ());
    world.write_message(TalentLevelUp {
        actor: caster,
        talent: pending,
        levels: 1,
    });
    step(&mut world, &mut schedule);
    assert_eq!(
        world.get::<TalentLevel>(pending).unwrap().0,
        1,
        "缺 max_level 时应跳过升级"
    );
}

// ---------------------------------------------------------------------------
// ③ 冷却写实例且每角色独立
// ---------------------------------------------------------------------------

#[test]
fn cooldown_is_written_on_the_instance_per_actor() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    // 两个角色各有一条同名技能实例：冷却必须互不影响。
    let first = spawn_caster(&mut world);
    let first_talent = add_talent(&mut world, first, "blast", 0.0, 0.0, 0.5);
    let second = spawn_caster(&mut world);
    let second_talent = add_talent(&mut world, second, "blast", 0.0, 0.0, 0.5);

    world.write_message(CastRequest {
        actor: first,
        talent: first_talent,
        target: None,
        target_pos: None,
    });
    step(&mut world, &mut schedule);

    let cooldown = world.get::<CooldownRemaining>(first_talent).unwrap().0;
    assert!(cooldown > 0.0, "施法后冷却应写在实例上，实际 {cooldown}");
    assert_eq!(
        world.get::<CooldownRemaining>(second_talent).unwrap().0,
        0.0,
        "另一角色的同名技能不受影响"
    );

    // 0.5s ≈ 30 步；多走几步确保归零。
    step_n(&mut world, &mut schedule, 40);
    assert_eq!(
        world.get::<CooldownRemaining>(first_talent).unwrap().0,
        0.0,
        "冷却应在实例上倒计时归零"
    );
}

// ---------------------------------------------------------------------------
// ④ 施法消息只携带实例 Entity
// ---------------------------------------------------------------------------

#[derive(Resource, Default)]
struct CastLog {
    started: Vec<Entity>,
    activated: Vec<Entity>,
    finished: Vec<Entity>,
    interrupted: Vec<Entity>,
}

fn collect_cast_messages(
    mut log: ResMut<CastLog>,
    mut started: MessageReader<CastStarted>,
    mut activated: MessageReader<CastActivated>,
    mut finished: MessageReader<CastFinished>,
    mut interrupted: MessageReader<CastInterrupted>,
) {
    log.started
        .extend(started.read().map(|message| message.talent));
    log.activated
        .extend(activated.read().map(|message| message.talent));
    log.finished
        .extend(finished.read().map(|message| message.talent));
    log.interrupted
        .extend(interrupted.read().map(|message| message.talent));
}

#[test]
fn cast_messages_carry_the_instance_entity() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    world.init_resource::<CastLog>();
    // 在所有施法相关系统之后、消息缓冲清理之前收集。
    schedule.add_systems(
        collect_cast_messages
            .after(ContentSet::Interrupt)
            .before(ContentSet::Messages),
    );

    let caster = spawn_caster(&mut world);
    let talent = add_talent(&mut world, caster, "blast", 0.2, 0.1, 5.0);

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: None,
        target_pos: None,
    });
    // 1 步起手 + 12 步过前摇 + 后摇。
    step_n(&mut world, &mut schedule, 24);

    let log = world.resource::<CastLog>();
    assert!(
        log.started.contains(&talent),
        "CastStarted 应携带天赋实例实体"
    );
    assert!(
        log.activated.contains(&talent),
        "CastActivated 应携带天赋实例实体"
    );
    assert!(
        log.finished.contains(&talent),
        "CastFinished 应携带天赋实例实体"
    );

    // 打断消息同样携带实例实体。
    let interrupted_caster = spawn_caster(&mut world);
    let interrupted_talent = add_talent(&mut world, interrupted_caster, "long", 1.0, 0.0, 0.0);
    world.write_message(CastRequest {
        actor: interrupted_caster,
        talent: interrupted_talent,
        target: None,
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    world.write_message(InterruptEvent {
        target: interrupted_caster,
        class: InterruptClass::Magical,
        power: value::Milli::from_int(3),
        ignore_class: false,
    });
    step(&mut world, &mut schedule);

    let log = world.resource::<CastLog>();
    assert!(
        log.interrupted.contains(&interrupted_talent),
        "CastInterrupted 应携带天赋实例实体"
    );
    assert!(
        log.started
            .iter()
            .chain(&log.activated)
            .chain(&log.finished)
            .chain(&log.interrupted)
            .all(|&entity| entity == talent || entity == interrupted_talent),
        "消息里只能出现实例实体，不能是定义实体/别的单位"
    );
}
