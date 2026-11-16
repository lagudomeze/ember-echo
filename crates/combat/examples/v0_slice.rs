//! v0 切片：火球（投射物 + 范围 + 火焰伤害）+ 战吼（状态）。
//!
//! `cargo run -p combat --example v0_slice`

use bevy_app::{App, TaskPoolPlugin};
use bevy_asset::AssetPlugin;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::Schedule;
use bevy_scene::{ScenePlugin, prelude::*};
use combat::{
    Accuracy, ActivationSpec, Arcane, AreaTargeting, Armor, BaseMaxHealth, BasePower, CombatRng,
    DamageFormula, DamageResolved, Evasion, Fire, FireDamage, Health, Part, Physical,
    PhysicalPower, Pos, ProjectileSpawn, Resist, SpellPower, SpellSave, StatusApply, StatusSpec,
    Statuses, Talent, TalentOf, Talents, TargetMode, Triggered, Turn, UseTalent,
    activate_talent_system, advance_turn_system, cleanup_projectiles_system, damage_effect_system,
    expire_status_system, projectile_motion_system, projectile_spawn_system, spell_power,
    status_apply_system,
};
use recompute::{Final, NoParams, recompute_system};
use resource::{Current, Pool, recompute_pool_system};
use value::{Factor, Milli};

fn log_damage(mut resolved: MessageReader<DamageResolved>) {
    for event in resolved.read() {
        println!(
            "  damage: {} -> {} = {}",
            event.source, event.target, event.amount
        );
    }
}

fn fire_formula() -> DamageFormula {
    DamageFormula {
        parts: vec![
            Part::Const(Milli::from_int(12)),
            Part::Flat {
                stat: spell_power,
                coef: Factor::from_percent(80),
            },
        ],
    }
}

fn spawn_actor(
    world: &mut World,
    pos: Pos,
    accuracy: Milli,
    evasion: Milli,
    armor: Milli,
    power: Milli,
) -> Entity {
    world
        .spawn((
            pos,
            Health::bundle(Milli::from_int(100)),
            BaseMaxHealth(Milli::from_int(100)),
            Final::<Accuracy>::new(accuracy),
            Final::<Evasion>::new(evasion),
            Final::<Armor>::new(armor),
            Final::<PhysicalPower>::default(),
            BasePower(power),
            Final::<SpellPower>::new(Milli::from_int(42)),
            Final::<SpellSave>::new(Milli::from_int(20)),
            Final::<Resist>::new(Milli::from_f32(0.8)),
            Statuses::default(),
            Talents::default(),
        ))
        .id()
}

fn use_talent(world: &mut World, caster: Entity, talent: Entity, target: Option<Entity>) {
    world
        .resource_mut::<Messages<UseTalent>>()
        .write(UseTalent {
            caster,
            talent,
            target,
        });
}

fn main() {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        AssetPlugin::default(),
        ScenePlugin,
    ));
    app.add_message::<UseTalent>();
    app.add_message::<Triggered>();
    app.add_message::<DamageResolved>();
    app.insert_resource(CombatRng::seeded(7));
    app.insert_resource(Turn(0));
    app.insert_resource(NoParams);
    app.finish();
    app.cleanup();

    let (a, b, fireball, warcry) = {
        let world = app.world_mut();
        let a = spawn_actor(
            world,
            Pos { x: 0, y: 0 },
            Milli::from_int(42),
            Milli::from_int(20),
            Milli::from_int(10),
            Milli::from_int(42),
        );
        let b = spawn_actor(
            world,
            Pos { x: 3, y: 0 },
            Milli::from_int(30),
            Milli::from_int(20),
            Milli::from_int(5),
            Milli::from_int(30),
        );

        let fireball = world
            .spawn_scene(bsn! {
                Talent { id: String::from("fireball"), level: 1, cost: 6, cooldown: 1 }
                ActivationSpec { target: TargetMode::Unit, range: 8 }
                ProjectileSpawn { speed: 2 }
                AreaTargeting { radius: 1 }
                FireDamage { formula: fire_formula(), hits: 1 }
            })
            .expect("火球 scene")
            .id();
        world.entity_mut(fireball).insert(TalentOf(a));

        let warcry = world
            .spawn_scene(bsn! {
                Talent { id: String::from("warcry"), level: 1, cost: 8, cooldown: 5 }
                ActivationSpec { target: TargetMode::None, range: 0 }
                StatusApply { status: StatusSpec { attack_incr: Factor::percent(20), duration: 3 } }
            })
            .expect("战吼 scene")
            .id();
        world.entity_mut(warcry).insert(TalentOf(a));

        (a, b, fireball, warcry)
    };

    let mut schedule = Schedule::default();
    schedule.add_systems(
        (
            advance_turn_system,
            expire_status_system,
            recompute_pool_system::<Health>,
            recompute_system::<PhysicalPower, (Statuses,)>,
            activate_talent_system,
            status_apply_system,
            projectile_spawn_system::<Physical>,
            projectile_spawn_system::<Fire>,
            projectile_spawn_system::<Arcane>,
            projectile_motion_system,
            damage_effect_system::<Physical>,
            damage_effect_system::<Fire>,
            damage_effect_system::<Arcane>,
            log_damage,
            cleanup_projectiles_system,
        )
            .chain(),
    );

    for turn in 1..=6 {
        if turn == 1 {
            use_talent(app.world_mut(), a, warcry, None);
            use_talent(app.world_mut(), a, fireball, Some(b));
        }

        schedule.run(app.world_mut());

        let world = app.world_mut();
        let power = world.get::<Final<PhysicalPower>>(a).unwrap().value();
        let health = world.get::<Current<Health>>(b).unwrap().current();
        println!("turn {turn}: A 物理强度 = {power}，B 生命 = {health}");
    }
}
