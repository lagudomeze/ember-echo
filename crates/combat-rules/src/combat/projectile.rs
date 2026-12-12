//! 投射物：飞行 → 命中 → 目标形状/衰减 → 伤害与效果。
//!
//! 投射物行为/目标形状来自**天赋领域**的资产（`ProjectileSpec` / `TargetShape`），
//! 这个模块是它们唯一的运行时解释处（见契约 match 表）。
//!
//! 坐标用格（`TilePos`），`progress ∝ 飞行时间`；表现层按 `from → to` 插值画火球。

use bevy::asset::Handle;
use bevy::prelude::*;
use combat::contest::Falloff;
use resource::PoolView;
use spatial::{Footprint, TilePos, chebyshev};
use value::{Factor, Milli};

use crate::combat::systems::scale_amount;
use crate::combat::talent_instance::TalentLevel;
use crate::components::{Facing, Faction};
use crate::skill::execution::{ExecutionContext, execute_root, hp_percent};
use combat::{DerivedView, Health};
use content_data::loaders::damage_loader::{DamageTypeAsset, PowerKind};
use content_data::loaders::variant_loader::VariantAsset;
use talent::{
    ProjectileBehavior, ProjectileSpec, TalentParts, TargetShape, Targeting, TargetingSpec,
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
    /// 天赋实例实体（命中时读它的参数与当前等级）。
    pub talent: Entity,
    /// 施放时的施法者等级快照（飞行途中升级不追溯）。
    pub caster_level: u32,
    /// 施放时选定的变体（伤害倍率与额外效果在落地时生效）。
    pub variant: Option<Handle<VariantAsset>>,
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
#[expect(
    clippy::too_many_arguments,
    reason = "投射物参数是天赋快照的显式展开，便于调用处核对来源"
)]
pub fn spawn_projectile(
    commands: &mut Commands,
    source: Entity,
    talent: Entity,
    spec: ProjectileSpec,
    caster_level: u32,
    from: TilePos,
    to: TilePos,
    target: Option<Entity>,
    variant: Option<Handle<VariantAsset>>,
) -> Entity {
    let distance = chebyshev(from, to) as f32;
    let duration = match spec.behavior {
        ProjectileBehavior::Instant => 0.0,
        ProjectileBehavior::Locked | ProjectileBehavior::Lobbed => {
            (distance / spec.speed.max(0.1)).max(0.03)
        }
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
            variant,
        })
        .id()
}

