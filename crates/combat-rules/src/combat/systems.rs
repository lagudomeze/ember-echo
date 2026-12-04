//! 施法管线系统链 + 固定步长测试脚手架。
//!
//! 顺序（因果靠系统顺序，不靠事件）：
//!
//! ```text
//! Due         收集本步到期的 Deadline（collect_due，紧跟 CastStart）
//! Recompute   主属性 -> 二级属性派生链（Final<...>，attributes 模块）
//! Vitals      生命/耐力/法力上限重算 + 新池填满（vitals 模块）
//! TalentRuntime 天赋实例升级/反应解锁缓存
//! CastStart   CastRequest -> CastState{Windup} + CastStarted
//! React       CastStarted -> 给附近单位挂 ReactWindow
//! CastTick    Windup -> Active(CastActivated) -> Recovery -> Idle(CastFinished)
//! TalentEffect CastActivated -> DamageEvent / ApplyEffect
//! Status      效果 tick（status 模块）
//! Damage      DamageEvent -> Health
//! ReactChoice ReactChoice + ReactWindow -> InterruptEvent / CounterEvent（先移除过期窗口）
//! Interrupt   InterruptEvent -> 取消施法 + 惩罚冷却
//! Cooldown    冷却锚点与倒计时
//! Messages    双缓冲清理（本步最后）
//! ```

use bevy::asset::Handle;
use bevy::ecs::message::message_update_system;
use bevy::prelude::*;
use bevy::time::Fixed;
use combat::contest::Potency;
use combat::time::{Deadline, Due, collect_due};
use combat::time::{Expired, ExpiresAt, expire_deadlines};
use resource::{PoolMut, PoolView};
use rng::{Chance, Random};
use spatial::{Footprint, chebyshev};
use value::{Factor, Milli};

use crate::action::ActionOf;
use crate::attributes::Level;
use crate::combat::cast::{
    CastActivated, CastFinished, CastInterrupted, CastPhase, CastRequest, CastStarted, CastState,
    secs,
};
use crate::combat::contest::{Accuracy, Evasion};
use crate::combat::effect_runtime;
use crate::combat::interrupt::{InterruptEvent, interrupt_system};
use crate::combat::lethal_save::{LethalSave, LethalSaved};
use crate::combat::projectile::{
    DEFAULT_RINGS, HitCandidate, ProjectileImpact, projectile_system, resolve_target_hits,
    spawn_projectile,
};
use crate::combat::react::{CounterEvent, ReactChoice, ReactKind, ReactWindow};
use crate::combat::talent_instance::{
    CooldownRemaining, ReactReady, TalentLevel, TalentLevelUp, TalentList, TalentOf,
    sync_react_ready_system, sync_talents, talent_level_up_system,
};
use crate::components::{CombatStats, DamageReduction, Faction, Penetrations, Resistances};
use crate::components::{RegenKind, ResourceRegen};
use crate::effects::{EffectInstance, EffectOf, Effects, Frozen};
use crate::skill::execution::{ExecutionContext, execute_root, hp_percent};
use combat::{DerivedView, Health, Mana, Stamina};
use content_data::loaders::damage_loader::{DamageTypeAsset, PowerKind};
use content_data::loaders::effect_loader::EffectAsset;
use content_data::loaders::variant_loader::VariantAsset;
use talent::{CooldownFrom, TalentKind, TalentParts, Targeting};

/// 反应窗口的有效距离（格）。v1 固定值；以后可挪进 ai/talent 数据。
pub const REACT_RANGE_TILES: u32 = 10;

// ---------------------------------------------------------------------------
// 伤害/效果交接消息
// ---------------------------------------------------------------------------

/// 一次伤害结算请求。由天赋效果/环境写出，damage 系统消费。
///
/// `amount` 用定点数（[`Milli`]）：天赋成长曲线/百分比阶段可以直接传小数，
/// 到落地时才由生命池按 `Milli` 扣除。
#[derive(Message, Debug, Clone)]
pub struct DamageEvent {
    pub source: Option<Entity>,
    pub target: Entity,
    pub amount: Milli,
    pub damage_type: Option<Handle<DamageTypeAsset>>,
    /// 攻击类伤害：走命中/暴击/护甲；DoT/环境 = false（跳过命中/暴击/护甲，仍吃抗性/平减）。
    pub is_attack: bool,
    /// 忽略体素掩体（环境/持续伤害）。
    pub ignores_cover: bool,
}

/// 伤害结算完成（含未命中的观测）。飘字/HUD 消费。
#[derive(Message, Debug, Clone)]
pub struct DamageApplied {
    /// 伤害来源（DoT/环境可为 `None`）。
    pub source: Option<Entity>,
    pub target: Entity,
    /// 伤害类型（元素配色/反馈用；`None` = 无类型）。
    pub damage_type: Option<Handle<DamageTypeAsset>>,
    /// 实际落地伤害（定点数：`to_int()` 用于显示/阈值比较）。
    pub amount: Milli,
    pub hit: bool,
    pub crit: bool,
    /// 是否直接攻击（`DamageEvent.is_attack`）；触发器的 DirectOnly 靠它过滤。
    pub direct: bool,
}

/// 施加状态效果的请求。由 `apply_effects_system` 消费（效果域怎么 tick，别处不管）。
#[derive(Message, Debug, Clone)]
pub struct ApplyEffect {
    pub target: Entity,
    pub effect: Handle<EffectAsset>,
    pub stacks: u8,
    /// 施加者的强度（走 `Potency` 对抗目标该系豁免；定点，直接来自 [`CombatStats`]）。
    pub power: Milli,
    /// 该效果吃哪一系豁免。
    pub kind: PowerKind,
}

