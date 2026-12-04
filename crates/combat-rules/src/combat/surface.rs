//! 地表运行时：生成 / 到期清理 / 元素反应（S6b）。
//!
//! 地表是**环境层实体**：每格一个 `Surface` 实体，带 `ExpiresAt` 自动到期；
//! 元素（伤害类型 id）命中地表时按资产配置做反应：
//!
//! - `convert_to`：把原地表换成另一种（水 → 带电地表）；
//! - `apply_effect`：给范围内单位施加状态（濡湿）；
//!
//! 与触发层（S3）分工：Trigger 监听"谁做了什么"，本模块只看"伤害元素落在了什么地表上"。

use bevy::prelude::*;
use combat::time::{Deadline, Expired, ExpiresAt};
use content_data::loaders::damage_loader::DamageTypeAsset;
use content_data::loaders::surface_loader::SurfaceAsset;
use spatial::{Footprint, TilePos};
use value::Milli;

use crate::combat::systems::{ApplyEffect, DamageEvent};
use crate::skill::effect::{DamageEffect, Effect, StatusApply};
use content_data::loaders::damage_loader::PowerKind;

/// 地表发生元素反应（表现层消费：转化闪光/电火花）。
#[derive(Message, Debug, Clone, Copy)]
pub struct SurfaceReacted {
    pub pos: TilePos,
    /// 是否发生了地表转化。
    pub converted: bool,
}

/// 地表的周期伤害计时器（有 `hazard` 的地表才有）。
#[derive(Component, Debug, Clone, Copy)]
pub struct SurfaceHazardTimer {
    /// 距下一次 tick 还有多少秒。
    pub remaining: f32,
}

/// 一格地表（每格一个实体）。
#[derive(Component, Debug, Clone)]
pub struct Surface {
    pub asset: Handle<SurfaceAsset>,
    /// 所在格（冗余；渲染/反应直接读它，不再查 `Footprint`）。
    pub pos: TilePos,
}

/// 在 `center` 周围（切比雪夫半径 `radius`）铺地表，返回生成的格数。
///
/// 已存在同格地表时先清掉旧的（新地表覆盖），避免同格多个覆盖层。
pub fn spawn_surfaces(
    commands: &mut Commands,
    assets: &Assets<SurfaceAsset>,
    existing: &[(Entity, &Surface)],
    now: core::time::Duration,
    asset: &Handle<SurfaceAsset>,
    center: TilePos,
    radius: u8,
) -> usize {
    let Some(data) = assets.get(asset) else {
        return 0;
    };
    let radius = i32::from(radius);
    let mut spawned = 0;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let pos = TilePos::new(center.x + dx, center.y + dy);
            // 覆盖：同格旧地表先移除。
            for (entity, surface) in existing {
                if surface.pos == pos {
                    commands.entity(*entity).despawn();
                }
            }
            let mut entity = commands.spawn(Surface {
                asset: asset.clone(),
                pos,
            });
            if data.duration > 0.0 {
                let duration = core::time::Duration::from_secs_f32(data.duration);
                entity.insert((
                    ExpiresAt::after(now, duration),
                    Deadline::after(now, duration),
                ));
            }
            if let Some(hazard) = &data.hazard {
                entity.insert(SurfaceHazardTimer {
                    remaining: hazard.interval,
                });
            }
            spawned += 1;
        }
    }
    spawned
}

/// 到期清理：`expire_deadlines` 打上 `Expired` 后 despawn。
pub fn cleanup_expired_surfaces(
    mut commands: Commands,
    surfaces: Query<Entity, (With<Surface>, With<Expired>)>,
) {
    for entity in &surfaces {
        commands.entity(entity).despawn();
    }
}

