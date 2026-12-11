//! 瞬时效果（Effect）：技能"这一刻结算什么"的纯数据 + 统一结算系统。
//!
//! 执行层（施法/投射物）只写 [`Effect`] 消息，不直接写伤害/状态消息；
//! [`settle_effects`] 是唯一的结算入口，把 Effect 翻译成既有管线消息：
//!
//! | Effect | 落地消息 | 后续消费 |
//! |---|---|---|
//! | [`Effect::Damage`] | `DamageEvent` | `damage_system`（命中/暴击/护甲/抗性/平减） |
//! | [`Effect::ApplyStatus`] | `ApplyEffect` | `apply_effects_system`（强度对抗/叠层） |
//! | [`Effect::Heal`] | 直接写 `Current<Health>` | 治疗（按 `Final<Max<Health>>` 截断） |
//!
//! 这样"伤害公式"仍只有一条（`damage_stages`），Effect 只是**入口数据**。

use std::collections::{HashMap, HashSet};

use bevy::asset::Handle;
use bevy::prelude::*;
use spatial::{Footprint, TilePos};
use value::Milli;

use crate::components::Facing;
use content_data::loaders::surface_loader::SurfaceAsset;
use voxel::query::VoxelWorld;

use content_data::loaders::damage_loader::{DamageTypeAsset, PowerKind};
use content_data::loaders::effect_loader::EffectAsset;

use crate::combat::systems::{ApplyEffect, DamageEvent};
use crate::effects::{EffectInstance, EffectOf};
use combat::Health;
use recompute::Final;
use resource::{Current, Max};

/// 一次「对目标造成伤害」的结算请求（伤害公式在 `damage_system` 里）。
#[derive(Debug, Clone)]
pub struct DamageEffect {
    /// 伤害来源（用于日志/归因；持续伤害可为 `None`）。
    pub source: Option<Entity>,
    pub target: Entity,
    /// 命中判定前的基础伤害（定点）。
    pub amount: Milli,
    pub damage_type: Option<Handle<DamageTypeAsset>>,
    /// `true` = 走命中/暴击/护甲；`false` = 只吃抗性/平减（DoT、真实伤害）。
    pub is_attack: bool,
    /// 是否忽略掩体减伤。
    pub ignores_cover: bool,
}

/// 一次「给目标施加状态」的结算请求（强度对抗/叠层在 `apply_effects_system` 里）。
#[derive(Debug, Clone)]
pub struct StatusApply {
    pub target: Entity,
    /// 施加者的强度（走 `Potency` 对抗目标该系豁免）。
    pub power: Milli,
    pub kind: PowerKind,
    pub effect: Handle<EffectAsset>,
    pub stacks: u8,
}

/// 位移方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplaceMode {
    /// 冲锋：被移动者朝锚点方向前进，停在锚点相邻格（不踩锚点格）。
    ChargeToward,
    /// 击退：被移动者沿「锚点 → 自己」方向被推开。
    PushAway,
}

/// 一次位移请求（冲锋/击退）。方向由锚点实体位置决定，结算时算格子。
#[derive(Debug, Clone)]
pub struct DisplaceEffect {
    /// 归属单位（伤害/日志归因；冲锋时 = 被移动者）。
    pub actor: Entity,
    /// 真正被移动的实体（冲锋 = 施法者；击退 = 被推目标）。
    pub target: Entity,
    /// 方向参照：冲锋 = 目标；击退 = 施法者。
    pub anchor: Entity,
    pub max_tiles: u8,
    pub mode: DisplaceMode,
    /// 位移被挡住（墙/边界/其他单位）时给被移动者的额外伤害。
    pub collision_damage: Option<Milli>,
    pub collision_damage_type: Option<Handle<DamageTypeAsset>>,
    /// 位移被挡住时给被移动者施加的状态。
    pub collision_effect: Option<(Handle<EffectAsset>, u8)>,
    /// 冲锋命中伤害：**只用于 [`DisplaceMode::ChargeToward`]**，到达锚点相邻才结算；
    /// 撞墙/超距不结算。随等级曲线走的数据由执行树填 `ExecutionContext::hit_damage`。
    pub hit_damage: Option<Milli>,
    /// 冲锋命中伤害的类型（同 [`Self::hit_damage`]）；`None` = 无属性伤害。
    pub hit_damage_type: Option<Handle<DamageTypeAsset>>,
}

