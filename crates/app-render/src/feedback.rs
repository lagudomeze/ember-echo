//! 打击反馈（表现层）：屏幕震动 + 受击闪白。
//!
//! 这两者都**只影响显示**：震动只改相机 `Transform`，闪白只改表现实体 `Sprite.color`，
//! 不写回任何玩法状态（`app-render` 的硬约束）。
//!
//! 数据来源是 content 的 `DamageApplied` 消息：
//!
//! | 事件 | 屏幕震动 | 受击闪白 |
//! |---|---|---|
//! | 暴击 | 1.0（强） | 0.12s 暖白 |
//! | 普通命中 | 0.45 | 0.07s 白 |
//! | 未命中 | 0.12（轻） | 不闪 |
//!
//! 抖动用**确定性的正弦噪声**（`sin(t·71)` / `cos(t·57)`），不是随机数：同一帧率下
//! 可复现，也不会在低帧率时抖动失真；强度按指数衰减，手感"一记重锤后迅速归位"。

use bevy::prelude::*;
use combat_rules::combat::lethal_save::LethalSaved;
use combat_rules::combat::systems::DamageApplied;
use spatial::Footprint;

use crate::{UnitVisual, UnitVisualKind};

/// 震动强度上限（多段命中叠加也不至于晃晕）。
pub const SHAKE_MAX: f32 = 2.4;
/// 震动指数衰减速率（每秒）。
pub const SHAKE_DECAY_PER_SEC: f32 = 9.0;
/// 强度 1.0 时相机最大偏移（世界单位，约 0.15 格）。
const SHAKE_AMPLITUDE: f32 = 4.2;

/// 受击闪白时长：暴击更久。
pub const CRIT_FLASH_SECS: f32 = 0.12;
pub const HIT_FLASH_SECS: f32 = 0.07;

/// 屏幕震动状态（表现层资源）。
#[derive(Resource, Debug, Default, Clone, Copy)]
pub struct ScreenShake {
    /// 当前强度（0 = 不抖）。
    pub strength: f32,
    /// 用于生成正弦噪声的时钟（真实秒）。
    pub clock: f32,
}

impl ScreenShake {
    /// 叠加一次震动（取上限，不无限累积）。
    pub fn add(&mut self, strength: f32) {
        if strength.is_finite() && strength > 0.0 {
            self.strength = (self.strength + strength).min(SHAKE_MAX);
        }
    }
}

/// 当前帧的相机偏移（纯函数，便于测试）。
///
/// 用两条不同频率的正弦叠加出"手抖"感；`strength` 为 0 时严格返回零。
pub fn shake_offset(clock: f32, strength: f32) -> Vec2 {
    if strength <= 0.0 || !strength.is_finite() {
        return Vec2::ZERO;
    }
    let x = (clock * 71.0).sin();
    let y = (clock * 57.0 + 1.7).cos() * 0.65;
    Vec2::new(x, y) * strength * SHAKE_AMPLITUDE
}

/// 强度衰减（纯函数）：指数趋近 0。
pub fn decay_strength(strength: f32, dt: f32) -> f32 {
    if strength <= 0.0 || dt <= 0.0 {
        return strength.max(0.0);
    }
    (strength * (-dt * SHAKE_DECAY_PER_SEC).exp()).max(0.0)
}

/// 受击闪白（挂在**表现实体**上，只影响显示）。
#[derive(Component, Debug, Clone, Copy)]
pub struct HitFlash {
    /// 剩余时间（真实秒）。
    pub remaining: f32,
    /// 总时长（用于算淡出比例）。
    pub total: f32,
    /// 闪白颜色（暴击偏暖）。
    pub color: Color,
}

impl HitFlash {
    /// 当前应显示的颜色：从闪白色淡回正常白。
    pub fn current_color(self) -> Color {
        let t = 1.0 - (self.remaining / self.total.max(f32::EPSILON)).clamp(0.0, 1.0);
        let alpha = 1.0 - t;
        let flash = self.color.to_srgba();
        Color::srgba(
            1.0 + (flash.red - 1.0) * alpha,
            1.0 + (flash.green - 1.0) * alpha,
            1.0 + (flash.blue - 1.0) * alpha,
            1.0,
        )
    }
}

