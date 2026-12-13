//! 单位周边特效：死亡残影、精英词缀光环、审判特效、陷阱 glyph、魔宠宝珠。
//!
//! 负责什么：只读玩法组件/消息，生成并推进纯表现实体（寿命、透明度、跟随）。
//! 不负责什么：不写玩法状态；单位本体的 sprite/动画在 `units`。

use bevy::prelude::*;
use bevy::sprite::Anchor;

use combat_rules::effects::{EffectInstance, Effects};
use content_data::loaders::effect_loader::EffectAsset;
use spatial::Footprint;

use app_core::{Projection, ground_circle_y_scale, tile_to_world_in};

use crate::units::{UnitVisual, UnitVisualKind};

/// 余烬精灵（随从）的环绕光点：玩家身上有 `familiar_bond` 效果时显示。
#[derive(Component, Debug)]
pub(crate) struct FamiliarOrb;

/// 精灵环绕玩家脚底的偏移（按投影压扁 + 轻微上下浮动）。
///
/// 轨道是一个地面圆：等距压成 2:1，正交保持正圆。
pub(crate) fn familiar_offset(time: f32, projection: Projection) -> Vec2 {
    let angle = time * 2.1;
    Vec2::new(
        angle.cos() * 15.0,
        angle.sin() * 7.5 * ground_circle_y_scale(projection) - 20.0,
    )
}

/// 是否拥有"余烬契约"效果（按 effect 资产 id 判定，不依赖资源路径）。
fn has_familiar_bond(
    effects: Option<&Effects>,
    instances: &Query<&EffectInstance>,
    assets: &Assets<EffectAsset>,
) -> bool {
    let Some(effects) = effects else {
        return false;
    };
    effects.collection().iter().any(|entity| {
        instances
            .get(*entity)
            .ok()
            .and_then(|instance| assets.get(&instance.effect))
            .is_some_and(|asset| asset.id == "familiar_bond")
    })
}

/// 随从光点：契约到期/角色死亡时移除。
pub(super) fn update_familiar_orbs(
    mut commands: Commands,
    time: Res<Time>,
    projection: Res<Projection>,
    players: Query<(&Footprint, Option<&Effects>), With<app_core::Player>>,
    instances: Query<&EffectInstance>,
    assets: Res<Assets<EffectAsset>>,
    mut orbs: Query<(Entity, &mut Transform, &mut Sprite), With<FamiliarOrb>>,
) {
    let Some((footprint, effects)) = players.iter().next() else {
        return;
    };
    let active = has_familiar_bond(effects, &instances, assets.as_ref());
    let base = tile_to_world_in(footprint.origin, *projection);
    let elapsed = time.elapsed_secs();
    let offset = familiar_offset(elapsed, *projection);
    let alpha = 0.65 + (elapsed * 6.0).sin() * 0.2;
    if !active {
        for (entity, _, _) in &mut orbs {
            commands.entity(entity).try_despawn();
        }
        return;
    }
    if let Some((_, mut transform, mut sprite)) = orbs.iter_mut().next() {
        transform.translation = Vec3::new(base.x + offset.x, base.y + offset.y, 900.0);
        sprite.color.set_alpha(alpha.clamp(0.2, 0.95));
        return;
    }
    let mut sprite = Sprite::from_color(
        Color::srgba(1.0, 0.92, 0.55, alpha.clamp(0.2, 0.95)),
        Vec2::splat(10.0),
    );
    sprite.custom_size = Some(Vec2::splat(10.0));
    commands.spawn((
        FamiliarOrb,
        sprite,
        Transform::from_xyz(base.x + offset.x, base.y + offset.y, 900.0),
        Name::new("familiar_orb"),
    ));
}
/// 击杀残影：复制阵亡单位最后一帧立绘，向上飘并快速淡出（纯表现，不参与玩法）。
#[derive(Component, Debug)]
pub(crate) struct DeathGhost {
    age: f32,
}

/// 残影寿命（秒）与上飘速度（px/s）。
pub(crate) const GHOST_LIFETIME: f32 = 0.45;
const GHOST_RISE_SPEED: f32 = 26.0;
pub(crate) const GHOST_START_ALPHA: f32 = 0.55;

/// 残影当前透明度（寿命末尾线性淡出到 0）。
pub(crate) fn ghost_alpha(age: f32) -> f32 {
    let remaining = (1.0 - age / GHOST_LIFETIME).clamp(0.0, 1.0);
    GHOST_START_ALPHA * remaining
}