/// 一次位移已落地（表现层消费：拖尾/冲击/震动）。
#[derive(Message, Debug, Clone, Copy)]
pub struct DisplacementApplied {
    pub actor: Entity,
    pub target: Entity,
    pub from: TilePos,
    pub to: TilePos,
    /// 是否被挡住（撞墙/边界/被占位）。
    pub blocked: bool,
    pub mode: DisplaceMode,
}

/// 一次「移除目标身上的某个状态」的结算请求（触发器"命中重置"等用）。
#[derive(Debug, Clone)]
pub struct RemoveStatus {
    pub target: Entity,
    pub effect: Handle<EffectAsset>,
}

/// 瞬时效果：执行层产出，[`settle_effects`] 统一结算。
#[derive(Message, Debug, Clone)]
pub enum Effect {
    Damage(DamageEffect),
    ApplyStatus(StatusApply),
    RemoveStatus(RemoveStatus),
    Displace(DisplaceEffect),
    /// 在目标格铺地表（造水术等）。
    CreateSurface(CreateSurfaceEffect),
    /// 治疗目标（不超过生命上限）。
    Heal(HealEffect),
}

/// 一次「治疗」请求：只回生命，不改状态。
#[derive(Debug, Clone)]
pub struct HealEffect {
    /// 治疗来源（日志/归因；可为 `None` 表示环境/自身回复）。
    pub source: Option<Entity>,
    pub target: Entity,
    /// 回复量（定点；实际结算按上限截断）。
    pub amount: Milli,
}

/// 一次「铺地表」请求。
#[derive(Debug, Clone)]
pub struct CreateSurfaceEffect {
    pub center: TilePos,
    pub surface: Handle<SurfaceAsset>,
    /// 切比雪夫半径（0 = 仅中心格）。
    pub radius: u8,
}

/// 统一结算：`Effect` → 既有管线消息（伤害/状态各只有一条入口）。
#[expect(
    clippy::too_many_arguments,
    reason = "统一结算入口要落地伤害/状态/移除/位移四类效果，参数显式展开便于核对先后"
)]
pub fn settle_effects(
    mut effects: MessageReader<Effect>,
    mut damage: MessageWriter<DamageEvent>,
    mut apply_effect: MessageWriter<ApplyEffect>,
    instances: Query<(Entity, &EffectInstance, &EffectOf)>,
    mut commands: Commands,
    world: Option<Res<VoxelWorld>>,
    mut footprints: Query<(Entity, &mut Footprint)>,
    mut facings: Query<&mut Facing>,
    surface_assets: Option<Res<Assets<SurfaceAsset>>>,
    mut healths: Query<(&mut Current<Health>, &Final<Max<Health>>)>,
    surfaces: Query<(Entity, &crate::combat::surface::Surface)>,
    time: Option<Res<Time<Fixed>>>,
    mut displaced: MessageWriter<DisplacementApplied>,
) {
    for effect in effects.read() {
        match effect {
            Effect::Damage(hit) => {
                damage.write(DamageEvent {
                    source: hit.source,
                    target: hit.target,
                    amount: hit.amount,
                    damage_type: hit.damage_type.clone(),
                    is_attack: hit.is_attack,
                    ignores_cover: hit.ignores_cover,
                });
            }
            Effect::ApplyStatus(apply) => {
                apply_effect.write(ApplyEffect {
                    target: apply.target,
                    effect: apply.effect.clone(),
                    stacks: apply.stacks,
                    power: apply.power,
                    kind: apply.kind,
                });
            }
            Effect::RemoveStatus(remove) => {
                // 移除目标身上所有匹配该效果的实例（重置类触发要求"清干净"）。
                for (entity, instance, effect_of) in &instances {
                    if effect_of.0 == remove.target && instance.effect == remove.effect {
                        commands.entity(entity).despawn();
                    }
                }
            }
            Effect::CreateSurface(create) => {
                let (Some(assets), Some(time)) = (surface_assets.as_deref(), time.as_deref())
                else {
                    continue;
                };
                let existing: Vec<(Entity, &crate::combat::surface::Surface)> =
                    surfaces.iter().collect();
                crate::combat::surface::spawn_surfaces(
                    &mut commands,
                    assets,
                    &existing,
                    time.elapsed(),
                    &create.surface,
                    create.center,
                    create.radius,
                );
            }
            Effect::Heal(heal) => {
                let Ok((mut current, max)) = healths.get_mut(heal.target) else {
                    continue;
                };
                let healed = (current.current() + heal.amount).min(max.value());
                *current.mut_current() = healed;
            }
            Effect::Displace(displace) => {
                settle_displace(
                    displace,
                    world.as_deref(),
                    &mut footprints,
                    &mut facings,
                    &mut damage,
                    &mut apply_effect,
                    &mut displaced,
                );
            }
        }
    }
}