// ---------------------------------------------------------------------------
// 系统集
// ---------------------------------------------------------------------------

/// 内容层系统集：顺序显式声明，不依赖注册顺序。
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContentSet {
    /// 装备同步：`Loadout` 变化 → 重建装备实体（必须在属性重算之前）。
    Equipment,
    /// 收集本步到期的 `Deadline`（施法相位、效果 tick 都消费这张表）。
    Due,
    /// 属性派生链（必须在所有读取 `CombatStats` 的系统之前）。
    Recompute,
    /// 生命/耐力/法力池：上限重算 + 新池填满（必须在 `Recompute` 之后）。
    Vitals,
    /// 天赋实例的运行时状态（升级、反应解锁缓存）。
    TalentRuntime,
    CastStart,
    React,
    CastTick,
    TalentEffect,
    Projectile,
    /// 把执行层产出的 `Effect` 统一翻译成伤害/状态消息（必须在 `Status`/`Damage` 之前）。
    Settle,
    Status,
    Damage,
    /// 战斗事实 → Trigger 事件 → 被动效果（在 `Damage` 之后，看到本步的命中/击杀）。
    Trigger,
    ReactChoice,
    Interrupt,
    Cooldown,
    Messages,
}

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
        // 权威侧距离校验：表现层/AI 的射程只是意图过滤，最终以定义实体为准。
        // 缺 `Footprint`（无头测试/木桩）时无法度量，保持不拦截以向后兼容。
        if let Ok(caster_footprint) = reads.footprints.get(request.actor) {
            let destination = request
                .target
                .and_then(|target| {
                    reads
                        .footprints
                        .get(target)
                        .ok()
                        .map(|footprint| footprint.origin)
                })
                .or(request.target_pos);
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
        let variant = select_variant(
            parts.variants(),
            request.target,
            &variants,
            &effects,
            &instances,
        );
        if let Some(handle) = &variant
            && let Some(variant_asset) = variants.get(handle)
            && variant_asset.consume
            && let (Some(target), Some((effect, need))) =
                (request.target, variant_asset.requires_stacks())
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
        let mut state = CastState::from_talent(
            &parts,
            request.talent,
            request.target,
            request.target_pos,
            now,
        );
        state.variant = variant;
        // 第一个到点事件是前摇结束；之后每个相位结束都会改写这个 `Deadline`。
        // 执行落到独立 action 实体（M2 S1）：角色身上不再挂 `CastState`。
        let windup_end = now.saturating_add(state.windup);
        let action = commands
            .spawn((ActionOf(request.actor), state, Deadline::at(windup_end)))
            .id();
        process_started.write(crate::skill::ProcessStarted::cast(request.actor, action));
        started.write(CastStarted {
            actor: request.actor,
            talent: request.talent,
            target: request.target,
            target_pos: request.target_pos,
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
fn close_react_window(commands: &mut Commands, entity: Entity) {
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

/// 推进施法相位；到点发 `CastActivated` / `CastFinished`。
///
/// 只处理 `Due` 里到期的施法者（`collect_due` 已按时刻排好序），
/// 每次到期推进一个相位并改写 `Deadline`；时间全是绝对时刻。
/// 一个 tick 内允许连续穿过零时长的相位（`active = 0`、`recovery = 0`）。
pub fn cast_tick_system(
    time: Res<Time<Fixed>>,
    due: Res<Due>,
    mut actions: Query<(&ActionOf, &mut CastState)>,
    mut commands: Commands,
    mut activated: MessageWriter<CastActivated>,
    mut finished: MessageWriter<CastFinished>,
    mut process_finished: MessageWriter<crate::skill::ProcessFinished>,
) {
    let now = time.elapsed();
    for (_, entity) in &due.deadlines {
        let Ok((action_of, mut cast)) = actions.get_mut(*entity) else {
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
                            *entity,
                            actor,
                            &mut finished,
                            &mut process_finished,
                        );
                        break;
                    }
                }
            };

            if let Some(next) = next {
                commands.entity(*entity).insert(Deadline::at(next));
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
            for apply in parts.applies() {
                effects.write(crate::skill::Effect::ApplyStatus(
                    crate::skill::StatusApply {
                        target: event.actor,
                        power: attack_power,
                        kind: save_kind,
                        effect: apply.effect.clone(),
                        stacks: apply.stacks,
                    },
                ));
            }
            for apply in variant_asset.map_or(&[][..], |variant| &variant.applies) {
                effects.write(crate::skill::Effect::ApplyStatus(
                    crate::skill::StatusApply {
                        target: event.actor,
                        power: attack_power,
                        kind: save_kind,
                        effect: apply.effect.clone(),
                        stacks: apply.stacks,
                    },
                ));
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
            let to = event
                .target_pos
                .or_else(|| {
                    event
                        .target
                        .and_then(|target| footprints.get(target).ok().map(|f| f.origin))
                })
                .unwrap_or(from);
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
        let center = event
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
            });
        let Some(center) = center else {
            continue;
        };
        // 变体可能扩大范围（`radius_bonus`）——形状怎么解释在 projectile 里，
        // 这里只把加成传过去（领域 enum 不在本文件 match）。
        let radius_bonus = variant_asset.map_or(0, |variant| variant.radius_bonus);
        let hits = resolve_target_hits(
            event.actor,
            factions.get(event.actor).ok().copied(),
            parts.targeting_spec(),
            radius_bonus,
            center,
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
            for apply in parts.applies() {
                effects.write(crate::skill::Effect::ApplyStatus(
                    crate::skill::StatusApply {
                        target,
                        power: attack_power,
                        kind: save_kind,
                        effect: apply.effect.clone(),
                        stacks: apply.stacks,
                    },
                ));
            }
            // 变体额外施加的效果（例如"处决·烬"额外上流血）。
            for apply in variant_asset.map_or(&[][..], |variant| &variant.applies) {
                effects.write(crate::skill::Effect::ApplyStatus(
                    crate::skill::StatusApply {
                        target,
                        power: attack_power,
                        kind: save_kind,
                        effect: apply.effect.clone(),
                        stacks: apply.stacks,
                    },
                ));
            }
        }
    }
}

/// 伤害阶段纯计算结果（命中/暴击的随机判定在 `damage_system` 完成，便于单测顺序）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DamageOutcome {
    pub amount: Milli,
    pub hit: bool,
    pub crit: bool,
}