/// 敌人阵亡时在阵亡位置生成残影（复制身体 Sprite；阴影不复制）。
pub(super) fn spawn_death_ghosts(
    mut commands: Commands,
    mut defeated: MessageReader<app_core::UnitDefeated>,
    visuals: Query<(&UnitVisual, &Sprite, &Transform, Option<&Anchor>)>,
) {
    for event in defeated.read() {
        if !event.hostile {
            continue;
        }
        let Some((_, sprite, transform, anchor)) = visuals.iter().find(|(visual, _, _, _)| {
            visual.unit == event.unit && visual.kind == UnitVisualKind::Body
        }) else {
            continue;
        };
        let mut ghost = sprite.clone();
        ghost.color = Color::srgba(0.82, 0.94, 1.0, GHOST_START_ALPHA);
        let mut entity = commands.spawn((
            ghost,
            DeathGhost { age: 0.0 },
            Transform::from_xyz(
                transform.translation.x,
                transform.translation.y + 2.0,
                transform.translation.z + 0.05,
            ),
            Name::new("death_ghost"),
        ));
        if let Some(anchor) = anchor {
            entity.insert(*anchor);
        }
    }
}

/// 残影动画：上飘 + 淡出，寿命结束销毁。
pub(super) fn update_death_ghosts(
    mut commands: Commands,
    time: Res<Time>,
    mut ghosts: Query<(Entity, &mut DeathGhost, &mut Sprite, &mut Transform)>,
) {
    let dt = time.delta_secs().max(0.0);
    for (entity, mut ghost, mut sprite, mut transform) in &mut ghosts {
        ghost.age += dt;
        if ghost.age >= GHOST_LIFETIME {
            commands.entity(entity).try_despawn();
            continue;
        }
        transform.translation.y += GHOST_RISE_SPEED * dt;
        sprite.color.set_alpha(ghost_alpha(ghost.age));
    }
}
/// 捕网陷阱标记：每个 `SnareTrap` 画一个小金色菱形（无状态，每帧重建，数量 ≤3）。
pub(super) fn sync_snare_trap_glyphs(
    mut commands: Commands,
    projection: Res<Projection>,
    traps: Query<&Footprint, With<app_core::SnareTrap>>,
    glyphs: Query<Entity, With<app_core::SnareTrapGlyph>>,
) {
    for entity in &glyphs {
        commands.entity(entity).try_despawn();
    }
    for footprint in &traps {
        let base = tile_to_world_in(footprint.origin, *projection);
        let mut sprite = Sprite::from_color(Color::srgba(1.0, 0.86, 0.32, 0.85), Vec2::splat(9.0));
        sprite.custom_size = Some(Vec2::splat(9.0));
        commands.spawn((
            app_core::SnareTrapGlyph,
            sprite,
            Transform::from_xyz(base.x, base.y - 4.0, 240.0),
            Name::new("snare_trap_glyph"),
        ));
    }
}

/// 词缀光环半径（世界像素）。
const AFFIX_AURA_SIZE: f32 = 32.0;
/// 词缀光环透明度。
const AFFIX_AURA_ALPHA: f32 = 0.5;

/// 词缀光环实体（独立 sprite，跟随宿主单位）。
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct AffixAura {
    owner: Entity,
    /// 第二词缀光环（更深层精英；画得略小一圈）。
    inner: bool,
}

/// 光环半径与偏移（第二环略小、更靠脚下）。
fn aura_size(inner: bool) -> f32 {
    if inner {
        AFFIX_AURA_SIZE * 0.62
    } else {
        AFFIX_AURA_SIZE
    }
}

fn aura_offset_y(inner: bool) -> f32 {
    if inner { -4.0 } else { -6.0 }
}

/// 精英词缀光环：给带 `EliteAffixVisual` 的敌人挂一圈词缀色小方块（独立实体，跟随宿主）。
///
/// 独立实体而不是子实体：单位位置由 y-sort 系统直接写 `Transform`，
/// 子实体会继承错误的世界坐标；跟随式改由 `update_elite_affix_auras` 每帧同步。
pub(super) fn spawn_elite_affix_auras(
    mut commands: Commands,
    fresh: Query<
        (
            Entity,
            &app_core::EliteAffixVisual,
            &Transform,
            Option<&app_core::EliteAffixVisualSecond>,
        ),
        Without<AffixAuraHost>,
    >,
) {
    for (entity, visual, transform, second) in &fresh {
        let spawn_ring = |affix: app_core::EliteAffix, inner: bool| {
            let (r, g, b) = affix.aura_rgb();
            let sprite = Sprite::from_color(
                Color::srgba(r, g, b, AFFIX_AURA_ALPHA),
                Vec2::splat(aura_size(inner)),
            );
            let mut aura = *transform;
            aura.translation.y -= aura_offset_y(inner);
            aura.translation.z += if inner { 0.45 } else { 0.5 };
            (
                sprite,
                aura,
                AffixAura {
                    owner: entity,
                    inner,
                },
            )
        };
        commands.spawn(spawn_ring(visual.0, false));
        if let Some(second) = second {
            commands.spawn(spawn_ring(second.0, true));
        }
        commands.entity(entity).try_insert(AffixAuraHost);
    }
}

/// 已挂词缀光环的宿主标记（避免重复生成）。
#[derive(Component)]
pub(super) struct AffixAuraHost;

