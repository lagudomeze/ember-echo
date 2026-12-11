//! `CastActivated` → 伤害/状态消息：天赋自带的 applies 与变体的额外效果。

use bevy::asset::Handle;
use bevy::prelude::*;
use combat::{DerivedView, Health};
use resource::PoolView;
use spatial::{Footprint, TilePos};
use value::Milli;

use crate::attributes::Level;
use crate::combat::cast::CastActivated;
use crate::combat::projectile::{
    DEFAULT_RINGS, HitCandidate, resolve_target_hits, spawn_projectile,
};
use crate::combat::talent_instance::TalentLevel;
use crate::components::{Facing, Faction};
use crate::skill::execution::{ExecutionContext, execute_root, hp_percent};
use content_data::loaders::damage_loader::{DamageTypeAsset, PowerKind};
use content_data::loaders::effect_loader::EffectAsset;
use content_data::loaders::variant_loader::VariantAsset;
use talent::{TalentKind, TalentParts, Targeting};

use super::scale_amount;

/// 结算中心：优先目标格，其次目标实体所在格，最后施法者所在格。
fn resolution_center(event: &CastActivated, footprints: &Query<&Footprint>) -> Option<TilePos> {
    event
        .target_pos
        .or_else(|| {
            event
                .target
                .and_then(|target| footprints.get(target).ok().map(|f| f.origin))
        })
        .or_else(|| {
            footprints
                .get(event.actor)
                .ok()
                .map(|footprint| footprint.origin)
        })
}

