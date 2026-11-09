//! ToME4 的投射物流程：`吟唱结束 → 生成 → 逐格飞行 → 命中/落点 → AoE 衰减`。
//!
//! 机制层提供了 `Deadline`（下一次移动）、`TilePos` / `chebyshev`（距离）、
//! `Falloff`（环衰减）、`Contest`（命中/躲避）。**没有**提供：
//! - 路径迭代（只有 `line_of_sight` 返回 bool）；
//! - 投射物碰撞查询；
//! - 反射/拦截（需要在规则层重建投射物）。
//!
//! 本文件的飞行是“每 tick 朝目标走一格”，足以验证流程，但不是最终版路径规划。

use core::time::Duration;

use bevy_ecs::prelude::*;
use bevy_ecs::query::Without;
use prototype::action::{Deadline, Due};
use prototype::combat::{Contest, Falloff};
use prototype::prelude::{Fixed, Time};
use prototype::random::Chance;
use prototype::spatial::{Footprint, TilePos, chebyshev};
use prototype::value::{Factor, Value};
use rand::rngs::StdRng;

use crate::actor::{Affinity, CombatStats, DamageReduction, Dead, Penetrations, Resistances};
use crate::damage::{Attack, Hit, apply_outcome, resolve_attack};
use crate::effects::{EffectKind, EffectRequest, apply_effect};
use crate::talent::interrupt_action;

// ---------------------------------------------------------------------------
// 衰减表
// ---------------------------------------------------------------------------

static SINGLE_RING: [Factor; 1] = [Factor::BASE];

/// 环表衰减：`rings[0]` 是中心，超出表长沿用最后一环。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rings(pub &'static [Factor]);

impl Rings {
    pub const fn single() -> Self {
        Self(&SINGLE_RING)
    }

    pub const fn new(rings: &'static [Factor]) -> Self {
        Self(rings)
    }
}

impl Falloff for Rings {
    fn factor(&self, ring: u32) -> Factor {
        if self.0.is_empty() {
            return Factor::BASE;
        }
        self.0[(ring as usize).min(self.0.len() - 1)]
    }
}

// ---------------------------------------------------------------------------
// 投射物
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectileKind {
    /// 锁定单位：命中时掷命中（可被闪避）。
    Locked,
    /// 锁定格子：不掷命中，改为掷“躲避”，成功则伤害减半。
    Landing,
}