/// 跟随宿主位置；宿主被销毁后光环也销毁。
pub(super) fn update_elite_affix_auras(
    mut commands: Commands,
    mut auras: Query<(Entity, &AffixAura, &mut Transform)>,
    hosts: Query<&Transform, (With<AffixAuraHost>, Without<AffixAura>)>,
) {
    for (aura_entity, aura, mut transform) in &mut auras {
        let Ok(host) = hosts.get(aura.owner) else {
            commands.entity(aura_entity).try_despawn();
            continue;
        };
        transform.translation.x = host.translation.x;
        transform.translation.y = host.translation.y - aura_offset_y(aura.inner);
        transform.translation.z = host.translation.z + if aura.inner { 0.45 } else { 0.5 };
    }
}

/// 三王终焉扩散环（表现层；寿命/透明度由纯函数控制）。
#[derive(Component, Debug)]
pub(crate) struct ApotheosisRing {
    age: f32,
}

/// 三王终焉全屏警示（一闪而过）。
#[derive(Component, Debug)]
pub(crate) struct ApotheosisFlash {
    age: f32,
}

/// 扩散环寿命（秒）与最大半径（px）。
pub(crate) const APOTHEOSIS_RING_LIFETIME: f32 = 0.9;
pub(crate) const APOTHEOSIS_RING_MAX_RADIUS: f32 = 260.0;
/// 全屏警示寿命（秒）。
pub(crate) const APOTHEOSIS_FLASH_LIFETIME: f32 = 0.35;

/// 扩散环在某时刻的半径（线性扩张）。
pub(crate) fn apotheosis_ring_radius(age: f32) -> f32 {
    let progress = (age / APOTHEOSIS_RING_LIFETIME).clamp(0.0, 1.0);
    12.0 + (APOTHEOSIS_RING_MAX_RADIUS - 12.0) * progress
}

/// 扩散环在某时刻的透明度（线性淡出）。
pub(crate) fn apotheosis_ring_alpha(age: f32) -> f32 {
    (1.0 - age / APOTHEOSIS_RING_LIFETIME).clamp(0.0, 1.0) * 0.85
}

/// 全屏警示在某时刻的透明度。
pub(crate) fn apotheosis_flash_alpha(age: f32) -> f32 {
    (1.0 - age / APOTHEOSIS_FLASH_LIFETIME).clamp(0.0, 1.0) * 0.32
}

/// 收到「三王终焉」：在玩家位置生成扩散环 + 全屏红色警示。
pub(super) fn spawn_apotheosis_fx(
    mut commands: Commands,
    mut events: MessageReader<app_core::TriadApotheosis>,
    projection: Res<Projection>,
    players: Query<&Footprint, With<app_core::Player>>,
    camera: Query<&Transform, With<Camera>>,
) {
    for _ in events.read() {
        let origin = players
            .iter()
            .next()
            .map(|footprint| tile_to_world_in(footprint.origin, *projection))
            .unwrap_or(Vec2::ZERO);
        commands.spawn((
            ApotheosisRing { age: 0.0 },
            Sprite::from_color(Color::srgba(1.0, 0.32, 0.24, 0.85), Vec2::splat(24.0)),
            Transform::from_xyz(origin.x, origin.y, 950.0),
            Name::new("apotheosis_ring"),
        ));
        let screen = camera
            .iter()
            .next()
            .map_or(Vec2::new(1280.0, 720.0), |transform| {
                Vec2::new(transform.translation.x.abs() * 2.0, 24.0)
            });
        commands.spawn((
            ApotheosisFlash { age: 0.0 },
            Sprite::from_color(Color::srgba(0.85, 0.12, 0.1, 0.32), screen),
            Transform::from_xyz(0.0, 0.0, 1500.0),
            Name::new("apotheosis_flash"),
        ));
    }
}

/// 扩散环 / 全屏警示的动画与清理。
pub(super) fn update_apotheosis_fx(
    mut commands: Commands,
    time: Res<Time>,
    mut rings: Query<(Entity, &mut ApotheosisRing, &mut Sprite, &mut Transform)>,
    mut flashes: Query<(Entity, &mut ApotheosisFlash, &mut Sprite), Without<ApotheosisRing>>,
) {
    let dt = time.delta_secs().max(0.0);
    for (entity, mut ring, mut sprite, mut transform) in &mut rings {
        ring.age += dt;
        if ring.age >= APOTHEOSIS_RING_LIFETIME {
            commands.entity(entity).try_despawn();
            continue;
        }
        let radius = apotheosis_ring_radius(ring.age);
        sprite.custom_size = Some(Vec2::splat(radius * 2.0));
        sprite.color.set_alpha(apotheosis_ring_alpha(ring.age));
        transform.scale = Vec3::splat(1.0);
    }
    for (entity, mut flash, mut sprite) in &mut flashes {
        flash.age += dt;
        if flash.age >= APOTHEOSIS_FLASH_LIFETIME {
            commands.entity(entity).try_despawn();
            continue;
        }
        sprite.color.set_alpha(apotheosis_flash_alpha(flash.age));
    }
}
