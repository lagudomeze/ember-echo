//! 投射物：飞行 → 命中 → 目标形状/衰减 → 伤害与效果。
//!
//! 投射物行为/目标形状来自**天赋领域**的资产（`ProjectileSpec` / `TargetShape`），
//! 这个模块是它们唯一的运行时解释处（见契约 match 表）。
//!
//! 坐标用格（`TilePos`），`progress ∝ 飞行时间`；表现层按 `from → to` 插值画火球。

use bevy::asset::Handle;
use bevy::prelude::*;
use prototype::spatial::{Footprint, TilePos, chebyshev};

use crate::combat::systems::{ApplyEffect, DamageEvent};
use crate::components::Health;
use crate::loaders::damage_loader::DamageTypeAsset;
use crate::loaders::talent_loader::{
    ProjectileBehavior, TalentAsset, TargetShape, Targeting, TargetingSpec,
};

/// 正在飞行的投射物（运行时组件）。
#[derive(Component, Debug, Clone)]
pub struct Projectile {
    pub source: Entity,
    /// 锁定型技能的目标实体。
    pub target: Option<Entity>,
    pub from: TilePos,
    pub to: TilePos,
    /// 0..=1。
    pub progress: f32,
    /// 飞行时长（秒）；0 = 立即命中。
    pub duration: f32,
    pub talent: Handle<TalentAsset>,
    pub caster_level: u32,
    pub talent_level: u8,
}

/// 投射物命中时的观测消息（表现层放命中特效）。
#[derive(Message, Debug, Clone)]
pub struct ProjectileImpact {
    pub source: Entity,
    pub pos: TilePos,
    pub radius: u32,
    pub damage_type: Option<Handle<DamageTypeAsset>>,
}

/// 创建一枚投射物实体。飞行时长由 `ProjectileSpec.behavior/speed` 与距离决定。
pub fn spawn_projectile(
    commands: &mut Commands,
    source: Entity,
    talent: Handle<TalentAsset>,
    asset: &TalentAsset,
    caster_level: u32,
    talent_level: u8,
    from: TilePos,
    to: TilePos,
    target: Option<Entity>,
) -> Entity {
    let distance = chebyshev(from, to) as f32;
    let duration = match asset.projectile {
        Some(spec) => match spec.behavior {
            ProjectileBehavior::Instant => 0.0,
            ProjectileBehavior::Locked | ProjectileBehavior::Lobbed => {
                (distance / spec.speed.max(0.1)).max(0.03)
            }
        },
        None => 0.0,
    };
    commands
        .spawn(Projectile {
            source,
            target,
            from,
            to,
            progress: 0.0,
            duration,
            talent,
            caster_level,
            talent_level,
        })
        .id()
}

/// 推进投射物；到达终点时结算伤害/效果并 despawn。
pub fn projectile_system(
    time: Res<Time<Fixed>>,
    mut commands: Commands,
    mut projectiles: Query<(Entity, &mut Projectile)>,
    assets: Res<Assets<TalentAsset>>,
    targets: Query<(Entity, &Footprint, &Health)>,
    mut damage: MessageWriter<DamageEvent>,
    mut apply_effect: MessageWriter<ApplyEffect>,
    mut impacts: MessageWriter<ProjectileImpact>,
) {
    let dt = time.delta_secs();
    for (entity, mut projectile) in &mut projectiles {
        let Some(asset) = assets.get(&projectile.talent) else {
            commands.entity(entity).despawn();
            continue;
        };
        if projectile.duration <= 0.0 {
            projectile.progress = 1.0;
        } else {
            projectile.progress = (projectile.progress + dt / projectile.duration).min(1.0);
        }
        if projectile.progress < 1.0 {
            continue;
        }

        // 结算目标：单位锁定 → 只打目标；地面/自身/位移 → 目标格形状范围内所有带 Health 的单位。
        let hits = resolve_hits(&projectile, asset, &targets);
        for (target, factor) in hits {
            let base = asset.damage_with_levels(projectile.caster_level, projectile.talent_level);
            let amount = ((base as f32) * factor).round().max(0.0) as i32;
            if amount > 0 {
                damage.write(DamageEvent {
                    source: Some(projectile.source),
                    target,
                    amount,
                    damage_type: asset.damage_type.clone(),
                    is_attack: true,
                    ignores_cover: false,
                });
            }
            for apply in &asset.applies {
                apply_effect.write(ApplyEffect {
                    target,
                    effect: apply.effect.clone(),
                    stacks: apply.stacks,
                });
            }
        }
        impacts.write(ProjectileImpact {
            source: projectile.source,
            pos: projectile.to,
            radius: shape_radius(asset.targeting),
            damage_type: asset.damage_type.clone(),
        });
        commands.entity(entity).despawn();
    }
}

/// 目标形状 → 命中列表（实体, 衰减系数）。
fn resolve_hits(
    projectile: &Projectile,
    asset: &TalentAsset,
    targets: &Query<(Entity, &Footprint, &Health)>,
) -> Vec<(Entity, f32)> {
    let mut hits = Vec::new();
    match asset.targeting.mode {
        Targeting::Unit => {
            if let Some(target) = projectile.target {
                let alive = targets
                    .get(target)
                    .is_ok_and(|(_, _, health)| !health.is_dead());
                if alive {
                    hits.push((target, 1.0));
                }
            }
        }
        Targeting::Ground | Targeting::SelfCast | Targeting::Move => {
            for (entity, footprint, health) in targets.iter() {
                if entity == projectile.source || health.is_dead() {
                    continue;
                }
                if !shape_contains(asset.targeting.shape, projectile.to, footprint.origin) {
                    continue;
                }
                hits.push((entity, falloff_factor(projectile.to, footprint.origin)));
            }
        }
    }
    hits
}

/// 目标形状包含判定（天赋领域 enum 的运行时解释；`TilePos` 以 `origin` 为圆心）。
fn shape_contains(shape: TargetShape, origin: TilePos, point: TilePos) -> bool {
    let dx = point.x - origin.x;
    let dy = point.y - origin.y;
    match shape {
        TargetShape::Point => dx == 0 && dy == 0,
        TargetShape::Circle { radius } => {
            let (dx, dy, radius) = (dx as i64, dy as i64, radius as i64);
            dx * dx + dy * dy <= radius * radius
        }
        TargetShape::Line { len, width } => {
            dx >= 0 && (dx as u32) < len && dy.unsigned_abs() <= width
        }
        TargetShape::Cone { len, degrees } => {
            if dx < 0 || (dx as u32) >= len {
                return false;
            }
            if dx == 0 && dy == 0 {
                return true;
            }
            // 朝 +x 的扇形：夹角阈值（M1 简化：不做任意朝向旋转）。
            let angle = (dy as f32).atan2(dx as f32).abs().to_degrees();
            angle <= (degrees as f32) / 2.0
        }
    }
}

/// 环形衰减：中心 100%，外围 50%（M1 固定；M2 可挪进天赋数据）。
fn falloff_factor(center: TilePos, point: TilePos) -> f32 {
    let ring = chebyshev(center, point);
    if ring == 0 { 1.0 } else { 0.5 }
}

fn shape_radius(targeting: TargetingSpec) -> u32 {
    match targeting.shape {
        TargetShape::Point => 0,
        TargetShape::Circle { radius } => radius,
        TargetShape::Line { len, width } => len.max(width),
        TargetShape::Cone { len, .. } => len,
    }
}
