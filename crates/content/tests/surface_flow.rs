//! S6b：地表（水洼）+ 元素反应（电击）集成测试。
//!
//! 用裸 World + 直接调用系统，验证：
//! - `Effect::CreateSurface` 铺格（半径内每格一个 `Surface`）；
//! - 冲击伤害命中水洼 → 地表转化为带电地表 + 范围内单位被施加濡湿。

use bevy::asset::{Assets, Handle};
use bevy::ecs::message::MessageRegistry;
use bevy::prelude::*;
use combat::time::fixed_clock;
use combat_rules::combat::surface::{
    Surface, SurfaceHazardTimer, SurfaceSpreadTimer, cleanup_expired_surfaces,
    surface_hazard_system, surface_reaction_system, surface_spread_system,
};
use combat_rules::combat::systems::{ApplyEffect, DamageEvent};
use combat_rules::skill::effect::{CreateSurfaceEffect, Effect, settle_effects};
use content_data::loaders::damage_loader::DamageTypeAsset;
use content_data::loaders::effect_loader::EffectAsset;
use content_data::loaders::surface_loader::{SurfaceAsset, SurfaceHazard, SurfaceReaction};
use spatial::{Footprint, TilePos};
use value::Milli;

fn app() -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    let world = app.world_mut();
    world.insert_resource(fixed_clock());
    world.insert_resource(Assets::<SurfaceAsset>::default());
    world.insert_resource(Assets::<DamageTypeAsset>::default());
    world.insert_resource(Assets::<EffectAsset>::default());
    MessageRegistry::register_message::<Effect>(world);
    MessageRegistry::register_message::<DamageEvent>(world);
    MessageRegistry::register_message::<ApplyEffect>(world);
    MessageRegistry::register_message::<combat_rules::combat::surface::SurfaceReacted>(world);
    MessageRegistry::register_message::<combat_rules::skill::DisplacementApplied>(world);
    app
}

fn drain<M: Message>(app: &mut App) -> Vec<M> {
    app.world_mut()
        .resource_mut::<Messages<M>>()
        .drain()
        .collect()
}

fn surface_count(app: &mut App) -> usize {
    let mut query = app.world_mut().query::<&Surface>();
    query.iter(app.world()).count()
}

#[test]
fn create_surface_effect_spawns_radius_tiles() {
    let mut app = app();
    let surface = app
        .world_mut()
        .resource_mut::<Assets<SurfaceAsset>>()
        .add(SurfaceAsset {
            id: "water".into(),
            name: "水洼".into(),
            color: "#2f6f8f".into(),
            element: "water".into(),
            duration: 10.0,
            reactions: Vec::new(),
            hazard: None,
            flammable: false,
            spread: None,
        });
    app.add_systems(Update, settle_effects);
    app.world_mut()
        .write_message(Effect::CreateSurface(CreateSurfaceEffect {
            center: TilePos::new(2, 2),
            surface,
            radius: 1,
        }));
    app.update();
    assert_eq!(surface_count(&mut app), 9, "半径 1 = 3×3 格");
}

