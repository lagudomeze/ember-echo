//! ToME4 的临时状态（timed effects）。
//!
//! 流程：**强度对抗 → 时长缩放 → 叠层/刷新 → 周期 tick → 到期清理**。
//!
//! 机制层能直接复用的只有：
//! - `Potency`（Power vs Save）
//! - `ScaledDuration`（基准时长 × 倍率）
//! - `ExpiresAt` / `Expired`（绝对到期时刻）
//! - `Deadline`（下一次 tick，需由本层自己改写成下一周期）
//!
//! **没有现成的周期调度、叠层、驱散、免疫**——这些都在本文件里补。
//! 其中“周期 tick”是最明显的缺口：`ExpiresAt` 只表达“到期一次”，
//! 所以每个 DoT 只能在 `Deadline` 上手写下一拍。

use core::time::Duration;

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use prototype::action::Deadline;
use prototype::combat::{Potency, ScaledDuration};
use prototype::prelude::{Fixed, Time};
use prototype::relationship::restore_empty;
use prototype::resource::PoolViewMut;
use prototype::time::{Expired, ExpiresAt};
use prototype::value::{Factor, Value};

use crate::actor::{CombatStats, DamageType, Dead, Health, PowerKind, Resistances};
use crate::damage::effective_resist_multiplier;
use crate::math::{add, percent_of, scale_by_factor};

// ---------------------------------------------------------------------------
// 状态定义
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EffectKind {
    Burning,
    Wet,
    Stun,
    Sunder,
    Frozen,
    Mark,
    Bleed,
    Weakness,
    Regeneration,
}

impl EffectKind {
    pub const COUNT: usize = 9;