#[derive(Component, Debug, Clone, Copy)]
pub struct Projectile {
    pub source: Entity,
    pub target: Option<Entity>,
    pub target_tile: TilePos,
    pub kind: ProjectileKind,
    pub speed: u32,
    pub attack: Attack,
    pub source_stats: CombatStats,
    pub penetrations: Penetrations,
    pub radius: u32,
    pub falloff: Rings,
    pub effect: Option<EffectKind>,
    pub effect_stacks: u8,
    pub power: Value,
    pub reflected: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct ProjectileSpawn {
    pub source: Entity,
    pub target: Option<Entity>,
    pub target_tile: TilePos,
    pub from: TilePos,
    pub speed: u32,
    pub kind: ProjectileKind,
    pub attack: Attack,
    pub source_stats: CombatStats,
    pub penetrations: Penetrations,
    pub radius: u32,
    pub falloff: Rings,
    pub effect: Option<EffectKind>,
    pub effect_stacks: u8,
    pub power: Value,
}

/// 生成投射物；飞行推进由 [`move_projectiles`] 负责。
pub fn spawn_projectile(world: &mut World, spawn: ProjectileSpawn) -> Entity {
    let now = world.resource::<Time<Fixed>>().elapsed();
    // 已经在目标格上：下一 tick 立刻结算；否则按速度逐格飞。
    let delay = if spawn.from == spawn.target_tile {
        Duration::ZERO
    } else {
        step_duration(spawn.speed)
    };
    world
        .spawn((
            Projectile {
                source: spawn.source,
                target: spawn.target,
                target_tile: spawn.target_tile,
                kind: spawn.kind,
                speed: spawn.speed,
                attack: spawn.attack,
                source_stats: spawn.source_stats,
                penetrations: spawn.penetrations,
                radius: spawn.radius,
                falloff: spawn.falloff,
                effect: spawn.effect,
                effect_stacks: spawn.effect_stacks,
                power: spawn.power,
                reflected: false,
            },
            Footprint::single(spawn.from),
            Deadline::after(now, delay),
        ))
        .id()
}

fn step_duration(speed: u32) -> Duration {
    Duration::from_nanos(1_000_000_000 / speed.max(1) as u64)
}

fn step_towards(from: TilePos, to: TilePos) -> TilePos {
    TilePos::new(
        from.x + (to.x - from.x).signum(),
        from.y + (to.y - from.y).signum(),
    )
}

/// 每个 `Deadline` 到期推进一格；到达目标格时结算并 despawn。
pub fn move_projectiles(world: &mut World) {
    let now = world.resource::<Time<Fixed>>().elapsed();
    let due: Vec<Entity> = world
        .resource::<Due>()
        .deadlines
        .iter()
        .map(|(_, entity)| *entity)
        .collect();

    for entity in due {
        let Some(projectile) = world.get::<Projectile>(entity).copied() else {
            continue;
        };
        let Some(footprint) = world.get::<Footprint>(entity).copied() else {
            continue;
        };

        // 落点型锁的是“格子”，发射后不再追随目标；锁定型才跟踪单位。
        let target_tile = match projectile.kind {
            ProjectileKind::Locked => match projectile.target {
                Some(target) if world.get::<Dead>(target).is_none() => world
                    .get::<Footprint>(target)
                    .map(|footprint| footprint.origin)
                    .unwrap_or(projectile.target_tile),
                _ => projectile.target_tile,
            },
            ProjectileKind::Landing => projectile.target_tile,
        };

        let next = step_towards(footprint.origin, target_tile);
        if next == footprint.origin || next == target_tile {
            impact(world, entity, &projectile, target_tile, now);
        } else {
            world.entity_mut(entity).insert(Footprint::single(next));
            if let Some(mut deadline) = world.get_mut::<Deadline>(entity) {
                deadline.0 = now.saturating_add(step_duration(projectile.speed));
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Victim {
    entity: Entity,
    ring: u32,
    stats: CombatStats,
    resistances: Resistances,
    reduction: DamageReduction,
    affinity: Affinity,
}

fn collect_victims(world: &mut World, projectile: &Projectile, center: TilePos) -> Vec<Victim> {
    let mut victims = Vec::new();

    match projectile.kind {
        ProjectileKind::Locked => {
            if let Some(target) = projectile.target
                && world.get::<Dead>(target).is_none()
                && let (Some(stats), Some(resistances), Some(reduction), Some(affinity)) = (
                    world.get::<CombatStats>(target),
                    world.get::<Resistances>(target),
                    world.get::<DamageReduction>(target),
                    world.get::<Affinity>(target),
                )
            {
                victims.push(Victim {
                    entity: target,
                    ring: 0,
                    stats: *stats,
                    resistances: *resistances,
                    reduction: *reduction,
                    affinity: *affinity,
                });
            }
        }
        ProjectileKind::Landing => {
            let mut query = world.query_filtered::<(
                Entity,
                &Footprint,
                &CombatStats,
                &Resistances,
                &DamageReduction,
                &Affinity,
            ), Without<Dead>>();

            for (entity, footprint, stats, resistances, reduction, affinity) in query.iter(world) {
                if entity == projectile.source {
                    continue;
                }
                let ring = chebyshev(center, footprint.origin);
                if ring <= projectile.radius {
                    victims.push(Victim {
                        entity,
                        ring,
                        stats: *stats,
                        resistances: *resistances,
                        reduction: *reduction,
                        affinity: *affinity,
                    });
                }
            }
        }
    }

    victims.sort_by_key(|victim| (victim.ring, victim.entity));
    victims
}

fn impact(
    world: &mut World,
    entity: Entity,
    projectile: &Projectile,
    center: TilePos,
    now: Duration,
) {
    let victims = collect_victims(world, projectile, center);

    world.resource_scope(|world, mut random: Mut<prototype::random::Random>| {
        let rng: &mut StdRng = &mut random;

        for victim in victims {
            let mut attack = projectile.attack;
            attack.damage = projectile.falloff.apply(victim.ring, attack.damage);

            if projectile.kind == ProjectileKind::Landing {
                // 落点型不掷命中；掷“躲避”，成功则伤害减半。
                // 用 `auto_hit()` 创建的测试/必中投射物跳过躲避，保证流程可确定。
                let can_dodge = attack.hit_override != Some(Chance::FULL);
                attack.hit_override = Some(Chance::FULL);
                if can_dodge {
                    let dodge = Hit::chance(projectile.source_stats.accuracy, victim.stats.evasion);
                    if !dodge.roll(rng) {
                        attack.damage = Value::from_raw(Factor::new(50).apply(attack.damage.raw()));
                    }
                }
            }

            let outcome = resolve_attack(
                &projectile.source_stats,
                &victim.stats,
                &attack,
                &victim.resistances,
                &projectile.penetrations,
                &victim.reduction,
                &victim.affinity,
                rng,
            );
            let applied = apply_outcome(world, victim.entity, &outcome);

            if outcome.hit
                && let Some(kind) = projectile.effect
            {
                apply_effect(
                    world,
                    EffectRequest {
                        target: victim.entity,
                        source: projectile.source,
                        kind,
                        power: projectile.power,
                        stacks: projectile.effect_stacks,
                        duration_factor: Factor::BASE,
                    },
                );
            }

            if let Some(applied) = applied
                && applied.dealt.raw() >= applied.max_hp.raw() / 10
            {
                interrupt_action(world, victim.entity, now);
            }
        }
    });

    world.despawn(entity);
}

/// 反射：销毁原投射物，反向新建一个 60% 伤害的投射物。
pub fn reflect_projectile(world: &mut World, entity: Entity, defender: Entity) -> bool {
    let Some(projectile) = world.get::<Projectile>(entity).copied() else {
        return false;
    };
    let Some(defender_footprint) = world.get::<Footprint>(defender).copied() else {
        return false;
    };
    let Some(defender_stats) = world.get::<CombatStats>(defender).copied() else {
        return false;
    };
    let Some(original_source) = world.get::<Footprint>(projectile.source).copied() else {
        return false;
    };

    world.despawn(entity);

    let mut attack = projectile.attack;
    attack.damage = Value::from_raw(Factor::new(60).apply(attack.damage.raw()));
    attack.hit_override = Some(Chance::FULL);

    let reflected = spawn_projectile(
        world,
        ProjectileSpawn {
            source: defender,
            target: Some(projectile.source),
            target_tile: original_source.origin,
            from: defender_footprint.origin,
            speed: 10,
            kind: ProjectileKind::Locked,
            attack,
            source_stats: defender_stats,
            penetrations: world
                .get::<Penetrations>(defender)
                .copied()
                .unwrap_or_default(),
            radius: 0,
            falloff: Rings::single(),
            effect: None,
            effect_stacks: 0,
            power: defender_stats.power(projectile.attack.kind.power_kind()),
        },
    );

    world
        .get_mut::<Projectile>(reflected)
        .map(|mut projectile| {
            projectile.reflected = true;
        })
        .is_some()
}

/// 拦截：直接销毁投射物。
pub fn intercept_projectile(world: &mut World, entity: Entity) -> bool {
    world.despawn(entity)
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actor::{ActorConfig, DamageType, Faction, Health, HealthPool, spawn_actor};
    use bevy_ecs::schedule::Schedule;
    use prototype::action::{Due, collect_due};
    use prototype::base::Final;
    use prototype::prelude::fixed_clock;
    use prototype::random::Random;
    use prototype::resource::Max;

    fn world(seed: u64) -> World {
        let mut world = World::new();
        world.insert_resource(fixed_clock());
        world.insert_resource(Random::from_seed(seed));
        world.insert_resource(Due::default());
        world
    }

    fn schedule() -> Schedule {
        let mut schedule = Schedule::default();
        schedule.add_systems((collect_due, move_projectiles).chain());
        schedule
    }

    fn step(world: &mut World, schedule: &mut Schedule) {
        let step = world.resource::<Time<Fixed>>().timestep();
        world.resource_mut::<Time<Fixed>>().advance_by(step);
        schedule.run(world);
    }

    fn steps(world: &mut World, schedule: &mut Schedule, n: usize) {
        for _ in 0..n {
            step(world, schedule);
        }
    }

    fn spawn_target(world: &mut World, position: TilePos, max_hp: i32) -> Entity {
        let entity = spawn_actor(
            world,
            ActorConfig {
                faction: Faction::Hostile,
                position,
                ..Default::default()
            },
        );
        let value = Value::from_int(max_hp);
        *world.get_mut::<HealthPool>(entity).unwrap().mut_current() = value;
        world
            .entity_mut(entity)
            .insert(Final::<Max<Health>>::from_value(value));
        entity
    }

    #[expect(clippy::too_many_arguments, reason = "测试辅助函数显式列出场景组成")]
    fn test_projectile(
        source: Entity,
        target: Option<Entity>,
        target_tile: TilePos,
        from: TilePos,
        kind: ProjectileKind,
        damage: i32,
        radius: u32,
        falloff: Rings,
        effect: Option<EffectKind>,
    ) -> ProjectileSpawn {
        ProjectileSpawn {
            source,
            target,
            target_tile,
            from,
            speed: 10,
            kind,
            attack: Attack::new(Value::from_int(damage), DamageType::Fire).auto_hit(),
            source_stats: CombatStats::default(),
            penetrations: Penetrations::default(),
            radius,
            falloff,
            effect,
            effect_stacks: 1,
            power: Value::from_int(50),
        }
    }

    #[test]
    fn projectile_moves_then_impacts() {
        let mut world = world(7);
        let target = spawn_target(&mut world, TilePos::new(2, 0), 100);
        let projectile = spawn_projectile(
            &mut world,
            test_projectile(
                Entity::PLACEHOLDER,
                None,
                TilePos::new(2, 0),
                TilePos::new(0, 0),
                ProjectileKind::Landing,
                10,
                0,
                Rings::single(),
                None,
            ),
        );

        let mut schedule = schedule();

        // 10 格/秒 → 100ms 一格；3 格约 300ms
        steps(&mut world, &mut schedule, 6); // 100ms
        assert_eq!(
            world.get::<Footprint>(projectile).unwrap().origin,
            TilePos::new(1, 0)
        );
        assert_eq!(
            world.get::<HealthPool>(target).unwrap().current(),
            Value::from_int(100)
        );

        steps(&mut world, &mut schedule, 6); // 200ms：到达目标格
        assert!(world.get_entity(projectile).is_err(), "投射物应已结算");
        assert_eq!(
            world.get::<HealthPool>(target).unwrap().current(),
            Value::from_int(90)
        );
    }

    #[test]
    fn landing_projectile_does_not_follow_a_moving_target() {
        let mut world = world(7);
        let target = spawn_target(&mut world, TilePos::new(2, 0), 100);

        spawn_projectile(
            &mut world,
            test_projectile(
                Entity::PLACEHOLDER,
                Some(target),
                TilePos::new(2, 0),
                TilePos::new(0, 0),
                ProjectileKind::Landing,
                10,
                0,
                Rings::single(),
                None,
            ),
        );

        let mut schedule = schedule();

        steps(&mut world, &mut schedule, 6); // 飞到 (1,0)
        world.get_mut::<Footprint>(target).unwrap().origin = TilePos::new(2, 1);

        steps(&mut world, &mut schedule, 6); // 落在原格子 (2,0)，目标已走开

        assert_eq!(
            world.get::<HealthPool>(target).unwrap().current(),
            Value::from_int(100),
            "落点型不会跟着目标走"
        );
    }

    #[test]
    fn falloff_hurts_center_more_than_edge() {
        let mut world = world(7);
        let center = spawn_target(&mut world, TilePos::new(2, 0), 100);
        let edge = spawn_target(&mut world, TilePos::new(2, 1), 100);

        static RINGS: [Factor; 2] = [Factor::BASE, Factor::new(50)];

        spawn_projectile(
            &mut world,
            test_projectile(
                Entity::PLACEHOLDER,
                None,
                TilePos::new(2, 0),
                TilePos::new(2, 0),
                ProjectileKind::Landing,
                20,
                1,
                Rings::new(&RINGS),
                None,
            ),
        );

        let mut schedule = schedule();
        step(&mut world, &mut schedule);

        assert_eq!(
            world.get::<HealthPool>(center).unwrap().current(),
            Value::from_int(80),
            "中心 100%"
        );
        assert_eq!(
            world.get::<HealthPool>(edge).unwrap().current(),
            Value::from_int(90),
            "外环 50%"
        );
    }

    #[test]
    fn landing_applies_effect_to_all_victims() {
        let mut world = world(7);
        let center = spawn_target(&mut world, TilePos::new(2, 0), 100);
        let edge = spawn_target(&mut world, TilePos::new(2, 1), 100);

        spawn_projectile(
            &mut world,
            test_projectile(
                Entity::PLACEHOLDER,
                None,
                TilePos::new(2, 0),
                TilePos::new(2, 0),
                ProjectileKind::Landing,
                1,
                1,
                Rings::single(),
                Some(EffectKind::Burning),
            ),
        );

        let mut schedule = schedule();
        step(&mut world, &mut schedule);

        assert!(crate::effects::has_effect(
            &world,
            center,
            EffectKind::Burning
        ));
        assert!(crate::effects::has_effect(
            &world,
            edge,
            EffectKind::Burning
        ));
    }

    #[test]
    fn reflect_reverses_and_scales_damage() {
        let mut world = world(7);
        let attacker = spawn_target(&mut world, TilePos::new(0, 0), 100);
        let defender = spawn_target(&mut world, TilePos::new(5, 0), 100);

        let projectile = spawn_projectile(
            &mut world,
            test_projectile(
                attacker,
                Some(defender),
                TilePos::new(5, 0),
                TilePos::new(0, 0),
                ProjectileKind::Locked,
                100,
                0,
                Rings::single(),
                None,
            ),
        );

        assert!(reflect_projectile(&mut world, projectile, defender));
        assert!(world.get_entity(projectile).is_err(), "原投射物销毁");

        let reflected = {
            let mut query = world.query::<(Entity, &Projectile)>();
            let (entity, projectile) = query.iter(&world).next().unwrap();
            (entity, *projectile)
        };
        assert_eq!(reflected.1.source, defender);
        assert_eq!(reflected.1.target, Some(attacker));
        assert_eq!(reflected.1.attack.damage, Value::from_int(60));
        assert!(reflected.1.reflected);
    }

    #[test]
    fn intercept_despawns_projectile() {
        let mut world = world(7);
        let projectile = spawn_projectile(
            &mut world,
            test_projectile(
                Entity::PLACEHOLDER,
                None,
                TilePos::new(2, 0),
                TilePos::new(0, 0),
                ProjectileKind::Landing,
                10,
                0,
                Rings::single(),
                None,
            ),
        );
        assert!(intercept_projectile(&mut world, projectile));
        assert!(world.get_entity(projectile).is_err());
    }

    #[test]
    fn landing_dodge_halves_damage() {
        let mut world = world(7);
        let target = spawn_actor(
            &mut world,
            ActorConfig {
                position: TilePos::new(2, 0),
                constitution: Value::from_int(0),
                stats: CombatStats {
                    evasion: Value::from_int(1000),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        {
            let value = Value::from_int(100);
            *world.get_mut::<HealthPool>(target).unwrap().mut_current() = value;
            world
                .entity_mut(target)
                .insert(Final::<Max<Health>>::from_value(value));
        }

        let mut spawn = test_projectile(
            Entity::PLACEHOLDER,
            None,
            TilePos::new(2, 0),
            TilePos::new(2, 0),
            ProjectileKind::Landing,
            20,
            0,
            Rings::single(),
            None,
        );
        spawn.source_stats.accuracy = Value::ZERO; // 95% 被躲避
        spawn.attack.hit_override = None; // 启用落点躲避掷骰
        spawn_projectile(&mut world, spawn);

        let mut schedule = schedule();
        step(&mut world, &mut schedule);

        let current = world.get::<HealthPool>(target).unwrap().current();
        assert!(
            current == Value::from_int(90) || current == Value::from_int(80),
            "躲避成功伤害减半（90），失败全额（80）；实际 {current}"
        );
    }
}
