//! 施法管线系统链 + 固定步长测试脚手架。
//!
//! 顺序（因果靠系统顺序，不靠事件）：
//!
//! ```text
//! TalentBook  升级/反应解锁缓存
//! CastStart   CastRequest -> CastState{Windup} + CastStarted
//! React       CastStarted -> 给附近单位挂 ReactWindow
//! CastTick    Windup -> Active(CastActivated) -> Recovery -> Idle(CastFinished)
//! TalentEffect CastActivated -> DamageEvent / ApplyEffect
//! Status      效果 tick（status 模块）
//! Damage      DamageEvent -> Health
//! ReactChoice ReactChoice + ReactWindow -> InterruptEvent / CounterEvent
//! Interrupt   InterruptEvent -> 取消施法 + 惩罚冷却
//! Cooldown    冷却锚点与倒计时
//! Messages    双缓冲清理（本步最后）
//! ```

use bevy::asset::Handle;
use bevy::ecs::message::message_update_system;
use bevy::prelude::*;
use bevy::time::Fixed;
use prototype::spatial::{Footprint, chebyshev};

use crate::combat::cast::{
    CastActivated, CastFinished, CastInterrupted, CastPhase, CastRequest, CastStarted, CastState,
    now_secs,
};
use crate::combat::interrupt::{InterruptClass, InterruptEvent, interrupt_system};
use crate::combat::react::{CounterEvent, ReactChoice, ReactKind};
use crate::combat::talent_book::{
    TalentBook, TalentLevelUp, sync_react_ready_system, talent_level_up_system,
};
use crate::components::{Attributes, CasterResources, Faction, Health};
use crate::loaders::damage_loader::DamageTypeAsset;
use crate::loaders::effect_loader::EffectAsset;
use crate::loaders::talent_loader::{CooldownFrom, TalentAsset, TalentKind};

/// 反应窗口的有效距离（格）。v1 固定值；以后可挪进 ai/talent 数据。
pub const REACT_RANGE_TILES: u32 = 10;

// ---------------------------------------------------------------------------
// 伤害/效果交接消息
// ---------------------------------------------------------------------------

/// 一次伤害结算请求。由天赋效果/环境写出，damage 系统消费。
#[derive(Message, Debug, Clone)]
pub struct DamageEvent {
    pub source: Option<Entity>,
    pub target: Entity,
    pub amount: i32,
    pub damage_type: Option<Handle<DamageTypeAsset>>,
    /// 真实/环境伤害跳过抗性（v1 保留字段；体素遮挡仍生效与否由这里控制）。
    pub ignores_cover: bool,
}

/// 伤害已落到 `Health` 上的观测消息。
#[derive(Message, Debug, Clone)]
pub struct DamageApplied {
    pub target: Entity,
    pub amount: i32,
}

/// 施加状态效果的请求。由 status 模块消费（效果域怎么 tick，别处不管）。
#[derive(Message, Debug, Clone)]
pub struct ApplyEffect {
    pub target: Entity,
    pub effect: Handle<EffectAsset>,
    pub stacks: u8,
}

// ---------------------------------------------------------------------------
// 系统集
// ---------------------------------------------------------------------------

/// 内容层系统集：顺序显式声明，不依赖注册顺序。
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContentSet {
    TalentBook,
    CastStart,
    React,
    CastTick,
    TalentEffect,
    Status,
    Damage,
    ReactChoice,
    Interrupt,
    Cooldown,
    Messages,
}

// ---------------------------------------------------------------------------
// 系统
// ---------------------------------------------------------------------------

/// 校验并开始施法。
pub fn cast_start_system(
    mut commands: Commands,
    mut requests: MessageReader<CastRequest>,
    mut started: MessageWriter<CastStarted>,
    assets: Res<Assets<TalentAsset>>,
    books: Query<(&TalentBook, Option<&CastState>)>,
    mut resources: Query<&mut CasterResources>,
) {
    for request in requests.read() {
        let Ok((book, cast)) = books.get(request.actor) else {
            continue;
        };
        if cast.is_some_and(CastState::is_busy) {
            continue;
        }
        let Some(entry) = book.entry(&request.talent) else {
            continue;
        };
        if entry.cooldown_remaining > 0.0 {
            continue;
        }
        let Some(asset) = assets.get(&request.talent) else {
            continue;
        };
        // 反应技只能由反应窗口触发，不能主动施放。
        if asset.kind == TalentKind::Reaction {
            continue;
        }
        // 有资源池就扣，没有资源池视为免费（木桩/测试单位可以没有池子）。
        if let Ok(mut pool) = resources.get_mut(request.actor) {
            if !asset.resource_cost.try_spend(&mut pool, entry.level) {
                continue;
            }
        }
        let state = CastState::from_talent(asset, request.talent.clone(), request.target);
        commands.entity(request.actor).insert(state);
        started.write(CastStarted {
            actor: request.actor,
            talent: request.talent.clone(),
            target: request.target,
        });
    }
}