/// 受击后仰（挂在 body 上，只影响显示）：沿"攻击者 → 目标"方向晃一下再归位。
///
/// 位置由 `units::update_unit_visuals` 叠加；本模块只负责挂/计时/移除。
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct HitRecoil {
    /// 已经过时间（真实秒）。
    pub(crate) elapsed: f32,
    /// 世界单位方向（背离攻击者；无来源时朝上）。
    pub(crate) dir: Vec2,
}

impl HitRecoil {
    pub(crate) fn progress(self) -> f32 {
        (self.elapsed / app_visuals::HIT_RECOIL_SECS).clamp(0.0, 1.0)
    }
}

/// 后仰方向：攻击者 → 目标的世界方向；自我伤害/缺来源时朝上。
fn recoil_direction(
    source: Option<Entity>,
    target: Entity,
    footprints: &Query<&Footprint>,
    projection: app_core::Projection,
) -> Vec2 {
    let Some(source) = source.filter(|source| *source != target) else {
        return Vec2::Y;
    };
    let (Ok(target_fp), Ok(source_fp)) = (footprints.get(target), footprints.get(source)) else {
        return Vec2::Y;
    };
    let delta = app_core::tile_to_world_in(target_fp.origin, projection)
        - app_core::tile_to_world_in(source_fp.origin, projection);
    if delta.length_squared() > f32::EPSILON {
        delta.normalize()
    } else {
        Vec2::Y
    }
}

/// 受击后仰计时；播完移除组件（重复命中会刷新，不会叠加）。
fn update_hit_recoil(
    mut commands: Commands,
    real: Res<Time<Real>>,
    mut recoils: Query<(Entity, &mut HitRecoil)>,
) {
    let dt = real.delta_secs();
    for (entity, mut recoil) in &mut recoils {
        recoil.elapsed += dt;
        if recoil.elapsed >= app_visuals::HIT_RECOIL_SECS {
            commands.entity(entity).try_remove::<HitRecoil>();
        }
    }
}

// ---------------------------------------------------------------------------
// 命中火花
// ---------------------------------------------------------------------------

/// 火花最大存活时间（秒）。
pub const SPARK_TTL_SECS: f32 = 0.22;
/// 每次命中生成的火花数（暴击更多）。
pub const SPARK_COUNT: usize = 3;

/// 命中火花：小方块粒子，向外飞散 + 减速 + 淡出。
#[derive(Component, Debug, Clone, Copy)]
pub struct HitSpark {
    /// 世界速度（像素/秒）。
    pub velocity: Vec2,
    pub age: f32,
    pub ttl: f32,
    pub color: Color,
}

/// 火花初速度方向（纯函数）：`index` 均匀分布在圆周上并带一点随机感。
pub fn spark_velocity(index: usize, seed: u32) -> Vec2 {
    let golden = 2.399_963_2_f32; // 黄金角：均匀散布不自聚
    let angle = (index as f32) * golden + (seed % 17) as f32 * 0.37;
    let speed = 70.0 + (seed % 41) as f32 * 1.6;
    Vec2::new(angle.cos(), angle.sin() * 0.75) * speed
}

/// 火花淡出颜色（纯函数）：`t` 0→1 从原色淡到透明。
pub fn spark_color(color: Color, t: f32) -> Color {
    let srgba = color.to_srgba();
    Color::srgba(
        srgba.red,
        srgba.green,
        srgba.blue,
        (1.0 - t.clamp(0.0, 1.0)).max(0.0),
    )
}

fn spawn_hit_sparks(
    mut commands: Commands,
    mut applied: MessageReader<DamageApplied>,
    visuals: Query<(&UnitVisual, &Transform)>,
    mut seed: Local<u32>,
) {
    for event in applied.read() {
        if !event.hit {
            continue;
        }
        let Some((_, transform)) = visuals
            .iter()
            .find(|(visual, _)| visual.unit == event.target && visual.kind == UnitVisualKind::Body)
        else {
            continue;
        };
        let origin = transform.translation.truncate() + Vec2::new(0.0, 4.0);
        let color = if event.crit {
            Color::srgb(1.0, 0.86, 0.30)
        } else {
            Color::srgb(1.0, 0.62, 0.32)
        };
        let count = if event.crit {
            SPARK_COUNT * 2
        } else {
            SPARK_COUNT
        };
        for index in 0..count {
            commands.spawn((
                HitSpark {
                    velocity: spark_velocity(index, *seed),
                    age: 0.0,
                    ttl: SPARK_TTL_SECS,
                    color,
                },
                Sprite::from_color(color, Vec2::splat(3.0)),
                Transform::from_xyz(origin.x, origin.y, crate::IMPACT_Z + 0.5),
                Name::new("hit_spark"),
            ));
        }
        *seed = seed.wrapping_add(1);
    }
}

