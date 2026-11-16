//! v0 的战斗系统：激活、伤害、状态、投射物、到期。

use bevy_ecs::prelude::*;
use rand::SeedableRng;
use rand::rngs::StdRng;
use value::Factor;

use crate::Chance;
use crate::components::{
    ActivationSpec, AreaTargeting, ExpiresAt, Pos, Projectile, ProjectileSpawn, StatusApply,
    StatusOf, TalentOf, TargetMode,
};
use crate::health::{Dead, HealthMut};
use crate::hit::EvasionCheck;
use crate::messages::{DamageResolved, Triggered, UseTalent};
use crate::mitigation::DamageReduction;
use crate::spec::{DamageSpec, DealsDamage};
use crate::stats::{PhysicalPower, StatView};

/// 战斗随机源。
#[derive(Resource)]
pub struct CombatRng(pub StdRng);

impl CombatRng {
    pub fn seeded(seed: u64) -> Self {
        Self(StdRng::seed_from_u64(seed))
    }
}

/// 回合计数（v0 一次 schedule 跑一回合）。
#[derive(Resource, Debug, Clone, Copy, Default)]
pub struct Turn(pub u64);

pub fn advance_turn_system(mut turn: ResMut<Turn>) {
    turn.0 += 1;
}

/// 消费 `UseTalent`，把它变成一次 `Triggered`。
pub fn activate_talent_system(
    mut requests: MessageReader<UseTalent>,
    talents: Query<(&TalentOf, Option<&ActivationSpec>)>,
    mut triggered: MessageWriter<Triggered>,
) {
    for request in requests.read() {
        let Ok((owner, spec)) = talents.get(request.talent) else {
            continue;
        };
        if owner.0 != request.caster {
            continue;
        }
        let targets = match spec.map(|spec| spec.target) {
            Some(TargetMode::Unit) => match request.target {
                Some(target) => vec![target],
                None => continue,
            },
            _ => vec![request.caster],
        };
        triggered.write(Triggered {
            container: request.talent,
            caster: request.caster,
            targets,
        });
    }
}

/// 伤害效果：命中 → 公式 → 减伤 → 扣血。
///
/// 带 `ProjectileSpawn` 的容器是发射器，不直接结算伤害；伤害组件会复制到投射物上。
pub fn damage_effect_system<S: DamageSpec>(
    mut triggered: MessageReader<Triggered>,
    damage: Query<&DealsDamage<S>, Without<ProjectileSpawn>>,
    stats: Query<StatView>,
    mut health: Query<HealthMut>,
    mut rng: ResMut<CombatRng>,
    mut resolved: MessageWriter<DamageResolved>,
    mut commands: Commands,
) {
    for trigger in triggered.read() {
        let Ok(deals) = damage.get(trigger.container) else {
            continue;
        };
        let Ok(caster) = stats.get(trigger.caster) else {
            continue;
        };
        for &target in &trigger.targets {
            let Ok(target_stats) = stats.get(target) else {
                continue;
            };
            let chance = S::Evasion::chance(&caster, &target_stats);

            for _ in 0..deals.hits.max(1) {
                let hit = if chance == Chance::FULL {
                    true
                } else {
                    chance.roll(&mut rng.0)
                };
                if !hit {
                    continue;
                }

                let base = deals.formula.evaluate(&caster);
                let amount = S::Reduction::reduce(base, &caster, &target_stats);

                let Ok(mut target_health) = health.get_mut(target) else {
                    continue;
                };
                if target_health.dead {
                    continue;
                }
                let killed = target_health.apply(amount);
                if killed {
                    commands.entity(target).insert(Dead);
                }
                resolved.write(DamageResolved {
                    source: trigger.caster,
                    target,
                    amount,
                });
            }
        }
    }
}

/// 状态效果：给目标 spawn Status；v0 的 buff 只演示 `Adjust<PhysicalPower>`，走 recompute。
pub fn status_apply_system(
    mut triggered: MessageReader<Triggered>,
    applies: Query<&StatusApply>,
    turn: Res<Turn>,
    mut commands: Commands,
) {
    for trigger in triggered.read() {
        let Ok(apply) = applies.get(trigger.container) else {
            continue;
        };
        for &target in &trigger.targets {
            let mut entity = commands.spawn((
                StatusOf(target),
                ExpiresAt {
                    turn: turn.0 + apply.status.duration as u64,
                },
            ));
            if apply.status.attack_incr != Factor::ONE {
                entity.insert(adjust::Adjust::<PhysicalPower>::incr(
                    apply.status.attack_incr,
                ));
            }
        }
    }
}

/// 投射物效果：从天赋生成投射物，伤害组件一起复制过去。
pub fn projectile_spawn_system<S: DamageSpec>(
    mut triggered: MessageReader<Triggered>,
    spawners: Query<(&ProjectileSpawn, &DealsDamage<S>, Option<&AreaTargeting>)>,
    positions: Query<&Pos>,
    mut commands: Commands,
) {
    for trigger in triggered.read() {
        let Ok((spawn, damage, area)) = spawners.get(trigger.container) else {
            continue;
        };
        let from = positions.get(trigger.caster).copied().unwrap_or_default();
        let to = trigger
            .targets
            .iter()
            .find_map(|target| positions.get(*target).ok().copied())
            .unwrap_or(from);
        commands.spawn((
            Projectile {
                source: trigger.caster,
                to,
                ticks: spawn.speed.max(1),
                radius: area.map_or(0, |area| area.radius),
                fired: false,
            },
            (*damage).clone(),
        ));
    }
}

/// 投射物飞行；到达后发 `Triggered`，由 cleanup 系统在伤害结算后销毁。
pub fn projectile_motion_system(
    mut projectiles: Query<(Entity, &mut Projectile)>,
    positions: Query<(Entity, &Pos)>,
    mut triggered: MessageWriter<Triggered>,
) {
    for (entity, mut projectile) in &mut projectiles {
        if projectile.ticks > 0 {
            projectile.ticks -= 1;
            continue;
        }
        if projectile.fired {
            continue;
        }
        projectile.fired = true;

        let targets = positions
            .iter()
            .filter(|(actor, pos)| {
                *actor != projectile.source
                    && (pos.x - projectile.to.x)
                        .abs()
                        .max((pos.y - projectile.to.y).abs())
                        <= projectile.radius as i32
            })
            .map(|(actor, _)| actor)
            .collect();

        triggered.write(Triggered {
            container: entity,
            caster: projectile.source,
            targets,
        });
    }
}

/// 到达的投射物在伤害结算后清理。
pub fn cleanup_projectiles_system(
    projectiles: Query<(Entity, &Projectile)>,
    mut commands: Commands,
) {
    for (entity, projectile) in &projectiles {
        if projectile.fired {
            commands.entity(entity).despawn();
        }
    }
}

/// 状态到期。
pub fn expire_status_system(
    turn: Res<Turn>,
    statuses: Query<(Entity, &ExpiresAt)>,
    mut commands: Commands,
) {
    for (entity, expires) in &statuses {
        if turn.0 >= expires.turn {
            commands.entity(entity).despawn();
        }
    }
}
