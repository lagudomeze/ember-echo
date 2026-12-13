//! 技能执行反馈（表现层）：技能名弹出 / 位移拖尾 / 地表反应闪光。
//!
//! 数据来源是内容层的**结果消息**（只读，不写玩法状态）：
//!
//! | 消息 | 表现 |
//! |---|---|
//! | `CastStarted`（玩家） | 施法者头顶弹出技能名，上升 + 淡出 |
//! | `DisplacementApplied` | 沿位移路径铺残影；撞墙额外冲击环 + 震动 |
//! | `SurfaceReacted` | 命中格扩散电光（水 → 带电地表） |
//!
//! 所有效果都是短生命周期的展示实体（`SkillFx { age, ttl }`），到期自 despawn。

use bevy::prelude::*;
use combat_rules::combat::cast::CastStarted;
use combat_rules::combat::react::CounterEvent;
use combat_rules::combat::surface::SurfaceReacted;
use combat_rules::components::Faction;
use combat_rules::skill::{DisplaceMode, DisplacementApplied};
use spatial::Footprint;
use talent::TalentName;

use app_core::{LIFT_FLOATING_TEXT, Projection, tile_screen_step, tile_to_world_in};

use crate::feedback::ScreenShake;
use crate::{IMPACT_Z, VisualAssets, layer_z};

/// 技能名弹出总时长（秒）。
pub const SKILL_POP_SECS: f32 = 0.75;
/// 位移残影总时长（秒）。
pub const TRAIL_SECS: f32 = 0.32;
/// 地表反应闪光总时长（秒）。
pub const REACTION_SECS: f32 = 0.45;

/// 短生命周期展示实体（到期自清理）。
#[derive(Component, Debug, Clone, Copy)]
struct SkillFx {
    age: f32,
    ttl: f32,
    /// 初始尺寸（扩散类按比例放大）。
    base_size: Vec2,
    /// 是否向上飘（技能名/文字类）。
    rise: f32,
}

/// 技能名弹出（跟随施法者头顶）。
#[derive(Component, Debug)]
struct SkillNamePop;

/// 透明淡出（纯函数）：0 → 1（不透明）→ 0。
pub fn fx_alpha(age: f32, ttl: f32) -> f32 {
    if ttl <= 0.0 || !age.is_finite() {
        return 0.0;
    }
    let t = (age / ttl).clamp(0.0, 1.0);
    // 前 20% 快速出现，之后线性淡出。
    (t / 0.2).min(1.0) * (1.0 - t)
}

/// 扩散环尺寸（纯函数）：随寿命从 0.7 倍长到 1.6 倍。
pub fn ring_size(base: Vec2, age: f32, ttl: f32) -> Vec2 {
    let t = if ttl <= 0.0 {
        1.0
    } else {
        (age / ttl).clamp(0.0, 1.0)
    };
    base * (0.7 + 0.9 * t)
}

/// 残影路径点（纯函数）：从起点格到终点格之间的世界坐标采样。
///
/// 采样间距 = 0.35 格屏幕步长（等距 11.2 / 正交 22.4 世界像素），
/// 两套投影下的残影密度一致。
pub fn trail_points(
    from: spatial::TilePos,
    to: spatial::TilePos,
    projection: Projection,
) -> Vec<Vec2> {
    let a = tile_to_world_in(from, projection);
    let b = tile_to_world_in(to, projection);
    let steps = ((a - b).length() / (tile_screen_step(projection) * 0.35)).ceil() as usize;
    let steps = steps.clamp(1, 8);
    (0..=steps)
        .map(|index| a.lerp(b, index as f32 / steps as f32))
        .collect()
}

/// 玩家施法 → 施法者头顶技能名弹出（敌方有前摇数字，避免刷屏）。
fn feed_skill_name_pop(
    mut commands: Commands,
    mut started: MessageReader<CastStarted>,
    projection: Res<Projection>,
    factions: Query<&Faction>,
    footprints: Query<&Footprint>,
    talents: Query<&TalentName>,
) {
    for event in started.read() {
        let is_player = factions
            .get(event.actor)
            .is_ok_and(|faction| *faction == Faction::Player);
        if !is_player {
            continue;
        }
        let Ok(footprint) = footprints.get(event.actor) else {
            continue;
        };
        let label = talents
            .get(event.talent)
            .map(|name| app_core::display::display_name(&name.0))
            .unwrap_or_else(|_| "skill".to_string());
        let world =
            tile_to_world_in(footprint.origin, *projection) + Vec2::new(0.0, LIFT_FLOATING_TEXT);
        commands.spawn((
            Text2d::new(label),
            TextFont::from_font_size(16.0),
            TextColor(Color::srgb(1.0, 0.88, 0.45)),
            Transform::from_xyz(world.x, world.y, IMPACT_Z + 2.5),
            SkillNamePop,
            SkillFx {
                age: 0.0,
                ttl: SKILL_POP_SECS,
                base_size: Vec2::ZERO,
                rise: 34.0,
            },
            Name::new("skill_name_pop"),
        ));
    }
}