#[test]
fn shock_on_water_converts_surface_and_applies_wet() {
    let mut app = app();
    let (water_asset, charged_asset, wet_asset) = {
        let mut assets = app.world_mut().resource_mut::<Assets<SurfaceAsset>>();
        let charged = assets.add(SurfaceAsset {
            id: "charged".into(),
            name: "带电地表".into(),
            color: "#7fd7ff".into(),
            element: "charged".into(),
            duration: 6.0,
            reactions: Vec::new(),
            hazard: None,
            flammable: false,
            spread: None,
        });
        let wet = Handle::<EffectAsset>::default();
        let water = assets.add(SurfaceAsset {
            id: "water".into(),
            name: "水洼".into(),
            color: "#2f6f8f".into(),
            element: "water".into(),
            duration: 10.0,
            reactions: vec![SurfaceReaction {
                on_element: "shock".into(),
                convert_to: Some(charged.clone()),
                apply_effect: Some(wet.clone()),
                stacks: 1,
                radius: 0,
                clear: false,
                damage: None,
            }],
            hazard: None,
            flammable: false,
            spread: None,
        });
        (water, charged, wet)
    };

    // 伤害类型：shock。
    let shock = app
        .world_mut()
        .resource_mut::<Assets<DamageTypeAsset>>()
        .add(DamageTypeAsset {
            id: "shock".into(),
            name: "电击".into(),
            power_kind: content_data::loaders::damage_loader::PowerKind::Spell,
            resist_key: None,
            environmental: false,
        });

    let surface = app
        .world_mut()
        .spawn(Surface {
            asset: water_asset,
            pos: TilePos::new(3, 3),
        })
        .id();
    let target = app
        .world_mut()
        .spawn(Footprint::single(TilePos::new(3, 3)))
        .id();
    app.add_systems(Update, surface_reaction_system);

    app.world_mut().write_message(DamageEvent {
        source: None,
        target,
        amount: Milli::from_int(10),
        damage_type: Some(shock),
        is_attack: true,
        ignores_cover: true,
    });
    app.update();

    // 旧水洼被替换成带电地表。
    assert!(app.world().get_entity(surface).is_err(), "水洼应被反应替换");
    let mut query = app.world_mut().query::<&Surface>();
    let converted = query
        .iter(app.world())
        .map(|s| s.asset.clone())
        .collect::<Vec<_>>();
    assert!(!converted.is_empty(), "应生成带电地表");
    let assets = app.world().resource::<Assets<SurfaceAsset>>();
    assert!(
        converted.iter().all(|handle| assets
            .get(handle)
            .is_some_and(|asset| asset.id == "charged")),
        "转化后的地表应是 charged"
    );

    // 濡湿：Effect::ApplyStatus 写入（击中的单位）。
    let effects = drain::<Effect>(&mut app);
    assert!(
        effects.iter().any(|effect| matches!(
            effect,
            Effect::ApplyStatus(apply) if apply.target == target && apply.effect == wet_asset
        )),
        "范围内单位应被施加濡湿，实际 {effects:?}"
    );
    let _ = charged_asset;
}

#[test]
fn expired_surfaces_are_cleaned_up() {
    use combat::time::Expired;
    let mut app = app();
    app.add_systems(Update, cleanup_expired_surfaces);
    let surface = app
        .world_mut()
        .spawn((
            Surface {
                asset: Handle::default(),
                pos: TilePos::new(0, 0),
            },
            Expired,
        ))
        .id();
    app.update();
    assert!(app.world().get_entity(surface).is_err(), "到期地表应被清理");
    assert_eq!(surface_count(&mut app), 0);
}

#[test]
fn hazard_surface_ticks_damage_only_on_its_tile() {
    let mut app = app();
    let surface_asset = app
        .world_mut()
        .resource_mut::<Assets<SurfaceAsset>>()
        .add(SurfaceAsset {
            id: "fire".into(),
            name: "火焰地表".into(),
            color: "#e06020".into(),
            element: "fire".into(),
            duration: 5.0,
            reactions: Vec::new(),
            flammable: false,
            spread: None,
            hazard: Some(SurfaceHazard {
                damage: 5,
                damage_type: Handle::default(),
                interval: 1.0,
                apply_effect: None,
                stacks: 1,
            }),
        });
    app.world_mut().spawn((
        Surface {
            asset: surface_asset,
            pos: TilePos::new(4, 5),
        },
        SurfaceHazardTimer { remaining: 1.0 },
    ));
    let on_tile = app
        .world_mut()
        .spawn(Footprint::single(TilePos::new(4, 5)))
        .id();
    let off_tile = app
        .world_mut()
        .spawn(Footprint::single(TilePos::new(0, 0)))
        .id();
    app.add_systems(Update, surface_hazard_system);

    // 手动推进固定时间 1.1s → 触发一次 tick。
    app.world_mut()
        .resource_mut::<Time<Fixed>>()
        .advance_by(core::time::Duration::from_secs_f32(1.1));
    app.update();

    let events = drain::<DamageEvent>(&mut app);
    assert_eq!(events.len(), 1, "一间隔只 tick 一次");
    assert_eq!(events[0].target, on_tile, "只烫站在地表上的单位");
    assert_eq!(events[0].amount.to_int(), 5);
    assert!(
        !events[0].is_attack && events[0].ignores_cover,
        "环境伤害不吃命中/掩体"
    );
    assert_ne!(events[0].target, off_tile);
}

