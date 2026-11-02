//! 反制流程：反应点 + 技能冷却 + 朝向 + 惊讶。
//!
//! ToME4 的防御是三层成本：
//! - **反应点**：整场能防几次（本实验默认 3 次，不回复）；
//! - **冷却**：同一个反制不能连用；
//! - **动作时间**：本实验暂未把反制做成一个占槽动作（见完备性缺口）。
//!
//! 机制层没有任何“反应”概念；这里全部用 `Duration` + 组件实现。

use core::time::Duration;

use bevy_ecs::prelude::*;
use prototype::prelude::{Fixed, Time};
use prototype::spatial::{Footprint, TilePos};
use prototype::value::{Factor, Value};

use crate::actor::{Dead, Facing};
use crate::projectile::{Projectile, intercept_projectile, reflect_projectile};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum ReactionKind {
    Block,
    Reflect,
    Intercept,
}

impl ReactionKind {
    pub const COUNT: usize = 3;

    pub const fn index(self) -> usize {
        self as usize
    }

    /// 冷却：格挡 2s / 反射 8s / 拦截 4s。
    pub const fn cooldown(self) -> Duration {
        match self {
            ReactionKind::Block => Duration::from_secs(2),
            ReactionKind::Reflect => Duration::from_secs(8),
            ReactionKind::Intercept => Duration::from_secs(4),
        }
    }
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReactionPoints {
    pub current: u8,
    pub max: u8,
}

impl Default for ReactionPoints {
    fn default() -> Self {
        Self { current: 3, max: 3 }
    }
}

impl ReactionPoints {
    pub fn reset(&mut self) {
        self.current = self.max;
    }

    pub fn can_spend(self) -> bool {
        self.current > 0
    }

    pub fn spend(&mut self) {
        self.current = self.current.saturating_sub(1);
    }
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReactionCooldowns {
    ready_at: [Duration; ReactionKind::COUNT],
}

impl Default for ReactionCooldowns {
    fn default() -> Self {
        Self {
            ready_at: [Duration::ZERO; ReactionKind::COUNT],
        }
    }
}

impl ReactionCooldowns {
    pub const fn get(&self, kind: ReactionKind) -> Duration {
        self.ready_at[kind.index()]
    }

    pub fn set(&mut self, kind: ReactionKind, ready_at: Duration) {
        self.ready_at[kind.index()] = ready_at;
    }

