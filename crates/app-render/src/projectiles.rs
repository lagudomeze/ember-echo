//! 投射物（火球）与命中扩散环。
//!
//! 负责什么：给 `Projectile` 实体挂火球 sprite 并按飞行进度插值；
//! 把 `ProjectileImpact` 消息画成等距椭圆命中环。
//! 不负责什么：不写玩法状态；命中结算在玩法层。

use bevy::prelude::*;

use combat_rules::combat::cast::CastActivated;
use combat_rules::combat::projectile::{Projectile, ProjectileImpact, shape_impact_radius};
use spatial::{Footprint, TilePos};
use talent::TalentParts;

use app_core::{Projection, ground_circle_y_scale, tile_screen_step, tile_to_world_in};
use app_visuals::{self, VisualAssets};

use crate::camera::{IMPACT_Z, PROJECTILE_Z};

/// 火球表现：记录基准尺寸（真素材 -> 约 30×21；程序化兜底 18×18），脉动缩放时用。
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct ProjectileVisual {
    pub(crate) base_size: Vec2,
}

/// `Added<Projectile>`：给投射物实体挂火球 sprite（content 只给数据，不给表现）。
///
/// 优先 `visuals/fx/fireball.png`（PixelForge，94×66）缩放成约 30×21；
/// 素材未就绪时回退程序化 16×16 火球纹理。
pub(super) fn attach_projectile_visuals(
    mut commands: Commands,
    added: Query<(Entity, &Projectile), Added<Projectile>>,
    visuals: Res<VisualAssets>,
    images: Res<Assets<Image>>,
    projection: Res<Projection>,
) {
    for (entity, projectile) in &added {
        let world = tile_to_world_in(projectile.from, *projection);
        let (image, base_size) = match app_visuals::loaded_size(&images, &visuals.art_fireball) {
            Some(art_size) => {
                // 等比缩小到最高 21px / 最宽 30px（小投射物；nearest 采样保持像素质感）。
                let scale = (30.0 / art_size.x).min(21.0 / art_size.y);
                (visuals.art_fireball.clone(), art_size * scale)
            }
            None => (visuals.fireball.clone(), Vec2::splat(18.0)),
        };
        commands.entity(entity).insert((
            Sprite {
                image,
                custom_size: Some(base_size),
                ..default()
            },
            ProjectileVisual { base_size },
            Transform::from_xyz(world.x, world.y, PROJECTILE_Z),
            Name::new("fireball"),
        ));
    }
}

/// 每帧按 `progress` 在 `from → to` 之间插值画火球（带一点抛物线弧度 + 呼吸缩放）。
pub(super) fn update_projectiles(
    time: Res<Time>,
    projection: Res<Projection>,
    mut projectiles: Query<(&Projectile, &ProjectileVisual, &mut Transform, &mut Sprite)>,
) {
    let pulse = (time.elapsed_secs() * 18.0).sin() * 0.12 + 1.0;
    for (projectile, visual, mut transform, mut sprite) in &mut projectiles {
        let t = projectile.progress.clamp(0.0, 1.0);
        let from = tile_to_world_in(projectile.from, *projection);
        let to = tile_to_world_in(projectile.to, *projection);
        let mut world = from.lerp(to, t);
        // 抛物线：飞行中段抬高，落地为 0（纯表现；命中点仍是 to）。
        world.y += (t * std::f32::consts::PI).sin() * 10.0;
        transform.translation = Vec3::new(world.x, world.y, PROJECTILE_Z);
        // 真素材默认尾巴朝右（= 向左飞）；向右飞时镜像。
        sprite.flip_x = projectile.to.x > projectile.from.x;
        sprite.custom_size = Some(visual.base_size * pulse);
    }
}

/// 命中扩散环（表现实体；TTL 后 despawn）。
#[derive(Component, Debug, Clone, Copy)]
pub struct ImpactRing {
    pub age: f32,
    pub ttl: f32,
    /// 环的基准尺寸（真素材 ~72×60；程序化按目标半径）。
    pub base_size: Vec2,
    /// 是否用 PixelForge 真素材（真素材自带颜色，只做 alpha 淡出）。
    pub external: bool,
}