/// 前摇中，给附近有反应能力的单位开窗口。
pub fn react_system(
    mut started: MessageReader<CastStarted>,
    time: Res<Time<Fixed>>,
    assets: Res<Assets<TalentAsset>>,
    casters: Query<(&Faction, Option<&Footprint>)>,
    mut reactors: Query<
        (Entity, &TalentBook, &Faction, Option<&Footprint>),
        Without<crate::combat::react::ReactWindow>,
    >,
    voxel: Option<Res<crate::voxel::query::VoxelWorld>>,
    mut commands: Commands,
) {
    let now = now_secs(&time);
    for event in started.read() {
        let Ok((caster_faction, caster_footprint)) = casters.get(event.actor) else {
            continue;
        };
        for (entity, book, faction, footprint) in &mut reactors {
            if entity == event.actor || !faction.is_hostile_to(*caster_faction) {
                continue;
            }
            if let (Some(reactor_pos), Some(caster_pos)) = (footprint, caster_footprint) {
                if chebyshev(reactor_pos.origin, caster_pos.origin) > REACT_RANGE_TILES {
                    continue;
                }
                // 反应窗口需要视线（体素只读查询；没有体素世界时视为通视）。
                if let Some(world) = voxel.as_deref() {
                    if !world.line_of_sight(reactor_pos.origin, caster_pos.origin) {
                        continue;
                    }
                }
            }
            for entry in book.reaction_entries() {
                let Some(asset) = assets.get(&entry.handle) else {
                    continue;
                };
                let Some(react) = asset.react_at(entry.level) else {
                    continue;
                };
                commands
                    .entity(entity)
                    .insert(crate::combat::react::ReactWindow {
                        source_cast: event.actor,
                        expires_at: now + react.window,
                        allowed: react.kind,
                        talent: entry.handle.clone(),
                    });
                break;
            }
        }
    }
}

/// 推进施法相位；到点发 `CastActivated` / `CastFinished`。
pub fn cast_tick_system(
    time: Res<Time<Fixed>>,
    mut casts: Query<(Entity, &mut CastState)>,
    mut activated: MessageWriter<CastActivated>,
    mut finished: MessageWriter<CastFinished>,
) {
    let dt = time.delta_secs();
    for (entity, mut cast) in &mut casts {
        if cast.phase == CastPhase::Idle {
            continue;
        }
        cast.elapsed += dt;
        // 一个 tick 内允许穿过多个零时长的相位（如 active=0）。
        for _ in 0..4 {
            match cast.phase {
                CastPhase::Windup => {
                    cast.interruptible = true;
                    if cast.elapsed + 1e-6 >= cast.windup {
                        cast.phase = CastPhase::Active;
                        cast.interruptible = false;
                        if let Some(talent) = cast.talent.clone() {
                            activated.write(CastActivated {
                                actor: entity,
                                talent,
                                target: cast.target,
                            });
                        }
                    } else {
                        break;
                    }
                }
                CastPhase::Active => {
                    if cast.elapsed + 1e-6 >= cast.hit_at() {
                        cast.phase = CastPhase::Recovery;
                    } else {
                        break;
                    }
                }
                CastPhase::Recovery => {
                    if cast.elapsed + 1e-6 >= cast.total_duration() {
                        cast.phase = CastPhase::Idle;
                        cast.interruptible = false;
                        if let Some(talent) = cast.talent.clone() {
                            finished.write(CastFinished {
                                actor: entity,
                                talent,
                            });
                        }
                    }
                    break;
                }
                // Cooldown 相位 v1 不使用（冷却在 TalentBook 上）。
                CastPhase::Idle | CastPhase::Cooldown => break,
            }
        }
    }
}

/// 消费 `CastActivated`：伤害走 `DamageEvent`，状态走 `ApplyEffect`。
///
/// 这里是唯一匹配 `TalentKind` 的行为点（反应技不产生效果）。
pub fn talent_effect_system(
    mut activated: MessageReader<CastActivated>,
    assets: Res<Assets<TalentAsset>>,
    books: Query<&TalentBook>,
    attributes: Query<&Attributes>,
    mut damage: MessageWriter<DamageEvent>,
    mut apply_effect: MessageWriter<ApplyEffect>,
) {
    for event in activated.read() {
        let Some(asset) = assets.get(&event.talent) else {
            continue;
        };
        match asset.kind {
            TalentKind::Reaction => continue,
            TalentKind::Instant | TalentKind::Channel => {}
        }
        let talent_level = books
            .get(event.actor)
            .ok()
            .and_then(|book| book.entry(&event.talent))
            .map(|entry| entry.level)
            .unwrap_or(1);
        let caster_level = attributes
            .get(event.actor)
            .map(|attributes| attributes.level)
            .unwrap_or(1);
        let Some(target) = event.target else {
            continue;
        };
        let amount = asset.damage_with_levels(caster_level, talent_level);
        if amount > 0 {
            damage.write(DamageEvent {
                source: Some(event.actor),
                target,
                amount,
                damage_type: asset.damage_type.clone(),
                ignores_cover: false,
            });
        }
        for apply in &asset.applies {
            apply_effect.write(ApplyEffect {
                target,
                effect: apply.effect.clone(),
                stacks: apply.stacks,
            });
        }
    }
}