/// 抗性倍率：正抗性最多 70%，负抗性视为易伤且最多 +50%；
/// 穿透只抵消正抗性，不会把伤害抬到 100% 以上（易伤时也不叠加穿透）。
fn resist_factor(resistance: f32, penetration: f32) -> Factor {
    let multiplier = if resistance >= 0.0 {
        let capped = resistance.min(0.70);
        let effective = (capped - penetration.max(0.0)).max(0.0);
        1.0 - effective
    } else {
        let vulnerability = (-resistance).min(0.50);
        1.0 + vulnerability
    };
    // 抗性本身是"倍率"语义：`0.7` → `-30%` 加成 → `Factor::percent_f32(-30.0)`。
    Factor::percent_f32((multiplier - 1.0) * 100.0)
}

/// 把定点伤害按浮点倍率缩放（只用于暴击/掩体/形状这类数据侧倍率）。
///
/// 结果仍以 [`Milli`] 保存；倍率来自内容/机制层时优先用 `Factor` 直接相乘。
pub(crate) fn scale_amount(amount: Milli, factor: f32) -> Milli {
    Milli::from_f32(amount.to_f32() * factor)
}

/// 伤害阶段的攻方数值：暴击倍率与护甲穿透都是**旋钮**（来自 [`CombatStats`]）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AttackProfile {
    /// 暴击倍率（1.6 = 160% 伤害）；`crit == false` 时不参与。
    pub crit_mult: f32,
    /// 护甲穿透（定点）。
    pub armor_pen: Milli,
}

/// 伤害阶段的守方数值：护甲来自 `Final<Armor>`，韧性是旋钮（来自 [`CombatStats`]）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DefenseProfile {
    /// 护甲（定点，来自 `Final<combat::Armor>`）。
    pub armor: Milli,
    /// 护甲韧性：最多吸收这一击的百分比（0.0..=1.0）。
    pub hardiness: f32,
}

/// 纯函数：按固定顺序算最终伤害：
/// 暴击倍率 → 护甲（仅物理且非环境，hardiness 封顶） → 抗性-穿透 → 平减 → 掩体。
///
/// - `is_attack == false`（DoT/环境）：跳过暴击/护甲；
/// - `damage_type.environmental == true`：跳过护甲与抗性阶段（只吃平减）；
/// - 掩体只在 `ignores_cover == false` 时乘；
/// - 全程定点（[`Milli`]）：不再在阶段之间取整，落地时才扣池；
/// - 攻守数值由调用方从 `Final<...>` / 旋钮现场取（[`AttackProfile`] / [`DefenseProfile`]），
///   不在组件里缓存派生值。
#[expect(clippy::too_many_arguments, reason = "伤害管线阶段显式展开，便于单测")]
pub fn damage_stages(
    base_amount: Milli,
    hit: bool,
    crit: bool,
    is_attack: bool,
    attack: Option<AttackProfile>,
    defense: Option<DefenseProfile>,
    damage_type: Option<&DamageTypeAsset>,
    resistances: Option<&Resistances>,
    penetrations: Option<&Penetrations>,
    reductions: Option<&DamageReduction>,
    cover: f32,
    ignores_cover: bool,
) -> DamageOutcome {
    if !hit {
        return DamageOutcome {
            amount: Milli::ZERO,
            hit: false,
            crit: false,
        };
    }

    let mut amount = base_amount.max(Milli::ZERO);

    // 环境/真实伤害跳过一切百分比减伤（护甲与抗性）。
    let environmental = damage_type.is_some_and(|damage_type| damage_type.environmental);

    // 暴击 + 护甲（攻击类且非环境伤害才走）。
    if is_attack && let (Some(attack), Some(defense)) = (attack, defense) {
        if crit {
            amount = scale_amount(amount, attack.crit_mult.max(1.0));
        }
        let physical = !environmental
            && damage_type.is_none_or(|damage_type| damage_type.power_kind == PowerKind::Physical);
        if physical {
            let armor = (defense.armor - attack.armor_pen).max(Milli::ZERO);
            let cap = scale_amount(amount, defense.hardiness.clamp(0.0, 1.0));
            amount = (amount - armor.min(cap)).max(Milli::ZERO);
        }
    }

    let resist_key = damage_type
        .and_then(|damage_type| damage_type.resist_key.as_deref())
        .unwrap_or("physical");

    // 抗性 - 穿透（环境/真实伤害跳过）。
    if !environmental {
        let resistance = resistances.map_or(0.0, |resistances| resistances.get(resist_key));
        let penetration = penetrations.map_or(0.0, |penetrations| penetrations.get(resist_key));
        amount *= resist_factor(resistance, penetration);
    }

    // 平减。
    let reduction = reductions.map_or(0, |reductions| reductions.get(resist_key));
    amount = (amount - Milli::from_int(reduction.max(0))).max(Milli::ZERO);

    // 掩体（战斗与体素的唯一交点由调用方查表后传入，本函数不碰体素类型）。
    if !ignores_cover {
        amount = scale_amount(amount, 1.0 - cover.clamp(0.0, 1.0));
    }

    DamageOutcome {
        amount,
        hit: true,
        crit,
    }
}