/// 位移 → 路径残影 + 撞墙冲击环 + 震动。
fn feed_displacement_fx(
    mut commands: Commands,
    mut events: MessageReader<DisplacementApplied>,
    visuals: Res<VisualAssets>,
    projection: Res<Projection>,
    mut shake: ResMut<ScreenShake>,
) {
    let trail_size = Vec2::splat(tile_screen_step(*projection) * 0.75);
    for event in events.read() {
        let color = match event.mode {
            DisplaceMode::ChargeToward => Color::srgba(1.0, 0.82, 0.35, 0.55),
            DisplaceMode::PushAway => Color::srgba(0.65, 0.85, 1.0, 0.5),
        };
        for point in trail_points(event.from, event.to, *projection) {
            let z = layer_z(point.y) - 0.001;
            commands.spawn((
                Sprite {
                    color,
                    custom_size: Some(trail_size),
                    ..default()
                },
                Transform::from_xyz(point.x, point.y, z),
                SkillFx {
                    age: 0.0,
                    ttl: TRAIL_SECS,
                    base_size: trail_size,
                    rise: 0.0,
                },
                Name::new("displace_trail"),
            ));
        }
        if event.blocked {
            shake.add(1.4);
            let world = tile_to_world_in(event.to, *projection)
                + Vec2::new(0.0, tile_screen_step(*projection) * 0.4);
            let ring_base = Vec2::splat(tile_screen_step(*projection) * 2.2);
            commands.spawn((
                Sprite {
                    image: visuals.impact_ring.clone(),
                    color: Color::srgba(1.0, 0.72, 0.3, 0.9),
                    custom_size: Some(ring_base * 0.45),
                    ..default()
                },
                Transform::from_xyz(world.x, world.y, IMPACT_Z),
                SkillFx {
                    age: 0.0,
                    ttl: REACTION_SECS,
                    base_size: ring_base,
                    rise: 0.0,
                },
                Name::new("collision_impact"),
            ));
        }
    }
}

/// 地表反应 → 命中格电光扩散 + 震动。
fn feed_surface_reaction_fx(
    mut commands: Commands,
    mut events: MessageReader<SurfaceReacted>,
    visuals: Res<VisualAssets>,
    projection: Res<Projection>,
    mut shake: ResMut<ScreenShake>,
) {
    let step = tile_screen_step(*projection);
    for event in events.read() {
        shake.add(0.8);
        let world = tile_to_world_in(event.pos, *projection);
        let flash_base = Vec2::splat(step * 2.4);
        commands.spawn((
            Sprite {
                image: visuals.impact_ring.clone(),
                color: Color::srgba(0.55, 0.9, 1.0, 0.95),
                custom_size: Some(Vec2::splat(step)),
                ..default()
            },
            Transform::from_xyz(world.x, world.y, IMPACT_Z + 0.2),
            SkillFx {
                age: 0.0,
                ttl: REACTION_SECS,
                base_size: flash_base,
                rise: 0.0,
            },
            Name::new("surface_reaction_flash"),
        ));
        // 电火花：一圈金色小方块向外扩散。
        for index in 0..10 {
            let angle = index as f32 / 10.0 * std::f32::consts::TAU;
            let dir = Vec2::new(angle.cos(), angle.sin() * 0.7);
            commands.spawn((
                Sprite {
                    color: Color::srgb(0.65, 0.94, 1.0),
                    custom_size: Some(Vec2::splat(3.0)),
                    ..default()
                },
                Transform::from_xyz(world.x, world.y, IMPACT_Z + 0.1),
                crate::feedback::HitSpark {
                    velocity: dir * 150.0,
                    age: 0.0,
                    ttl: REACTION_SECS,
                    color: Color::srgb(0.65, 0.94, 1.0),
                },
                Name::new("reaction_spark"),
            ));
        }
    }
}

