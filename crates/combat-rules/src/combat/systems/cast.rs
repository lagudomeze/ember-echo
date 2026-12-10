//! 施法起始、相位推进、反应窗口与打断交接。

use bevy::prelude::*;
use bevy::time::Fixed;
use combat::time::{Expired, ExpiresAt};
use combat::{Action as CombatAction, ActionTriggered, Mana, Stamina, TargetIntent};
use resource::PoolMut;
use spatial::{Footprint, chebyshev};

use crate::action::ActionOf;
use crate::combat::cast::{
    CastActivated, CastFinished, CastPhase, CastRequest, CastStarted, CastState, secs,
};
use crate::combat::react::ReactWindow;
use crate::combat::talent_instance::{
    CooldownRemaining, ReactReady, TalentLevel, TalentList, TalentOf,
};
use crate::components::Faction;
use crate::effects::{EffectInstance, Effects, Frozen};
use content_data::loaders::effect_loader::EffectAsset;
use content_data::loaders::variant_loader::VariantAsset;
use talent::{TalentKind, TalentParts, Targeting};

use super::REACT_RANGE_TILES;

// ---------------------------------------------------------------------------
// 系统
// ---------------------------------------------------------------------------

/// 校验并开始施法。
/// `cast_start_system` 的只读查询组。
///
/// Bevy 单系统最多 16 个参数；这里把三个同类只读查询打包（不是为复用，是被框架限制逼的）。
#[derive(bevy::ecs::system::SystemParam)]
pub struct CastStartReads<'w, 's> {
    actions: Query<'w, 's, &'static ActionOf>,
    frozen: Query<'w, 's, (), With<Frozen>>,
    footprints: Query<'w, 's, &'static Footprint>,
}

pub fn cast_start_system(
    time: Res<Time<Fixed>>,
    mut commands: Commands,
    mut requests: MessageReader<CastRequest>,
    mut started: MessageWriter<CastStarted>,
    talents: Query<TalentParts>,
    levels: Query<&TalentLevel>,
    cooldowns: Query<&CooldownRemaining>,
    owners: Query<&TalentOf>,
    reads: CastStartReads,
    variants: Res<Assets<VariantAsset>>,
    effects: Query<&Effects>,
    instances: Query<&EffectInstance>,
    mut manas: Query<PoolMut<Mana>>,
    mut staminas: Query<PoolMut<Stamina>>,
    mut process_started: MessageWriter<crate::skill::ProcessStarted>,
) {
    for request in requests.read() {
        // 实例必须属于施法者：消息只带实例实体，所有权在这里校验。
        if owners.get(request.talent).map(|owner| owner.0).ok() != Some(request.actor) {
            continue;
        }
        // 冻结/控制中：不能开始新的 action（已在进行中的 action 不在此中断）。
        if reads.frozen.contains(request.actor) {
            continue;
        }
        if reads
            .actions
            .iter()
            .any(|action_of| action_of.0 == request.actor)
        {
            continue;
        }
        if cooldowns
            .get(request.talent)
            .is_ok_and(|cooldown| cooldown.0 > 0.0)
        {
            continue;
        }
        // 实例参数可能尚未就绪（ScenePatch 异步 apply）：跳过本次请求，下一帧可重试。
        let Some(parts) = talents.get(request.talent).ok() else {
            continue;
        };
        let level = levels.get(request.talent).map_or(1, |level| level.0);
        // 反应技只能由反应窗口触发，不能主动施放。
        if parts.kind() == TalentKind::Reaction {
            continue;
        }
        // 目标意图归一：Unit 只保留实体，Ground/Move 只保留格子。
        // 否则 `target_pos` 会污染 Unit 技能，让所有点目标技能按旧格结算。
        let mode = parts.targeting_spec().mode;
        let target = match mode {
            Targeting::Unit => request.target,
            Targeting::SelfCast => Some(request.actor),
            Targeting::Ground | Targeting::Move => None,
        };
        let target_pos = match mode {
            Targeting::Unit | Targeting::SelfCast => None,
            Targeting::Ground => request.target_pos.or_else(|| {
                request.target.and_then(|target| {
                    reads
                        .footprints
                        .get(target)
                        .ok()
                        .map(|footprint| footprint.origin)
                })
            }),
            Targeting::Move => request.target_pos,
        };
        // 权威侧距离校验：表现层/AI 的射程只是意图过滤，最终以定义实体为准。
        // 缺 `Footprint`（无头测试/木桩）时无法度量，保持不拦截以向后兼容。
        if let Ok(caster_footprint) = reads.footprints.get(request.actor) {
            let destination = target
                .and_then(|target| {
                    reads
                        .footprints
                        .get(target)
                        .ok()
                        .map(|footprint| footprint.origin)
                })
                .or(target_pos);
            if let Some(destination) = destination
                && chebyshev(caster_footprint.origin, destination) > parts.targeting_spec().range
            {
                continue;
            }
        }
        // 有资源池就扣，没有资源池视为免费（木桩/测试单位可以没有池子）。
        let mut mana = manas.get_mut(request.actor).ok();
        let mut stamina = staminas.get_mut(request.actor).ok();
        if !parts
            .cost()
            .try_spend(mana.as_mut(), stamina.as_mut(), level)
        {
            continue;
        }
        // 变体：按目标状态选第一个满足条件的；满足就**预扣除**所需层数
        // （设计 B：施放时扣，被打断不返还）。
        let variant = select_variant(parts.variants(), target, &variants, &effects, &instances);
        if let Some(handle) = &variant
            && let Some(variant_asset) = variants.get(handle)
            && variant_asset.consume
            && let (Some(target), Some((effect, need))) = (target, variant_asset.requires_stacks())
            && let Some((instance, remaining)) =
                find_stacks(target, effect, need, &effects, &instances)
        {
            if remaining == 0 {
                commands.entity(instance).despawn();
            } else {
                commands.entity(instance).insert(EffectInstance {
                    effect: effect.clone(),
                    stacks: remaining,
                });
            }
        }

        let now = time.elapsed();
        let mut state = CastState::from_talent(&parts, request.talent, target, target_pos, now);
        state.variant = variant;
        // 调度统一走 `combat::Action`：一个行动者同一时刻只有一个 Action；
        // 相位结束时重挂下一个 `ready_at`，不再维护 `Deadline` 副本。
        let windup_end = now.saturating_add(state.windup);
        let action = commands.spawn((ActionOf(request.actor), state)).id();
        let targeting = match (target, target_pos) {
            (Some(target), _) => TargetIntent::Unit(target),
            (None, Some(point)) => TargetIntent::Point(point),
            (None, None) => TargetIntent::SelfOnly,
        };
        commands.entity(request.actor).insert(CombatAction {
            ready_at: windup_end,
            payload: action,
            targeting,
        });
        process_started.write(crate::skill::ProcessStarted::cast(request.actor, action));
        started.write(CastStarted {
            actor: request.actor,
            talent: request.talent,
            target,
            target_pos,
        });
    }
}