/// 消费 `CastActivated`：投射物技能先发射，否则立即结算伤害/状态。
///
/// 这里是唯一匹配 `TalentKind` 的行为点（反应技不产生效果）。
/// 非投射物技能也按 `targeting.shape` 结算（单体/地面/位移共用同一套形状逻辑）。
#[expect(
    clippy::too_many_arguments,
    reason = "天赋结算需要同时读取资产/施法者/目标/阵营，参数显式展开便于系统排序"
)]
pub fn talent_effect_system(
    mut activated: MessageReader<CastActivated>,
    mut commands: Commands,
    talents: Query<TalentParts>,
    damage_types: Res<Assets<DamageTypeAsset>>,
    variants: Res<Assets<VariantAsset>>,
    ranks: Query<&TalentLevel>,
    levels: Query<&Level>,
    footprints: Query<&Footprint>,
    factions: Query<&Faction>,
    casters: Query<DerivedView>,
    targets: Query<(Entity, PoolView<Health>, Option<&Faction>)>,
    mut effects: MessageWriter<crate::skill::Effect>,
    mut process_started: MessageWriter<crate::skill::ProcessStarted>,
) {
    for event in activated.read() {
        // 实例参数未就绪（或已被移除）：本次生效帧没有参数，跳过。
        let Some(parts) = talents.get(event.talent).ok() else {
            continue;
        };
        match parts.kind() {
            TalentKind::Reaction => continue,
            TalentKind::Instant | TalentKind::Channel => {}
        }
        let talent_level = ranks.get(event.talent).map_or(1, |level| level.0);
        let caster_level = levels.get(event.actor).map(|level| level.0).unwrap_or(1);
        // 变体加成：伤害倍率与额外效果。
        let variant_asset = event
            .variant
            .as_ref()
            .and_then(|handle| variants.get(handle));
        let damage_mult = variant_asset.map_or(1.0, |variant| variant.damage_mult);
        let base = scale_amount(
            parts.damage_with_levels(caster_level, talent_level),
            damage_mult,
        );
        // 效果的强度对抗：强度来自施法者的对应系，豁免类别来自伤害类型。
        let save_kind = parts
            .damage_type()
            .and_then(|handle| damage_types.get(handle))
            .map_or(PowerKind::Physical, |damage_type| damage_type.power_kind);
        let attack_power = casters
            .get(event.actor)
            .map_or(Milli::ZERO, |view| match save_kind {
                PowerKind::Physical => view.physical_power.value(),
                PowerKind::Spell => view.spell_power.value(),
                PowerKind::Mind => view.mind_power.value(),
            });

        // 自施法（战吼/护盾类）：效果只施加给施法者自己，不参与命中/伤害结算。
        if parts.targeting_spec().mode == Targeting::SelfCast {
            // 执行树（S4）：自施法只结算树，不落伤害（Damage 叶子 hit_damage=0 自动跳过）。
            if let Some(tree) = parts.execution() {
                let self_hp = targets.get(event.actor).map_or(1.0, |(_, health, _)| {
                    hp_percent(health.current().to_int(), health.max().to_int())
                });
                let ctx = ExecutionContext {
                    actor: event.actor,
                    target: event.actor,
                    hit_damage: Milli::ZERO,
                    damage_type: parts.damage_type().cloned(),
                    is_attack: false,
                    ignores_cover: true,
                    power: attack_power,
                    save_kind,
                    target_hp_percent: self_hp,
                    self_hp_percent: self_hp,
                    target_pos: footprints.get(event.actor).ok().map(|f| f.origin),
                };
                for effect in execute_root(tree, &ctx) {
                    effects.write(effect);
                }
                continue;
            }
            write_applies(
                &mut effects,
                event.actor,
                attack_power,
                save_kind,
                parts
                    .applies()
                    .iter()
                    .map(|apply| (&apply.effect, apply.stacks)),
            );
            if let Some(variant) = variant_asset {
                write_applies(
                    &mut effects,
                    event.actor,
                    attack_power,
                    save_kind,
                    variant
                        .applies
                        .iter()
                        .map(|apply| (&apply.effect, apply.stacks)),
                );
            }
            continue;
        }

        // 投射物技能：飞行 → 命中时结算（伤害/效果在 projectile_system 里统一写）。
        if let Some(spec) = parts.projectile_spec() {
            let Some(from) = footprints
                .get(event.actor)
                .ok()
                .map(|footprint| footprint.origin)
            else {
                continue;
            };
            let to = resolution_center(event, &footprints).unwrap_or(from);
            let projectile = spawn_projectile(
                &mut commands,
                event.actor,
                event.talent,
                spec,
                caster_level,
                from,
                to,
                event.target,
                event.variant.clone(),
            );
            process_started.write(crate::skill::ProcessStarted::projectile(
                event.actor,
                projectile,
            ));
            continue;
        }

        // 非投射物：按目标形状取命中列表（点形状/单体目标仍等价于只打锁定目标）。
        let Some(center) = resolution_center(event, &footprints) else {
            continue;
        };
        // 变体可能扩大范围（`radius_bonus`）——形状怎么解释在 projectile 里，
        // 这里只把加成传过去（领域 enum 不在本文件 match）。
        let radius_bonus = variant_asset.map_or(0, |variant| variant.radius_bonus);
        // 形状以落点为原点、按"施法者 → 落点"展开；施法者位置缺失时退回默认朝向。
        let facing = footprints
            .get(event.actor)
            .ok()
            .map_or_else(Facing::default, |footprint| {
                Facing::towards(footprint.origin, center)
            });
        let hits = resolve_target_hits(
            event.actor,
            factions.get(event.actor).ok().copied(),
            parts.targeting_spec(),
            radius_bonus,
            center,
            facing,
            event.target,
            DEFAULT_RINGS,
            targets
                .iter()
                .map(|(entity, health, faction)| HitCandidate {
                    entity,
                    pos: footprints.get(entity).ok().map(|f| f.origin),
                    dead: health.is_empty(),
                    faction: faction.copied(),
                }),
        );
        for (target, factor) in hits {
            let amount = scale_amount(base, factor);
            // 执行树（S4）：树存在时由它解释伤害/施加（`applies` 视为旧字段不再重复结算）。
            if let Some(tree) = parts.execution() {
                let target_hp = targets.get(target).map_or(1.0, |(_, health, _)| {
                    hp_percent(health.current().to_int(), health.max().to_int())
                });
                let self_hp = targets.get(event.actor).map_or(1.0, |(_, health, _)| {
                    hp_percent(health.current().to_int(), health.max().to_int())
                });
                let ctx = ExecutionContext {
                    actor: event.actor,
                    target,
                    hit_damage: amount,
                    damage_type: parts.damage_type().cloned(),
                    is_attack: true,
                    ignores_cover: false,
                    power: attack_power,
                    save_kind,
                    target_hp_percent: target_hp,
                    self_hp_percent: self_hp,
                    target_pos: footprints
                        .get(target)
                        .ok()
                        .map(|f| f.origin)
                        .or(event.target_pos)
                        .or(Some(center)),
                };
                for effect in execute_root(tree, &ctx) {
                    effects.write(effect);
                }
                continue;
            }
            if amount > Milli::ZERO {
                effects.write(crate::skill::Effect::Damage(crate::skill::DamageEffect {
                    source: Some(event.actor),
                    target,
                    amount,
                    damage_type: parts.damage_type().cloned(),
                    is_attack: true,
                    ignores_cover: false,
                }));
            }
            write_applies(
                &mut effects,
                target,
                attack_power,
                save_kind,
                parts
                    .applies()
                    .iter()
                    .map(|apply| (&apply.effect, apply.stacks)),
            );
            // 变体额外施加的效果（例如"处决·烬"额外上流血）。
            if let Some(variant) = variant_asset {
                write_applies(
                    &mut effects,
                    target,
                    attack_power,
                    save_kind,
                    variant
                        .applies
                        .iter()
                        .map(|apply| (&apply.effect, apply.stacks)),
                );
            }
        }
    }
}

/// 把一组“施加状态”配置统一写成 `ApplyStatus` 消息（天赋自带 + 变体额外）。
///
/// 消息顺序只由调用点传入的迭代顺序决定：自施法与命中结算都先写天赋自带、
/// 再写变体额外。
fn write_applies<'a>(
    effects: &mut MessageWriter<crate::skill::Effect>,
    target: Entity,
    power: Milli,
    kind: PowerKind,
    applies: impl IntoIterator<Item = (&'a Handle<EffectAsset>, u8)>,
) {
    for (effect, stacks) in applies {
        effects.write(crate::skill::Effect::ApplyStatus(
            crate::skill::StatusApply {
                target,
                power,
                kind,
                effect: effect.clone(),
                stacks,
            },
        ));
    }
}
