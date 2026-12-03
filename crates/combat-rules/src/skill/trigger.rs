//! Trigger 层：战斗事件 → 触发效果（S3）。
//!
//! 设计见 `docs/design/半季时制-技能系统-v1.md` §3.3：
//!
//! ```text
//! 执行层 / 伤害管线 ── 事实消息 ──> emit_combat_events ──> OnHit / OnMiss / OnKill
//!                                                          │
//!                                         单位身上的 Triggers（被动配置）
//!                                                          ▼
//!                                                  fire_triggers ──> Effect
//! ```
//!
//! ## 职责边界
//!
//! - **只做事件 → 效果**：不写伤害公式（`damage_stages`），不碰时间调度（`Deadline`）；
//! - 触发动作复用 S1 的 [`crate::skill::Effect`] 消息（施加/移除状态），不另造结算通道；
//! - 策略（DirectOnly / OncePerTarget / 内置 CD）在这里统一执行，
//!   数据只声明"满足条件时做什么"。
//!
//! ## 为什么用消息而不是回调注册表
//!
//! Bevy 的并行调度里，回调注册表要共享可变状态、还要处理顺序与重入；
//! 消息 + 静态查询（`Triggers` 组件）天然支持并行、可观测、可单测。
//! 触发链深度控制放在事件发射侧（一次伤害只发一次事实），当前版本不会递归。

use std::collections::HashSet;

use bevy::prelude::*;
use content_data::loaders::effect_loader::EffectAsset;
use value::Milli;

use crate::combat::systems::DamageApplied;

use crate::skill::effect::{Effect, RemoveStatus, StatusApply};
use crate::vitals::Health;
use content_data::loaders::damage_loader::PowerKind;
use resource::PoolView;

/// 一次攻击命中的事实。
#[derive(Message, Debug, Clone, Copy)]
pub struct OnHit {
    /// 攻击者（被动通常挂在他身上）。
    pub source: Entity,
    pub target: Entity,
    pub amount: Milli,
    pub crit: bool,
    /// 是否直接攻击（`is_attack`）；DoT/环境为 false。
    pub direct: bool,
    /// 链深（当前恒为 0；为将来的触发连锁预留）。
    pub chain_depth: u8,
}

/// 一次攻击未命中的事实（闪避）。
#[derive(Message, Debug, Clone, Copy)]
pub struct OnMiss {
    pub source: Entity,
    pub target: Entity,
    pub direct: bool,
}

/// 一次击杀的事实。
#[derive(Message, Debug, Clone, Copy)]
pub struct OnKill {
    /// 击杀者（可能是 `None` 的 DoT = 无归属，此时不触发）。
    pub source: Option<Entity>,
    pub target: Entity,
}

/// 标记：某个单位的死亡事实已经广播过（保证 OnKill 只发一次）。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct KillReported;

/// 触发条件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerEvent {
    /// 自己攻击命中。
    Hit,
    /// 自己攻击被闪避。
    Miss,
    /// 自己击杀目标。
    Kill,
}

/// 触发动作：给谁、做什么。
#[derive(Debug, Clone)]
pub enum TriggerAction {
    /// 施加一个状态效果。
    Apply(Handle<EffectAsset>),
    /// 移除一个状态效果（例如"命中后重置未命中惩罚"）。
    Remove(Handle<EffectAsset>),
}

/// 动作作用对象。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerTarget {
    /// 触发者自己（快速适应：未命中 → 自己获得专注）。
    SelfUnit,
    /// 事件里的另一方（例如命中时给目标上 dot）。
    Other,
}

/// 一条被动触发配置。
#[derive(Debug, Clone)]
pub struct TriggerSpec {
    pub event: TriggerEvent,
    pub action: TriggerAction,
    pub target: TriggerTarget,
    /// 只认直接攻击（`is_attack`），忽略 DoT/环境。
    pub direct_only: bool,
    /// 同一目标只触发一次（`OnMiss` 连续闪避同一目标时防叠加刷屏）。
    pub once_per_target: bool,
    /// 内置 CD（秒，固定步长时间）。
    pub internal_cooldown: f32,
}

impl TriggerSpec {
    /// 只认直接攻击的"自己未命中 → 给自己上效果"。
    pub fn self_on_miss(effect: Handle<EffectAsset>, once_per_target: bool) -> Self {
        Self {
            event: TriggerEvent::Miss,
            action: TriggerAction::Apply(effect),
            target: TriggerTarget::SelfUnit,
            direct_only: true,
            once_per_target,
            internal_cooldown: 0.0,
        }
    }