/// 推进投射物；到达终点时结算伤害/效果并 despawn。
#[expect(
    clippy::too_many_arguments,
    reason = "投射物结算需要读写多类实体与消息，保持系统参数显式"
)]
pub fn projectile_system(
    time: Res<Time<Fixed>>,
    mut commands: Commands,
    mut projectiles: Query<(Entity, &mut Projectile)>,
    talents: Query<TalentParts>,
    levels: Query<&TalentLevel>,
    damage_types: Res<Assets<DamageTypeAsset>>,
    variants: Res<Assets<VariantAsset>>,
    targets: Query<(Entity, &Footprint, PoolView<Health>, Option<&Faction>)>,
    casters: Query<DerivedView>,
    factions: Query<&Faction>,
    mut effects: MessageWriter<crate::skill::Effect>,
    mut impacts: MessageWriter<ProjectileImpact>,
    mut process_finished: MessageWriter<crate::skill::ProcessFinished>,
) {
    let dt = time.delta_secs();
    for (entity, mut projectile) in &mut projectiles {
        let Some(parts) = talents.get(projectile.talent).ok() else {
            // 实例参数尚未就绪/实例已被移除：投射物没有参数可结算，直接清理（中止）。
            process_finished.write(crate::skill::ProcessFinished::interrupted(
                projectile.source,
                entity,
                crate::skill::ProcessKind::Projectile,
            ));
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

        // 效果的强度对抗输入：强度来自施法者，豁免类别来自伤害类型。
        let save_kind = parts
            .damage_type()
            .and_then(|handle| damage_types.get(handle))
            .map_or(PowerKind::Physical, |damage_type| damage_type.power_kind);
        let power = casters
            .get(projectile.source)
            .map_or(Milli::ZERO, |view| match save_kind {
                PowerKind::Physical => view.physical_power.value(),
                PowerKind::Spell => view.spell_power.value(),
                PowerKind::Mind => view.mind_power.value(),
            });

        // 结算目标：单位锁定 → 只打目标；否则按目标格形状取范围内的敌对单位。
        // 形状以落点为原点、按"施法者 → 落点"展开；施法者位置缺失时退回默认朝向。
        let facing = targets.get(projectile.source).map_or_else(
            |_| Facing::default(),
            |(_, footprint, _, _)| Facing::towards(footprint.origin, projectile.to),
        );
        let hits = resolve_target_hits(
            projectile.source,
            factions.get(projectile.source).ok().copied(),
            parts.targeting_spec(),
            projectile
                .variant
                .as_ref()
                .and_then(|handle| variants.get(handle))
                .map_or(0, |variant| variant.radius_bonus),
            projectile.to,
            facing,
            projectile.target,
            DEFAULT_RINGS,
            targets
                .iter()
                .map(|(entity, footprint, health, faction)| HitCandidate {
                    entity,
                    pos: Some(footprint.origin),
                    dead: health.is_empty(),
                    faction: faction.copied(),
                }),
        );
        // 变体在落地时生效：伤害倍率 + 额外效果。
        let variant_asset = projectile
            .variant
            .as_ref()
            .and_then(|handle| variants.get(handle));
        let damage_mult = variant_asset.map_or(1.0, |variant| variant.damage_mult);
        // 命中时读实例当前等级：参数与等级都在落地帧结算（施法者等级才是起手快照）。
        let talent_level = levels.get(projectile.talent).map_or(1, |level| level.0);
        for (target, factor) in hits {
            let base = parts.damage_with_levels(projectile.caster_level, talent_level);
            let amount = scale_amount(base, damage_mult * factor);
            // 执行树（S4）：树存在时由它解释伤害/施加（旧 `applies` 不再重复结算）。
            if let Some(tree) = parts.execution() {
                let target_hp = targets.get(target).map_or(1.0, |(_, _, health, _)| {
                    hp_percent(health.current().to_int(), health.max().to_int())
                });
                let self_hp = targets
                    .get(projectile.source)
                    .map_or(1.0, |(_, _, health, _)| {
                        hp_percent(health.current().to_int(), health.max().to_int())
                    });
                let ctx = ExecutionContext {
                    actor: projectile.source,
                    target,
                    hit_damage: amount,
                    damage_type: parts.damage_type().cloned(),
                    is_attack: true,
                    ignores_cover: false,
                    power,
                    save_kind,
                    target_hp_percent: target_hp,
                    self_hp_percent: self_hp,
                    target_pos: Some(projectile.to),
                };
                for effect in execute_root(tree, &ctx) {
                    effects.write(effect);
                }
                continue;
            }
            if amount > Milli::ZERO {
                effects.write(crate::skill::Effect::Damage(crate::skill::DamageEffect {
                    source: Some(projectile.source),
                    target,
                    amount,
                    damage_type: parts.damage_type().cloned(),
                    is_attack: true,
                    ignores_cover: false,
                }));
            }
            for apply in parts.applies() {
                effects.write(crate::skill::Effect::ApplyStatus(
                    crate::skill::StatusApply {
                        target,
                        power,
                        kind: save_kind,
                        effect: apply.effect.clone(),
                        stacks: apply.stacks,
                    },
                ));
            }
            for apply in variant_asset.map_or(&[][..], |variant| &variant.applies) {
                effects.write(crate::skill::Effect::ApplyStatus(
                    crate::skill::StatusApply {
                        target,
                        power,
                        kind: save_kind,
                        effect: apply.effect.clone(),
                        stacks: apply.stacks,
                    },
                ));
            }
        }
        process_finished.write(crate::skill::ProcessFinished::finished(
            projectile.source,
            entity,
            crate::skill::ProcessKind::Projectile,
        ));
        impacts.write(ProjectileImpact {
            source: projectile.source,
            pos: projectile.to,
            radius: shape_radius(parts.targeting_spec()),
            damage_type: parts.damage_type().cloned(),
        });
        commands.entity(entity).despawn();
    }
}

/// 目标形状结算的候选单位（由调用方的 ECS 查询投影得到）。
#[derive(Debug, Clone, Copy)]
pub struct HitCandidate {
    pub entity: Entity,
    pub pos: Option<TilePos>,
    pub dead: bool,
    pub faction: Option<Faction>,
}

/// 目标形状 → 命中列表（实体, 衰减系数）。投射物与非投射物天赋共用这一处解释。
///
/// - `Targeting::Unit` + `Point`：显式锁定单体，只打目标（不按阵营过滤）；
/// - 其余情况：以 `center` 为形状原点、`facing` 为形状朝向展开，排除施法者、死亡单位与友军。
#[expect(
    clippy::too_many_arguments,
    reason = "形状结算要同时知道施法者/阵营/形状/变体加成/原点/朝向/锁定目标/衰减/候选集合"
)]
pub fn resolve_target_hits(
    source: Entity,
    source_faction: Option<Faction>,
    targeting: TargetingSpec,
    radius_bonus: u32,
    center: TilePos,
    facing: Facing,
    locked_target: Option<Entity>,
    falloff: impl Falloff,
    candidates: impl IntoIterator<Item = HitCandidate>,
) -> Vec<(Entity, f32)> {
    // 变体/装备可以扩大范围：形状本身由本文件解释（天赋领域 enum 只在这里 match）。
    let targeting = targeting_with_radius_bonus(targeting, radius_bonus);
    let candidates: Vec<HitCandidate> = candidates.into_iter().collect();

    if targeting.mode == Targeting::Unit && targeting.shape == TargetShape::Point {
        return match locked_target {
            Some(target)
                if candidates
                    .iter()
                    .any(|candidate| candidate.entity == target && !candidate.dead) =>
            {
                vec![(target, 1.0)]
            }
            _ => Vec::new(),
        };
    }

    let mut hits = Vec::new();
    for candidate in candidates {
        if candidate.entity == source || candidate.dead {
            continue;
        }
        let Some(pos) = candidate.pos else {
            continue;
        };
        if !faction_allows(source_faction, candidate.faction) {
            continue;
        }
        if !shape_contains(targeting.shape, center, pos, facing) {
            continue;
        }
        // 距离衰减走 `combat::contest::Falloff`：没有衰减时按全额。
        let multiplier = falloff.factor(chebyshev(center, pos)).to_ratio_f32();
        hits.push((candidate.entity, multiplier));
    }
    hits
}