#[test]
fn oil_fire_reaction_clears_surface_and_bursts() {
    use content_data::loaders::surface_loader::{ReactionDamage, SurfaceReaction};

    let mut app = app();
    let (fire_type, oil_asset) = {
        let fire_type = app
            .world_mut()
            .resource_mut::<Assets<DamageTypeAsset>>()
            .add(DamageTypeAsset {
                id: "fire".into(),
                name: "火焰".into(),
                power_kind: content_data::loaders::damage_loader::PowerKind::Physical,
                resist_key: None,
                environmental: true,
            });
        let mut assets = app.world_mut().resource_mut::<Assets<SurfaceAsset>>();
        let oil = assets.add(SurfaceAsset {
            id: "oil".into(),
            name: "油污".into(),
            color: "#3a2f22".into(),
            element: "oil".into(),
            duration: 12.0,
            reactions: vec![SurfaceReaction {
                on_element: "fire".into(),
                convert_to: None,
                apply_effect: None,
                stacks: 1,
                radius: 1,
                clear: true,
                damage: Some(ReactionDamage {
                    damage_type: fire_type.clone(),
                    amount: 8,
                }),
            }],
            hazard: None,
            flammable: false,
            spread: None,
        });
        (fire_type, oil)
    };
    let surface = app
        .world_mut()
        .spawn(Surface {
            asset: oil_asset,
            pos: TilePos::new(2, 2),
        })
        .id();
    let on_tile = app
        .world_mut()
        .spawn(Footprint::single(TilePos::new(2, 2)))
        .id();
    let adjacent = app
        .world_mut()
        .spawn(Footprint::single(TilePos::new(3, 2)))
        .id();
    app.add_systems(Update, surface_reaction_system);

    app.world_mut().write_message(DamageEvent {
        source: None,
        target: on_tile,
        amount: Milli::from_int(1),
        damage_type: Some(fire_type),
        is_attack: true,
        ignores_cover: true,
    });
    app.update();

    // 油污被清除。
    assert!(app.world().get_entity(surface).is_err(), "油污应被清除");
    // 半径 1 内的两个单位都吃爆发伤害（走 Effect::Damage）。
    let effects = drain::<Effect>(&mut app);
    let hit: Vec<Entity> = effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Damage(damage) => Some(damage.target),
            _ => None,
        })
        .collect();
    assert!(hit.contains(&on_tile), "命中格单位应吃爆发伤害：{hit:?}");
    assert!(hit.contains(&adjacent), "半径内相邻单位也应吃爆发：{hit:?}");
}

#[test]
fn fire_spreads_to_flammable_surfaces() {
    use content_data::loaders::surface_loader::SurfaceSpread;

    let mut app = app();
    let (fire, oil) = {
        let mut assets = app.world_mut().resource_mut::<Assets<SurfaceAsset>>();
        let fire = assets.add(SurfaceAsset {
            id: "fire".into(),
            name: "火焰地表".into(),
            color: "#e06020".into(),
            element: "fire".into(),
            duration: 5.0,
            reactions: Vec::new(),
            hazard: None,
            flammable: false,
            spread: Some(SurfaceSpread {
                interval: 1.0,
                radius: 1,
            }),
        });
        let oil = assets.add(SurfaceAsset {
            id: "oil".into(),
            name: "油污".into(),
            color: "#3a2f22".into(),
            element: "oil".into(),
            duration: 12.0,
            reactions: Vec::new(),
            hazard: None,
            flammable: true,
            spread: None,
        });
        (fire, oil)
    };
    // 火焰在 (0,0)，油污在相邻 (1,0)、以及远处 (5,5)。
    let source = app
        .world_mut()
        .spawn((
            Surface {
                asset: fire.clone(),
                pos: TilePos::new(0, 0),
            },
            SurfaceSpreadTimer { remaining: 1.0 },
        ))
        .id();
    let near = app
        .world_mut()
        .spawn(Surface {
            asset: oil.clone(),
            pos: TilePos::new(1, 0),
        })
        .id();
    let far = app
        .world_mut()
        .spawn(Surface {
            asset: oil,
            pos: TilePos::new(5, 5),
        })
        .id();
    app.add_systems(Update, surface_spread_system);

    // 推进 1.1s → 一次蔓延判定：相邻油污被点燃成火，远处不受影响。
    app.world_mut()
        .resource_mut::<Time<Fixed>>()
        .advance_by(core::time::Duration::from_secs_f32(1.1));
    app.update();

    assert!(
        app.world().get_entity(near).is_err(),
        "相邻油污应被点燃（旧实体消失）"
    );
    assert!(app.world().get_entity(far).is_ok(), "远处油污不应被点燃");
    let fires: Vec<TilePos> = {
        let mut query = app.world_mut().query::<&Surface>();
        query
            .iter(app.world())
            .filter(|surface| surface.asset == fire)
            .map(|surface| surface.pos)
            .collect()
    };
    assert!(
        fires.iter().any(|pos| *pos == TilePos::new(1, 0)),
        "相邻格应变成火焰：{fires:?}"
    );
    // 蔓延源自身仍在。
    assert!(app.world().get_entity(source).is_ok(), "蔓延源应保留");
}