/// 伤害系统：命中/暴击掷骰 → `damage_stages` → 落到 `Health` → 发 `DamageApplied`。
/// 命中方向：用攻击者相对目标的方位与目标朝向做点积判定。
///
/// - 目标没有 `Facing` 或攻击者没有位置（DoT/环境）→ 正面（不享受背刺）。
/// - 点积 > 0 = 正面，= 0 = 侧面，< 0 = 背面。
pub fn hit_side(
    source: Option<Entity>,
    target: Entity,
    footprints: &Query<&Footprint>,
    facings: &Query<&crate::components::Facing>,
) -> crate::combat::plates::HitSide {
    use crate::combat::plates::HitSide;
    let Ok(facing) = facings.get(target) else {
        return HitSide::Front;
    };
    let (Ok(target_footprint), Some(source)) = (footprints.get(target), source) else {
        return HitSide::Front;
    };
    let Ok(source_footprint) = footprints.get(source) else {
        return HitSide::Front;
    };
    let dx = source_footprint.origin.x - target_footprint.origin.x;
    let dy = source_footprint.origin.y - target_footprint.origin.y;
    let dot = dx * facing.dx + dy * facing.dy;
    if dot > 0 {
        HitSide::Front
    } else if dot == 0 {
        HitSide::Flank
    } else {
        HitSide::Back
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "伤害结算要同时读攻守双方与抗性/穿透/平减/体素，参数显式展开便于核对管线顺序"
)]
pub fn damage_system(
    mut events: MessageReader<DamageEvent>,
    damage_types: Res<Assets<DamageTypeAsset>>,
    fighters: Query<(DerivedView, &CombatStats)>,
    mut healths: Query<PoolMut<Health>>,
    resistances: Query<&Resistances>,
    penetrations: Query<&Penetrations>,
    reductions: Query<&DamageReduction>,
    footprints: Query<&Footprint>,
    voxel: Option<Res<voxel::query::VoxelWorld>>,
    mut random: Option<ResMut<Random>>,
    mut applied: MessageWriter<DamageApplied>,
    mut saves: Query<&mut LethalSave>,
    mut saved: MessageWriter<LethalSaved>,
    mut armor_hooks: PlateHooks,
    facings: Query<&crate::components::Facing>,
) {
    for event in events.read() {
        let damage_type = event
            .damage_type
            .as_ref()
            .and_then(|handle| damage_types.get(handle));

        // 命中/暴击/护甲需要的派生值从 `Final<...>` 现场读，旋钮从 [`CombatStats`] 读：
        // 攻守双方都只有"有派生值 + 有旋钮"时才掷骰（缺组件 = 测试木桩，跳过随机）。
        let attacker = event.source.and_then(|source| fighters.get(source).ok());
        let defender = fighters.get(event.target).ok();

        // ① 命中 / ② 暴击（只有攻击类伤害掷骰）。
        let mut hit = true;
        let mut crit = false;
        if event.is_attack
            && let (Some((attack_view, attack_knobs)), Some((defend_view, _))) =
                (attacker.as_ref(), defender.as_ref())
        {
            let hit_chance = Accuracy::new(attack_view.accuracy.value())
                .chance(Evasion::new(defend_view.evasion.value()));
            hit = match random.as_mut() {
                Some(rng) => hit_chance.roll(rng.rng()),
                None => true,
            };
            if hit {
                let crit_percent =
                    (attack_knobs.crit_chance.clamp(0.0, 1.0) * 100.0).round() as i32;
                let crit_chance = Chance::from_percent(crit_percent);
                crit = match random.as_mut() {
                    Some(rng) => crit_chance.roll(rng.rng()),
                    None => false,
                };
            }
        }

        if !hit {
            applied.write(DamageApplied {
                source: event.source,
                target: event.target,
                damage_type: event.damage_type.clone(),
                amount: Milli::ZERO,
                hit: false,
                crit: false,
                direct: event.is_attack,
            });
            continue;
        }

        // ⑥ 掩体查询（战斗与体素的唯一交点就在这里）。
        let cover = if event.ignores_cover {
            0.0
        } else {
            match (voxel.as_deref(), footprints.get(event.target)) {
                (Some(world), Ok(footprint)) => world.cover_at(footprint.origin),
                _ => 0.0,
            }
        };

        // ⑤.4 命中方向：按目标朝向判定正面 / 侧面 / 背面（背刺加成 + 绕盾）。
        let side = hit_side(event.source, event.target, &footprints, &facings);
        let side_multiplier: f32 = if event.is_attack {
            match side {
                crate::combat::plates::HitSide::Back => 1.25,
                crate::combat::plates::HitSide::Flank => 1.10,
                crate::combat::plates::HitSide::Front => 1.0,
            }
        } else {
            1.0
        };
        let incoming = if (side_multiplier - 1.0).abs() > f32::EPSILON {
            event.amount * Factor::from_percent((side_multiplier * 100.0).round() as i32)
        } else {
            event.amount
        };

        // 攻守数值现场组装成阶段输入（不落任何快照组件）。
        let attack = attacker.as_ref().map(|(_, knobs)| AttackProfile {
            crit_mult: knobs.crit_mult,
            armor_pen: knobs.armor_pen,
        });
        let defense = defender.as_ref().map(|(view, knobs)| DefenseProfile {
            armor: view.armor.value(),
            hardiness: knobs.hardiness,
        });
        let outcome = damage_stages(
            incoming,
            hit,
            crit,
            event.is_attack,
            attack,
            defense,
            damage_type,
            resistances.get(event.target).ok(),
            event.source.and_then(|s| penetrations.get(s).ok()),
            reductions.get(event.target).ok(),
            cover,
            event.ignores_cover,
        );
        // ⑤.5 护甲板（部位）吸收：先扣板子耐久，破板溢出才进生命。
        // 与九命同层内联——跨系统往返会出现"先掉血后破甲"的错序。
        let mut outcome_amount = outcome.amount;
        if outcome.hit
            && let Ok(mut armor) = armor_hooks.plates.get_mut(event.target)
        {
            let (overflow, broken_index) = armor.absorb(side, outcome_amount);
            if let Some(index) = broken_index {
                let plate = &armor.plates[index];
                armor_hooks
                    .broken
                    .write(crate::combat::plates::PlateBroken {
                        unit: event.target,
                        name: plate.name.clone(),
                    });
                // 破板施加状态（破甲/虚弱等）：走 Effect 管线统一结算。
                if let Some(effect) = plate.break_effect.clone() {
                    armor_hooks.effects.write(ApplyEffect {
                        target: event.target,
                        effect,
                        stacks: plate.break_stacks,
                        power: Milli::from_int(500),
                        kind: PowerKind::Physical,
                    });
                }
            }
            outcome_amount = overflow;
        }

        // 实际落地伤害直接扣定点池：`DamageApplied.amount` 就是池上的实际变化量，
        // 不再经过 `i32` 往返（`to_int()` 只用于显示/阈值比较）。
        let landed = match healths.get_mut(event.target) {
            Ok(mut health) => {
                let before = health.current();
                // 九命（S6a）：致命伤害先拦截，改写为守 1..=max 血。
                if outcome.hit
                    && let Ok(mut save) = saves.get_mut(event.target)
                    && let Some(remaining) = save.try_save(before, outcome_amount, &mut random)
                {
                    health.set_current(remaining);
                    let landed = before - remaining;
                    saved.write(LethalSaved {
                        unit: event.target,
                        remaining_hp: remaining,
                    });
                    applied.write(DamageApplied {
                        source: event.source,
                        target: event.target,
                        damage_type: event.damage_type.clone(),
                        amount: landed,
                        hit: true,
                        crit: outcome.crit,
                        direct: event.is_attack,
                    });
                    before - health.current()
                } else {
                    health.take(outcome_amount);
                    before - health.current()
                }
            }
            Err(_) => Milli::ZERO,
        };
        applied.write(DamageApplied {
            source: event.source,
            target: event.target,
            damage_type: event.damage_type.clone(),
            amount: landed,
            hit: outcome.hit,
            crit: outcome.crit,
            direct: event.is_attack,
        });
    }
}