/// 命中阵营规则（以施法者视角）：
/// - 同阵营（含自己）永不误伤；
/// - 玩家可以攻击敌对与中性单位（M1 木桩的既有玩法）；
/// - 其余按 [`Faction::is_hostile_to`] 判定；
/// - 任一方缺 `Faction`（无头测试/旧数据）时不拦截。
fn faction_allows(source: Option<Faction>, target: Option<Faction>) -> bool {
    match (source, target) {
        (Some(source), Some(target)) => {
            (source == Faction::Player && target == Faction::Neutral)
                || target.is_hostile_to(source)
        }
        _ => true,
    }
}

/// 给形状加半径（只影响 `Circle`；其它形状原样返回）。
/// 变体/装备扩大范围：只对 `Circle` 生效（其它形状原样返回）。
pub fn targeting_with_radius_bonus(targeting: TargetingSpec, bonus: u32) -> TargetingSpec {
    if bonus == 0 {
        return targeting;
    }
    match targeting.shape {
        TargetShape::Circle { radius } => TargetingSpec {
            shape: TargetShape::Circle {
                radius: radius.saturating_add(bonus),
            },
            ..targeting
        },
        _ => targeting,
    }
}

/// 目标形状包含判定（天赋领域 enum 的运行时解释；`origin` 为形状原点，`facing` 只影响线/锥）。
fn shape_contains(shape: TargetShape, origin: TilePos, point: TilePos, facing: Facing) -> bool {
    let dx = point.x - origin.x;
    let dy = point.y - origin.y;
    match shape {
        TargetShape::Point => dx == 0 && dy == 0,
        TargetShape::Circle { radius } => {
            let (dx, dy, radius) = (dx as i64, dy as i64, radius as i64);
            dx * dx + dy * dy <= radius * radius
        }
        TargetShape::Line { len, width } => {
            // 方向向量投影：`dot` 沿朝向的长度，`cross` 到中心线的垂直距离（未归一化）。
            let (fx, fy) = facing_axes(facing);
            let norm2 = i64::from(fx) * i64::from(fx) + i64::from(fy) * i64::from(fy);
            let (dx, dy) = (i64::from(dx), i64::from(dy));
            let dot = dx * i64::from(fx) + dy * i64::from(fy);
            let cross = dx * i64::from(fy) - dy * i64::from(fx);
            dot >= 0
                && dot < i64::from(len) * norm2
                && cross * cross <= i64::from(width) * i64::from(width) * norm2
        }
        TargetShape::Cone { len, degrees } => {
            // 与轴向的夹角 <= 半张角，且切比雪夫长度在 `len` 内（避免正后方被包进扇形）。
            let (fx, fy) = facing_axes(facing);
            let dot = dx as f32 * fx as f32 + dy as f32 * fy as f32;
            let cross = dx as f32 * fy as f32 - dy as f32 * fx as f32;
            let angle = cross.atan2(dot).abs().to_degrees();
            angle <= (degrees as f32) / 2.0 && dx.unsigned_abs().max(dy.unsigned_abs()) < len
        }
    }
}

