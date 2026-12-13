//! 环境氛围粒子（表现层）：让状态与地表"活起来"。
//!
//! | 来源 | 粒子 |
//! |---|---|
//! | 带电地表（`Surface` 元素 = charged） | 青色小电弧向上迸出 |
//! | 燃烧中的单位 | 橙色余烬上飘 |
//! | 濡湿中的单位 | 蓝色水滴下坠 |
//! | 冻结中的单位 | 冰白碎屑（缓慢上浮） |
//!
//! 性能约束：每 [`AMBIENT_INTERVAL`] 秒才批量生成一次，且每批有 [`AMBIENT_BUDGET`] 上限；
//! 粒子复用 `HitSpark` 的推进/淡出/回收系统（本模块只负责"什么时候、在哪里、什么颜色"）。

use bevy::prelude::*;
use combat_rules::combat::surface::Surface;
use combat_rules::effects::{EffectInstance, Effects};
use content_data::loaders::effect_loader::EffectAsset;
use content_data::loaders::surface_loader::SurfaceAsset;
use spatial::Footprint;

use crate::IMPACT_Z;
use crate::feedback::HitSpark;
use app_core::{Projection, tile_to_world_in};

/// 环境粒子刷新间隔（秒）。
pub const AMBIENT_INTERVAL: f32 = 0.22;
/// 每批最多生成多少粒子（防止大场面刷爆）。
pub const AMBIENT_BUDGET: usize = 24;
/// 带电地表电弧在格中心之上的抬升（世界像素，贴地薄薄一层）。
const SURFACE_ARC_LIFT: f32 = 6.0;
/// 单位状态粒子的横向抖动半宽与抬升（世界像素，相对脚底）。
const UNIT_FX_SPREAD: f32 = 10.0;
const UNIT_FX_LIFT: f32 = 18.0;

/// 环境粒子计时器。
#[derive(Resource, Default)]
struct AmbientClock {
    accumulator: f32,
    tick: u32,
}

/// 状态 id → 环境粒子的颜色（纯函数；不在表里的状态没有氛围粒子）。
pub fn ambient_effect_color(effect_id: &str) -> Option<Color> {
    match effect_id {
        "burning" => Some(Color::srgba(1.0, 0.58, 0.22, 0.9)),
        "wet" => Some(Color::srgba(0.42, 0.70, 1.0, 0.85)),
        "frozen" => Some(Color::srgba(0.75, 0.92, 1.0, 0.85)),
        _ => None,
    }
}

/// 粒子初速度（纯函数）：`seed`/`index` 决定散布，向上脉冲或下落。
pub fn ambient_velocity(kind: AmbientKind, tick: u32, index: usize) -> Vec2 {
    let jitter = ((tick.wrapping_mul(37).wrapping_add(index as u32 * 11)) % 21) as f32 / 21.0;
    let spread = (jitter - 0.5) * 34.0;
    match kind {
        AmbientKind::Ember => Vec2::new(spread, 26.0 + jitter * 22.0),
        AmbientKind::Droplet => Vec2::new(spread * 0.5, -30.0 - jitter * 18.0),
        AmbientKind::Arc => Vec2::new(spread, 14.0 + jitter * 20.0),
        AmbientKind::Frost => Vec2::new(spread * 0.4, 8.0 + jitter * 10.0),
    }
}

/// 粒子种类（只影响速度形状与大小）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmbientKind {
    Ember,
    Droplet,
    Arc,
    Frost,
}

impl AmbientKind {
    /// 粒子尺寸（像素）。
    pub fn size(self) -> Vec2 {
        match self {
            AmbientKind::Ember => Vec2::new(2.0, 3.0),
            AmbientKind::Droplet => Vec2::splat(2.0),
            AmbientKind::Arc => Vec2::new(1.0, 4.0),
            AmbientKind::Frost => Vec2::splat(2.0),
        }
    }

    /// 粒子存活时间（秒）。
    pub fn ttl(self) -> f32 {
        match self {
            AmbientKind::Ember => 0.55,
            AmbientKind::Droplet => 0.45,
            AmbientKind::Arc => 0.30,
            AmbientKind::Frost => 0.65,
        }
    }
}