/// 选出本次施法可用的变体：天赋列出的变体里，**第一个**目标满足条件的。
///
/// 条件 = 目标身上有该效果且层数够。没有目标或没有变体时返回 `None`。
fn select_variant(
    candidates: &[Handle<VariantAsset>],
    target: Option<Entity>,
    variants: &Assets<VariantAsset>,
    effects: &Query<&Effects>,
    instances: &Query<&EffectInstance>,
) -> Option<Handle<VariantAsset>> {
    let target = target?;
    candidates.iter().find_map(|handle| {
        let asset = variants.get(handle)?;
        let available = match asset.requires_stacks() {
            Some((effect, need)) => find_stacks(target, effect, need, effects, instances).is_some(),
            None => true,
        };
        available.then(|| handle.clone())
    })
}

/// 目标身上某个效果的实例 + 扣除 `need` 层后剩下的层数。
fn find_stacks(
    target: Entity,
    effect: &Handle<EffectAsset>,
    need: u8,
    effects: &Query<&Effects>,
    instances: &Query<&EffectInstance>,
) -> Option<(Entity, u8)> {
    let effect_id = effect.id();
    let list = effects.get(target).ok()?;
    list.collection().iter().copied().find_map(|entity| {
        let instance = instances.get(entity).ok()?;
        (instance.effect.id() == effect_id && instance.stacks >= need)
            .then(|| (entity, instance.stacks - need))
    })
}

/// 前摇中，给附近有反应能力的单位开窗口。
pub fn react_system(
    mut started: MessageReader<CastStarted>,
    time: Res<Time<Fixed>>,
    instances: Query<(TalentParts, &TalentLevel, &ReactReady, &CooldownRemaining)>,
    casters: Query<(&Faction, Option<&Footprint>)>,
    mut reactors: Query<(Entity, &TalentList, &Faction, Option<&Footprint>), Without<ReactWindow>>,
    voxel: Option<Res<voxel::query::VoxelWorld>>,
    mut commands: Commands,
) {
    let now = time.elapsed();
    for event in started.read() {
        let Ok((caster_faction, caster_footprint)) = casters.get(event.actor) else {
            continue;
        };
        for (entity, list, faction, footprint) in &mut reactors {
            if entity == event.actor || !faction.is_hostile_to(*caster_faction) {
                continue;
            }
            if let (Some(reactor_pos), Some(caster_pos)) = (footprint, caster_footprint) {
                if chebyshev(reactor_pos.origin, caster_pos.origin) > REACT_RANGE_TILES {
                    continue;
                }
                // 反应窗口需要视线（体素只读查询；没有体素世界时视为通视）。
                if let Some(world) = voxel.as_deref()
                    && !world.line_of_sight(reactor_pos.origin, caster_pos.origin)
                {
                    continue;
                }
            }
            for &instance in list.collection() {
                let Ok((parts, level, ready, cooldown)) = instances.get(instance) else {
                    continue;
                };
                if !ready.0 || cooldown.0 > 0.0 {
                    continue;
                }
                let Some(react) = parts.react_at(level.0) else {
                    continue;
                };
                let window = secs(react.window);
                commands.entity(entity).insert((
                    ReactWindow {
                        source_cast: event.actor,
                        expires_at: now + window,
                        allowed: react.kind,
                        talent: instance,
                    },
                    ExpiresAt::after(now, window),
                ));
                break;
            }
        }
    }
}