/// 形状朝向的方向向量；零向量（`Facing::new(0, 0)`）回退到默认朝向，保证几何判定总有方向。
fn facing_axes(facing: Facing) -> (i32, i32) {
    if facing.dx == 0 && facing.dy == 0 {
        (Facing::default().dx, Facing::default().dy)
    } else {
        (facing.dx, facing.dy)
    }
}

/// 环表衰减：`rings[0]` 是中心，超出表长沿用最后一环。
///
/// 这是 `combat::contest::Falloff` 的具体实现；形状（几环、每环多少）
/// 以后可以随天赋数据下发，机制不变。
#[derive(Debug, Clone, Copy)]
pub struct Rings(pub &'static [Factor]);

impl Falloff for Rings {
    fn factor(&self, ring: u32) -> Factor {
        if self.0.is_empty() {
            return Factor::ONE;
        }
        self.0[(ring as usize).min(self.0.len() - 1)]
    }
}

/// 默认衰减：中心 100%，其余 50%。
pub static DEFAULT_FALLOFF: [Factor; 2] = [Factor::ONE, Factor::from_percent(50)];

/// 默认环表。
pub const DEFAULT_RINGS: Rings = Rings(&DEFAULT_FALLOFF);

/// 形状覆盖的格子列表（以 `center` 为原点、`facing` 为朝向，行优先）。
///
/// 这是"敌人要打哪里"预警的唯一几何来源：与 `resolve_target_hits` 共用
/// [`shape_contains`]，避免表现层另写一份形状解释（一个概念只有一份定义）。
pub fn shape_tiles(targeting: TargetingSpec, center: TilePos, facing: Facing) -> Vec<TilePos> {
    let radius = shape_radius(targeting) as i32;
    let mut tiles = Vec::new();
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let point = TilePos::new(center.x + dx, center.y + dy);
            if shape_contains(targeting.shape, center, point, facing) {
                tiles.push(point);
            }
        }
    }
    tiles
}
fn shape_radius(targeting: TargetingSpec) -> u32 {
    match targeting.shape {
        TargetShape::Point => 0,
        TargetShape::Circle { radius } => radius,
        TargetShape::Line { len, width } => len.max(width),
        TargetShape::Cone { len, .. } => len,
    }
}