/// 把一次位移落到格子上：冲锋停在锚点相邻格；击退沿背离方向推。
///
/// 阻挡 = 边界外 / 不可走体素 / 其他单位占据。挡住的瞬间结算撞墙伤害/效果
/// （设计 §8.3/§8.4 的 `OnCollision` 语义；当前用效果数据表达，不额外发事件）。
fn settle_displace(
    displace: &DisplaceEffect,
    world: Option<&VoxelWorld>,
    footprints: &mut Query<(Entity, &mut Footprint)>,
    facings: &mut Query<&mut Facing>,
    damage: &mut MessageWriter<DamageEvent>,
    apply_effect: &mut MessageWriter<ApplyEffect>,
    displaced: &mut MessageWriter<DisplacementApplied>,
) {
    // 无体素世界（裸 World 单测）时不做几何位移，避免错误搬家。
    let Some(world) = world else {
        return;
    };
    let Some(anchor_pos) = footprints
        .get(displace.anchor)
        .ok()
        .map(|(_, footprint)| footprint.origin)
    else {
        return;
    };
    let Ok(Some(from)) = footprints
        .get(displace.target)
        .map(|(_, footprint)| Some(footprint.origin))
    else {
        return;
    };

    // 占位表：先把所有单位当前位置拍下来（同一帧多段位移时按顺序规避）。
    let mut occupied: HashMap<TilePos, Entity> = HashMap::new();
    for (entity, footprint) in footprints.iter() {
        occupied.insert(footprint.origin, entity);
    }
    occupied.remove(&from);
    let delta = TilePos::new(
        (anchor_pos.x - from.x).signum(),
        (anchor_pos.y - from.y).signum(),
    );
    // 冲锋：朝锚点走，撞到锚点前停下（停在相邻格）。
    // 击退：反方向走（从锚点往外推）。
    let (dx, dy) = match displace.mode {
        DisplaceMode::ChargeToward => (delta.x, delta.y),
        DisplaceMode::PushAway => (-delta.x, -delta.y),
    };
    if dx == 0 && dy == 0 {
        return;
    }

    let mut pos = from;
    let mut blocked = false;
    for _ in 0..displace.max_tiles.max(1) {
        let next = TilePos::new(pos.x + dx, pos.y + dy);
        if displace.mode == DisplaceMode::ChargeToward && next == anchor_pos {
            break;
        }
        if !world.is_walkable(next) || occupied.contains_key(&next) {
            blocked = true;
            break;
        }
        pos = next;
    }
    // 到达判定：停下的格子沿冲锋方向再走一步就是锚点格。这同时覆盖
    // “循环因 next == 锚点格 提前 break”与“max_tiles 恰好用尽、刚好停在锚点相邻”
    // 两种情况；撞墙/单位/边界挡住时那一步不是锚点格，判为未到达。
    let arrived = displace.mode == DisplaceMode::ChargeToward
        && TilePos::new(pos.x + dx, pos.y + dy) == anchor_pos;
    if pos == from {
        if blocked {
            apply_collision(displace, from, damage, apply_effect);
            displaced.write(DisplacementApplied {
                actor: displace.actor,
                target: displace.target,
                from,
                to: from,
                blocked: true,
                mode: displace.mode,
            });
        }
    } else {
        if let Ok((_, mut moved)) = footprints.get_mut(displace.target) {
            moved.origin = pos;
        }
        if let Ok(mut facing) = facings.get_mut(displace.target) {
            *facing = Facing::towards(from, pos);
        }
        displaced.write(DisplacementApplied {
            actor: displace.actor,
            target: displace.target,
            from,
            to: pos,
            blocked,
            mode: displace.mode,
        });
        if blocked {
            apply_collision(displace, pos, damage, apply_effect);
        }
    }
    // 冲锋命中：只有真正到达锚点相邻才结算，撞墙/超距都不打。
    // 与旧 `Damage` 叶子的行为对齐（冲锋是物理攻击：命中/暴击/护甲照走，不忽略掩体）。
    if arrived
        && let Some(amount) = displace.hit_damage
        && amount > Milli::ZERO
    {
        damage.write(DamageEvent {
            source: None,
            target: displace.anchor,
            amount,
            damage_type: displace.hit_damage_type.clone(),
            is_attack: true,
            ignores_cover: false,
        });
    }
}