/// 伤害结算里的护甲板相关访问（板子耐久 / 破板消息 / 破板效果）。
///
/// 打包成 `SystemParam` 只为把 `damage_system` 的参数压回 Bevy 的 16 上限；
/// 这三个访问总是一起用，语义上也是一件事。
#[derive(bevy::ecs::system::SystemParam)]
pub struct PlateHooks<'w, 's> {
    plates: Query<'w, 's, &'static mut crate::combat::plates::ArmorPlates>,
    broken: MessageWriter<'w, crate::combat::plates::PlateBroken>,
    effects: MessageWriter<'w, ApplyEffect>,
}

/// 单次伤害达到目标最大生命的一定比例就打断其施法（"够痛就打断"）。
pub const DAMAGE_INTERRUPT_PERCENT: i32 = 10;

/// 伤害打断：读 `DamageApplied`，对正在前摇且可打断的目标发 `InterruptEvent`。
///
/// 直接作用在**实际落地伤害**上（不是结算前的数值），所以抗性/护甲会削弱打断能力。
/// 忽略类别匹配——伤害打断不看伤害系别，只看疼不疼。
pub fn damage_interrupt_system(
    mut applied: MessageReader<DamageApplied>,
    actions: Query<(&ActionOf, &CastState)>,
    pools: Query<PoolView<Health>>,
    mut interrupts: MessageWriter<InterruptEvent>,
) {
    for event in applied.read() {
        if !event.hit || event.amount <= Milli::ZERO {
            continue;
        }
        let Some((_, cast)) = actions
            .iter()
            .find(|(action_of, _)| action_of.0 == event.target)
        else {
            continue;
        };
        if cast.phase != CastPhase::Windup || !cast.interruptible {
            continue;
        }
        let Ok(health) = pools.get(event.target) else {
            continue;
        };
        let threshold =
            Milli::from_int((health.max().to_int() * DAMAGE_INTERRUPT_PERCENT / 100).max(1));
        if event.amount >= threshold {
            interrupts.write(InterruptEvent {
                target: event.target,
                class: cast.interrupt_class,
                power: event.amount,
                ignore_class: true,
            });
        }
    }
}