/// 把 `DamageEvent` 落到 `Health` 上。
///
/// 与体素的唯一交点：掩体查询 **一行**（`VoxelWorld::cover_at`），不认识任何体素 enum。
pub fn damage_system(
    mut events: MessageReader<DamageEvent>,
    mut healths: Query<&mut Health>,
    footprints: Query<&Footprint>,
    voxel: Option<Res<crate::voxel::query::VoxelWorld>>,
    mut applied: MessageWriter<DamageApplied>,
) {
    for event in events.read() {
        let mut amount = event.amount.max(0);
        if !event.ignores_cover {
            if let (Some(world), Ok(footprint)) = (voxel.as_deref(), footprints.get(event.target)) {
                // ↓ 战斗与体素的唯一交点：只读查询，不 match 任何体素 enum。
                let cover = world.cover_at(footprint.origin).clamp(0.0, 1.0);
                amount = ((amount as f32) * (1.0 - cover)).round() as i32;
            }
        }
        let Ok(mut health) = healths.get_mut(event.target) else {
            continue;
        };
        let landed = health.take_damage(amount);
        applied.write(DamageApplied {
            target: event.target,
            amount: landed,
        });
    }
}

/// 消费反应选择：校验窗口 → 扣资源/冷却 → 发打断或反制消息。
pub fn react_choice_system(
    mut choices: MessageReader<ReactChoice>,
    time: Res<Time<Fixed>>,
    windows: Query<&crate::combat::react::ReactWindow>,
    assets: Res<Assets<TalentAsset>>,
    mut books: Query<&mut TalentBook>,
    mut resources: Query<&mut CasterResources>,
    sources: Query<&CastState>,
    mut commands: Commands,
    mut interrupts: MessageWriter<InterruptEvent>,
    mut counters: MessageWriter<CounterEvent>,
) {
    let now = now_secs(&time);
    for choice in choices.read() {
        let Ok(window) = windows.get(choice.actor) else {
            continue;
        };
        if now > window.expires_at || window.allowed != choice.kind {
            commands
                .entity(choice.actor)
                .remove::<crate::combat::react::ReactWindow>();
            continue;
        }
        let Some(asset) = assets.get(&window.talent) else {
            continue;
        };
        let Ok(book) = books.get(choice.actor) else {
            continue;
        };
        let Some(entry) = book.entry(&window.talent) else {
            continue;
        };
        let level = entry.level;
        let Some(react) = asset.react_at(level) else {
            continue;
        };
        if let Ok(mut pool) = resources.get_mut(choice.actor) {
            if !react.cost.try_spend(&mut pool, level) {
                commands
                    .entity(choice.actor)
                    .remove::<crate::combat::react::ReactWindow>();
                continue;
            }
        }
        if let Ok(mut book) = books.get_mut(choice.actor) {
            if let Some(entry) = book.entry_mut(&window.talent) {
                entry.cooldown_remaining = react.cooldown;
            }
        }
        let source = window.source_cast;
        match window.allowed {
            ReactKind::Interrupt => {
                // 反应技的打断类别跟随目标施法：类别匹配成功由语义决定。
                let class = sources
                    .get(source)
                    .map(|cast| cast.interrupt_class)
                    .unwrap_or(InterruptClass::None);
                interrupts.write(InterruptEvent {
                    target: source,
                    class,
                    power: 3,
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
        commands
            .entity(choice.actor)
            .remove::<crate::combat::react::ReactWindow>();
    }
}

/// 冷却锚点：按资产 `cooldown_from` 决定从哪一帧开始倒计时。
pub fn cooldown_start_system(
    mut started: MessageReader<CastStarted>,
    mut activated: MessageReader<CastActivated>,
    mut finished: MessageReader<CastFinished>,
    assets: Res<Assets<TalentAsset>>,
    mut books: Query<&mut TalentBook>,
) {
    for event in started.read() {
        set_cooldown(
            &assets,
            &mut books,
            event.actor,
            &event.talent,
            CooldownFrom::WindupStart,
        );
    }
    for event in activated.read() {
        set_cooldown(
            &assets,
            &mut books,
            event.actor,
            &event.talent,
            CooldownFrom::Active,
        );
    }
    for event in finished.read() {
        set_cooldown(
            &assets,
            &mut books,
            event.actor,
            &event.talent,
            CooldownFrom::RecoveryEnd,
        );
    }
}

fn set_cooldown(
    assets: &Assets<TalentAsset>,
    books: &mut Query<&mut TalentBook>,
    actor: Entity,
    talent: &Handle<TalentAsset>,
    anchor: CooldownFrom,
) {
    let Some(asset) = assets.get(talent) else {
        return;
    };
    if asset.cooldown_from != anchor {
        return;
    }
    let Ok(mut book) = books.get_mut(actor) else {
        return;
    };
    let Some(entry) = book.entry_mut(talent) else {
        return;
    };
    entry.cooldown_remaining = asset.cooldown_with_level(entry.level);
}

/// 冷却倒计时 + 反应技冷却。
pub fn cooldown_tick_system(time: Res<Time<Fixed>>, mut books: Query<&mut TalentBook>) {
    let dt = time.delta_secs();
    for mut book in &mut books {
        for entry in &mut book.entries {
            if entry.cooldown_remaining > 0.0 {
                entry.cooldown_remaining = (entry.cooldown_remaining - dt).max(0.0);
            }
        }
    }
}

/// 应用状态效果（解释在 effect_runtime / effect 域；本系统只做接线与 Health 落点）。
pub fn status_system(
    mut requests: MessageReader<ApplyEffect>,
    time: Res<Time<Fixed>>,
    assets: Res<Assets<EffectAsset>>,
    mut actors: Query<(Entity, &mut crate::components::StatusEffects, &mut Health)>,
    mut damage: MessageWriter<DamageEvent>,
) {
    let dt = time.delta_secs();
    for request in requests.read() {
        let Some(effect) = assets.get(&request.effect) else {
            continue;
        };
        let Ok((_, mut statuses, _)) = actors.get_mut(request.target) else {
            continue;
        };
        crate::combat::effect_runtime::apply_effect(
            &mut statuses,
            &request.effect,
            effect,
            request.stacks,
        );
    }
    for (entity, mut statuses, mut health) in &mut actors {
        let events =
            crate::combat::effect_runtime::tick_effects(&mut statuses, &assets, dt, &health);
        for event in events {
            match event {
                crate::combat::effect_runtime::StatusTickEvent::Damage {
                    damage_type,
                    amount,
                } => {
                    damage.write(DamageEvent {
                        source: None,
                        target: entity,
                        amount,
                        damage_type: Some(damage_type),
                        // 持续伤害/环境伤害不因掩体减伤（规则层决定；v1 固定）。
                        ignores_cover: true,
                    });
                }
                crate::combat::effect_runtime::StatusTickEvent::Heal { amount } => {
                    health.heal(amount);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 无头脚手架（与 game/combat-flows 的测试惯例一致）
// ---------------------------------------------------------------------------

/// 建一个只含内容层基础资源的世界（测试/回放用）。
pub fn build_world() -> World {
    let mut world = World::new();
    world.insert_resource(prototype::time::fixed_clock());
    world.insert_resource(Time::<Virtual>::default());
    world.init_resource::<Assets<TalentAsset>>();
    world.init_resource::<Assets<EffectAsset>>();
    world.init_resource::<Assets<DamageTypeAsset>>();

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
    world
}

/// 组装内容层调度。
pub fn build_schedule() -> Schedule {
    let mut schedule = Schedule::default();
    schedule.configure_sets(
        (
            ContentSet::TalentBook,
            ContentSet::CastStart,
            ContentSet::React,
            ContentSet::CastTick,
            ContentSet::TalentEffect,
            ContentSet::Status,
            ContentSet::Damage,
            ContentSet::ReactChoice,
            ContentSet::Interrupt,
            ContentSet::Cooldown,
            ContentSet::Messages,
        )
            .chain(),
    );

    schedule.add_systems(
        (sync_react_ready_system, talent_level_up_system)
            .chain()
            .in_set(ContentSet::TalentBook),
    );
    schedule.add_systems(cast_start_system.in_set(ContentSet::CastStart));
    schedule.add_systems(react_system.in_set(ContentSet::React));
    schedule.add_systems(cast_tick_system.in_set(ContentSet::CastTick));
    schedule.add_systems(talent_effect_system.in_set(ContentSet::TalentEffect));
    schedule.add_systems(status_system.in_set(ContentSet::Status));
    schedule.add_systems(damage_system.in_set(ContentSet::Damage));
    schedule.add_systems(react_choice_system.in_set(ContentSet::ReactChoice));
    schedule.add_systems(interrupt_system.in_set(ContentSet::Interrupt));
    schedule.add_systems(
        (cooldown_start_system, cooldown_tick_system)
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