    pub fn is_ready(&self, kind: ReactionKind, now: Duration) -> bool {
        now >= self.get(kind)
    }
}

/// 惊讶：本实验用标记表示；由先手系统施加、1 回合后移除。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Surprised;

/// 给单位装上反制资源。
pub fn give_reactions(world: &mut World, entity: Entity) {
    world
        .entity_mut(entity)
        .insert((ReactionPoints::default(), ReactionCooldowns::default()));
}

pub fn can_react(
    world: &World,
    defender: Entity,
    kind: ReactionKind,
    attacker_position: TilePos,
    now: Duration,
) -> bool {
    if world.get::<Dead>(defender).is_some() || world.get::<Surprised>(defender).is_some() {
        return false;
    }

    let Some(points) = world.get::<ReactionPoints>(defender) else {
        return false;
    };
    if !points.can_spend() {
        return false;
    }

    let Some(cooldowns) = world.get::<ReactionCooldowns>(defender) else {
        return false;
    };
    if !cooldowns.is_ready(kind, now) {
        return false;
    }

    // 有朝向就必须在正面 180° 内。
    if let (Some(facing), Some(footprint)) = (
        world.get::<Facing>(defender),
        world.get::<Footprint>(defender),
    ) && !facing.is_front(footprint.origin, attacker_position)
    {
        return false;
    }

    true
}

fn spend(world: &mut World, defender: Entity, kind: ReactionKind, now: Duration) {
    if let Some(mut points) = world.get_mut::<ReactionPoints>(defender) {
        points.spend();
    }
    if let Some(mut cooldowns) = world.get_mut::<ReactionCooldowns>(defender) {
        cooldowns.set(kind, now.saturating_add(kind.cooldown()));
    }
}

/// 格挡：扣 1 点反应点 + 进入 2s 冷却。伤害削减由调用方用 [`block_damage`] 应用。
pub fn try_block(
    world: &mut World,
    defender: Entity,
    attacker_position: TilePos,
    now: Duration,
) -> bool {
    if !can_react(world, defender, ReactionKind::Block, attacker_position, now) {
        return false;
    }
    spend(world, defender, ReactionKind::Block, now);
    true
}

/// 格挡后的伤害：减少 70%。
pub fn block_damage(damage: Value) -> Value {
    Value::from_raw(Factor::new(30).apply(damage.raw()))
}

/// 反射：销毁来袭投射物，并生成一个 60% 伤害的反向投射物。
pub fn try_reflect(
    world: &mut World,
    defender: Entity,
    projectile: Entity,
    attacker_position: TilePos,
    now: Duration,
) -> bool {
    if !can_react(
        world,
        defender,
        ReactionKind::Reflect,
        attacker_position,
        now,
    ) {
        return false;
    }
    if world.get::<Projectile>(projectile).is_none() {
        return false;
    }
    if !reflect_projectile(world, projectile, defender) {
        return false;
    }
    spend(world, defender, ReactionKind::Reflect, now);
    true
}

/// 拦截：销毁投射物。
pub fn try_intercept(
    world: &mut World,
    defender: Entity,
    projectile: Entity,
    attacker_position: TilePos,
    now: Duration,
) -> bool {
    if !can_react(
        world,
        defender,
        ReactionKind::Intercept,
        attacker_position,
        now,
    ) {
        return false;
    }
    if !intercept_projectile(world, projectile) {
        return false;
    }
    spend(world, defender, ReactionKind::Intercept, now);
    true
}

pub fn now(world: &World) -> Duration {
    world.resource::<Time<Fixed>>().elapsed()
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actor::{ActorConfig, Faction, spawn_actor};
    use crate::actor::{CombatStats, DamageType};
    use crate::damage::Attack;
    use crate::projectile::{ProjectileKind, ProjectileSpawn, Rings, spawn_projectile};
    use prototype::prelude::fixed_clock;
    use prototype::random::Random;

    fn world() -> World {
        let mut world = World::new();
        world.insert_resource(fixed_clock());
        world.insert_resource(Random::from_seed(7));
        world
    }

    fn defender(world: &mut World) -> Entity {
        let entity = spawn_actor(
            world,
            ActorConfig {
                faction: Faction::Player,
                position: TilePos::new(0, 0),
                ..Default::default()
            },
        );
        world.entity_mut(entity).insert(Facing::new(0, 1)); // 面向 +y
        give_reactions(world, entity);
        entity
    }

    #[test]
    fn block_spends_point_and_sets_cooldown() {
        let mut world = world();
        let entity = defender(&mut world);
        let attacker = TilePos::new(0, 2); // 正面

        assert!(try_block(&mut world, entity, attacker, Duration::ZERO));
        assert_eq!(world.get::<ReactionPoints>(entity).unwrap().current, 2);
        assert_eq!(
            world
                .get::<ReactionCooldowns>(entity)
                .unwrap()
                .get(ReactionKind::Block),
            Duration::from_secs(2)
        );
        assert_eq!(block_damage(Value::from_int(100)), Value::from_int(30));
    }

    #[test]
    fn cooldown_prevents_second_block() {
        let mut world = world();
        let entity = defender(&mut world);
        let attacker = TilePos::new(0, 2);

        assert!(try_block(&mut world, entity, attacker, Duration::ZERO));
        assert!(!try_block(
            &mut world,
            entity,
            attacker,
            Duration::from_secs(1)
        ));
        assert!(try_block(
            &mut world,
            entity,
            attacker,
            Duration::from_secs(2)
        ));
    }

    #[test]
    fn no_points_prevents_reaction() {
        let mut world = world();
        let entity = defender(&mut world);
        world.get_mut::<ReactionPoints>(entity).unwrap().current = 0;
        assert!(!try_block(
            &mut world,
            entity,
            TilePos::new(0, 2),
            Duration::ZERO
        ));
    }

    #[test]
    fn surprised_prevents_reaction() {
        let mut world = world();
        let entity = defender(&mut world);
        world.entity_mut(entity).insert(Surprised);
        assert!(!try_block(
            &mut world,
            entity,
            TilePos::new(0, 2),
            Duration::ZERO
        ));
    }

    #[test]
    fn facing_matters() {
        let mut world = world();
        let entity = defender(&mut world);
        // 背后来袭
        assert!(!try_block(
            &mut world,
            entity,
            TilePos::new(0, -2),
            Duration::ZERO
        ));
    }

    #[test]
    fn intercept_consumes_projectile_and_point() {
        let mut world = world();
        let entity = defender(&mut world);
        let projectile = spawn_projectile(
            &mut world,
            ProjectileSpawn {
                source: Entity::PLACEHOLDER,
                target: None,
                target_tile: TilePos::new(0, 2),
                from: TilePos::new(0, 2),
                speed: 10,
                kind: ProjectileKind::Landing,
                attack: Attack::new(Value::from_int(10), DamageType::Fire).auto_hit(),
                source_stats: CombatStats::default(),
                penetrations: Default::default(),
                radius: 0,
                falloff: Rings::single(),
                effect: None,
                effect_stacks: 0,
                power: Value::from_int(10),
            },
        );

        assert!(try_intercept(
            &mut world,
            entity,
            projectile,
            TilePos::new(0, 2),
            Duration::ZERO
        ));
        assert!(world.get_entity(projectile).is_err());
        assert_eq!(world.get::<ReactionPoints>(entity).unwrap().current, 2);
    }

    #[test]
    fn reflect_consumes_point_and_reverses() {
        let mut world = world();
        let entity = defender(&mut world);
        let attacker = spawn_actor(
            &mut world,
            ActorConfig {
                faction: Faction::Hostile,
                position: TilePos::new(0, 5),
                ..Default::default()
            },
        );
        let projectile = spawn_projectile(
            &mut world,
            ProjectileSpawn {
                source: attacker,
                target: Some(entity),
                target_tile: TilePos::new(0, 0),
                from: TilePos::new(0, 5),
                speed: 10,
                kind: ProjectileKind::Locked,
                attack: Attack::new(Value::from_int(100), DamageType::Physical),
                source_stats: CombatStats::default(),
                penetrations: Default::default(),
                radius: 0,
                falloff: Rings::single(),
                effect: None,
                effect_stacks: 0,
                power: Value::from_int(10),
            },
        );

        assert!(try_reflect(
            &mut world,
            entity,
            projectile,
            TilePos::new(0, 5),
            Duration::ZERO
        ));
        assert!(world.get_entity(projectile).is_err());
        assert_eq!(world.get::<ReactionPoints>(entity).unwrap().current, 2);
    }
}