    pub const ALL: [EffectKind; Self::COUNT] = [
        EffectKind::Burning,
        EffectKind::Wet,
        EffectKind::Stun,
        EffectKind::Sunder,
        EffectKind::Frozen,
        EffectKind::Mark,
        EffectKind::Bleed,
        EffectKind::Weakness,
        EffectKind::Regeneration,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn bit(self) -> u32 {
        1u32 << self.index()
    }

    pub fn stacking(self) -> Stacking {
        match self {
            EffectKind::Burning => Stacking::Stack(3),
            EffectKind::Bleed => Stacking::Stack(5),
            EffectKind::Mark => Stacking::Stack(3),
            EffectKind::Wet
            | EffectKind::Stun
            | EffectKind::Sunder
            | EffectKind::Frozen
            | EffectKind::Weakness
            | EffectKind::Regeneration => Stacking::Refresh,
        }
    }

    pub fn tick(self) -> Option<TickSpec> {
        match self {
            EffectKind::Burning => Some(TickSpec {
                interval: Duration::from_secs(1),
                percent_of_max: 3, // 3% 最大生命
                flat: Value::ZERO,
                kind: DamageType::Fire,
                healing: false,
            }),
            EffectKind::Bleed => Some(TickSpec {
                interval: Duration::from_secs(1),
                percent_of_max: 2,
                flat: Value::ZERO,
                kind: DamageType::Physical,
                healing: false,
            }),
            EffectKind::Regeneration => Some(TickSpec {
                interval: Duration::from_secs(1),
                percent_of_max: 2,
                flat: Value::ZERO,
                kind: DamageType::Physical,
                healing: true,
            }),
            _ => None,
        }
    }

    /// 控制类状态：会阻止开始新动作 / 打断当前动作。
    pub fn is_control(self) -> bool {
        matches!(self, EffectKind::Stun | EffectKind::Frozen)
    }

    /// 这个状态吃哪一系强度 / 豁免。
    pub const fn power_kind(self) -> PowerKind {
        match self {
            EffectKind::Burning | EffectKind::Wet | EffectKind::Frozen => PowerKind::Spell,
            EffectKind::Mark | EffectKind::Weakness => PowerKind::Mind,
            EffectKind::Stun
            | EffectKind::Sunder
            | EffectKind::Bleed
            | EffectKind::Regeneration => PowerKind::Physical,
        }
    }

    /// 增益不掷豁免（Regeneration 是正面效果）。
    pub const fn is_buff(self) -> bool {
        matches!(self, EffectKind::Regeneration)
    }

    pub fn scaled_duration(self, factor: Factor) -> Duration {
        match self {
            EffectKind::Burning => BurningRule::duration(factor),
            EffectKind::Wet => WetRule::duration(factor),
            EffectKind::Stun => StunRule::duration(factor),
            EffectKind::Sunder => SunderRule::duration(factor),
            EffectKind::Frozen => FrozenRule::duration(factor),
            EffectKind::Mark => MarkRule::duration(factor),
            EffectKind::Bleed => BleedRule::duration(factor),
            EffectKind::Weakness => WeaknessRule::duration(factor),
            EffectKind::Regeneration => RegenerationRule::duration(factor),
        }
    }
}

macro_rules! duration_rule {
    ($name:ident, $nanos:expr) => {
        struct $name;
        impl ScaledDuration for $name {
            const BASE: Duration = Duration::from_millis($nanos);
        }
    };
}

duration_rule!(BurningRule, 4_000);
duration_rule!(WetRule, 6_000);
duration_rule!(StunRule, 3_000);
duration_rule!(SunderRule, 4_000);
duration_rule!(FrozenRule, 2_000);
duration_rule!(MarkRule, 8_000);
duration_rule!(BleedRule, 6_000);
duration_rule!(WeaknessRule, 6_000);
duration_rule!(RegenerationRule, 5_000);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stacking {
    /// 刷新持续时间，层数取较大者。
    Refresh,
    /// 叠层，最多 `n` 层。
    Stack(u8),
    /// 每次施加都生成独立实例。
    Independent,
}

// ---------------------------------------------------------------------------
// 运行时组件
// ---------------------------------------------------------------------------

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectInstance {
    pub kind: EffectKind,
    pub stacks: u8,
    pub source: Entity,
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct TickSpec {
    pub interval: Duration,
    /// 每层每 tick 造成最大生命的百分比（`3` = 3%）。
    pub percent_of_max: i32,
    pub flat: Value,
    pub kind: DamageType,
    pub healing: bool,
}

#[derive(Component, Debug, Clone, Copy)]
#[relationship(relationship_target = Effects)]
pub struct EffectOf(pub Entity);

#[derive(Component, Default, Debug)]
#[relationship_target(relationship = EffectOf)]
#[component(on_remove = restore_empty::<Effects>)]
pub struct Effects(Vec<Entity>);

/// 状态免疫位图。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EffectImmunity(pub u32);

impl EffectImmunity {
    pub fn blocks(self, kind: EffectKind) -> bool {
        self.0 & kind.bit() != 0
    }

    pub fn with(mut self, kind: EffectKind) -> Self {
        self.0 |= kind.bit();
        self
    }
}

/// 状态强度对抗：`Power` vs `Save`。
pub struct SaveCheck;

impl Potency for SaveCheck {
    type Offense = Value;
    type Defense = Value;
}

// ---------------------------------------------------------------------------
// 施加 / 叠层 / 消耗
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct EffectRequest {
    pub target: Entity,
    pub source: Entity,
    pub kind: EffectKind,
    pub power: Value,
    pub stacks: u8,
    /// 额外的时长倍率（雨天浇灭火焰 = `Factor::new(50)`）。
    pub duration_factor: Factor,
}

impl EffectRequest {
    pub fn new(target: Entity, source: Entity, kind: EffectKind, power: Value) -> Self {
        Self {
            target,
            source,
            kind,
            power,
            stacks: 1,
            duration_factor: Factor::BASE,
        }
    }
}

/// 施加（或叠层/刷新）一个状态。
///
/// 返回 `None` 表示完全抵抗 / 免疫 / 目标已死亡。
pub fn apply_effect(world: &mut World, request: EffectRequest) -> Option<Entity> {
    let target = request.target;
    if world.get::<Dead>(target).is_some() {
        return None;
    }
    if let Some(immunity) = world.get::<EffectImmunity>(target)
        && immunity.blocks(request.kind)
    {
        return None;
    }

    let now = world.resource::<Time<Fixed>>().elapsed();
    let duration = if request.kind.is_buff() {
        request.kind.scaled_duration(Factor::BASE)
    } else {
        let save = world
            .get::<CombatStats>(target)
            .map(|stats| stats.save(request.kind.power_kind()))
            .unwrap_or(Value::ZERO);
        let factor = SaveCheck::factor(request.power, save);
        if factor == <SaveCheck as Potency>::MIN {
            return None;
        }
        request.kind.scaled_duration(factor)
    };
    let duration = scale_by_factor(duration, request.duration_factor);
    let stacks = request.stacks.max(1);

    if let Some(existing) = find_effect(world, target, request.kind) {
        match request.kind.stacking() {
            Stacking::Independent => {
                return Some(spawn_effect(world, request, now, duration, stacks));
            }
            Stacking::Refresh => {
                if let Some(mut instance) = world.get_mut::<EffectInstance>(existing) {
                    instance.stacks = instance.stacks.max(stacks);
                }
            }
            Stacking::Stack(max) => {
                if let Some(mut instance) = world.get_mut::<EffectInstance>(existing) {
                    instance.stacks = instance.stacks.saturating_add(stacks).min(max.max(1));
                }
            }
        }

        if let Some(mut expires) = world.get_mut::<ExpiresAt>(existing) {
            expires.0 = now.saturating_add(duration);
        }
        if let Some(tick) = request.kind.tick()
            && let Some(mut deadline) = world.get_mut::<Deadline>(existing)
        {
            deadline.0 = now.saturating_add(tick.interval);
        }
        return Some(existing);
    }

    Some(spawn_effect(world, request, now, duration, stacks))
}

fn spawn_effect(
    world: &mut World,
    request: EffectRequest,
    now: Duration,
    duration: Duration,
    stacks: u8,
) -> Entity {
    let mut entity = world.spawn((
        EffectInstance {
            kind: request.kind,
            stacks,
            source: request.source,
        },
        EffectOf(request.target),
        ExpiresAt::after(now, duration),
    ));

    if let Some(tick) = request.kind.tick() {
        entity.insert((tick, Deadline::after(now, tick.interval)));
    }

    let id = entity.id();
    // 关系目标组件（Effects）可能延迟到 flush 才写回目标实体；
    // 立刻 flush，保证同一帧内多次施加能正确叠层。
    world.flush();
    id
}

/// 找到目标身上某类状态的第一个未过期实例。
pub fn find_effect(world: &World, target: Entity, kind: EffectKind) -> Option<Entity> {
    let effects = world.get::<Effects>(target)?;
    for &entity in effects.collection().iter() {
        if let Some(instance) = world.get::<EffectInstance>(entity)
            && instance.kind == kind
            && world.get::<Expired>(entity).is_none()
        {
            return Some(entity);
        }
    }
    None
}

pub fn has_effect(world: &World, target: Entity, kind: EffectKind) -> bool {
    find_effect(world, target, kind).is_some()
}

pub fn effect_stacks(world: &World, target: Entity, kind: EffectKind) -> u8 {
    find_effect(world, target, kind)
        .and_then(|entity| world.get::<EffectInstance>(entity))
        .map(|instance| instance.stacks)
        .unwrap_or(0)
}

/// 预消耗状态层数。层数不够时**不扣**，返回 `false`。
///
/// 对应设计 B 的“变体预扣除”：施放时扣，被打断不返还。
pub fn consume_effect(world: &mut World, target: Entity, kind: EffectKind, stacks: u8) -> bool {
    if stacks == 0 {
        return true;
    }
    let Some(entity) = find_effect(world, target, kind) else {
        return false;
    };
    let current = world
        .get::<EffectInstance>(entity)
        .map(|instance| instance.stacks)
        .unwrap_or(0);
    if current < stacks {
        return false;
    }

    if current == stacks {
        world.despawn(entity);
    } else if let Some(mut instance) = world.get_mut::<EffectInstance>(entity) {
        instance.stacks = current - stacks;
    }
    true
}

/// 驱散某类状态的所有实例。
pub fn cleanse_effect(world: &mut World, target: Entity, kind: EffectKind) {
    let entities: Vec<Entity> = world
        .get::<Effects>(target)
        .map(|effects| effects.collection().to_vec())
        .unwrap_or_default();

    for entity in entities {
        if world
            .get::<EffectInstance>(entity)
            .is_some_and(|instance| instance.kind == kind)
        {
            world.despawn(entity);
        }
    }
}

// ---------------------------------------------------------------------------
// 系统：周期 tick + 到期清理
// ---------------------------------------------------------------------------

/// 每个到期 tick 造成一次伤害/治疗，并把 `Deadline` 改写到下一拍。
///
/// DoT 只吃抗性，不吃护甲/平减/暴击——这是规则层的选择，不是机制层强制的。
#[derive(QueryData)]
#[query_data(mutable)]
pub struct EffectTickView {
    pub deadline: &'static mut Deadline,
    pub instance: &'static EffectInstance,
    pub tick: &'static TickSpec,
    pub effect_of: &'static EffectOf,
    pub expired: Option<&'static Expired>,
}

#[derive(QueryData)]
#[query_data(mutable)]
pub struct EffectTargetView {
    pub pool: PoolViewMut<Health>,
    pub resistances: &'static Resistances,
}

pub fn tick_effects(
    now: Res<Time<Fixed>>,
    due: Res<prototype::action::Due>,
    mut effects: Query<EffectTickView>,
    mut targets: Query<EffectTargetView, Without<Dead>>,
) {
    let now = now.elapsed();

    for (_, entity) in &due.deadlines {
        let Ok(mut view) = effects.get_mut(*entity) else {
            continue;
        };
        if view.expired.is_some() {
            continue;
        }
        let Ok(mut target) = targets.get_mut(view.effect_of.0) else {
            continue;
        };

        let max = target.pool.max();
        let mut amount = view.tick.flat;
        if view.tick.percent_of_max > 0 {
            amount = add(amount, percent_of(max, view.tick.percent_of_max));
        }
        let total = Value::from_raw(amount.raw().saturating_mul(view.instance.stacks as i32));

        let current = target.pool.current().raw();
        if view.tick.healing {
            let next = current.saturating_add(total.raw()).min(max.raw());
            target.pool.set_current(Value::from_raw(next));
        } else {
            let multiplier = effective_resist_multiplier(
                target.resistances.get(view.tick.kind),
                Factor::ZERO,
            );
            let dealt = Value::from_raw(multiplier.apply(total.raw()));
            let next = current.saturating_sub(dealt.raw()).max(0);
            target.pool.set_current(Value::from_raw(next));
        }

        view.deadline.0 = now.saturating_add(view.tick.interval);
    }
}
/// `ExpiresAt` 到期后，`expire_deadlines` 只会打 `Expired` 标记；
/// 状态语义是“实例消失”，所以这里负责 despawn。
pub fn cleanup_expired_effects(
    mut commands: Commands,
    expired: Query<Entity, (With<EffectInstance>, With<Expired>)>,
) {
    for entity in &expired {
        commands.entity(entity).despawn();
    }
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::schedule::Schedule;
    use crate::actor::HealthPool;
    use prototype::action::Due;
    use prototype::action::collect_due;
    use prototype::resolve::Final;
    use prototype::resource::{Max, Pool};
    use prototype::time::{expire_deadlines, fixed_clock};

    fn world() -> World {
        let mut world = World::new();
        world.insert_resource(fixed_clock());
        world.insert_resource(Due::default());
        world
    }

    fn schedule() -> Schedule {
        let mut schedule = Schedule::default();
        schedule.add_systems(
            (
                collect_due,
                tick_effects,
                expire_deadlines,
                cleanup_expired_effects,
            )
                .chain(),
        );
        schedule
    }

    fn step(world: &mut World, schedule: &mut Schedule) {
        let step = world.resource::<Time<Fixed>>().timestep();
        world.resource_mut::<Time<Fixed>>().advance_by(step);
        schedule.run(world);
    }

    fn steps(world: &mut World, schedule: &mut Schedule, n: usize) {
        for _ in 0..n {
            step(world, schedule);
        }
    }

    fn target(world: &mut World, max_hp: i32, save: i32) -> Entity {
        let entity = world
            .spawn((
                Health::bundle(Value::from_int(max_hp)),
                CombatStats::default().with_all_saves(Value::from_int(save)),
                Resistances::default(),
            ))
            .id();
        world
            .entity_mut(entity)
            .insert(Final::<Max<Health>>::from_value(Value::from_int(max_hp)));
        world.flush();
        entity
    }

    #[test]
    fn high_save_fully_resists() {
        let mut world = world();
        let entity = target(&mut world, 100, 150);
        let result = apply_effect(
            &mut world,
            EffectRequest::new(
                entity,
                Entity::PLACEHOLDER,
                EffectKind::Burning,
                Value::from_int(50),
            ),
        );
        assert!(result.is_none(), "50 强度 vs 150 豁免 = 0 倍率");
        assert_eq!(effect_stacks(&world, entity, EffectKind::Burning), 0);
    }

    #[test]
    fn duration_scales_with_potency() {
        let mut world = world();
        let entity = target(&mut world, 100, 50);
        let effect = apply_effect(
            &mut world,
            EffectRequest::new(
                entity,
                Entity::PLACEHOLDER,
                EffectKind::Burning,
                Value::from_int(150),
            ),
        )
        .unwrap();

        // 150 强度 vs 50 豁免 = ×2.0；燃烧基础 4s → 8s
        let expires = world.get::<ExpiresAt>(effect).unwrap();
        assert_eq!(expires.0, Duration::from_secs(8));
    }

    #[test]
    fn stacking_caps_at_max() {
        let mut world = world();
        let entity = target(&mut world, 100, 50);

        for _ in 0..5 {
            apply_effect(
                &mut world,
                EffectRequest::new(
                    entity,
                    Entity::PLACEHOLDER,
                    EffectKind::Burning,
                    Value::from_int(50),
                ),
            );
        }

        assert_eq!(
            effect_stacks(&world, entity, EffectKind::Burning),
            3,
            "燃烧最多 3 层"
        );
    }

    #[test]
    fn refresh_keeps_existing_instance() {
        let mut world = world();
        let entity = target(&mut world, 100, 50);

        let first = apply_effect(
            &mut world,
            EffectRequest::new(
                entity,
                Entity::PLACEHOLDER,
                EffectKind::Wet,
                Value::from_int(50),
            ),
        )
        .unwrap();
        let second = apply_effect(
            &mut world,
            EffectRequest::new(
                entity,
                Entity::PLACEHOLDER,
                EffectKind::Wet,
                Value::from_int(50),
            ),
        )
        .unwrap();

        assert_eq!(first, second, "刷新应复用同一个实例");
        assert_eq!(effect_stacks(&world, entity, EffectKind::Wet), 1);
    }

    #[test]
    fn burning_ticks_every_second() {
        let mut world = world();
        let entity = target(&mut world, 100, 50);
        apply_effect(
            &mut world,
            EffectRequest::new(
                entity,
                Entity::PLACEHOLDER,
                EffectKind::Burning,
                Value::from_int(50),
            ),
        );
        let effect = find_effect(&world, entity, EffectKind::Burning).unwrap();

        let mut schedule = schedule();

        // 1s：3% × 100 = 3
        steps(&mut world, &mut schedule, 60);
        assert_eq!(
            world.get::<HealthPool>(entity).unwrap().current(),
            Value::from_int(97)
        );

        // 再 1s：6 点总伤害
        steps(&mut world, &mut schedule, 60);
        assert_eq!(
            world.get::<HealthPool>(entity).unwrap().current(),
            Value::from_int(94)
        );

        assert!(world.get_entity(effect).is_ok(), "4s 之前状态仍在");
    }

    #[test]
    fn effects_expire_and_are_despawned() {
        let mut world = world();
        let entity = target(&mut world, 100, 50);
        let effect = apply_effect(
            &mut world,
            EffectRequest::new(
                entity,
                Entity::PLACEHOLDER,
                EffectKind::Stun,
                Value::from_int(50),
            ),
        )
        .unwrap();

        let mut schedule = schedule();
        steps(&mut world, &mut schedule, 60 * 2); // 2s < 3s
        assert!(world.get_entity(effect).is_ok());

        steps(&mut world, &mut schedule, 60); // 3s
        assert!(world.get_entity(effect).is_err(), "到期后实例应消失");
    }

    #[test]
    fn consume_only_when_enough_stacks() {
        let mut world = world();
        let entity = target(&mut world, 100, 50);
        apply_effect(
            &mut world,
            EffectRequest {
                stacks: 2,
                ..EffectRequest::new(
                    entity,
                    Entity::PLACEHOLDER,
                    EffectKind::Mark,
                    Value::from_int(50),
                )
            },
        );

        assert!(!consume_effect(&mut world, entity, EffectKind::Mark, 3));
        assert_eq!(effect_stacks(&world, entity, EffectKind::Mark), 2);

        assert!(consume_effect(&mut world, entity, EffectKind::Mark, 2));
        assert_eq!(effect_stacks(&world, entity, EffectKind::Mark), 0);
    }

    #[test]
    fn cleanse_removes_all_instances_of_kind() {
        let mut world = world();
        let entity = target(&mut world, 100, 50);
        apply_effect(
            &mut world,
            EffectRequest::new(
                entity,
                Entity::PLACEHOLDER,
                EffectKind::Bleed,
                Value::from_int(50),
            ),
        );
        cleanse_effect(&mut world, entity, EffectKind::Bleed);
        assert!(!has_effect(&world, entity, EffectKind::Bleed));
    }

    #[test]
    fn immunity_blocks_application() {
        let mut world = world();
        let entity = target(&mut world, 100, 50);
        world
            .entity_mut(entity)
            .insert(EffectImmunity::default().with(EffectKind::Burning));

        let result = apply_effect(
            &mut world,
            EffectRequest::new(
                entity,
                Entity::PLACEHOLDER,
                EffectKind::Burning,
                Value::from_int(100),
            ),
        );
        assert!(result.is_none());
    }

    #[test]
    fn external_duration_modifier_shortens_effect() {
        let mut world = world();
        let entity = target(&mut world, 100, 50);
        let effect = apply_effect(
            &mut world,
            EffectRequest {
                duration_factor: Factor::new(50),
                ..EffectRequest::new(
                    entity,
                    Entity::PLACEHOLDER,
                    EffectKind::Burning,
                    Value::from_int(50),
                )
            },
        )
        .unwrap();
        // 4s × 0.5 = 2s
        assert_eq!(
            world.get::<ExpiresAt>(effect).unwrap().0,
            Duration::from_secs(2)
        );
    }
}