fn update_hit_sparks(
    mut commands: Commands,
    real: Res<Time<Real>>,
    mut sparks: Query<(Entity, &mut HitSpark, &mut Transform, &mut Sprite)>,
) {
    let dt = real.delta_secs();
    for (entity, mut spark, mut transform, mut sprite) in &mut sparks {
        spark.age += dt;
        let t = (spark.age / spark.ttl).clamp(0.0, 1.0);
        transform.translation.x += spark.velocity.x * dt;
        transform.translation.y += spark.velocity.y * dt;
        // 空气阻力：越飞越慢。
        spark.velocity *= (-dt * 6.0).exp();
        sprite.color = spark_color(spark.color, t);
        let size = 3.0 * (1.0 - t * 0.6);
        sprite.custom_size = Some(Vec2::splat(size.max(1.0)));
        if spark.age >= spark.ttl {
            commands.entity(entity).despawn();
        }
    }
}

// ---------------------------------------------------------------------------
// 死亡爆散
// ---------------------------------------------------------------------------

/// 死亡碎片存活时间（秒）。
pub const DEATH_FRAGMENT_TTL: f32 = 0.55;
/// 敌方死亡碎片数（玩家死亡更多，强调"你死了"）。
pub const DEATH_FRAGMENT_COUNT: usize = 10;

/// 死亡碎片（表现实体，TTL 后回收）。
#[derive(Component, Debug, Clone, Copy)]
pub struct DeathFragment {
    pub velocity: Vec2,
    pub age: f32,
    pub ttl: f32,
    pub color: Color,
}

/// 死亡爆散初速度（纯函数，黄金角散布 + 比命中火花更快）。
pub fn death_fragment_velocity(index: usize, seed: u32, count: usize) -> Vec2 {
    let golden = 2.399_963_2_f32;
    let angle = (index as f32 / count.max(1) as f32) * std::f32::consts::TAU
        + (seed % 23) as f32 * 0.17
        + (index as f32) * golden * 0.12;
    let speed = 90.0 + (seed % 37) as f32 * 2.2;
    Vec2::new(angle.cos(), angle.sin() * 0.8) * speed
}

/// `UnitDefeated` → 爆散碎片 + 更强的屏幕震动。
fn feed_death_burst(
    mut commands: Commands,
    mut defeated: MessageReader<app_core::UnitDefeated>,
    projection: Res<app_core::Projection>,
    mut shake: ResMut<ScreenShake>,
    mut seed: Local<u32>,
) {
    for event in defeated.read() {
        let origin = app_core::tile_to_world_in(event.pos, *projection) + Vec2::new(0.0, 6.0);
        let color = if event.hostile {
            Color::srgb(0.95, 0.42, 0.28)
        } else {
            Color::srgb(0.55, 0.72, 1.0)
        };
        let count = if event.hostile {
            DEATH_FRAGMENT_COUNT
        } else {
            DEATH_FRAGMENT_COUNT * 2
        };
        // 玩家死亡：明显更重的一记震动。
        shake.add(if event.hostile { 1.2 } else { 2.4 });
        for index in 0..count {
            let size = 3.0 + (index % 3) as f32;
            commands.spawn((
                DeathFragment {
                    velocity: death_fragment_velocity(index, *seed, count),
                    age: 0.0,
                    ttl: DEATH_FRAGMENT_TTL,
                    color,
                },
                Sprite::from_color(color, Vec2::splat(size)),
                Transform::from_xyz(origin.x, origin.y, crate::IMPACT_Z + 0.6),
                Name::new("death_fragment"),
            ));
        }
        *seed = seed.wrapping_add(1);
    }
}

