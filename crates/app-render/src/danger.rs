//! 敌人"打哪一格"预警：前摇期间把技能的命中格高亮成半透明危险区。
//!
//! 半即时战斗的决策核心是"读招"：敌人头顶有倒计时（何时），脚下有进度圈（多急），
//! 但**打哪里**只靠数字读不出来。本模块用 `combat-rules` 的同一套形状逻辑
//! （[`shape_tiles`]）算出命中格，在格面上铺半透明色块：
//!
//! | 情况 | 表现 |
//! |---|---|
//! | 普通范围 | 橙红半透明，越接近出手越实（alpha 0.10 → 0.32） |
//! | 玩家站在命中格里 | 更红的实块（alpha 0.20 → 0.55），提示"这一下会打到你" |
//! | 单体技能 | 只亮目标格 |
//!
//! 只读 `CastState` / 天赋参数 / 位置，**不写任何玩法状态**；动作结束后自动回收。

use bevy::prelude::*;

use app_visuals::VisualAssets;
use combat_rules::action::ActionOf;
use combat_rules::combat::cast::{CastPhase, CastState};
use combat_rules::combat::projectile::{shape_tiles, targeting_with_radius_bonus};
use combat_rules::components::{Facing, Faction};
use content_data::loaders::variant_loader::VariantAsset;
use spatial::{Footprint, TilePos};
use talent::TalentParts;

use crate::cast_fx::windup_progress;
use crate::{TILE, tile_to_world};

/// 危险格 z：盖在地面之上、单位之下（地面 -10、单位约 0）。
pub(crate) const DANGER_Z: f32 = -1.0;
/// 危险格基础尺寸（格比例）：留一点缝，看得出格子边界。
const DANGER_TILE_SCALE: f32 = 0.86;

/// 一块危险格（表现实体，键 = 哪个 action 的哪一格）。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DangerTile {
    /// 来源 action 实体。
    pub action: Entity,
    /// 覆盖的格子。
    pub pos: TilePos,
}

/// 危险格颜色（纯函数）：越接近出手越实；玩家会被打中时更红更亮。
pub fn danger_color(progress: f32, targets_player: bool) -> Color {
    // 坏数据（NaN）按"刚开始"处理，避免颜色变成 NaN 导致整块消失。
    let t = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if targets_player {
        Color::srgba(1.0, 0.20, 0.14, 0.20 + 0.35 * t)
    } else {
        Color::srgba(1.0, 0.42 + 0.28 * (1.0 - t), 0.18, 0.10 + 0.22 * t)
    }
}

/// 危险格边长（纯函数）：随前摇进度略微放大（0.86 → 0.94 格）。
pub fn danger_tile_side(progress: f32) -> f32 {
    let t = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    TILE * (DANGER_TILE_SCALE + 0.08 * t)
}

