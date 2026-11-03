//! ToME4 的天赋 / 动作流程。
//!
//! ```text
//! 开始动作：检查冷却 / 资源 / 控制 / 变体 → 预扣状态 → 设冷却 → 生成 action
//! 推进：瞬时技在 +0.2s 结算，然后进入后摇；吟唱技在 T 末尾结算
//! 打断：单次伤害 ≥ 10% 最大生命 / 控制 → 销毁 action + 半冷却，不返还资源
//! ```
//!
//! 机制层给了 `Deadline` + `DecisionSlot` + `pause_when_slot_empty`。
//! **没有**给冷却、资源、动作阶段、打断、变体——这些都必须在规则层写。
//! 本文件用一个 action 实体 + 不断改写的 `Deadline` 表达所有阶段，
//! 这正好复用了 `prototype::action` 的设计：时间点挂在实体上，despawn 即消失。

use core::num::NonZeroU16;
use core::time::Duration;

use bevy_ecs::prelude::*;
use prototype::action::{Deadline, DecisionSlot, Due, SimFlow, resume};
use prototype::prelude::{Fixed, Time, Virtual};
use prototype::random::{Chance, Dice};
use prototype::resource::{Pool, PoolViewMut};
use prototype::spatial::Footprint;
use prototype::value::{Factor, Value};
use rand::rngs::StdRng;

use crate::actor::{
    Affinity, CombatStats, DamageReduction, DamageType, Dead, Penetrations, Resistances, Stamina,
    StaminaPool, DEFAULT_POOL_MAX,
};
use crate::damage::{Attack, apply_outcome, resolve_attack};
use crate::effects::{EffectKind, EffectRequest, apply_effect, consume_effect, has_effect};
use crate::math::{half_duration, scale_duration};
use crate::projectile::{ProjectileKind, ProjectileSpawn, Rings, spawn_projectile};

/// 瞬时技命中时点（设计 B：按下后 0.2s）。
pub const INSTANT_HIT_DELAY: Duration = Duration::from_millis(200);

static FIREBALL_RINGS: [Factor; 2] = [Factor::BASE, Factor::new(50)];

// ---------------------------------------------------------------------------
// 天赋数据
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(usize)]
pub enum TalentId {
    Strike,
    Fireball,
    Execute,
    /// 等待：没有效果，只用来占住决策槽让时间继续走。
    Wait,
}

impl TalentId {
    pub const COUNT: usize = 4;

    pub const fn index(self) -> usize {
        self as usize
    }

    pub fn spec(self) -> TalentSpec {
        match self {
            TalentId::Strike => TalentSpec {
                id: self,
                kind: TalentKind::Instant,
                delivery: TalentDelivery::Melee,
                duration: Duration::from_millis(1_200),
                cooldown: Duration::ZERO,
                cost: Value::from_int(5),
                damage: dice(2, 6, 0),
                damage_type: DamageType::Physical,
                effect: None,
                effect_stacks: 0,
                radius: 0,
                falloff: Rings::single(),
                projectile_kind: ProjectileKind::Locked,
                variant: None,
                // 本实验把基础攻击设为必中，避免随机性干扰动作流程验证。
                auto_hit: true,
            },
            TalentId::Fireball => TalentSpec {
                id: self,
                kind: TalentKind::Channel,
                delivery: TalentDelivery::Projectile,
                duration: Duration::from_millis(1_800),
                cooldown: Duration::from_secs(5),
                cost: Value::from_int(20),
                damage: dice(3, 6, 4),
                damage_type: DamageType::Fire,
                effect: Some(EffectKind::Burning),
                effect_stacks: 2,
                radius: 2,
                falloff: Rings::new(&FIREBALL_RINGS),
                projectile_kind: ProjectileKind::Landing,
                variant: None,
                auto_hit: false,
            },
            TalentId::Execute => TalentSpec {
                id: self,
                kind: TalentKind::Channel,
                delivery: TalentDelivery::Melee,
                duration: Duration::from_millis(2_300),
                cooldown: Duration::from_secs(6),
                cost: Value::from_int(30),
                damage: dice(4, 10, 10),
                damage_type: DamageType::Physical,
                effect: None,
                effect_stacks: 0,
                radius: 0,
                falloff: Rings::single(),
                projectile_kind: ProjectileKind::Locked,
                variant: Some(Variant {
                    requires: EffectKind::Stun,
                    consume: 1,
                    damage_mult: Factor::new(200),
                    radius_bonus: 0,
                }),
                auto_hit: true,
            },
            TalentId::Wait => TalentSpec {
                id: self,
                kind: TalentKind::Channel,
                delivery: TalentDelivery::Melee,
                duration: Duration::from_secs(1),
                cooldown: Duration::ZERO,
                cost: Value::ZERO,
                damage: dice(1, 1, 0),
                damage_type: DamageType::Physical,
                effect: None,
                effect_stacks: 0,
                radius: 0,
                falloff: Rings::single(),
                projectile_kind: ProjectileKind::Locked,
                variant: None,
                auto_hit: true,
            },
        }
    }
}

