//! 时间与动作调度：绝对时刻、到期收集、施法完成、冷却就绪。

use core::time::Duration;

use bevy_ecs::prelude::*;

/// 游戏时钟：只保存绝对时刻，不保存 delta。
#[derive(Resource, Debug, Clone, Copy, Default)]
pub struct Clock {
    now: Duration,
}

impl Clock {
    pub const fn new(now: Duration) -> Self {
        Self { now }
    }

    pub const fn now(&self) -> Duration {
        self.now
    }

    pub fn advance(&mut self, delta: Duration) {
        self.now = self.now.saturating_add(delta);
    }

    pub fn set(&mut self, now: Duration) {
        self.now = now;
    }
}

/// 绝对到期时刻。
#[derive(Component, Debug, Clone, Copy)]
pub struct Deadline {
    pub at: Duration,
}

impl Deadline {
    pub fn after(now: Duration, delay: Duration) -> Self {
        Self {
            at: now.saturating_add(delay),
        }
    }

    pub fn is_due(&self, now: Duration) -> bool {
        now >= self.at
    }
}

/// 本帧到期的实体（由 [`collect_due_system`] 填充）。
#[derive(Resource, Debug, Default)]
pub struct Due {
    pub entities: Vec<Entity>,
}

pub fn collect_due_system(
    clock: Res<Clock>,
    deadlines: Query<(Entity, &Deadline)>,
    mut due: ResMut<Due>,
) {
    due.entities.clear();
    for (entity, deadline) in &deadlines {
        if deadline.is_due(clock.now()) {
            due.entities.push(entity);
        }
    }
    due.entities.sort_unstable_by_key(|entity| entity.index());
}

/// 正在执行的动作（施法/前摇）；和 [`Deadline`] 一起挂在施法者上。
#[derive(Component, Debug, Clone)]
pub struct Casting {
    pub talent: Entity,
    pub caster: Entity,
    pub targets: Vec<Entity>,
}

/// 动作执行完成，交给天赋/效果系统处理。
#[derive(Message, Debug, Clone)]
pub struct ActionTriggered {
    pub talent: Entity,
    pub caster: Entity,
    pub targets: Vec<Entity>,
}

pub fn finish_casting_system(
    due: Res<Due>,
    castings: Query<&Casting>,
    mut triggered: MessageWriter<ActionTriggered>,
    mut commands: Commands,
) {
    for entity in &due.entities {
        let Ok(casting) = castings.get(*entity) else {
            continue;
        };
        triggered.write(ActionTriggered {
            talent: casting.talent,
            caster: casting.caster,
            targets: casting.targets.clone(),
        });
        commands.entity(*entity).remove::<(Casting, Deadline)>();
    }
}

/// 冷却：天赋上的绝对就绪时刻。
#[derive(Component, Debug, Clone, Copy)]
pub struct ReadyAt {
    pub at: Duration,
}

impl ReadyAt {
    pub fn after(now: Duration, cooldown: Duration) -> Self {
        Self {
            at: now.saturating_add(cooldown),
        }
    }

    pub fn is_ready(&self, now: Duration) -> bool {
        now >= self.at
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::schedule::Schedule;

    #[derive(Resource, Default)]
    struct Last(Option<ActionTriggered>);

    fn record(mut reader: MessageReader<ActionTriggered>, mut last: ResMut<Last>) {
        for event in reader.read() {
            last.0 = Some(event.clone());
        }
    }

    #[test]
    fn clock_advances_by_delta() {
        let mut clock = Clock::default();
        clock.advance(Duration::from_millis(250));
        assert_eq!(clock.now(), Duration::from_millis(250));
    }

    #[test]
    fn due_collects_only_reached_deadlines() {
        let mut world = World::new();
        world.insert_resource(Clock::default());
        world.init_resource::<Due>();

        let soon = world
            .spawn(Deadline::after(Duration::ZERO, Duration::from_secs(1)))
            .id();
        let later = world
            .spawn(Deadline::after(Duration::ZERO, Duration::from_secs(2)))
            .id();

        let mut schedule = Schedule::default();
        schedule.add_systems(collect_due_system);

        schedule.run(&mut world);
        assert!(world.resource::<Due>().entities.is_empty());

        world
            .resource_mut::<Clock>()
            .advance(Duration::from_secs(1));
        schedule.run(&mut world);
        assert_eq!(world.resource::<Due>().entities, vec![soon]);

        world
            .resource_mut::<Clock>()
            .advance(Duration::from_secs(1));
        schedule.run(&mut world);
        assert_eq!(world.resource::<Due>().entities, vec![soon, later]);
    }

    #[test]
    fn casting_finishes_on_deadline_and_emits_action() {
        let mut world = World::new();
        world.insert_resource(Clock::default());
        world.init_resource::<Due>();
        world.init_resource::<Last>();
        world.init_resource::<Messages<ActionTriggered>>();

        let talent = world.spawn_empty().id();
        let target = world.spawn_empty().id();
        let caster = world.spawn_empty().id();
        world.entity_mut(caster).insert((
            Casting {
                talent,
                caster,
                targets: vec![target],
            },
            Deadline::after(Duration::ZERO, Duration::from_secs(2)),
        ));

        let mut schedule = Schedule::default();
        schedule.add_systems((collect_due_system, finish_casting_system, record).chain());

        schedule.run(&mut world);
        assert!(world.resource::<Last>().0.is_none());
        assert!(world.get::<Casting>(caster).is_some());

        world
            .resource_mut::<Clock>()
            .advance(Duration::from_secs(2));
        schedule.run(&mut world);

        let event = world.resource::<Last>().0.clone().unwrap();
        assert_eq!(event.talent, talent);
        assert_eq!(event.caster, caster);
        assert_eq!(event.targets, vec![target]);
        assert!(world.get::<Casting>(caster).is_none());
        assert!(world.get::<Deadline>(caster).is_none());
    }

    #[test]
    fn ready_at_compares_absolute_time() {
        let ready = ReadyAt::after(Duration::from_secs(1), Duration::from_secs(2));
        assert!(!ready.is_ready(Duration::from_secs(2)));
        assert!(ready.is_ready(Duration::from_secs(3)));
    }
}