/// 命中扩散环的表现半径（格）：点=0，圆=半径，线/锥=长度一半。
///
/// 表现层不自己解释 `TargetShape`（工程约束 §3），需要"这次效果多大"时统一从这里取。
pub fn shape_impact_radius(targeting: TargetingSpec) -> u32 {
    match targeting.shape {
        TargetShape::Point => 0,
        TargetShape::Circle { radius } => radius,
        TargetShape::Line { len, .. } | TargetShape::Cone { len, .. } => len / 2,
    }
}

#[cfg(test)]
mod shape_tiles_tests {
    use super::{
        DEFAULT_RINGS, Facing, HitCandidate, resolve_target_hits, shape_tiles,
        targeting_with_radius_bonus,
    };
    use bevy::prelude::Entity;
    use spatial::TilePos;
    use talent::{TargetShape, TargetingSpec};

    fn spec(shape: TargetShape, range: u32) -> TargetingSpec {
        TargetingSpec {
            shape,
            range,
            ..TargetingSpec::default()
        }
    }

    #[test]
    fn impact_radius_follows_shape() {
        assert_eq!(
            super::shape_impact_radius(spec(TargetShape::Point, 1)),
            0,
            "点形状无扩散"
        );
        assert_eq!(
            super::shape_impact_radius(spec(TargetShape::Circle { radius: 3 }, 1)),
            3,
            "圆形取半径"
        );
        assert_eq!(
            super::shape_impact_radius(spec(TargetShape::Line { len: 5, width: 1 }, 1)),
            2,
            "线形取长度一半"
        );
        assert_eq!(
            super::shape_impact_radius(spec(
                TargetShape::Cone {
                    len: 6,
                    degrees: 90
                },
                1
            )),
            3,
            "锥形取长度一半"
        );
    }

    #[test]
    fn point_shape_covers_exactly_one_tile() {
        let center = TilePos::new(3, 4);
        let tiles = shape_tiles(spec(TargetShape::Point, 1), center, Facing::new(1, 0));
        assert_eq!(tiles, vec![center]);
    }

    #[test]
    fn circle_covers_radius_cross() {
        let center = TilePos::new(0, 0);
        let tiles = shape_tiles(
            spec(TargetShape::Circle { radius: 1 }, 3),
            center,
            Facing::new(1, 0),
        );
        assert_eq!(
            tiles.len(),
            5,
            "半径 1 的圆 = 中心 + 四正方向，实际 {tiles:?}"
        );
        assert!(tiles.contains(&TilePos::new(1, 0)));
        assert!(!tiles.contains(&TilePos::new(1, 1)), "对角在圆外");
    }

    #[test]
    fn line_is_forward_only() {
        let center = TilePos::new(0, 0);
        let shape = spec(TargetShape::Line { len: 3, width: 0 }, 3);
        let tiles = shape_tiles(shape, center, Facing::new(1, 0));
        assert_eq!(tiles.len(), 3, "+x 线覆盖 3 格，实际 {tiles:?}");
        assert!(tiles.iter().all(|tile| tile.x >= 0), "线只朝 +x：{tiles:?}");
        assert!(tiles.contains(&TilePos::new(2, 0)));
        assert_eq!(
            shape_tiles(shape, center, Facing::new(0, 0)),
            shape_tiles(shape, center, Facing::default()),
            "零向量朝向回退到默认朝向"
        );
    }