/// 消费反应选择：校验窗口 → 扣资源/冷却 → 发打断或反制消息。
#[expect(
    clippy::too_many_arguments,
    reason = "反应结算要同时校验窗口/技能书/资源并发两类消息，参数显式展开"
)]
pub fn react_choice_system(
    mut choices: MessageReader<ReactChoice>,
    time: Res<Time<Fixed>>,
    windows: Query<&ReactWindow>,
    talents: Query<TalentParts>,
    levels: Query<&TalentLevel>,
    owners: Query<&TalentOf>,
    mut cooldowns: Query<&mut CooldownRemaining>,
    mut manas: Query<PoolMut<Mana>>,
    mut staminas: Query<PoolMut<Stamina>>,
    mut commands: Commands,
    mut interrupts: MessageWriter<InterruptEvent>,
    mut counters: MessageWriter<CounterEvent>,
) {
    let now = time.elapsed();
    for choice in choices.read() {
        let Ok(window) = windows.get(choice.actor) else {
            continue;
        };
        if now > window.expires_at || window.allowed != choice.kind {
            close_react_window(&mut commands, choice.actor);
            continue;
        }
        // 窗口里的实例必须属于反应者（窗口是挂在反应者身上的）。
        if owners.get(window.talent).map(|owner| owner.0).ok() != Some(choice.actor) {
            continue;
        }
        let Some(parts) = talents.get(window.talent).ok() else {
            continue;
        };
        let level = levels.get(window.talent).map_or(1, |level| level.0);
        let Some(react) = parts.react_at(level) else {
            continue;
        };
        let mut mana = manas.get_mut(choice.actor).ok();
        let mut stamina = staminas.get_mut(choice.actor).ok();
        if !react.cost.try_spend(mana.as_mut(), stamina.as_mut(), level) {
            close_react_window(&mut commands, choice.actor);
            continue;
        }
        if let Ok(mut cooldown) = cooldowns.get_mut(window.talent) {
            cooldown.0 = react.cooldown;
        }
        let source = window.source_cast;
        match window.allowed {
            ReactKind::Interrupt => {
                // 打断类别来自**发起反应的技能**（`window.talent`），不是被打断的目标。
                // `interrupt_system` 会拿它和目标前摇的 `interrupt_class` 比对。
                interrupts.write(InterruptEvent {
                    target: source,
                    class: parts.interrupt_class(),
                    power: Milli::from_int(3),
                    ignore_class: false,
                });
            }
            ReactKind::Counter | ReactKind::Dodge | ReactKind::Reflect => {
                counters.write(CounterEvent {
                    actor: choice.actor,
                    target: source,
                    kind: window.allowed,
                });
            }
        }
        close_react_window(&mut commands, choice.actor);
    }
}

/// 冷却锚点：按实例参数的 `cooldown_from` 决定从哪一帧开始倒计时。
pub fn cooldown_start_system(
    mut started: MessageReader<CastStarted>,
    mut activated: MessageReader<CastActivated>,
    mut finished: MessageReader<CastFinished>,
    talents: Query<TalentParts>,
    levels: Query<&TalentLevel>,
    mut cooldowns: Query<&mut CooldownRemaining>,
) {
    for event in started.read() {
        set_cooldown(
            &talents,
            &levels,
            &mut cooldowns,
            event.talent,
            CooldownFrom::WindupStart,
        );
    }
    for event in activated.read() {
        set_cooldown(
            &talents,
            &levels,
            &mut cooldowns,
            event.talent,
            CooldownFrom::Active,
        );
    }
    for event in finished.read() {
        set_cooldown(
            &talents,
            &levels,
            &mut cooldowns,
            event.talent,
            CooldownFrom::RecoveryEnd,
        );
    }
}

fn set_cooldown(
    talents: &Query<TalentParts>,
    levels: &Query<&TalentLevel>,
    cooldowns: &mut Query<&mut CooldownRemaining>,
    talent: Entity,
    anchor: CooldownFrom,
) {
    let Some(parts) = talents.get(talent).ok() else {
        return;
    };
    if parts.cooldown_from() != anchor {
        return;
    }
    let Ok(mut cooldown) = cooldowns.get_mut(talent) else {
        return;
    };
    let level = levels.get(talent).map_or(1, |level| level.0);
    cooldown.0 = parts.cooldown_with_level(level);
}

/// 回复目标：带回复余数的单位可选的耐力/法力池。
type RegenTargets<'w, 's> =
    Query<'w, 's, (Entity, Option<PoolMut<Mana>>, Option<PoolMut<Stamina>>), With<ResourceRegen>>;

/// 资源回复：法力/耐力每秒按上限 3% 回复（设计文档"每回合 +3%"；实时下按 1s 结算）。
///
/// 池只存"当前值 / 上限"，回复速率是规则层的策略：这里结算余数再写回池。
pub fn resource_regen_system(
    time: Res<Time<Fixed>>,
    mut actors: RegenTargets,
    mut regens: Query<&mut ResourceRegen>,
) {
    let dt = time.delta_secs();
    for (entity, mana, stamina) in &mut actors {
        let Ok(mut regen) = regens.get_mut(entity) else {
            continue;
        };
        if let Some(mut mana) = mana {
            let point = regen.accrue(dt, mana.max(), 0.03, RegenKind::Mana);
            if point > Milli::ZERO {
                mana.restore(point);
            }
        }
        if let Some(mut stamina) = stamina {
            let point = regen.accrue(dt, stamina.max(), 0.03, RegenKind::Stamina);
            if point > Milli::ZERO {
                stamina.restore(point);
            }
        }
    }
}

/// 冷却倒计时（每个天赋实例一份）。
pub fn cooldown_tick_system(time: Res<Time<Fixed>>, mut cooldowns: Query<&mut CooldownRemaining>) {
    let dt = time.delta_secs();
    for mut cooldown in &mut cooldowns {
        if cooldown.0 > 0.0 {
            cooldown.0 = (cooldown.0 - dt).max(0.0);
        }
    }
}