/// 关闭一个反应窗口：窗口本体 + 它的到期时刻 / 到期标记一起移除。
///
/// 必须三个一起移除：只删 `ReactWindow` 会把 `ExpiresAt` 留在单位上，
/// 之后 `expire_deadlines` 会给这个单位打 `Expired`（误伤其它领域）。
pub(super) fn close_react_window(commands: &mut Commands, entity: Entity) {
    commands
        .entity(entity)
        .remove::<(ReactWindow, ExpiresAt, Expired)>();
}

/// 清理已到期（`Expired` 标记）的反应窗口。
///
/// 窗口只在 `ReactChoice` 被消费时才会移除，若玩家/AI 不反应就会永久挂着，
/// 使该单位再也开不出新窗口。到期判定交给 `combat::time::expire_deadlines`
/// （与效果、投射物共用同一套 `ExpiresAt` 机制），这里只做组件回收。
pub fn cleanup_expired_react_windows(
    mut commands: Commands,
    expired: Query<Entity, (With<ReactWindow>, With<Expired>)>,
) {
    for entity in &expired {
        close_react_window(&mut commands, entity);
    }
}

/// 把当前施法目标映射成通用动作意图，供 `combat::Action` 重挂调度。
fn target_intent(cast: &CastState) -> TargetIntent {
    match (cast.target, cast.target_pos) {
        (Some(target), _) => TargetIntent::Unit(target),
        (None, Some(point)) => TargetIntent::Point(point),
        (None, None) => TargetIntent::SelfOnly,
    }
}

/// 推进施法相位；到点发 `CastActivated` / `CastFinished`。
///
/// 调度只认 `combat::Action`：`finish_action_system` 在到点时移除行动者的
/// Action 并发 [`ActionTriggered`]；本系统按 payload 找到 action 实体上的
/// `CastState`，推进一个相位，再为下一个相位重挂 Action。
/// 零时长相位在同一 tick 内连续穿过（最多 3 次，覆盖 windup/active/recovery）。
pub fn cast_tick_system(
    time: Res<Time<Fixed>>,
    mut triggered: MessageReader<ActionTriggered>,
    mut actions: Query<(Entity, &ActionOf, &mut CastState)>,
    mut commands: Commands,
    mut activated: MessageWriter<CastActivated>,
    mut finished: MessageWriter<CastFinished>,
    mut process_finished: MessageWriter<crate::skill::ProcessFinished>,
) {
    let now = time.elapsed();
    for event in triggered.read() {
        let Ok((entity, action_of, mut cast)) = actions.get_mut(event.payload) else {
            continue;
        };
        let actor = action_of.0;

        for _ in 0..3 {
            let next = match cast.phase {
                CastPhase::Idle | CastPhase::Cooldown => break,
                CastPhase::Windup => {
                    let windup_end = cast.started_at.saturating_add(cast.windup);
                    if now < windup_end {
                        Some(windup_end)
                    } else {
                        cast.phase = CastPhase::Active;
                        cast.interruptible = false;
                        if let Some(talent) = cast.talent {
                            activated.write(CastActivated {
                                actor,
                                talent,
                                target: cast.target,
                                target_pos: cast.target_pos,
                                variant: cast.variant.clone(),
                            });
                        }
                        None
                    }
                }
                CastPhase::Active => {
                    if now < cast.hit_at {
                        Some(cast.hit_at)
                    } else {
                        cast.phase = CastPhase::Recovery;
                        None
                    }
                }
                CastPhase::Recovery => {
                    if now < cast.ends_at {
                        Some(cast.ends_at)
                    } else {
                        finish_cast(
                            &mut cast,
                            &mut commands,
                            entity,
                            actor,
                            &mut finished,
                            &mut process_finished,
                        );
                        break;
                    }
                }
            };

            if let Some(next) = next {
                commands.entity(actor).insert(CombatAction {
                    ready_at: next,
                    payload: event.payload,
                    targeting: target_intent(&cast),
                });
                break;
            }
        }
    }
}

/// 施法结束：发 `CastFinished`，despawn action 实体（角色恢复空闲）。
fn finish_cast(
    cast: &mut CastState,
    commands: &mut Commands,
    action: Entity,
    actor: Entity,
    finished: &mut MessageWriter<CastFinished>,
    process_finished: &mut MessageWriter<crate::skill::ProcessFinished>,
) {
    cast.phase = CastPhase::Idle;
    cast.interruptible = false;
    if let Some(talent) = cast.talent.take() {
        finished.write(CastFinished { actor, talent });
    }
    process_finished.write(crate::skill::ProcessFinished::finished(
        actor,
        action,
        crate::skill::ProcessKind::Cast,
    ));
    commands.entity(action).despawn();
}