/// 每帧同步危险格：新出现的生成、已有的刷新颜色/大小、消失的回收。
pub fn sync_danger_tiles(
    mut commands: Commands,
    time: Res<Time<Fixed>>,
    casts: Query<(Entity, &ActionOf, &CastState)>,
    factions: Query<&Faction>,
    footprints: Query<&Footprint>,
    talents: Query<TalentParts>,
    variants: Res<Assets<VariantAsset>>,
    players: Query<&Footprint, With<app_core::Player>>,
    visuals: Res<VisualAssets>,
    mut existing: Query<(Entity, &DangerTile, &mut Sprite, &mut Transform)>,
) {
    let now = time.elapsed();
    let player_pos = players.single().ok().map(|footprint| footprint.origin);

    // ① 本帧应亮哪些格：`(action, tile) -> (progress, 是否打到玩家)`。
    let mut wanted: std::collections::HashMap<(Entity, TilePos), (f32, bool)> =
        std::collections::HashMap::new();
    for (action, action_of, cast) in &casts {
        if cast.phase != CastPhase::Windup {
            continue;
        }
        if !factions
            .get(action_of.0)
            .is_ok_and(|faction| *faction == Faction::Hostile)
        {
            continue;
        }
        let Some(talent) = cast.talent else {
            continue;
        };
        let Ok(parts) = talents.get(talent) else {
            continue;
        };
        // 变体可能扩大范围（与命中结算同一套规则）。
        let mut targeting = parts.targeting_spec();
        if let Some(variant) = cast
            .variant
            .as_ref()
            .and_then(|handle| variants.get(handle))
        {
            targeting = targeting_with_radius_bonus(targeting, variant.radius_bonus);
        }
        // 中心：与 `talent_effect_system` 一致（目标位置 → `target_pos` → 施法者位置）。
        let center = cast
            .target_pos
            .or_else(|| {
                cast.target
                    .and_then(|target| footprints.get(target).ok().map(|f| f.origin))
            })
            .or_else(|| footprints.get(action_of.0).ok().map(|f| f.origin));
        let Some(center) = center else {
            continue;
        };
        let progress = windup_progress(now, cast.started_at, cast.windup);
        // 形状朝向与结算链路一致：施法者位置 → 落点；缺失时退回默认朝向。
        let facing = footprints.get(action_of.0).map_or_else(
            |_| Facing::default(),
            |footprint| Facing::towards(footprint.origin, center),
        );
        for pos in shape_tiles(targeting, center, facing) {
            let hits_player = player_pos == Some(pos);
            let entry = wanted
                .entry((action, pos))
                .or_insert((progress, hits_player));
            entry.0 = entry.0.max(progress);
            entry.1 |= hits_player;
        }
    }

    // ② 已有实体：仍需要就刷新，不需要就回收。
    let mut seen: std::collections::HashSet<(Entity, TilePos)> = std::collections::HashSet::new();
    for (entity, tile, mut sprite, mut transform) in &mut existing {
        let key = (tile.action, tile.pos);
        let Some(&(progress, hits_player)) = wanted.get(&key) else {
            commands.entity(entity).despawn();
            continue;
        };
        seen.insert(key);
        let side = danger_tile_side(progress);
        sprite.custom_size = Some(Vec2::new(side * 2.0, side));
        sprite.color = danger_color(progress, hits_player);
        let world = tile_to_world(tile.pos);
        transform.translation = Vec3::new(world.x, world.y, DANGER_Z);
    }

    // ③ 新出现的格：生成半透明色块。
    for ((action, pos), (progress, hits_player)) in wanted {
        if seen.contains(&(action, pos)) {
            continue;
        }
        let world = tile_to_world(pos);
        let side = danger_tile_side(progress);
        commands.spawn((
            DangerTile { action, pos },
            Sprite {
                image: visuals.diamond.clone(),
                color: danger_color(progress, hits_player),
                custom_size: Some(Vec2::new(side * 2.0, side)),
                ..default()
            },
            Transform::from_xyz(world.x, world.y, DANGER_Z),
            Name::new("danger_tile"),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::{danger_color, danger_tile_side};
    use crate::TILE;

    #[test]
    fn danger_gets_solid_as_cast_completes() {
        let early = danger_color(0.0, false).to_srgba().alpha;
        let mid = danger_color(0.5, false).to_srgba().alpha;
        let late = danger_color(1.0, false).to_srgba().alpha;
        assert!(
            early < mid && mid < late,
            "alpha 应随前摇增大：{early} {mid} {late}"
        );
        assert!(late < 0.5, "普通范围不应糊住画面");
    }

    #[test]
    fn player_tile_is_redder_and_stronger() {
        let normal = danger_color(0.6, false).to_srgba();
        let dangerous = danger_color(0.6, true).to_srgba();
        assert!(dangerous.alpha > normal.alpha, "打中玩家时更实");
        assert!(dangerous.green < normal.green, "打中玩家时更红");
        assert!(
            danger_color(f32::NAN, false).to_srgba().alpha > 0.0,
            "坏进度也不应变成负 alpha（clamp 兜底）"
        );
    }

    #[test]
    fn tile_side_grows_with_progress() {
        assert!(danger_tile_side(0.0) < danger_tile_side(1.0));
        assert!(danger_tile_side(0.0) > TILE * 0.8);
        assert!(danger_tile_side(1.0) <= TILE);
    }
}