/// 施加/叠加状态效果：**每个效果是一个实体**。
///
/// 流程：强度对抗（`Potency`）→ 叠层合并 → 刷新 `ExpiresAt` / 重排 `Deadline`。
/// 完全抵抗时**不创建**效果；时长按倍率缩放（基准时长来自效果资产）。
pub fn apply_effects_system(
    time: Res<Time<Fixed>>,
    mut commands: Commands,
    mut requests: MessageReader<ApplyEffect>,
    assets: Res<Assets<EffectAsset>>,
    targets: Query<&Effects>,
    saves: Query<DerivedView>,
    instances: Query<(&EffectInstance, Option<&Expired>)>,
) {
    let now = time.elapsed();
    for request in requests.read() {
        let Some(asset) = assets.get(&request.effect) else {
            continue;
        };
        let target = request.target;

        // ① 强度对抗：强度 vs 该系豁免；完全抵抗则不施加。
        let factor = match saves.get(target) {
            Ok(view) => {
                let save = match request.kind {
                    PowerKind::Physical => view.physical_save.value(),
                    PowerKind::Spell => view.spell_save.value(),
                    PowerKind::Mind => view.mind_save.value(),
                };
                effect_runtime::SaveCheck::factor(request.power, save)
            }
            // 目标没有派生值（测试木桩）时视为无豁免。
            Err(_) => Factor::ONE,
        };
        if factor == <effect_runtime::SaveCheck as Potency>::MIN {
            continue;
        }

        let duration = effect_runtime::scale_seconds(asset.duration, factor);
        let stacks = request.stacks.max(1);
        let interval = effect_runtime::interval_of(asset);

        // ② 已有效果：合并层数并刷新时长。
        let existing = targets.get(target).ok().and_then(|effects| {
            effects
                .collection()
                .iter()
                .find(|effect| {
                    instances.get(**effect).is_ok_and(|(instance, expired)| {
                        instance.effect.id() == request.effect.id() && expired.is_none()
                    })
                })
                .copied()
        });

        if let Some(entity) = existing {
            let current = instances
                .get(entity)
                .map_or(stacks, |(instance, _)| instance.stacks);
            let merged =
                effect_runtime::stack_rule(asset.stacking).merge(current, stacks, asset.max_stacks);
            commands.entity(entity).insert((
                EffectInstance {
                    effect: request.effect.clone(),
                    stacks: merged,
                },
                ExpiresAt::after(now, secs(duration)),
            ));
            if interval > 0.0 {
                commands
                    .entity(entity)
                    .insert(Deadline::after(now, secs(interval)));
            }
            continue;
        }

        // ③ 新效果实体。
        let mut entity = commands.spawn((
            EffectInstance {
                effect: request.effect.clone(),
                stacks: stacks.min(asset.max_stacks.max(1)),
            },
            EffectOf(target),
            ExpiresAt::after(now, secs(duration)),
        ));
        if interval > 0.0 {
            entity.insert(Deadline::after(now, secs(interval)));
        }
    }
}

/// 周期 tick：消费 `Due`，对到期的效果实体结算一次并排下一拍。
pub fn tick_effects_system(
    time: Res<Time<Fixed>>,
    due: Res<Due>,
    assets: Res<Assets<EffectAsset>>,
    mut effects: Query<(&EffectInstance, &EffectOf), Without<Expired>>,
    mut pools: Query<PoolMut<Health>>,
    mut commands: Commands,
    mut damage: MessageWriter<DamageEvent>,
) {
    let now = time.elapsed();
    for (_, entity) in &due.deadlines {
        let Ok((instance, effect_of)) = effects.get_mut(*entity) else {
            continue;
        };
        let Some(asset) = assets.get(&instance.effect) else {
            continue;
        };
        let Ok(mut pool) = pools.get_mut(effect_of.0) else {
            continue;
        };

        if let Some(event) =
            effect_runtime::tick_event(asset, instance.stacks, pool.current(), pool.max())
        {
            match event {
                effect_runtime::StatusTickEvent::Damage {
                    damage_type,
                    amount,
                } => {
                    damage.write(DamageEvent {
                        source: None,
                        target: effect_of.0,
                        amount,
                        damage_type: Some(damage_type),
                        // 持续伤害不走命中/暴击/护甲，只吃抗性/平减。
                        is_attack: false,
                        // 持续伤害不因掩体减伤（规则层决定；v1 固定）。
                        ignores_cover: true,
                    });
                }
                effect_runtime::StatusTickEvent::Heal { amount } => {
                    pool.restore(amount);
                }
            }
        }

        // 排下一拍：仍是绝对时刻，不会因漏步累积误差。
        let interval = effect_runtime::interval_of(asset);
        if interval > 0.0 {
            commands
                .entity(*entity)
                .insert(Deadline::after(now, secs(interval)));
        } else {
            commands.entity(*entity).remove::<Deadline>();
        }
    }
}

/// 到期效果清场：`expire_deadlines` 打上 `Expired` 后由这里 despawn。
pub fn cleanup_expired_effects(
    mut commands: Commands,
    expired: Query<Entity, (With<EffectInstance>, With<Expired>)>,
) {
    for entity in &expired {
        commands.entity(entity).despawn();
    }
}

// ---------------------------------------------------------------------------
// 无头脚手架（测试用：裸 World + Schedule，不依赖资产系统）
// ---------------------------------------------------------------------------