/// 每 [`AMBIENT_INTERVAL`] 秒扫描一次地表/状态，撒一批环境粒子。
fn tick_ambient_fx(
    time: Res<Time>,
    mut clock: ResMut<AmbientClock>,
    mut commands: Commands,
    projection: Res<Projection>,
    surfaces: Query<&Surface>,
    surface_assets: Res<Assets<SurfaceAsset>>,
    units: Query<(&Footprint, &Effects)>,
    instances: Query<&EffectInstance>,
    effect_assets: Res<Assets<EffectAsset>>,
) {
    clock.accumulator += time.delta_secs();
    if clock.accumulator < AMBIENT_INTERVAL {
        return;
    }
    clock.accumulator = 0.0;
    clock.tick = clock.tick.wrapping_add(1);
    let tick = clock.tick;
    let mut budget = AMBIENT_BUDGET;
    let mut index = 0usize;

    // 带电地表：青色电弧（每个地表本批最多 1 个）。
    for surface in &surfaces {
        if budget == 0 {
            return;
        }
        let Some(asset) = surface_assets.get(&surface.asset) else {
            continue;
        };
        let (kind, color) = match asset.element.as_str() {
            "charged" => (AmbientKind::Arc, Color::srgba(0.55, 0.90, 1.0, 0.9)),
            "fire" => (AmbientKind::Ember, Color::srgba(1.0, 0.55, 0.20, 0.9)),
            _ => continue,
        };
        let world = tile_to_world_in(surface.pos, *projection);
        spawn_ambient(
            &mut commands,
            kind,
            world + Vec2::new(0.0, SURFACE_ARC_LIFT),
            ambient_velocity(kind, tick, index),
            color,
        );
        budget -= 1;
        index += 1;
    }

    // 单位状态：燃烧余烬 / 濡湿水滴 / 冻结碎屑。
    for (footprint, effects) in &units {
        if budget == 0 {
            return;
        }
        let world = tile_to_world_in(footprint.origin, *projection);
        for effect in effects.collection() {
            let Ok(instance) = instances.get(*effect) else {
                continue;
            };
            let Some(asset) = effect_assets.get(&instance.effect) else {
                continue;
            };
            let Some(color) = ambient_effect_color(&asset.id) else {
                continue;
            };
            let kind = match asset.id.as_str() {
                "burning" => AmbientKind::Ember,
                "wet" => AmbientKind::Droplet,
                "frozen" => AmbientKind::Frost,
                _ => continue,
            };
            let jitter = ((tick.wrapping_add(index as u32) * 29) % 17) as f32 / 17.0;
            let offset = Vec2::new((jitter - 0.5) * UNIT_FX_SPREAD * 2.0, UNIT_FX_LIFT);
            spawn_ambient(
                &mut commands,
                kind,
                world + offset,
                ambient_velocity(kind, tick, index),
                color,
            );
            budget -= 1;
            index += 1;
            if budget == 0 {
                return;
            }
        }
    }
}

/// 生成一个环境粒子（复用 `HitSpark` 的推进/淡出/回收）。
fn spawn_ambient(
    commands: &mut Commands,
    kind: AmbientKind,
    pos: Vec2,
    velocity: Vec2,
    color: Color,
) {
    commands.spawn((
        HitSpark {
            velocity,
            age: 0.0,
            ttl: kind.ttl(),
            color,
        },
        Sprite {
            color,
            custom_size: Some(kind.size()),
            ..default()
        },
        Transform::from_xyz(pos.x, pos.y, IMPACT_Z - 0.3),
        Name::new("ambient_particle"),
    ));
}

/// 环境氛围插件（只挂窗口版）。
pub struct AmbientFxPlugin;

impl Plugin for AmbientFxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AmbientClock>()
            .add_systems(Update, tick_ambient_fx);
    }
}

#[cfg(test)]
mod tests {
    use super::{AmbientKind, ambient_effect_color, ambient_velocity};

    #[test]
    fn ambient_colors_only_for_living_statuses() {
        assert!(ambient_effect_color("burning").is_some());
        assert!(ambient_effect_color("wet").is_some());
        assert_ne!(ambient_effect_color("burning"), ambient_effect_color("wet"));
        assert!(ambient_effect_color("focus").is_none());
        assert!(ambient_effect_color("unknown").is_none());
    }

    #[test]
    fn ambient_velocities_point_the_right_way() {
        for kind in [
            AmbientKind::Ember,
            AmbientKind::Droplet,
            AmbientKind::Arc,
            AmbientKind::Frost,
        ] {
            let velocity = ambient_velocity(kind, 7, 3);
            assert!(velocity.is_finite(), "{kind:?} 速度应为有限值");
            assert!(velocity.length() < 120.0, "{kind:?} 速度不应过冲");
        }
        assert!(ambient_velocity(AmbientKind::Ember, 1, 1).y > 0.0);
        assert!(ambient_velocity(AmbientKind::Droplet, 1, 1).y < 0.0);
        // 同参数确定性（回放/测试稳定）。
        assert_eq!(
            ambient_velocity(AmbientKind::Ember, 9, 2),
            ambient_velocity(AmbientKind::Ember, 9, 2)
        );
    }
}