fn update_death_fragments(
    mut commands: Commands,
    real: Res<Time<Real>>,
    mut fragments: Query<(Entity, &mut DeathFragment, &mut Transform, &mut Sprite)>,
) {
    let dt = real.delta_secs();
    for (entity, mut fragment, mut transform, mut sprite) in &mut fragments {
        fragment.age += dt;
        let t = (fragment.age / fragment.ttl).clamp(0.0, 1.0);
        transform.translation.x += fragment.velocity.x * dt;
        transform.translation.y += fragment.velocity.y * dt;
        // 重力下坠 + 阻力，碎片"砸下去"而不是飘走。
        fragment.velocity.y -= 260.0 * dt;
        fragment.velocity *= (-dt * 3.5).exp();
        sprite.color = spark_color(fragment.color, t);
        sprite.custom_size = Some(Vec2::splat((4.0 * (1.0 - t)).max(1.0)));
        if fragment.age >= fragment.ttl {
            commands.entity(entity).despawn();
        }
    }
}

/// 表现层反馈插件（只挂窗口版；headless 不需要相机/闪白）。
pub struct FeedbackPlugin;

impl Plugin for FeedbackPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ScreenShake>()
            .add_message::<app_core::UnitDefeated>()
            .add_systems(
                Update,
                (
                    feed_screen_shake,
                    update_camera_shake.in_set(crate::CameraSet::Apply),
                    feed_hit_flash,
                    update_hit_flash,
                    update_hit_recoil,
                    spawn_hit_sparks,
                    update_hit_sparks,
                    feed_death_burst,
                    update_death_fragments,
                    feed_lethal_saved,
                ),
            );
    }
}

/// `LethalSaved`（九命）→ 金色爆闪 + 强震动：这一下"本来该死"。
fn feed_lethal_saved(
    mut commands: Commands,
    mut saved: MessageReader<LethalSaved>,
    projection: Res<app_core::Projection>,
    mut shake: ResMut<ScreenShake>,
    units: Query<&Footprint>,
    mut seed: Local<u32>,
) {
    for event in saved.read() {
        *seed = seed.wrapping_add(1);
        shake.add(2.0);
        let Some(footprint) = units.get(event.unit).ok() else {
            continue;
        };
        let origin =
            app_core::tile_to_world_in(footprint.origin, *projection) + Vec2::new(0.0, 6.0);
        // 金色火花环：NINE LIVES 的"擦身而过"演出。
        for index in 0..14 {
            let velocity = death_fragment_velocity(index, *seed, 14) * 0.7;
            commands.spawn((
                HitSpark {
                    velocity,
                    age: 0.0,
                    ttl: SPARK_TTL_SECS * 2.0,
                    color: Color::srgb(1.0, 0.88, 0.35),
                },
                Sprite {
                    color: Color::srgb(1.0, 0.88, 0.35),
                    custom_size: Some(Vec2::splat(3.0)),
                    ..default()
                },
                Transform::from_xyz(origin.x, origin.y, crate::layer_z(origin.y) + 1.0),
            ));
        }
    }
}

/// `DamageApplied` → 震动强度。
fn feed_screen_shake(mut shake: ResMut<ScreenShake>, mut applied: MessageReader<DamageApplied>) {
    for event in applied.read() {
        if !event.hit {
            shake.add(0.12);
        } else if event.crit {
            shake.add(1.0);
        } else {
            shake.add(0.45);
        }
    }
}

/// 震动衰减 + 写相机偏移（基准中心由 `camera::follow_player_camera` 每帧写入）。
fn update_camera_shake(
    real: Res<Time<Real>>,
    mut shake: ResMut<ScreenShake>,
    base: Res<crate::CameraBase>,
    mut cameras: Query<&mut Transform, With<Camera2d>>,
) {
    let dt = real.delta_secs();
    shake.clock += dt;
    shake.strength = decay_strength(shake.strength, dt);
    let offset = shake_offset(shake.clock, shake.strength);
    for mut transform in &mut cameras {
        transform.translation.x = base.0.x + offset.x;
        transform.translation.y = base.0.y + offset.y;
    }
}