/// 建一个只含内容层基础资源的世界（测试/回放用）。
pub fn build_world() -> World {
    let mut world = World::new();
    world.insert_resource(combat::time::fixed_clock());
    world.insert_resource(Time::<Virtual>::default());
    world.insert_resource(Random::from_seed(0xE6E0_0001));
    world.insert_resource(Due::default());
    world.init_resource::<Assets<EffectAsset>>();
    world.init_resource::<Assets<DamageTypeAsset>>();
    world.init_resource::<Assets<VariantAsset>>();
    world.init_resource::<Assets<content_data::loaders::surface_loader::SurfaceAsset>>();
    world.init_resource::<Assets<content_data::loaders::object_loader::ObjectAsset>>();
    // 属性/池重算需要的公式参数资源（没有配置资产时走默认值）。
    crate::attributes::init_assets(&mut world);
    world.init_resource::<Assets<combat::VitalsParams>>();

    bevy::ecs::message::MessageRegistry::register_message::<CastRequest>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<CastStarted>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<CastActivated>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<CastFinished>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<CastInterrupted>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<InterruptEvent>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<ReactChoice>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<CounterEvent>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<TalentLevelUp>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<DamageEvent>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<DamageApplied>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<ApplyEffect>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<ProjectileImpact>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<crate::skill::Effect>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<crate::skill::trigger::OnHit>(
        &mut world,
    );
    bevy::ecs::message::MessageRegistry::register_message::<crate::skill::trigger::OnMiss>(
        &mut world,
    );
    bevy::ecs::message::MessageRegistry::register_message::<crate::skill::trigger::OnKill>(
        &mut world,
    );
    bevy::ecs::message::MessageRegistry::register_message::<crate::skill::ProcessStarted>(
        &mut world,
    );
    bevy::ecs::message::MessageRegistry::register_message::<crate::skill::ProcessFinished>(
        &mut world,
    );
    bevy::ecs::message::MessageRegistry::register_message::<LethalSaved>(&mut world);
    bevy::ecs::message::MessageRegistry::register_message::<crate::combat::plates::PlateBroken>(
        &mut world,
    );
    bevy::ecs::message::MessageRegistry::register_message::<crate::skill::DisplacementApplied>(
        &mut world,
    );
    bevy::ecs::message::MessageRegistry::register_message::<crate::combat::surface::SurfaceReacted>(
        &mut world,
    );
    world
}

/// 组装内容层调度。
pub fn build_schedule() -> Schedule {
    let mut schedule = Schedule::default();
    schedule.configure_sets(
        (
            ContentSet::Equipment,
            ContentSet::Recompute,
            ContentSet::Vitals,
            ContentSet::TalentRuntime,
            ContentSet::CastStart,
            // `collect_due` 放在 `CastStart` 之后：本步新建的 `Deadline::at(now)`
            // （零时长技能）能在同一步被收集，行为与"起手即结算"一致。
            ContentSet::Due,
            ContentSet::React,
            ContentSet::CastTick,
            ContentSet::TalentEffect,
            ContentSet::Projectile,
            ContentSet::Settle,
            ContentSet::Status,
            ContentSet::Damage,
            ContentSet::Trigger,
            ContentSet::ReactChoice,
            ContentSet::Interrupt,
            ContentSet::Cooldown,
            ContentSet::Messages,
        )
            .chain(),
    );

    schedule.add_systems(
        (crate::equipment::sync_equipment, sync_talents).in_set(ContentSet::Equipment),
    );
    schedule.add_systems(collect_due.in_set(ContentSet::Due));
    schedule.add_systems(crate::attributes::recompute_systems().in_set(ContentSet::Recompute));
    schedule.add_systems(crate::vitals::systems().in_set(ContentSet::Vitals));
    schedule.add_systems(
        (talent_level_up_system, sync_react_ready_system)
            .chain()
            .in_set(ContentSet::TalentRuntime),
    );
    schedule.add_systems(cast_start_system.in_set(ContentSet::CastStart));
    schedule.add_systems(react_system.in_set(ContentSet::React));
    schedule.add_systems(cast_tick_system.in_set(ContentSet::CastTick));
    schedule.add_systems(talent_effect_system.in_set(ContentSet::TalentEffect));
    schedule.add_systems(projectile_system.in_set(ContentSet::Projectile));
    schedule.add_systems(
        (
            crate::skill::settle_effects,
            crate::combat::surface::surface_hazard_system,
        )
            .chain()
            .in_set(ContentSet::Settle),
    );
    schedule.add_systems(
        (
            apply_effects_system,
            expire_deadlines,
            tick_effects_system,
            cleanup_expired_effects,
            crate::effects::sync_effect_modifiers,
            crate::effects::sync_control_effects,
        )
            .chain()
            .in_set(ContentSet::Status),
    );
    schedule.add_systems(
        (damage_system, damage_interrupt_system)
            .chain()
            .in_set(ContentSet::Damage),
    );
    schedule.add_systems(
        (
            crate::skill::trigger::emit_combat_events,
            crate::skill::trigger::fire_triggers,
            crate::combat::surface::surface_reaction_system,
        )
            .chain()
            .in_set(ContentSet::Trigger),
    );
    schedule.add_systems(
        (cleanup_expired_react_windows, react_choice_system)
            .chain()
            .in_set(ContentSet::ReactChoice),
    );
    schedule.add_systems(interrupt_system.in_set(ContentSet::Interrupt));
    schedule.add_systems(
        (
            resource_regen_system,
            cooldown_start_system,
            cooldown_tick_system,
        )
            .chain()
            .in_set(ContentSet::Cooldown),
    );
    schedule.add_systems(message_update_system.in_set(ContentSet::Messages));

    schedule
}

/// 推进一步固定步长并跑一次调度。
pub fn step(world: &mut World, schedule: &mut Schedule) {
    let timestep = world.resource::<Time<Fixed>>().timestep();
    world.resource_mut::<Time<Fixed>>().advance_by(timestep);
    schedule.run(world);
}

/// 推进 `n` 步。
pub fn step_n(world: &mut World, schedule: &mut Schedule, n: usize) {
    for _ in 0..n {
        step(world, schedule);
    }
}
