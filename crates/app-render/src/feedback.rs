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
use content::combat::systems::DamageApplied;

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

/// 表现层反馈插件（只挂窗口版；headless 不需要相机/闪白）。
pub struct FeedbackPlugin;

impl Plugin for FeedbackPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ScreenShake>().add_systems(
            Update,
            (
                feed_screen_shake,
                update_camera_shake,
                feed_hit_flash,
                update_hit_flash,
            ),
        );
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

/// 震动衰减 + 写相机偏移（相机基准位置 = 场地中心）。
fn update_camera_shake(
    real: Res<Time<Real>>,
    mut shake: ResMut<ScreenShake>,
    mut cameras: Query<&mut Transform, With<Camera2d>>,
) {
    let dt = real.delta_secs();
    shake.clock += dt;
    shake.strength = decay_strength(shake.strength, dt);
    let offset = shake_offset(shake.clock, shake.strength);
    let base = crate::camera_center();
    for mut transform in &mut cameras {
        transform.translation.x = base.x + offset.x;
        transform.translation.y = base.y + offset.y;
    }
}

/// `DamageApplied` → 给目标的身体表现实体挂/刷新 `HitFlash`。
fn feed_hit_flash(
    mut commands: Commands,
    mut applied: MessageReader<DamageApplied>,
    mut visuals: Query<(Entity, &UnitVisual, &mut Sprite)>,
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
        }
    }
}

/// 闪白淡出；结束时恢复原色并移除组件（重复命中会刷新）。
fn update_hit_flash(
    mut commands: Commands,
    real: Res<Time<Real>>,
    mut flashes: Query<(Entity, &mut HitFlash, &mut Sprite)>,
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

    use super::{CRIT_FLASH_SECS, HitFlash, SHAKE_MAX, ScreenShake, decay_strength, shake_offset};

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
}