/// 闪避落点：找「背离来源」的一格空格，返回 `(from, to)`。
///
/// 候选只有 4 个正邻（固定顺序 N→E→S→W，保证同一局面结果可复现）；要求体素可走、
/// 无其他单位占据、不是来源格；优先切比雪夫距离离 `source` 更远的格子。
/// `None` = 没地方躲（无体素世界 / 四周被墙、边界或单位围住），调用方据此判反应失败。
pub(crate) fn dodge_spot(
    world: &VoxelWorld,
    footprints: &mut Query<(Entity, &mut Footprint)>,
    mover: Entity,
    source: Entity,
) -> Option<(TilePos, TilePos)> {
    let from = footprints.get(mover).ok()?.1.origin;
    let source_pos = footprints.get(source).ok()?.1.origin;
    // 占位表：除自己外，所有单位的 origin 都算占据（与 `settle_displace` 同口径）。
    let mut occupied: HashSet<TilePos> = HashSet::new();
    for (entity, footprint) in footprints.iter() {
        if entity != mover {
            occupied.insert(footprint.origin);
        }
    }
    const NEIGHBORS: [(i32, i32); 4] = [(0, 1), (1, 0), (0, -1), (-1, 0)];
    let mut best: Option<(TilePos, u32)> = None;
    for (dx, dy) in NEIGHBORS {
        let pos = from.offset(dx, dy);
        if pos == source_pos || occupied.contains(&pos) || !world.is_walkable(pos) {
            continue;
        }
        let dist = spatial::chebyshev(source_pos, pos);
        if best.is_none_or(|(_, best_dist)| dist > best_dist) {
            best = Some((pos, dist));
        }
    }
    best.map(|(pos, _)| (from, pos))
}