/// 危险地表周期伤害：站在火焰/带电地表上的单位按资产配置掉血（环境伤害）。
///
/// 计时用固定步长，与其它内容系统同一套节奏；同一格多个单位都会被 tick 到。
pub fn surface_hazard_system(
    time: Res<Time<Fixed>>,
    surface_assets: Res<Assets<SurfaceAsset>>,
    mut surfaces: Query<(&Surface, &mut SurfaceHazardTimer)>,
    footprints: Query<(Entity, &Footprint)>,
    mut damage: MessageWriter<DamageEvent>,
    mut effects: MessageWriter<ApplyEffect>,
) {
    let dt = time.delta_secs();
    for (surface, mut timer) in &mut surfaces {
        let Some(data) = surface_assets.get(&surface.asset) else {
            continue;
        };
        let Some(hazard) = &data.hazard else {
            continue;
        };
        timer.remaining -= dt;
        if timer.remaining > 0.0 {
            continue;
        }
        // 保持节拍：把剩余时间回卷一个间隔（多个间隔只补发一次，避免爆发）。
        timer.remaining += hazard.interval.max(0.05);
        for (entity, footprint) in &footprints {
            if footprint.origin != surface.pos {
                continue;
            }
            damage.write(DamageEvent {
                source: None,
                target: entity,
                amount: Milli::from_int(hazard.damage),
                damage_type: Some(hazard.damage_type.clone()),
                is_attack: false,
                ignores_cover: true,
            });
            if let Some(effect) = &hazard.apply_effect {
                effects.write(ApplyEffect {
                    target: entity,
                    effect: effect.clone(),
                    stacks: hazard.stacks,
                    power: Milli::from_int(500),
                    kind: PowerKind::Spell,
                });
            }
        }
    }
}
/// 元素反应：伤害命中带反应配置的地表 → 转化 + 范围施加效果。
///
/// 同一伤害只触发一次（命中格上的第一个匹配反应）。
pub fn surface_reaction_system(
    mut events: MessageReader<DamageEvent>,
    damage_types: Res<Assets<DamageTypeAsset>>,
    surface_assets: Res<Assets<SurfaceAsset>>,
    surfaces: Query<(Entity, &Surface)>,
    footprints: Query<(Entity, &Footprint)>,
    mut commands: Commands,
    mut effects: MessageWriter<Effect>,
    mut reacted: MessageWriter<SurfaceReacted>,
) {
    for event in events.read() {
        let Some(damage_type) = event
            .damage_type
            .as_ref()
            .and_then(|handle| damage_types.get(handle))
        else {
            continue;
        };
        let Ok((_target_entity, footprint)) = footprints.get(event.target) else {
            continue;
        };
        let hit_pos = footprint.origin;

        let Some((surface_entity, surface)) =
            surfaces.iter().find(|(_, surface)| surface.pos == hit_pos)
        else {
            continue;
        };
        let Some(data) = surface_assets.get(&surface.asset) else {
            continue;
        };
        let Some(reaction) = data.reaction_for(&damage_type.id) else {
            continue;
        };

        // ① 清除：只让原地表消失（不转化）。
        if reaction.clear && reaction.convert_to.is_none() {
            commands.entity(surface_entity).despawn();
        }
        // ① 爆发伤害：给半径内所有单位（油火爆炸等）。
        if let Some(burst) = &reaction.damage
            && burst.amount > 0
        {
            let radius = i32::from(reaction.radius);
            for (entity, unit_footprint) in &footprints {
                let pos = unit_footprint.origin;
                if (pos.x - hit_pos.x).abs() <= radius && (pos.y - hit_pos.y).abs() <= radius {
                    // 走 Effect 通道（本系统已经在读 DamageEvent，直接写会 Res/ResMut 冲突）。
                    effects.write(Effect::Damage(DamageEffect {
                        source: None,
                        target: entity,
                        amount: Milli::from_int(burst.amount),
                        damage_type: Some(burst.damage_type.clone()),
                        is_attack: false,
                        ignores_cover: true,
                    }));
                }
            }
        }
        // ② 转化：替换命中格地表（半径内也铺新地表）。
        if let Some(convert_to) = &reaction.convert_to
            && let Some(converted) = surface_assets.get(convert_to)
        {
            commands.entity(surface_entity).despawn();
            let existing: Vec<(Entity, &Surface)> = surfaces
                .iter()
                .filter(|(entity, _)| *entity != surface_entity)
                .collect();
            let _ = converted;
            spawn_surfaces(
                &mut commands,
                &surface_assets,
                &existing,
                core::time::Duration::ZERO,
                convert_to,
                hit_pos,
                reaction.radius,
            );
        }

        reacted.write(SurfaceReacted {
            pos: hit_pos,
            converted: reaction.convert_to.is_some() || reaction.clear,
        });

        // ③ 施加状态：范围内所有单位（含目标）。
        if let Some(effect) = &reaction.apply_effect {
            let radius = i32::from(reaction.radius);
            for (entity, unit_footprint) in &footprints {
                let pos = unit_footprint.origin;
                if (pos.x - hit_pos.x).abs() <= radius && (pos.y - hit_pos.y).abs() <= radius {
                    effects.write(Effect::ApplyStatus(StatusApply {
                        target: entity,
                        power: Milli::from_int(500),
                        kind: PowerKind::Spell,
                        effect: effect.clone(),
                        stacks: reaction.stacks.max(1),
                    }));
                }
            }
        }
    }
}

/// 地表是否在给定格（测试/上层查询用）。
pub fn surface_at<'a>(
    surfaces: impl Iterator<Item = &'a Surface>,
    pos: TilePos,
) -> Option<&'a Surface> {
    surfaces.into_iter().find(|surface| surface.pos == pos)
}