    #[test]
    fn line_rotates_with_facing() {
        let center = TilePos::new(0, 0);
        let shape = spec(TargetShape::Line { len: 3, width: 0 }, 3);
        let north = shape_tiles(shape, center, Facing::new(0, -1));
        assert_eq!(north.len(), 3, "北向线覆盖 3 格，实际 {north:?}");
        assert!(
            north.iter().all(|tile| tile.x == 0 && tile.y <= 0),
            "北向线只覆盖北侧，实际 {north:?}"
        );
        let west = shape_tiles(shape, center, Facing::new(-1, 0));
        assert!(
            west.iter().all(|tile| tile.y == 0 && tile.x <= 0),
            "西向线只覆盖西侧，实际 {west:?}"
        );
        assert!(
            west.contains(&TilePos::new(-2, 0)),
            "西向线含 -2 格：{west:?}"
        );
    }

    #[test]
    fn cone_rotates_with_facing() {
        let center = TilePos::new(0, 0);
        let shape = spec(
            TargetShape::Cone {
                len: 3,
                degrees: 90,
            },
            3,
        );
        let east = shape_tiles(shape, center, Facing::new(1, 0));
        assert!(
            east.contains(&TilePos::new(1, 0)),
            "正东在 90° 锥内：{east:?}"
        );
        assert!(
            east.contains(&TilePos::new(2, 1)),
            "东偏南 26.6° 在 90° 锥内：{east:?}"
        );
        assert!(
            !east.contains(&TilePos::new(-1, 0)),
            "背后不该命中：{east:?}"
        );
    }

    #[test]
    fn diagonal_line_stays_on_its_axis() {
        let center = TilePos::new(0, 0);
        let shape = spec(TargetShape::Line { len: 3, width: 0 }, 3);
        let diagonal = shape_tiles(shape, center, Facing::new(1, 1));
        assert!(diagonal.contains(&TilePos::new(1, 1)), "{diagonal:?}");
        assert!(diagonal.contains(&TilePos::new(2, 2)), "{diagonal:?}");
        assert!(
            !diagonal.contains(&TilePos::new(1, 0)),
            "斜向线不该覆盖轴向右邻：{diagonal:?}"
        );
        assert!(
            !diagonal.contains(&TilePos::new(-1, -1)),
            "反方向不该命中：{diagonal:?}"
        );
    }

    #[test]
    fn resolve_target_hits_uses_facing() {
        let source = Entity::from_bits(1);
        let north = HitCandidate {
            entity: Entity::from_bits(2),
            pos: Some(TilePos::new(0, -2)),
            dead: false,
            faction: None,
        };
        let east = HitCandidate {
            entity: Entity::from_bits(3),
            pos: Some(TilePos::new(2, 0)),
            dead: false,
            faction: None,
        };
        let hits = resolve_target_hits(
            source,
            None,
            spec(TargetShape::Line { len: 3, width: 0 }, 3),
            0,
            TilePos::new(0, 0),
            Facing::new(0, -1),
            None,
            DEFAULT_RINGS,
            [north, east],
        );
        assert_eq!(hits.len(), 1, "朝北只命中北侧目标，实际 {hits:?}");
        assert_eq!(hits[0].0, north.entity, "命中的应是北侧目标：{hits:?}");
        assert!(
            (hits[0].1 - 0.5).abs() < 1e-6,
            "第 2 环衰减 50%，实际 {}",
            hits[0].1
        );
    }

    #[test]
    fn radius_bonus_only_widens_circles() {
        let circle = spec(TargetShape::Circle { radius: 1 }, 3);
        let widened = targeting_with_radius_bonus(circle, 1);
        match widened.shape {
            TargetShape::Circle { radius } => assert_eq!(radius, 2),
            other => panic!("应仍是圆，实际 {other:?}"),
        }
        let line = spec(TargetShape::Line { len: 3, width: 0 }, 3);
        assert_eq!(
            targeting_with_radius_bonus(line, 2).shape,
            line.shape,
            "其它形状不受范围加成影响"
        );
    }
}