/// 撞墙结算：额外伤害 + 额外状态（都挂给被移动者）。
fn apply_collision(
    displace: &DisplaceEffect,
    at: TilePos,
    damage: &mut MessageWriter<DamageEvent>,
    apply_effect: &mut MessageWriter<ApplyEffect>,
) {
    if let Some(amount) = displace.collision_damage
        && amount > Milli::ZERO
    {
        damage.write(DamageEvent {
            source: Some(displace.actor),
            target: displace.target,
            amount,
            damage_type: displace.collision_damage_type.clone(),
            // 撞墙是环境伤害：不走命中/暴击/护甲。
            is_attack: false,
            ignores_cover: true,
        });
        let _ = at; // 位置只用于日志（暂未接表现层碰撞特效）
    }
    if let Some((effect, stacks)) = &displace.collision_effect {
        apply_effect.write(ApplyEffect {
            target: displace.target,
            effect: effect.clone(),
            stacks: *stacks,
            power: Milli::from_int(500),
            kind: PowerKind::Physical,
        });
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::message::MessageRegistry;
    use bevy::prelude::*;

    use super::{DamageEffect, Effect, StatusApply, settle_effects};
    use crate::combat::systems::{ApplyEffect, DamageEvent};
    use content_data::loaders::damage_loader::PowerKind;
    use value::Milli;

    /// 结算后的观测快照（测试用：把消息拷成资源再断言）。
    #[derive(Resource, Default)]
    struct Settled {
        damage: Vec<(Entity, Milli)>,
        applied: Vec<(Entity, u8)>,
    }

    fn collect(
        mut damage: MessageReader<DamageEvent>,
        mut apply: MessageReader<ApplyEffect>,
        mut settled: ResMut<Settled>,
    ) {
        for event in damage.read() {
            settled.damage.push((event.target, event.amount));
        }
        for event in apply.read() {
            settled.applied.push((event.target, event.stacks));
        }
    }

    #[test]
    fn settle_translates_effect_to_pipeline_messages() {
        let mut world = World::new();
        MessageRegistry::register_message::<Effect>(&mut world);
        MessageRegistry::register_message::<DamageEvent>(&mut world);
        MessageRegistry::register_message::<ApplyEffect>(&mut world);
        MessageRegistry::register_message::<super::DisplacementApplied>(&mut world);
        world.init_resource::<Settled>();

        let target = world.spawn_empty().id();
        let other = world.spawn_empty().id();
        world.write_message(Effect::Damage(DamageEffect {
            source: None,
            target,
            amount: Milli::from_int(12),
            damage_type: None,
            is_attack: true,
            ignores_cover: false,
        }));
        world.write_message(Effect::ApplyStatus(StatusApply {
            target: other,
            power: Milli::from_int(10),
            kind: PowerKind::Spell,
            effect: Handle::default(),
            stacks: 2,
        }));

        let mut schedule = Schedule::default();
        schedule.add_systems((settle_effects, collect).chain());
        schedule.run(&mut world);

        let settled = world.resource::<Settled>();
        assert_eq!(settled.damage, vec![(target, Milli::from_int(12))]);
        assert_eq!(settled.applied, vec![(other, 2)]);
    }

    #[test]
    fn damage_effect_keeps_flags_for_attack_pipeline() {
        // 纯数据校验：DoT 走 `is_attack=false` + 忽略掩体，与既有规则一致。
        let effect = DamageEffect {
            source: None,
            target: Entity::PLACEHOLDER,
            amount: Milli::from_int(3),
            damage_type: None,
            is_attack: false,
            ignores_cover: true,
        };
        assert!(!effect.is_attack);
        assert!(effect.ignores_cover);
    }
    #[test]
    fn heal_effect_restores_and_clamps_to_max() {
        let mut world = World::new();
        MessageRegistry::register_message::<Effect>(&mut world);
        MessageRegistry::register_message::<DamageEvent>(&mut world);
        MessageRegistry::register_message::<ApplyEffect>(&mut world);
        MessageRegistry::register_message::<super::DisplacementApplied>(&mut world);
        world.init_resource::<Settled>();

        // 单位：当前 30、上限 74。
        let unit = world
            .spawn((
                resource::Current::<combat::Health>::new(Milli::from_int(30)),
                recompute::Final::<resource::Max<combat::Health>>::new(Milli::from_int(74)),
            ))
            .id();
        let mut schedule = Schedule::default();
        schedule.add_systems(settle_effects);
        // 第一次回 18 → 48；第二次回 100 → 截到 74。
        for amount in [18, 100] {
            world.write_message(Effect::Heal(super::HealEffect {
                source: None,
                target: unit,
                amount: Milli::from_int(amount),
            }));
            schedule.run(&mut world);
        }
        let current = world
            .get::<resource::Current<combat::Health>>(unit)
            .expect("Health")
            .current()
            .to_int();
        assert_eq!(current, 74, "治疗应截到生命上限");
    }
}