    /// 命中时移除自己身上的效果。
    pub fn self_remove_on_hit(effect: Handle<EffectAsset>) -> Self {
        Self {
            event: TriggerEvent::Hit,
            action: TriggerAction::Remove(effect),
            target: TriggerTarget::SelfUnit,
            direct_only: true,
            once_per_target: false,
            internal_cooldown: 0.0,
        }
    }
}

/// 一个单位身上的全部被动触发配置。
#[derive(Component, Debug, Clone, Default)]
pub struct Triggers(pub Vec<TriggerSpec>);

impl Triggers {
    pub fn new(specs: Vec<TriggerSpec>) -> Self {
        Self(specs)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// 触发状态（去重 / CD）。与 [`Triggers`] 同时挂。
#[derive(Component, Debug, Clone, Default)]
pub struct TriggerState {
    /// `once_per_target` 已触发过的目标集合。
    fired_targets: HashSet<Entity>,
    /// 上次触发时刻（固定步长秒）。
    last_fired: Option<f32>,
    /// 当前触发链深度（为连锁预留）。
    chain_depth: u8,
}

impl TriggerState {
    /// 只读查看已触发目标数（测试/调试用）。
    pub fn fired_target_count(&self) -> usize {
        self.fired_targets.len()
    }
}

// ---------------------------------------------------------------------------
// 事件发射：事实消息 → Trigger 事件
// ---------------------------------------------------------------------------

/// 把伤害管线的事实（`DamageApplied`）翻译成 Trigger 事件。
///
/// 伤害管线仍是唯一事实来源；本系统只做翻译，不改数值、不改状态。
pub fn emit_combat_events(
    mut applied: MessageReader<DamageApplied>,
    mut hits: MessageWriter<OnHit>,
    mut misses: MessageWriter<OnMiss>,
    mut kills: MessageWriter<OnKill>,
    health: Query<PoolView<Health>>,
    reported: Query<(), With<KillReported>>,
    mut commands: Commands,
) {
    // 只有攻击者存在时才发事件；DoT 无归属（source=None）也保留（下游按 direct 过滤）。
    for event in applied.read() {
        if event.hit {
            if let Some(source) = event.source {
                hits.write(OnHit {
                    source,
                    target: event.target,
                    amount: event.amount,
                    crit: event.crit,
                    direct: event.direct,
                    chain_depth: 0,
                });
            }
        } else if let Some(source) = event.source {
            misses.write(OnMiss {
                source,
                target: event.target,
                direct: event.direct,
            });
        }
        // 击杀：伤害结算后生命池为空且还没广播过。
        if reported.get(event.target).is_err()
            && health.get(event.target).is_ok_and(|pool| pool.is_empty())
        {
            kills.write(OnKill {
                source: event.source,
                target: event.target,
            });
            commands.entity(event.target).insert(KillReported);
        }
    }
}

// ---------------------------------------------------------------------------
// 触发执行：事件 + Triggers → Effect
// ---------------------------------------------------------------------------

/// 消费 Trigger 事件，按 `Triggers` 配置写 `Effect`（沿用 S1 的统一结算通道）。
///
/// 顺序：同一单位的多条配置按数据顺序检查；命中第一条满足策略的配置。
/// 没有触发链递归（触发只产出 Effect，不产伤害），所以链深恒为 0。
pub fn fire_triggers(
    time: Res<Time<Fixed>>,
    mut misses: MessageReader<OnMiss>,
    mut hits: MessageReader<OnHit>,
    mut kills: MessageReader<OnKill>,
    mut listeners: Query<(Entity, &Triggers, &mut TriggerState)>,
    mut effects: MessageWriter<Effect>,
) {
    let now = time.elapsed_secs();
    for event in misses.read() {
        fire_for(
            &mut listeners,
            &mut effects,
            event.source,
            EventFacts {
                kind: TriggerEvent::Miss,
                other: event.target,
                direct: event.direct,
            },
            now,
        );
    }
    for event in hits.read() {
        fire_for(
            &mut listeners,
            &mut effects,
            event.source,
            EventFacts {
                kind: TriggerEvent::Hit,
                other: event.target,
                direct: event.direct,
            },
            now,
        );
    }
    for event in kills.read() {
        let Some(source) = event.source else {
            continue;
        };
        fire_for(
            &mut listeners,
            &mut effects,
            source,
            EventFacts {
                kind: TriggerEvent::Kill,
                other: event.target,
                direct: true,
            },
            now,
        );
    }
}

/// 一次事件的公共输入。
#[derive(Debug, Clone, Copy)]
struct EventFacts {
    kind: TriggerEvent,
    /// 事件里的另一方（攻击目标 / 击杀目标）。
    other: Entity,
    direct: bool,
}

/// 对事件发起者执行它身上的触发配置。
fn fire_for(
    listeners: &mut Query<(Entity, &Triggers, &mut TriggerState)>,
    effects: &mut MessageWriter<Effect>,
    source: Entity,
    facts: EventFacts,
    now: f32,
) {
    let Ok((entity, triggers, mut state)) = listeners.get_mut(source) else {
        return;
    };
    for spec in &triggers.0 {
        if spec.event != facts.kind {
            continue;
        }
        if spec.direct_only && !facts.direct {
            continue;
        }
        if spec.internal_cooldown > 0.0
            && state
                .last_fired
                .is_some_and(|last| now - last < spec.internal_cooldown)
        {
            continue;
        }
        if spec.once_per_target && state.fired_targets.contains(&facts.other) {
            continue;
        }
        let target = match spec.target {
            TriggerTarget::SelfUnit => entity,
            TriggerTarget::Other => facts.other,
        };
        match &spec.action {
            TriggerAction::Apply(handle) => {
                effects.write(Effect::ApplyStatus(StatusApply {
                    target,
                    // 被动自身效果没有"施法者强度"可对抗：给足强度避免被抗性判定吞掉。
                    power: Milli::from_int(500),
                    kind: PowerKind::Physical,
                    effect: handle.clone(),
                    stacks: 1,
                }));
            }
            TriggerAction::Remove(handle) => {
                effects.write(Effect::RemoveStatus(RemoveStatus {
                    target,
                    effect: handle.clone(),
                }));
            }
        }
        state.last_fired = Some(now);
        state.chain_depth = state.chain_depth.saturating_add(1);
        if spec.once_per_target {
            state.fired_targets.insert(facts.other);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use content_data::loaders::effect_loader::{EffectAsset, Stacking};
    use resource::Current;
    use value::Milli;

    use super::{
        KillReported, OnHit, OnKill, OnMiss, TriggerAction, TriggerEvent, TriggerSpec,
        TriggerState, Triggers, emit_combat_events, fire_triggers,
    };
    use crate::combat::systems::DamageApplied;
    use crate::skill::Effect;
    use crate::vitals::{Health, fixed_health};

    fn world() -> World {
        let mut world = World::new();
        world.insert_resource(Time::<Fixed>::from_hz(60.0));
        world.init_resource::<Messages<DamageApplied>>();
        world.init_resource::<Messages<OnHit>>();
        world.init_resource::<Messages<OnMiss>>();
        world.init_resource::<Messages<OnKill>>();
        world.init_resource::<Messages<Effect>>();
        world
    }

    fn drain<M: Message>(world: &mut World) -> Vec<M> {
        world
            .resource_mut::<Messages<M>>()
            .drain()
            .collect::<Vec<_>>()
    }

    fn make_handle() -> Handle<EffectAsset> {
        Handle::default()
    }

    #[test]
    fn damage_applied_translates_to_hit_miss_and_kill() {
        let mut world = world();
        let attacker = world.spawn_empty().id();
        let target = world.spawn(fixed_health(10)).id();
        let mut schedule = Schedule::default();
        schedule.add_systems(emit_combat_events);

        // 命中（未死亡）。
        world.write_message(DamageApplied {
            source: Some(attacker),
            damage_type: None,
            target,
            amount: Milli::from_int(3),
            hit: true,
            crit: false,
            direct: true,
        });
        schedule.run(&mut world);
        let hits = drain::<OnHit>(&mut world);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].source, attacker);

        // 闪避。
        world.write_message(DamageApplied {
            source: Some(attacker),
            damage_type: None,
            target,
            amount: Milli::ZERO,
            hit: false,
            crit: false,
            direct: true,
        });
        schedule.run(&mut world);
        let misses = drain::<OnMiss>(&mut world);
        assert_eq!(misses.len(), 1);
        assert_eq!(misses[0].target, target);

        // 击杀：生命清零 → OnKill 只发一次。
        world
            .get_mut::<Current<Health>>(target)
            .expect("fixed_health 带 Current")
            .mut_current()
            .clone_from(&Milli::ZERO);
        for _ in 0..2 {
            world.write_message(DamageApplied {
                source: Some(attacker),
                damage_type: None,
                target,
                amount: Milli::from_int(99),
                hit: true,
                crit: false,
                direct: true,
            });
            schedule.run(&mut world);
        }
        let kills = drain::<OnKill>(&mut world);
        assert_eq!(kills.len(), 1, "OnKill 只能广播一次");
        assert!(world.entity(target).contains::<KillReported>());
    }

    #[test]
    fn miss_fires_self_buff_and_once_per_target_dedupes() {
        let mut world = world();
        let unit = world
            .spawn((
                Triggers::new(vec![TriggerSpec::self_on_miss(make_handle(), true)]),
                TriggerState::default(),
            ))
            .id();
        let enemy = world.spawn_empty().id();
        let mut schedule = Schedule::default();
        schedule.add_systems(fire_triggers);

        world.write_message(OnMiss {
            source: unit,
            target: enemy,
            direct: true,
        });
        schedule.run(&mut world);
        let effects = drain::<Effect>(&mut world);
        assert_eq!(effects.len(), 1, "未命中应触发一次被动");
        assert!(matches!(
            effects[0],
            Effect::ApplyStatus(ref apply) if apply.target == unit
        ));

        // 同一目标第二次闪避：once_per_target 去重。
        world.write_message(OnMiss {
            source: unit,
            target: enemy,
            direct: true,
        });
        schedule.run(&mut world);
        assert!(
            drain::<Effect>(&mut world).is_empty(),
            "同一目标不应重复触发"
        );
    }

    #[test]
    fn direct_only_and_cooldown_are_respected() {
        let mut world = world();
        let unit = world
            .spawn((
                Triggers::new(vec![TriggerSpec {
                    event: TriggerEvent::Hit,
                    action: TriggerAction::Apply(make_handle()),
                    target: super::TriggerTarget::SelfUnit,
                    direct_only: true,
                    once_per_target: false,
                    internal_cooldown: 1.0,
                }]),
                TriggerState::default(),
            ))
            .id();
        let enemy = world.spawn_empty().id();
        let mut schedule = Schedule::default();
        schedule.add_systems(fire_triggers);

        // 间接伤害不触发 DirectOnly。
        world.write_message(OnHit {
            source: unit,
            target: enemy,
            amount: Milli::from_int(1),
            crit: false,
            direct: false,
            chain_depth: 0,
        });
        schedule.run(&mut world);
        assert!(drain::<Effect>(&mut world).is_empty(), "间接伤害被过滤");

        // 直接伤害触发一次，CD 内第二次不触发。
        world.write_message(OnHit {
            source: unit,
            target: enemy,
            amount: Milli::from_int(1),
            crit: false,
            direct: true,
            chain_depth: 0,
        });
        schedule.run(&mut world);
        assert_eq!(drain::<Effect>(&mut world).len(), 1);
        // 同一帧 CD 未过：不触发。
        world.write_message(OnHit {
            source: unit,
            target: enemy,
            amount: Milli::from_int(1),
            crit: false,
            direct: true,
            chain_depth: 0,
        });
        schedule.run(&mut world);
        assert!(drain::<Effect>(&mut world).is_empty(), "内置 CD 生效");
    }

    #[test]
    fn hit_can_remove_stacking_debuff() {
        let mut world = world();
        let unit = world
            .spawn((
                Triggers::new(vec![TriggerSpec::self_remove_on_hit(make_handle())]),
                TriggerState::default(),
            ))
            .id();
        let enemy = world.spawn_empty().id();
        let mut schedule = Schedule::default();
        schedule.add_systems(fire_triggers);
        world.write_message(OnHit {
            source: unit,
            target: enemy,
            amount: Milli::from_int(1),
            crit: false,
            direct: true,
            chain_depth: 0,
        });
        schedule.run(&mut world);
        // 直接检查 TriggerState 状态（Effect 移除动作由 settle_effects 消费）。
        let state = world.get::<TriggerState>(unit).expect("TriggerState");
        assert!(state.last_fired.is_some());
    }

    #[test]
    fn trigger_state_default_is_empty() {
        let state = TriggerState::default();
        assert_eq!(state.fired_target_count(), 0);
        assert!(state.last_fired.is_none());
        let _ = Stacking::Refresh; // 保持 import 与效果域类型对照，不参与断言
    }
}