/// 在 `pos` 生成一个扩散环（命中环与施法命中环共用同一素材/尺寸公式）。
fn spawn_impact_ring(
    commands: &mut Commands,
    visuals: &VisualAssets,
    images: &Assets<Image>,
    pos: TilePos,
    radius: u32,
    projection: Projection,
) {
    let world = tile_to_world_in(pos, projection);
    let external = app_visuals::loaded_size(images, &visuals.art_impact_ring);
    let (image, base_size, color) = match external {
        Some(art_size) => {
            // 真素材 79×66 → 基准约 72×60；AoE 半径越大环越大。
            let scale = (72.0 / art_size.x).min(60.0 / art_size.y) * (1.0 + radius as f32 * 0.35);
            (
                visuals.art_impact_ring.clone(),
                art_size * scale,
                Color::WHITE,
            )
        }
        None => {
            let base = (radius as f32 * 2.0 + 1.0) * tile_screen_step(projection) * 0.75;
            (
                visuals.impact_ring.clone(),
                Vec2::splat(base),
                Color::srgb(1.0, 0.78, 0.28),
            )
        }
    };
    // 地面圆按投影压扁：等距 2:1 椭圆，正交正圆。
    let base_size = Vec2::new(base_size.x, base_size.y * ground_circle_y_scale(projection));
    commands.spawn((
        ImpactRing {
            age: 0.0,
            ttl: 0.25,
            base_size,
            external: external.is_some(),
        },
        Sprite {
            image,
            custom_size: Some(base_size * 0.35),
            color,
            ..default()
        },
        Transform::from_xyz(world.x, world.y, IMPACT_Z),
        Name::new("impact_ring"),
    ));
}

/// `ProjectileImpact` 消息 → 在命中格播一个扩散环。
pub(super) fn spawn_impact_rings(
    mut commands: Commands,
    mut impacts: MessageReader<ProjectileImpact>,
    visuals: Res<VisualAssets>,
    images: Res<Assets<Image>>,
    projection: Res<Projection>,
) {
    for impact in impacts.read() {
        spawn_impact_ring(
            &mut commands,
            &visuals,
            &images,
            impact.pos,
            impact.radius,
            *projection,
        );
    }
}

/// `CastActivated` 消息 → 非投射物技能在生效格播命中环。
///
/// 投射物的命中环由 `ProjectileImpact` 在落地时生成，这里跳过；
/// 天赋参数未就绪（`TalentId` 还没写）时也跳过——那是加载时序，不是错误。
/// 投射物的命中环由 `ProjectileImpact` 在落地时生成，这里跳过；
/// 天赋参数未就绪（`TalentId` 还没写）时也跳过——那是加载时序，不是错误。
pub(super) fn spawn_cast_impact_rings(
    mut commands: Commands,
    mut activated: MessageReader<CastActivated>,
    visuals: Res<VisualAssets>,
    images: Res<Assets<Image>>,
    talents: Query<TalentParts>,
    footprints: Query<&Footprint>,
    projection: Res<Projection>,
) {
    for activation in activated.read() {
        let Ok(parts) = talents.get(activation.talent) else {
            continue;
        };
        if parts.projectile.is_some() {
            continue;
        }
        // 落点：目标实体 → 目标格 → 施法者（自施法/无目标）。
        let pos = activation
            .target
            .and_then(|target| footprints.get(target).ok())
            .map(|footprint| footprint.origin)
            .or(activation.target_pos)
            .or_else(|| {
                footprints
                    .get(activation.actor)
                    .ok()
                    .map(|footprint| footprint.origin)
            });
        let Some(pos) = pos else {
            continue;
        };
        let radius = shape_impact_radius(parts.targeting_spec());
        spawn_impact_ring(&mut commands, &visuals, &images, pos, radius, *projection);
    }
}

/// 扩散 + 淡出；TTL 到点 despawn。
pub(super) fn update_impact_rings(
    mut commands: Commands,
    time: Res<Time>,
    mut rings: Query<(Entity, &mut ImpactRing, &mut Sprite)>,
) {
    let dt = time.delta_secs();
    for (entity, mut ring, mut sprite) in &mut rings {
        ring.age += dt;
        let t = (ring.age / ring.ttl).clamp(0.0, 1.0);
        sprite.custom_size = Some(ring.base_size * (0.35 + 0.75 * t));
        sprite.color = if ring.external {
            // 真素材自带火焰配色，只淡出 alpha。
            Color::srgba(1.0, 1.0, 1.0, 1.0 - t)
        } else {
            Color::srgba(1.0, 0.78 - 0.45 * t, 0.22, 1.0 - t)
        };
        if ring.age >= ring.ttl {
            commands.entity(entity).despawn();
        }
    }
}