fn dice(count: u16, sides: u16, bonus: i32) -> Dice {
    Dice::new(
        NonZeroU16::new(count).expect("骰子数量非零"),
        NonZeroU16::new(sides).expect("骰子面数非零"),
        bonus,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TalentKind {
    /// 命中在 +0.2s，之后是后摇。
    Instant,
    /// 命中在动作末尾。
    Channel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TalentDelivery {
    Melee,
    Projectile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Variant {
    pub requires: EffectKind,
    pub consume: u8,
    pub damage_mult: Factor,
    pub radius_bonus: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct TalentSpec {
    pub id: TalentId,
    pub kind: TalentKind,
    pub delivery: TalentDelivery,
    pub duration: Duration,
    pub cooldown: Duration,
    pub cost: Value,
    pub damage: Dice,
    pub damage_type: DamageType,
    pub effect: Option<EffectKind>,
    pub effect_stacks: u8,
    pub radius: u32,
    pub falloff: Rings,
    pub projectile_kind: ProjectileKind,
    pub variant: Option<Variant>,
    pub auto_hit: bool,
}

// ---------------------------------------------------------------------------
// 运行时状态
// ---------------------------------------------------------------------------

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cooldowns {
    ready_at: [Duration; TalentId::COUNT],
}

impl Default for Cooldowns {
    fn default() -> Self {
        Self {
            ready_at: [Duration::ZERO; TalentId::COUNT],
        }
    }
}

impl Cooldowns {
    pub const fn get(&self, id: TalentId) -> Duration {
        self.ready_at[id.index()]
    }

    pub fn set(&mut self, id: TalentId, ready_at: Duration) {
        self.ready_at[id.index()] = ready_at;
    }

    pub fn is_ready(&self, id: TalentId, now: Duration) -> bool {
        now >= self.get(id)
    }
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionInProgress {
    pub action: Entity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionPhase {
    Windup,
    Recovery,
}

#[derive(Component, Debug, Clone, Copy)]
pub struct TalentAction {
    pub actor: Entity,
    pub target: Option<Entity>,
    pub spec: TalentSpec,
    pub phase: ActionPhase,
    pub variant: bool,
    pub started_at: Duration,
    pub hit_after: Duration,
    pub end_after: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartError {
    Dead,
    AlreadyActing,
    Controlled,
    OnCooldown,
    NotEnoughResource,
    VariantUnavailable,
}

// ---------------------------------------------------------------------------
// 开始动作
// ---------------------------------------------------------------------------

/// 开始一个天赋动作。
///
/// 玩家会同时占用 [`DecisionSlot`] 并恢复时间推进；怪物没有槽位，直接行动。
pub fn start_talent(
    world: &mut World,
    actor: Entity,
    target: Option<Entity>,
    id: TalentId,
    use_variant: bool,
) -> Result<Entity, StartError> {
    if world.get::<Dead>(actor).is_some() {
        return Err(StartError::Dead);
    }
    if world.get::<ActionInProgress>(actor).is_some() {
        return Err(StartError::AlreadyActing);
    }
    if has_effect(world, actor, EffectKind::Stun) || has_effect(world, actor, EffectKind::Frozen) {
        return Err(StartError::Controlled);
    }

    let spec = id.spec();
    let now = now(world);

    if world.get::<Cooldowns>(actor).is_none() {
        world.entity_mut(actor).insert(Cooldowns::default());
    }
    if !world
        .get::<Cooldowns>(actor)
        .is_some_and(|cooldowns| cooldowns.is_ready(id, now))
    {
        return Err(StartError::OnCooldown);
    }

    if world.get::<StaminaPool>(actor).is_none() {
        world
            .entity_mut(actor)
            .insert(Stamina::bundle(DEFAULT_POOL_MAX));
    }
    let stamina = world.get::<StaminaPool>(actor).copied().unwrap_or_else(|| {
        StaminaPool::new(DEFAULT_POOL_MAX)
    });
    if stamina.current() < spec.cost {
        return Err(StartError::NotEnoughResource);
    }

    if use_variant {
        let Some(variant) = spec.variant else {
            return Err(StartError::VariantUnavailable);
        };
        let Some(target) = target else {
            return Err(StartError::VariantUnavailable);
        };
        if !consume_effect(world, target, variant.requires, variant.consume) {
            return Err(StartError::VariantUnavailable);
        }
    }

    let mut stamina_query = world.query::<PoolViewMut<Stamina>>();
    if let Ok(mut stamina) = stamina_query.get_mut(world, actor) {
        stamina.spend(spec.cost);
    }
    if let Some(mut cooldowns) = world.get_mut::<Cooldowns>(actor) {
        cooldowns.set(id, now.saturating_add(spec.cooldown));
    }

    let speed = world
        .get::<CombatStats>(actor)
        .map(|stats| stats.speed)
        .unwrap_or(Factor::BASE);
    let duration = scale_duration(spec.duration, speed);
    let hit_after = match spec.kind {
        TalentKind::Instant => scale_duration(INSTANT_HIT_DELAY, speed).min(duration),
        TalentKind::Channel => duration,
    };

    let action = world
        .spawn((
            TalentAction {
                actor,
                target,
                spec,
                phase: ActionPhase::Windup,
                variant: use_variant,
                started_at: now,
                hit_after,
                end_after: duration,
            },
            Deadline::after(now, hit_after),
        ))
        .id();

    world.entity_mut(actor).insert(ActionInProgress { action });

    if world.get::<DecisionSlot>(actor).is_some() {
        if let Some(mut slot) = world.get_mut::<DecisionSlot>(actor) {
            slot.0 = Some(action);
        }
        resume_world(world);
    }

    Ok(action)
}

fn resume_world(world: &mut World) {
    world.resource_scope(|world, mut flow: Mut<SimFlow>| {
        let mut virtual_time = world.resource_mut::<Time<Virtual>>();
        resume(&mut flow, &mut virtual_time);
    });
}

// ---------------------------------------------------------------------------
// 推进动作
// ---------------------------------------------------------------------------

/// 每个到期 action 处理一个阶段；处理完改写 `Deadline` 或 despawn。
pub fn resolve_actions(world: &mut World) {
    let now = now(world);
    let due: Vec<Entity> = world
        .resource::<Due>()
        .deadlines
        .iter()
        .map(|(_, entity)| *entity)
        .collect();

    for entity in due {
        let Some(action) = world.get::<TalentAction>(entity).copied() else {
            continue;
        };
        if world.get::<Deadline>(entity).is_none() {
            continue;
        }

        let actor = action.actor;
        if world.get::<Dead>(actor).is_some() {
            finish_action(world, entity, actor);
            continue;
        }
        if has_effect(world, actor, EffectKind::Stun)
            || has_effect(world, actor, EffectKind::Frozen)
        {
            interrupt_action(world, actor, now);
            continue;
        }

        match action.spec.kind {
            TalentKind::Channel => {
                resolve_talent(world, &action, now);
                finish_action(world, entity, actor);
            }
            TalentKind::Instant => match action.phase {
                ActionPhase::Windup => {
                    resolve_talent(world, &action, now);
                    let remaining = action.end_after.saturating_sub(action.hit_after);
                    if remaining.is_zero() {
                        finish_action(world, entity, actor);
                    } else {
                        if let Some(mut talent_action) = world.get_mut::<TalentAction>(entity) {
                            talent_action.phase = ActionPhase::Recovery;
                        }
                        if let Some(mut deadline) = world.get_mut::<Deadline>(entity) {
                            deadline.0 = now.saturating_add(remaining);
                        }
                    }
                }
                ActionPhase::Recovery => finish_action(world, entity, actor),
            },
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn damage_target(
    world: &mut World,
    source: Entity,
    target: Entity,
    attack: &Attack,
    source_stats: &CombatStats,
    penetrations: &Penetrations,
    effect: Option<EffectKind>,
    effect_stacks: u8,
    rng: &mut StdRng,
    now: Duration,
) {
    let Some(defender) = world.get::<CombatStats>(target).copied() else {
        return;
    };
    let resistances = world
        .get::<Resistances>(target)
        .copied()
        .unwrap_or_default();
    let reduction = world
        .get::<DamageReduction>(target)
        .copied()
        .unwrap_or_default();
    let affinity = world.get::<Affinity>(target).copied().unwrap_or_default();

    let outcome = resolve_attack(
        source_stats,
        &defender,
        attack,
        &resistances,
        penetrations,
        &reduction,
        &affinity,
        rng,
    );
    let applied = apply_outcome(world, target, &outcome);

    if outcome.hit
        && let Some(kind) = effect
    {
        apply_effect(
            world,
            EffectRequest {
                target,
                source,
                kind,
                power: source_stats.power(kind.power_kind()),
                stacks: effect_stacks,
                duration_factor: Factor::BASE,
            },
        );
    }

    if let Some(applied) = applied
        && applied.dealt.raw() >= applied.max_hp.raw() / 10
    {
        interrupt_action(world, target, now);
    }
}

fn resolve_talent(world: &mut World, action: &TalentAction, now: Duration) {
    let Some(attack_stats) = world.get::<CombatStats>(action.actor).copied() else {
        return;
    };
    let Some(penetrations) = world.get::<Penetrations>(action.actor).copied() else {
        return;
    };
    let Some(from) = world.get::<Footprint>(action.actor).map(|f| f.origin) else {
        return;
    };

    let mut damage_mult = Factor::BASE;
    let mut radius = action.spec.radius;
    if action.variant
        && let Some(variant) = action.spec.variant
    {
        damage_mult = variant.damage_mult;
        radius = radius.saturating_add(variant.radius_bonus);
    }

    world.resource_scope(|world, mut random: Mut<prototype::random::Random>| {
        let rng: &mut StdRng = &mut random;
        let rolled = action.spec.damage.roll(rng);
        let damage = Value::from_raw(damage_mult.apply(Value::from_int(rolled).raw()));
        let attack = Attack {
            damage,
            kind: action.spec.damage_type,
            crit_chance: attack_stats.crit_chance,
            crit_mult: attack_stats.crit_mult,
            armor_pen: attack_stats.armor_pen,
            hit_override: if action.spec.auto_hit {
                Some(Chance::FULL)
            } else {
                None
            },
        };

        match action.spec.delivery {
            TalentDelivery::Melee => {
                let Some(target) = action.target else {
                    return;
                };
                damage_target(
                    world,
                    action.actor,
                    target,
                    &attack,
                    &attack_stats,
                    &penetrations,
                    action.spec.effect,
                    action.spec.effect_stacks,
                    rng,
                    now,
                );
            }
            TalentDelivery::Projectile => {
                let Some(target) = action.target else {
                    return;
                };
                let Some(target_tile) = world.get::<Footprint>(target).map(|f| f.origin) else {
                    return;
                };
                spawn_projectile(
                    world,
                    ProjectileSpawn {
                        source: action.actor,
                        target: Some(target),
                        target_tile,
                        from,
                        speed: 3,
                        kind: action.spec.projectile_kind,
                        attack,
                        source_stats: attack_stats,
                        penetrations,
                        radius,
                        falloff: action.spec.falloff,
                        effect: action.spec.effect,
                        effect_stacks: action.spec.effect_stacks,
                        power: attack_stats.power(action.spec.damage_type.power_kind()),
                    },
                );
            }
        }
    });
}

fn finish_action(world: &mut World, action: Entity, actor: Entity) {
    world.despawn(action);

    let in_progress = world
        .get::<ActionInProgress>(actor)
        .is_some_and(|state| state.action == action);
    if in_progress {
        world.entity_mut(actor).remove::<ActionInProgress>();
    }

    if let Some(mut slot) = world.get_mut::<DecisionSlot>(actor)
        && slot.0 == Some(action)
    {
        slot.0 = None;
    }
}

/// 打断当前动作：销毁 action、清槽位、进入半冷却。
///
/// **不返还**已扣资源，也**不返还**变体预扣除的状态——这是设计 B 的明确规则。
pub fn interrupt_action(world: &mut World, actor: Entity, now: Duration) {
    let Some(action_entity) = world
        .get::<ActionInProgress>(actor)
        .map(|state| state.action)
    else {
        return;
    };
    let Some(action) = world.get::<TalentAction>(action_entity).copied() else {
        return;
    };

    world.despawn(action_entity);
    world.entity_mut(actor).remove::<ActionInProgress>();

    if let Some(mut slot) = world.get_mut::<DecisionSlot>(actor)
        && slot.0 == Some(action_entity)
    {
        slot.0 = None;
    }

    if world.get::<Cooldowns>(actor).is_none() {
        world.entity_mut(actor).insert(Cooldowns::default());
    }
    if let Some(mut cooldowns) = world.get_mut::<Cooldowns>(actor) {
        cooldowns.set(
            action.spec.id,
            now.saturating_add(half_duration(action.spec.cooldown)),
        );
    }
}

fn now(world: &World) -> Duration {
    world.resource::<Time<Fixed>>().elapsed()
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actor::{
        ActorConfig, Faction, Health, HealthPool, StaminaPool, spawn_actor,
    };
    use prototype::resolve::Final;
    use prototype::resource::Max;
    use crate::effects::{effect_stacks, find_effect};
    use bevy_ecs::schedule::Schedule;
    use prototype::action::collect_due;
    use prototype::prelude::fixed_clock;
    use prototype::random::Random;

    fn world(seed: u64) -> World {
        let mut world = World::new();
        world.insert_resource(fixed_clock());
        world.insert_resource(Time::<Virtual>::default());
        world.insert_resource(Random::from_seed(seed));
        world.insert_resource(Due::default());
        world.insert_resource(SimFlow::default());
        world
    }

    fn schedule() -> Schedule {
        let mut schedule = Schedule::default();
        schedule.add_systems((collect_due, resolve_actions).chain());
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

    fn actor(world: &mut World, faction: Faction, position: TilePos) -> Entity {
        spawn_actor(
            world,
            ActorConfig {
                faction,
                position,
                ..Default::default()
            },
        )
    }

    fn set_health(world: &mut World, entity: Entity, hp: i32) {
        let value = Value::from_int(hp);
        *world.get_mut::<HealthPool>(entity).unwrap().mut_current() = value;
        world
            .entity_mut(entity)
            .insert(Final::<Max<Health>>::from_value(value));
    }

    use prototype::spatial::TilePos;

    #[test]
    fn instant_strike_resolves_at_hit_time() {
        let mut world = world(7);
        let player = actor(&mut world, Faction::Player, TilePos::new(0, 0));
        let target = actor(&mut world, Faction::Hostile, TilePos::new(1, 0));
        set_health(&mut world, target, 100);

        start_talent(&mut world, player, Some(target), TalentId::Strike, false).unwrap();
        assert!(world.get::<ActionInProgress>(player).is_some());

        let mut schedule = schedule();
        // 0.2s = 12 步：命中时点
        steps(&mut world, &mut schedule, 12);
        let hp = world.get::<HealthPool>(target).unwrap().current();
        assert!(hp < Value::from_int(100), "0.2s 时应该已命中，实际 {hp}");

        // 1.2s = 72 步：后摇结束
        steps(&mut world, &mut schedule, 60);
        assert!(world.get::<ActionInProgress>(player).is_none());
        assert_eq!(
            world.get::<DecisionSlot>(player).unwrap().0,
            None,
            "动作结束后清空决策槽"
        );
    }

    #[test]
    fn channel_only_spawns_projectile_at_end() {
        let mut world = world(7);
        let player = actor(&mut world, Faction::Player, TilePos::new(0, 0));
        let target = actor(&mut world, Faction::Hostile, TilePos::new(5, 0));
        set_health(&mut world, target, 100);

        start_talent(&mut world, player, Some(target), TalentId::Fireball, false).unwrap();
        let mut schedule = schedule();

        // 1.7s = 102 步
        steps(&mut world, &mut schedule, 102);
        let count = world
            .query::<&crate::projectile::Projectile>()
            .iter(&world)
            .count();
        assert_eq!(count, 0, "吟唱未结束时不应生成投射物");

        // 1.8s = 108 步
        steps(&mut world, &mut schedule, 6);
        let count = world
            .query::<&crate::projectile::Projectile>()
            .iter(&world)
            .count();
        assert_eq!(count, 1, "吟唱结束生成投射物");
        assert!(world.get::<ActionInProgress>(player).is_none());
    }

    #[test]
    fn interrupt_cancels_and_half_cooldown() {
        let mut world = world(7);
        let player = actor(&mut world, Faction::Player, TilePos::new(0, 0));
        let target = actor(&mut world, Faction::Hostile, TilePos::new(5, 0));

        let action =
            start_talent(&mut world, player, Some(target), TalentId::Fireball, false).unwrap();
        let now = now(&world);
        interrupt_action(&mut world, player, now);

        assert!(world.get_entity(action).is_err());
        assert!(world.get::<ActionInProgress>(player).is_none());
        assert_eq!(
            world
                .get::<Cooldowns>(player)
                .unwrap()
                .get(TalentId::Fireball),
            now + Duration::from_millis(2_500),
            "半冷却 2.5s"
        );
    }

    #[test]
    fn cooldown_blocks_restart() {
        let mut world = world(7);
        let player = actor(&mut world, Faction::Player, TilePos::new(0, 0));
        let target = actor(&mut world, Faction::Hostile, TilePos::new(5, 0));

        start_talent(&mut world, player, Some(target), TalentId::Fireball, false).unwrap();
        let mut schedule = schedule();
        steps(&mut world, &mut schedule, 109); // 略过 1.8s

        assert_eq!(
            start_talent(&mut world, player, Some(target), TalentId::Fireball, false),
            Err(StartError::OnCooldown)
        );
    }

    #[test]
    fn variant_preconsumes_stun_and_is_not_refunded() {
        let mut world = world(7);
        let player = actor(&mut world, Faction::Player, TilePos::new(0, 0));
        let target = actor(&mut world, Faction::Hostile, TilePos::new(1, 0));
        set_health(&mut world, target, 100);

        apply_effect(
            &mut world,
            EffectRequest::new(target, player, EffectKind::Stun, Value::from_int(50)),
        )
        .unwrap();
        assert_eq!(effect_stacks(&world, target, EffectKind::Stun), 1);

        let action =
            start_talent(&mut world, player, Some(target), TalentId::Execute, true).unwrap();
        assert_eq!(
            effect_stacks(&world, target, EffectKind::Stun),
            0,
            "施放时预扣除"
        );

        let now = now(&world);
        interrupt_action(&mut world, player, now);
        assert!(world.get_entity(action).is_err());
        assert_eq!(
            effect_stacks(&world, target, EffectKind::Stun),
            0,
            "被打断不返还"
        );
    }

    #[test]
    fn variant_requires_effect() {
        let mut world = world(7);
        let player = actor(&mut world, Faction::Player, TilePos::new(0, 0));
        let target = actor(&mut world, Faction::Hostile, TilePos::new(1, 0));

        assert_eq!(
            start_talent(&mut world, player, Some(target), TalentId::Execute, true),
            Err(StartError::VariantUnavailable)
        );
        assert!(find_effect(&world, target, EffectKind::Stun).is_none());
    }

    #[test]
    fn control_blocks_new_actions() {
        let mut world = world(7);
        let player = actor(&mut world, Faction::Player, TilePos::new(0, 0));
        apply_effect(
            &mut world,
            EffectRequest::new(
                player,
                Entity::PLACEHOLDER,
                EffectKind::Frozen,
                Value::from_int(50),
            ),
        )
        .unwrap();

        assert_eq!(
            start_talent(&mut world, player, None, TalentId::Strike, false),
            Err(StartError::Controlled)
        );
    }

    #[test]
    fn resource_is_checked_and_spent() {
        let mut world = world(7);
        let player = actor(&mut world, Faction::Player, TilePos::new(0, 0));
        world
            .entity_mut(player)
            .insert(Stamina::bundle(Value::from_int(100)));
        *world.get_mut::<StaminaPool>(player).unwrap().mut_current() =
            Value::from_int(3);

        assert_eq!(
            start_talent(&mut world, player, None, TalentId::Strike, false),
            Err(StartError::NotEnoughResource)
        );

        world
            .entity_mut(player)
            .insert(Stamina::bundle(DEFAULT_POOL_MAX));
        start_talent(&mut world, player, None, TalentId::Strike, false).unwrap();
        assert_eq!(
            world.get::<StaminaPool>(player).unwrap().current(),
            Value::from_int(95)
        );
    }

    #[test]
    fn action_duration_scales_with_speed() {
        let mut world = world(7);
        let player = actor(&mut world, Faction::Player, TilePos::new(0, 0));
        if let Some(mut stats) = world.get_mut::<CombatStats>(player) {
            stats.speed = Factor::new(200); // 动作时间减半
        }

        let action = start_talent(&mut world, player, None, TalentId::Strike, false).unwrap();
        let talent_action = world.get::<TalentAction>(action).unwrap();
        assert_eq!(talent_action.end_after, Duration::from_millis(600));
        assert_eq!(talent_action.hit_after, Duration::from_millis(100));
    }
}