/// 敌人/玩家触发反应（格挡/闪避/反射）→ 头顶 `COUNTER!` + 轻震。
///
/// 反应是概率性的，没有视觉提示玩家容易以为"技能没放出来"；一个短促的
/// 金色文字 + 火花把"对方刚才做了动作"说清楚。
fn feed_counter_fx(
    mut commands: Commands,
    mut events: MessageReader<CounterEvent>,
    projection: Res<Projection>,
    footprints: Query<&Footprint>,
    mut shake: ResMut<ScreenShake>,
) {
    for event in events.read() {
        let Ok(footprint) = footprints.get(event.actor) else {
            continue;
        };
        shake.add(0.6);
        let world = tile_to_world_in(footprint.origin, *projection)
            + Vec2::new(0.0, LIFT_FLOATING_TEXT * 0.95);
        commands.spawn((
            Text2d::new("COUNTER!"),
            TextFont::from_font_size(18.0),
            TextColor(Color::srgb(1.0, 0.88, 0.45)),
            Transform::from_xyz(world.x, world.y, IMPACT_Z + 2.6),
            SkillFx {
                age: 0.0,
                ttl: REACTION_SECS * 1.6,
                base_size: Vec2::ZERO,
                rise: 26.0,
            },
            Name::new("counter_text"),
        ));
        for index in 0..8 {
            let angle = index as f32 / 8.0 * std::f32::consts::TAU;
            let dir = Vec2::new(angle.cos(), angle.sin() * 0.8);
            commands.spawn((
                crate::feedback::HitSpark {
                    velocity: dir * 130.0,
                    age: 0.0,
                    ttl: REACTION_SECS,
                    color: Color::srgb(1.0, 0.90, 0.55),
                },
                Sprite {
                    color: Color::srgb(1.0, 0.90, 0.55),
                    custom_size: Some(Vec2::splat(3.0)),
                    ..default()
                },
                Transform::from_xyz(world.x, world.y - 6.0, IMPACT_Z + 2.4),
                Name::new("counter_spark"),
            ));
        }
    }
}
/// 统一推进短生命周期效果：淡出 / 上飘 / 扩散 / despawn。
fn update_skill_fx(
    time: Res<Time<Real>>,
    mut commands: Commands,
    mut effects: Query<(
        Entity,
        &mut SkillFx,
        &mut Transform,
        Option<&mut Sprite>,
        Option<&mut TextColor>,
    )>,
) {
    let dt = time.delta_secs().max(0.0);
    for (entity, mut fx, mut transform, sprite, text_color) in &mut effects {
        fx.age += dt;
        if fx.age >= fx.ttl {
            commands.entity(entity).despawn();
            continue;
        }
        let alpha = fx_alpha(fx.age, fx.ttl);
        transform.translation.y += fx.rise * dt;
        if let Some(mut sprite) = sprite {
            sprite.color = sprite.color.with_alpha(alpha * 0.9);
            if fx.base_size != Vec2::ZERO {
                sprite.custom_size = Some(ring_size(fx.base_size, fx.age, fx.ttl));
            }
        }
        // 文字：只取组件首帧克隆（Text2d 走 TextColor；Text2d 无 Sprite）。
        if let Some(mut color) = text_color {
            color.0 = color.0.with_alpha(alpha);
        }
    }
}

/// 技能反馈插件（只挂窗口版）。
pub struct SkillFxPlugin;

impl Plugin for SkillFxPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                feed_skill_name_pop,
                feed_displacement_fx,
                feed_surface_reaction_fx,
                feed_counter_fx,
                update_skill_fx,
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{fx_alpha, ring_size, trail_points};
    use spatial::TilePos;

    #[test]
    fn fx_alpha_fades_out() {
        assert_eq!(fx_alpha(0.0, 1.0), 0.0);
        assert!(fx_alpha(0.2, 1.0) > 0.7, "出现段应快速变亮");
        assert!(fx_alpha(1.0, 1.0) <= 0.01);
        assert_eq!(fx_alpha(0.5, 0.0), 0.0);
    }

    #[test]
    fn ring_expands_monotonically() {
        let base = bevy::prelude::Vec2::splat(10.0);
        assert!(ring_size(base, 0.0, 1.0).x < ring_size(base, 0.5, 1.0).x);
        assert!(ring_size(base, 0.5, 1.0).x < ring_size(base, 1.0, 1.0).x);
    }

    #[test]
    fn trail_points_span_the_displacement() {
        use app_core::Projection;
        use bevy::prelude::Vec2;

        let points = trail_points(TilePos::new(0, 0), TilePos::new(3, 0), Projection::Iso);
        assert!(points.len() >= 2, "至少起点+终点");
        assert_ne!(points.first(), points.last());
        // 正交下起点/终点按方格投影，间隔按 64 步长采样。
        let ortho = trail_points(TilePos::new(0, 0), TilePos::new(3, 0), Projection::Ortho);
        assert_eq!(ortho.first().copied(), Some(Vec2::ZERO));
        assert_eq!(
            ortho.last().copied(),
            Some(Vec2::new(3.0 * app_core::ORTHO_TILE, 0.0))
        );
    }
}