/// `DamageApplied` → 给目标的身体表现实体挂/刷新 `HitFlash` + `HitRecoil`。
fn feed_hit_flash(
    mut commands: Commands,
    mut applied: MessageReader<DamageApplied>,
    projection: Res<app_core::Projection>,
    mut visuals: Query<(Entity, &UnitVisual, &mut Sprite), Without<crate::units::DeathFade>>,
    footprints: Query<&Footprint>,
) {
    for event in applied.read() {
        if !event.hit {
            continue;
        }
        let color = if event.crit {
            Color::srgb(1.0, 0.86, 0.35)
        } else {
            Color::srgb(1.0, 0.62, 0.52)
        };
        let total = if event.crit {
            CRIT_FLASH_SECS
        } else {
            HIT_FLASH_SECS
        };
        let dir = recoil_direction(event.source, event.target, &footprints, *projection);
        for (entity, visual, mut sprite) in &mut visuals {
            if visual.unit != event.target || visual.kind != UnitVisualKind::Body {
                continue;
            }
            sprite.color = color;
            commands.entity(entity).insert(HitFlash {
                remaining: total,
                total,
                color,
            });
            // 重复命中刷新计时（不是再叠一层后仰）。
            commands
                .entity(entity)
                .try_insert(HitRecoil { elapsed: 0.0, dir });
        }
    }
}

/// 闪白淡出；结束时恢复原色并移除组件（重复命中会刷新）。
fn update_hit_flash(
    mut commands: Commands,
    real: Res<Time<Real>>,
    mut flashes: Query<(Entity, &mut HitFlash, &mut Sprite), Without<crate::units::DeathFade>>,
) {
    let dt = real.delta_secs();
    for (entity, mut flash, mut sprite) in &mut flashes {
        flash.remaining -= dt;
        if flash.remaining <= 0.0 {
            sprite.color = Color::WHITE;
            commands.entity(entity).remove::<HitFlash>();
            continue;
        }
        sprite.color = flash.current_color();
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{
        CRIT_FLASH_SECS, HitFlash, SHAKE_MAX, ScreenShake, death_fragment_velocity, decay_strength,
        shake_offset,
    };

    #[test]
    fn zero_strength_means_zero_offset() {
        assert_eq!(shake_offset(1.23, 0.0), Vec2::ZERO);
        assert_eq!(shake_offset(1.23, f32::NAN), Vec2::ZERO);
    }

    #[test]
    fn offset_scales_with_strength() {
        let weak = shake_offset(0.37, 0.5).length();
        let strong = shake_offset(0.37, 1.5).length();
        assert!(weak > 0.0, "有强度就应有偏移");
        assert!((strong / weak - 3.0).abs() < 1e-3, "偏移与强度线性");
    }

    #[test]
    fn strength_decays_monotonically_to_zero() {
        let mut strength = 1.0;
        for _ in 0..30 {
            let next = decay_strength(strength, 1.0 / 60.0);
            assert!(next <= strength, "衰减必须单调不增");
            strength = next;
        }
        assert!(strength < 0.02, "0.5s 后应基本归位，实际 {strength}");
        assert_eq!(decay_strength(0.0, 0.016), 0.0);
    }

    #[test]
    fn shake_clamps_at_max() {
        let mut shake = ScreenShake::default();
        for _ in 0..10 {
            shake.add(1.0);
        }
        assert_eq!(shake.strength, SHAKE_MAX, "多次震动应封顶");
        shake.add(f32::NAN);
        assert_eq!(shake.strength, SHAKE_MAX, "非有限值应忽略");
    }

    #[test]
    fn hit_flash_fades_back_to_white() {
        let flash = HitFlash {
            remaining: CRIT_FLASH_SECS,
            total: CRIT_FLASH_SECS,
            color: Color::srgb(1.0, 0.86, 0.35),
        };
        let start = flash.current_color().to_srgba();
        assert!((start.green - 0.86).abs() < 1e-3, "起始为闪白色");

        let faded = HitFlash {
            remaining: CRIT_FLASH_SECS * 0.01,
            ..flash
        }
        .current_color()
        .to_srgba();
        assert!((faded.green - 1.0).abs() < 0.02, "结束接近正常白");
    }

    #[test]
    fn death_fragments_fly_outward_and_differ_by_count() {
        let a = death_fragment_velocity(0, 3, 10);
        let b = death_fragment_velocity(5, 3, 10);
        assert!(a.length() > 50.0 && b.length() > 50.0, "碎片要有初速");
        assert_ne!(a, b, "不同索引方向不同");
        // 碎片数不同 → 同一索引的角度不同（玩家死亡更密）。
        let player = death_fragment_velocity(5, 3, 20);
        assert_ne!(b, player);
    }
}
