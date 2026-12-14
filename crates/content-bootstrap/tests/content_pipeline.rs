//! 配置化内容层端到端集成测试：**真实 `data/**` 文件** 走完整的 AssetServer + loader + BSN 场景。
//!
//! 覆盖：
//! - `data/**` 下全部数据文件由各自 loader 加载（含跨领域依赖解析）；
//! - 天赋/效果/伤害类型/AI/装备/配方/工作台的字段与交叉引用；
//! - NPC 场景配置 → `ScenePatch` → `ScenePatchInstance` → 实体组件；
//! - 体素资产 → `VoxelWorld`。
//!
//! 不硬编码文件清单：从 `data/` 目录扫描（同时验证"文件名 = id"约定）。

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy::app::TaskPoolPlugin;
use bevy::asset::{AssetId, AssetPlugin, AssetServer, Assets, Handle};
use bevy::prelude::*;
use bevy::scene::{ScenePatch, ScenePatchInstance, ScenePlugin};
use combat_rules::attributes::{Accuracy, Armor, Evasion, Level};
use combat_rules::combat::lethal_save::LethalSave;
use combat_rules::combat::talent_instance::{TalentList, TalentLoadout, TalentSource};
use combat_rules::components::{
    AiBrain, CombatStats, Facing, Faction, Loadout, Penetrations, Resistances,
};
use combat_rules::skill::trigger::{TriggerAction, TriggerEvent, Triggers};
use combat_rules::vitals::Health;
use content_asset::{
    ai_path, damage_path, effect_path, object_path, recipe_path, scenario_path, talent_path,
    variant_path, voxel_path, workbench_path,
};
use content_bootstrap::ContentPlugin;
use content_data::loaders::ai_loader::AiProfileAsset;
use content_data::loaders::damage_loader::DamageTypeAsset;
use content_data::loaders::effect_loader::{EffectAsset, EffectTick};
use content_data::loaders::object_loader::{ObjectAsset, ObjectKind};
use content_data::loaders::scenario_loader::ScenarioAsset;
use content_data::loaders::variant_loader::VariantAsset;
use crafting::loader::{RecipeAsset, WorkbenchAsset};
use recompute::Final;
use resource::{Current, Max};
use spatial::TilePos;
use talent::{
    ExecutionNode, TalentApplies, TalentDamage, TalentExecution, TalentId, TalentKind,
    TalentKindComp, TalentLevelsComp, TalentReact, TalentVariants,
};
use value::Milli;
use voxel::loader::{VoxelAsset, VoxelLoader, VoxelMaterialClass};
use voxel::query::VoxelWorld;
use voxel::systems::VoxelSource;

// ---------------------------------------------------------------------------
// 测试基础设施
// ---------------------------------------------------------------------------

fn final_int<T: Component>(world: &World, entity: Entity) -> i32 {
    world
        .get::<Final<T>>(entity)
        .expect("Final<派生值>")
        .value()
        .to_int()
}

fn repo_data_dir() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .to_string_lossy()
        .into_owned()
}

fn data_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
}

/// 扫描目录里 `{id}{suffix}` 文件，返回 id 列表（排序保证确定性）。
fn ids_in(dir: &str, suffix: &str) -> Vec<String> {
    let path = data_root().join(dir);
    let mut ids: Vec<String> = std::fs::read_dir(&path)
        .unwrap_or_else(|error| panic!("读目录 {} 失败：{error}", path.display()))
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.strip_suffix(suffix).map(str::to_string)
        })
        .collect();
    ids.sort();
    assert!(!ids.is_empty(), "{} 下没有 *{suffix} 文件", path.display());
    ids
}

fn build_app() -> App {
    let mut app = App::new();
    // `TimePlugin` 提供 `Time<Virtual>/Time<Fixed>`：属性派生链跑在 FixedUpdate，
    // 没有它 `app.update()` 不会推进固定步长。
    app.add_plugins((
        TaskPoolPlugin::default(),
        bevy::time::TimePlugin,
        AssetPlugin {
            file_path: repo_data_dir(),
            ..default()
        },
        ScenePlugin,
    ));
    app.add_plugins(ContentPlugin);
    app.finish();
    app.cleanup();
    app
}

/// 限时 `app.update()` 循环（资产加载是异步的）。
fn drive(app: &mut App, what: &str, mut done: impl FnMut(&App) -> bool) {
    const TIMEOUT: Duration = Duration::from_secs(15);
    let start = Instant::now();
    loop {
        app.update();
        if done(app) {
            return;
        }
        assert!(start.elapsed() < TIMEOUT, "等待超时：{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn loaded<T: Asset>(app: &App, handles: &[Handle<T>]) -> bool {
    let server = app.world().resource::<AssetServer>();
    handles
        .iter()
        .all(|handle| server.is_loaded_with_dependencies(handle))
}

/// 已 apply 完组件（带 `TalentId`）的天赋实例实体。
fn talent_entity(app: &mut App, id: &str) -> Entity {
    let world = app.world_mut();
    let mut query = world.query::<(Entity, &TalentId)>();
    query
        .iter(world)
        .find(|(_, talent_id)| talent_id.0 == id)
        .map(|(entity, _)| entity)
        .unwrap_or_else(|| panic!("找不到天赋实例 {id}"))
}

/// 找出 `TalentSource` 句柄与给定句柄一致的天赋实例。
fn instance_with_source(app: &mut App, handle: &Handle<ScenePatch>) -> Option<Entity> {
    let world = app.world_mut();
    let mut query = world.query::<(Entity, &TalentSource)>();
    query
        .iter(world)
        .find(|(_, source)| source.0.id() == handle.id())
        .map(|(entity, _)| entity)
}

/// 角色的天赋实例都已 spawn 且参数组件已 apply。
fn instances_ready(app: &App, actor: Entity) -> bool {
    app.world().get::<TalentList>(actor).is_some_and(|list| {
        !list.is_empty()
            && list
                .collection()
                .iter()
                .all(|&instance| app.world().get::<TalentId>(instance).is_some())
    })
}

// ---------------------------------------------------------------------------
// 1. 数据资产全量加载 + 交叉引用
// ---------------------------------------------------------------------------

#[test]
fn loads_all_real_data_assets_and_resolves_cross_references() {
    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();

    let talent_ids = ids_in("talents", ".talent.scn.json");
    let effect_ids = ids_in("effects", ".effect.scn.json");
    let damage_ids = ids_in("damage_types", ".damage.scn.json");
    let ai_ids = ids_in("ai", ".ai.scn.json");
    let object_ids = ids_in("objects", ".object.scn.json");
    let recipe_ids = ids_in("crafting/recipes", ".recipe.scn.json");
    let workbench_ids = ids_in("crafting/workbenches", ".workbench.scn.json");

    assert_eq!(
        talent_ids.len(),
        80,
        "talents 数量（玩家技能 + 7 职业 × 3 分支 + 油瓶 + 萨满 2 个 + 4 个 Boss 阶段技 + 5 个敌人变体）"
    );
    assert_eq!(effect_ids.len(), 16, "effects 数量");
    assert_eq!(damage_ids.len(), 8, "damage_types 数量");
    assert_eq!(
        ai_ids.len(),
        24,
        "ai 数量（基础 7 + 6 个 Boss 专属 + 7 个敌人变体 + 4 个深层变体）"
    );
    assert!(object_ids.len() >= 18, "objects 数量");

    let talents: Vec<Handle<ScenePatch>> = talent_ids
        .iter()
        .map(|id| server.load(talent_path(id)))
        .collect();
    let effects: Vec<Handle<EffectAsset>> = effect_ids
        .iter()
        .map(|id| server.load(effect_path(id)))
        .collect();
    let damages: Vec<Handle<DamageTypeAsset>> = damage_ids
        .iter()
        .map(|id| server.load(damage_path(id)))
        .collect();
    let ais: Vec<Handle<AiProfileAsset>> =
        ai_ids.iter().map(|id| server.load(ai_path(id))).collect();
    let objects: Vec<Handle<ObjectAsset>> = object_ids
        .iter()
        .map(|id| server.load(object_path(id)))
        .collect();
    let recipes: Vec<Handle<RecipeAsset>> = recipe_ids
        .iter()
        .map(|id| server.load(recipe_path(id)))
        .collect();
    let workbenches: Vec<Handle<WorkbenchAsset>> = workbench_ids
        .iter()
        .map(|id| server.load(workbench_path(id)))
        .collect();
    let variant_ids = ids_in("variants", ".variant.scn.json");
    assert_eq!(variant_ids.len(), 5, "variants 数量");
    let variants: Vec<Handle<VariantAsset>> = variant_ids
        .iter()
        .map(|id| server.load(variant_path(id)))
        .collect();

    drive(&mut app, "全部数据资产加载", |app| {
        loaded(app, &talents)
            && loaded(app, &effects)
            && loaded(app, &damages)
            && loaded(app, &ais)
            && loaded(app, &objects)
            && loaded(app, &recipes)
            && loaded(app, &workbenches)
            && loaded(app, &variants)
    });

    // --- 天赋实例：每角色一份；这里临时给一个 inspector 角色学会全部 20 条。
    // `sync_talents` 在固定步长里按 `TalentLoadout` 增量 spawn 实例，
    // 再由 ScenePlugin 异步 apply 参数组件；20 个实例都带 `TalentId` 才算就绪。
    let inspector = app
        .world_mut()
        .spawn(TalentLoadout::new(talents.clone()))
        .id();
    drive(&mut app, "天赋实例组件应用", |app| {
        instances_ready(app, inspector)
    });
    let talent_id_count = {
        let world = app.world_mut();
        let mut query = world.query::<&TalentId>();
        query.iter(world).count()
    };
    assert_eq!(talent_id_count, 80, "80 条天赋应各生成一个实例");

    let execution = talent_entity(&mut app, "execution_ember");
    let fireball = talent_entity(&mut app, "fireball");
    let spark = talent_entity(&mut app, "spark");
    let charge = talent_entity(&mut app, "charge");
    let trample = talent_entity(&mut app, "trample");
    let block = talent_entity(&mut app, "block");

    let world = app.world();
    let effect_assets = world.resource::<Assets<EffectAsset>>();
    let damage_assets = world.resource::<Assets<DamageTypeAsset>>();
    let ai_assets = world.resource::<Assets<AiProfileAsset>>();
    let object_assets = world.resource::<Assets<ObjectAsset>>();
    let variant_assets = world.resource::<Assets<VariantAsset>>();

    // 变体：字段与额外效果的句柄解析。
    assert_eq!(variant_assets.len(), 5, "变体资产应全部加载");
    let decapitation = variant_assets
        .iter()
        .find(|(_, variant)| variant.id == "decapitation")
        .map(|(_, variant)| variant)
        .expect("decapitation");
    assert!(decapitation.consume, "斩首要消耗层数");
    assert!((decapitation.damage_mult - 2.0).abs() < f32::EPSILON);
    assert_eq!(decapitation.applies.len(), 1, "额外上流血");
    assert!(
        effect_assets.get(&decapitation.applies[0].effect).is_some(),
        "变体的 applies 应解析到 EffectAsset"
    );
    // 变体条件引用效果资产。
    assert!(decapitation.requires.is_some(), "斩首需要目标身上的状态");

    // 天赋引用的变体应解析成句柄。
    let variants = world
        .get::<TalentVariants>(execution)
        .expect("execution_ember 的变体组件");
    assert_eq!(variants.0.len(), 1, "处决·烬带一个变体");
    assert!(
        variant_assets.get(&variants.0[0]).is_some(),
        "变体句柄应指向已加载的 VariantAsset"
    );

    let fireball_kind = world
        .get::<TalentKindComp>(fireball)
        .expect("fireball 的 kind");
    assert_eq!(fireball_kind.0, TalentKind::Channel);
    let fireball_damage = world
        .get::<TalentDamage>(fireball)
        .expect("fireball 的 damage");
    assert_eq!(fireball_damage.base, 13);
    assert_eq!(
        world
            .get::<TalentLevelsComp>(fireball)
            .expect("fireball 的 levels")
            .0
            .max_level,
        5
    );
    assert!(fireball_damage.damage_type.is_some());
    let applies = world
        .get::<TalentApplies>(fireball)
        .expect("fireball 的 applies");
    assert_eq!(applies.0.len(), 1);
    assert!(
        effect_assets.get(&applies.0[0].effect).is_some(),
        "火球的 applied effect 应解析到 EffectAsset"
    );
    // S4：执行树（火球 = damage + apply burning 2，与旧字段等价但由树解释）。
    let fireball_execution = world
        .get::<TalentExecution>(fireball)
        .expect("fireball 执行树");
    match &fireball_execution.0 {
        ExecutionNode::Sequence(nodes) => {
            assert_eq!(nodes.len(), 2);
            assert!(matches!(nodes[0], ExecutionNode::Damage));
            assert!(
                matches!(nodes[1], ExecutionNode::ApplyStatus { stacks: 2, .. }),
                "火球执行树应施加 2 层燃烧"
            );
            if let ExecutionNode::ApplyStatus { effect, .. } = &nodes[1] {
                assert!(effect_assets.get(effect).is_some());
            }
        }
        other => panic!("火球执行树应为 Sequence，实际 {other:?}"),
    }
    let fire = damage_assets
        .get(fireball_damage.damage_type.as_ref().unwrap())
        .expect("fire damage type");
    assert_eq!(fire.id, "fire");

    // S4：条件执行树（火花：目标低血时燃烧层数 2，否则 1）。
    let spark_execution = world.get::<TalentExecution>(spark).expect("spark 执行树");
    assert!(
        matches!(&spark_execution.0, ExecutionNode::Sequence(nodes) if nodes.iter().any(|node| matches!(node, ExecutionNode::Conditional { .. }))),
        "火花执行树应包含条件分支"
    );

    // S5：冲锋/猛踹执行树（位移 + 撞墙参数解析）。
    let charge_execution = world.get::<TalentExecution>(charge).expect("charge 执行树");
    assert!(
        matches!(&charge_execution.0, ExecutionNode::Sequence(nodes) if nodes.iter().any(|node| matches!(node, ExecutionNode::Charge { max_tiles: 4 }))),
        "冲锋执行树应包含 Charge(max_tiles=4)"
    );
    let trample_execution = world
        .get::<TalentExecution>(trample)
        .expect("trample 执行树");
    let knockback = match &trample_execution.0 {
        ExecutionNode::Sequence(nodes) => nodes.iter().find_map(|node| match node {
            ExecutionNode::Knockback {
                tiles,
                collision_damage,
                ..
            } => Some((*tiles, *collision_damage)),
            _ => None,
        }),
        _ => None,
    };
    assert_eq!(
        knockback,
        Some((2, Some(8))),
        "猛踹应带 Knockback(2 格, 撞墙 8 伤害)"
    );

    let block_kind = world.get::<TalentKindComp>(block).expect("block 的 kind");
    assert_eq!(block_kind.0, TalentKind::Reaction);
    let react = world.get::<TalentReact>(block).expect("block 应有 react");
    assert!(react.0.unlock_level >= 1);

    // --- 效果 tick 解释
    let burning = effect_assets
        .iter()
        .find(|(_, effect)| effect.id == "burning")
        .map(|(_, effect)| effect)
        .expect("burning");
    assert!(matches!(
        burning.tick,
        EffectTick::DamageOverTime {
            interval,
            amount: 3,
            ..
        } if (interval - 1.0).abs() < 1e-6
    ));

    // --- AI：技能句柄（延后到资产借用释放后再查实例）
    let melee_skill = ai_assets
        .iter()
        .find(|(_, ai)| ai.id == "melee")
        .map(|(_, ai)| {
            assert!(!ai.skills.is_empty());
            ai.skills[0].talent.clone()
        })
        .expect("melee ai");

    // --- 装备：材料/武器字段
    let iron_sword = object_assets
        .iter()
        .find(|(_, object)| object.id == "iron_sword")
        .map(|(_, object)| object)
        .expect("iron_sword");
    assert_eq!(iron_sword.kind, ObjectKind::Weapon);
    assert_eq!(iron_sword.damage, 11);
    let iron_ore = object_assets
        .iter()
        .find(|(_, object)| object.id == "iron_ore")
        .map(|(_, object)| object)
        .expect("iron_ore");
    assert_eq!(iron_ore.kind, ObjectKind::Material);

    let recipe_assets = app.world().resource::<Assets<RecipeAsset>>();
    assert_eq!(recipe_assets.len(), recipe_ids.len());
    assert_eq!(
        app.world().resource::<Assets<WorkbenchAsset>>().len(),
        workbench_ids.len()
    );

    assert!(
        instance_with_source(&mut app, &melee_skill).is_some(),
        "AI 技能句柄应解析到某个天赋实例的 TalentSource"
    );
}

// ---------------------------------------------------------------------------
// 2. NPC 场景配置 → 实体
// ---------------------------------------------------------------------------

#[test]
fn spawns_npcs_from_real_scene_configs() {
    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();

    let wolf_handle: Handle<ScenePatch> = server.load(content_asset::npc_path("wolf"));
    let archer_handle: Handle<ScenePatch> = server.load(content_asset::npc_path("goblin_archer"));
    let player_handle: Handle<ScenePatch> =
        server.load(content_asset::npc_path("player_pyromancer"));

    drive(&mut app, "NPC ScenePatch 解析", |app| {
        let server = app.world().resource::<AssetServer>();
        let patches = app.world().resource::<Assets<ScenePatch>>();
        let ready = |handle: &Handle<ScenePatch>| {
            server.is_loaded_with_dependencies(handle)
                && patches
                    .get(handle)
                    .is_some_and(|patch| patch.resolved.is_some())
        };
        ready(&wolf_handle) && ready(&archer_handle) && ready(&player_handle)
    });

    let wolf = app.world_mut().spawn(ScenePatchInstance(wolf_handle)).id();
    let archer = app
        .world_mut()
        .spawn(ScenePatchInstance(archer_handle))
        .id();
    let player = app
        .world_mut()
        .spawn(ScenePatchInstance(player_handle))
        .id();

    // ScenePlugin 在 SpawnScene 调度里把 patch 应用到根实体；随后固定步长的
    // `ContentSet::Recompute`/`Vitals` 才会把属性与生命上限派生出来，
    // `sync_talents` 也会把 `TalentLoadout` 增量对账成实例。
    drive(&mut app, "NPC 实体组件应用 + 派生链", |app| {
        [wolf, archer, player].into_iter().all(|entity| {
            app.world().get::<Current<Health>>(entity).is_some()
                && app
                    .world()
                    .get::<Final<Max<Health>>>(entity)
                    .is_some_and(|max| max.value() > Milli::ZERO)
                && instances_ready(app, entity)
        })
    });

    let health_max = app
        .world()
        .get::<Final<Max<Health>>>(wolf)
        .expect("wolf 生命上限");
    assert_eq!(health_max.value().to_int(), 46, "25 + 3.5×6");
    let health = app
        .world()
        .get::<Current<Health>>(wolf)
        .expect("wolf Health");
    assert_eq!(health.current().to_int(), 46, "生成时池是满的");
    let level = app.world().get::<Level>(wolf).expect("wolf Level");
    assert_eq!(level.0, 1);
    assert_eq!(app.world().get::<Faction>(wolf), Some(&Faction::Hostile));
    let talents = app
        .world()
        .get::<TalentList>(wolf)
        .expect("wolf TalentList");
    assert_eq!(talents.len(), 2, "狼：撕咬 + 闪避（反应技）");
    let ai = app.world().get::<AiBrain>(wolf).expect("wolf AiBrain");
    assert!(
        app.world()
            .resource::<Assets<AiProfileAsset>>()
            .get(&ai.profile)
            .is_some(),
        "AiBrain 应指向已加载的 AI 资产"
    );
    assert!(app.world().get::<Loadout>(wolf).is_some());
    assert!(
        app.world()
            .get::<combat_rules::effects::Effects>(wolf)
            .is_some()
    );
    // 走 `SceneComponent::scene` 的配置指令：派生值在 `Final<...>`，按 key 的条目表在组件。
    assert_eq!(
        final_int::<Accuracy>(app.world(), wolf),
        22,
        "15 + 0.6×12 = 22.2 → 22"
    );
    assert_eq!(final_int::<Armor>(app.world(), wolf), 4, "0.3×14 = 4.2 → 4");
    let penetrations = app
        .world()
        .get::<Penetrations>(wolf)
        .expect("wolf Penetrations");
    assert_eq!(penetrations.get("physical"), 0.05);
    assert_eq!(
        app.world().get::<Name>(wolf).map(|name| name.as_str()),
        Some("狼")
    );

    // 哥布林弓手：装备槽引用 hunter_bow。
    let loadout = app.world().get::<Loadout>(archer).expect("archer Loadout");
    let weapon = loadout.weapon.as_ref().expect("archer 应有武器");
    let weapon_asset = app
        .world()
        .resource::<Assets<ObjectAsset>>()
        .get(weapon)
        .expect("武器资产应已加载");
    assert_eq!(weapon_asset.id, "hunter_bow");

    // 狼：派生战斗数值 + 穿透。数值全部由主属性算出（`attributes` 模块），
    // 数据里只写了 STR14/DEX12/CON10/MAG10/WIL6/CUN10。
    assert_eq!(
        final_int::<Accuracy>(app.world(), wolf),
        22,
        "15 + 0.6×12 = 22.2 → 22"
    );
    assert_eq!(
        final_int::<Evasion>(app.world(), wolf),
        14,
        "8 + 0.5×12 = 14"
    );
    assert_eq!(final_int::<Armor>(app.world(), wolf), 4, "0.3×14 = 4.2 → 4");
    let wolf_pen = app
        .world()
        .get::<Penetrations>(wolf)
        .expect("wolf Penetrations");
    assert!((wolf_pen.get("physical") - 0.05).abs() < 1e-6);

    // 牌手：faction/资源/技能书/火抗/战斗数值/朝向（NPC loader 自动补 Facing）。
    assert_eq!(app.world().get::<Faction>(player), Some(&Faction::Player));
    // S6a：玩家配了九命（致命伤害拦截一次）。
    assert!(
        app.world().get::<LethalSave>(player).is_some(),
        "玩家 NPC 应带九命配置"
    );
    // 被动触发（S3）：玩家 NPC 配置了"未命中 → 专注 / 命中 → 移除专注"。
    let triggers = app
        .world()
        .get::<Triggers>(player)
        .expect("player Triggers（被动触发配置）");
    assert_eq!(triggers.0.len(), 2, "玩家应有两条被动触发");
    assert!(triggers.0.iter().any(|spec| {
        spec.event == TriggerEvent::Miss
            && matches!(&spec.action, TriggerAction::Apply(handle) if handle.id() != AssetId::default())
    }));
    assert!(triggers.0.iter().any(|spec| {
        spec.event == TriggerEvent::Hit && matches!(spec.action, TriggerAction::Remove(_))
    }));
    let focus = triggers
        .0
        .iter()
        .find_map(|spec| match &spec.action {
            TriggerAction::Apply(handle) => Some(handle.clone()),
            TriggerAction::Remove(_) => None,
        })
        .expect("未命中触发应指向 focus 效果");
    assert!(
        app.world()
            .resource::<Assets<EffectAsset>>()
            .get(&focus)
            .is_some_and(|asset| asset.id == "focus"),
        "focus 效果资产应已加载"
    );
    // 法力上限由 MAG/WIL 派生：`50 + 3×MAG + 2×WIL`，玩家 MAG 10 / WIL 12 → 104。
    let mana_max = app
        .world()
        .get::<Final<Max<combat_rules::vitals::Mana>>>(player)
        .expect("player 法力上限");
    assert_eq!(mana_max.value().to_int(), 104, "50 + 3×10 + 2×12");
    assert_eq!(
        app.world()
            .get::<TalentList>(player)
            .expect("player TalentList")
            .len(),
        18,
        "玩家技能书：…/fire_wall/meteor/execution_ember/magma_step/summon_familiar"
    );
    assert_eq!(
        final_int::<Accuracy>(app.world(), player),
        22,
        "15 + 0.6×12 = 22.2 → 22"
    );
    let player_knobs = app
        .world()
        .get::<CombatStats>(player)
        .expect("player CombatStats（旋钮）");
    assert!((player_knobs.crit_chance - 0.10).abs() < 1e-6);
    let player_res = app
        .world()
        .get::<Resistances>(player)
        .expect("player Resistances");
    assert!((player_res.get("fire") - 0.20).abs() < 1e-6);
    assert!(app.world().get::<Facing>(player).is_some());

    // 把枪口抬高一寸：确认队友/数据作者写的场景配置能被消费。
    let _ = TilePos::new(0, 0);
}

// ---------------------------------------------------------------------------
// 3. 体素资产 → VoxelWorld
// ---------------------------------------------------------------------------

#[test]
fn installs_voxel_world_from_real_assets() {
    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();

    let voxel_ids = ids_in("voxel", ".voxel.scn.json");
    let handles: Vec<Handle<VoxelAsset>> = voxel_ids
        .iter()
        .map(|id| server.load(voxel_path(id)))
        .collect();
    app.world_mut()
        .resource_mut::<VoxelSource>()
        .handles
        .extend(handles.iter().cloned());

    drive(&mut app, "体素资产装载", |app| {
        !app.world().resource::<VoxelWorld>().is_empty()
    });

    let world = app.world().resource::<VoxelWorld>();
    assert!(world.len() >= 64, "forest_floor 8×8 至少 64 格");
    // 任意取一格有掩体的位置：数据里 wood_wall cover=0.5。
    assert!(
        world.cells().any(|(_, cell)| cell.cover > 0.0),
        "体素世界应包含有掩体的格子"
    );
    // 查询 API 可用（不 panic）。
    let _ = world.line_of_sight(TilePos::new(0, 0), TilePos::new(7, 0));
    let _ = world.voxel_at(TilePos::new(0, 0));
    let _ = world.cover_at(TilePos::new(0, 0));

    // 走位查询：液体（水）与 solid（树/岩石）都挡移动，草地可走。
    let liquid = world
        .cells()
        .find(|(_, cell)| cell.material_class == VoxelMaterialClass::Liquid)
        .map(|(pos, _)| *pos)
        .expect("forest_clearing 应有水格");
    assert!(!world.is_walkable(liquid), "水在 M1 不可走");
    let solid = world
        .cells()
        .find(|(_, cell)| cell.solid)
        .map(|(pos, _)| *pos)
        .expect("forest_clearing 应有树/岩石");
    assert!(!world.is_walkable(solid), "solid 不可走");
    let grass = world
        .cells()
        .find(|(_, cell)| !cell.solid && cell.material_class == VoxelMaterialClass::Passable)
        .map(|(pos, _)| *pos)
        .expect("forest_clearing 应有草地");
    assert!(world.is_walkable(grass), "草地可走");
}

// ---------------------------------------------------------------------------
// 4. 场景配置（地图 + 出生点 + 波次）
// ---------------------------------------------------------------------------

#[test]
fn scenarios_reference_walkable_spawn_tiles() {
    let scenario_ids = ids_in("scenes", ".scene.scn.json");
    assert!(
        scenario_ids.len() >= 2,
        "至少应有森林空地 + 岛图两个场景（得到 {scenario_ids:?}）"
    );

    for id in scenario_ids {
        let mut app = build_app();
        let server = app.world().resource::<AssetServer>().clone();
        let handle: Handle<ScenarioAsset> = server.load(scenario_path(&id));
        drive(&mut app, &format!("场景 {id} 装载"), |app| {
            app.world()
                .resource::<Assets<ScenarioAsset>>()
                .get(&handle)
                .is_some()
        });
        let scenario = app
            .world()
            .resource::<Assets<ScenarioAsset>>()
            .get(&handle)
            .expect("场景资产应已加载")
            .clone();
        assert_eq!(scenario.id, id, "场景 id 必须等于文件名");
        assert!(!scenario.voxel.is_empty());

        // 加载该场景指定的体素地图。
        let voxel_handle: Handle<VoxelAsset> = server.load(voxel_path(&scenario.voxel));
        app.world_mut()
            .resource_mut::<VoxelSource>()
            .handles
            .push(voxel_handle);
        drive(&mut app, &format!("场景 {id} 的体素装载"), |app| {
            !app.world().resource::<VoxelWorld>().is_empty()
        });
        let world = app.world().resource::<VoxelWorld>();

        let mut spawns = vec![scenario.player.clone()];
        for wave in &scenario.waves {
            spawns.extend(wave.enemies.iter().cloned());
        }
        for spawn in spawns {
            let pos = TilePos::new(spawn.at[0], spawn.at[1]);
            assert!(
                world.voxel_at(pos).is_some(),
                "{id}: {} 出生格 {pos:?} 没有体素",
                spawn.npc
            );
            assert!(
                world.is_walkable(pos),
                "{id}: {} 的出生格 {pos:?} 不可走",
                spawn.npc
            );
        }
    }
}
/// 手写两张大地图（YT-36）的结构约束：≥90×51、可走格全连通、2 格高岩石 + 液体夹具、
/// Boss 区开阔，且场景里所有出生/波次坐标都落在连通区内。
#[test]
fn handwritten_large_maps_keep_fixtures_and_connectivity() {
    for id in ["forest_clearing", "island_shallow"] {
        let mut app = build_app();
        let server = app.world().resource::<AssetServer>().clone();
        let scenario_handle: Handle<ScenarioAsset> = server.load(scenario_path(id));
        drive(&mut app, &format!("场景 {id} 装载"), |app| {
            app.world()
                .resource::<Assets<ScenarioAsset>>()
                .get(&scenario_handle)
                .is_some()
        });
        let scenario = app
            .world()
            .resource::<Assets<ScenarioAsset>>()
            .get(&scenario_handle)
            .expect("场景资产应已加载")
            .clone();

        let voxel_handle: Handle<VoxelAsset> = server.load(voxel_path(&scenario.voxel));
        app.world_mut()
            .resource_mut::<VoxelSource>()
            .handles
            .push(voxel_handle.clone());
        drive(&mut app, &format!("{id} 的体素装载"), |app| {
            app.world()
                .resource::<Assets<VoxelAsset>>()
                .get(&voxel_handle)
                .is_some()
                && !app.world().resource::<VoxelWorld>().is_empty()
        });

        let asset = app
            .world()
            .resource::<Assets<VoxelAsset>>()
            .get(&voxel_handle)
            .expect("体素资产应已加载")
            .clone();
        let (width, height) = (asset.size[0] as i32, asset.size[1] as i32);
        assert!(
            width >= 90 && height >= 51,
            "{id}: 手写地图应扩到 ≥90×51（得到 {width}×{height}）"
        );

        let world = app.world().resource::<VoxelWorld>();
        let index = |x: i32, y: i32| (y * width + x) as usize;

        // 至少一处液体（aim_invalid 的不可达目标）。
        assert!(
            world
                .cells()
                .any(|(_, cell)| cell.material_class == VoxelMaterialClass::Liquid),
            "{id}: 至少要有一处液体格"
        );
        // 至少一种 2 格高的岩石墙材质（occlusion 的整墙淡出）。
        let rock_height = asset
            .materials
            .get("rock")
            .and_then(|material| material.height)
            .unwrap_or(0.0);
        assert!(
            rock_height >= 2.0,
            "{id}: rock 材质应为 2 格高（得到 {rock_height}）"
        );
        assert!(
            world
                .cells()
                .any(|(_, cell)| cell.solid && cell.occluder && cell.cover >= 0.6),
            "{id}: 至少应有一格 2 格高岩石墙"
        );

        // 可走格连通：从玩家出生格 BFS，地图内所有可走格都必须可达。
        let start = TilePos::new(scenario.player.at[0], scenario.player.at[1]);
        assert!(
            world.voxel_at(start).is_some() && world.is_walkable(start),
            "{id}: 玩家出生格 {start:?} 不可走"
        );
        let mut seen = vec![false; (width * height) as usize];
        seen[index(start.x, start.y)] = true;
        let mut queue = VecDeque::from([start]);
        while let Some(pos) = queue.pop_front() {
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let next = TilePos::new(pos.x + dx, pos.y + dy);
                if next.x < 0 || next.y < 0 || next.x >= width || next.y >= height {
                    continue;
                }
                let next_index = index(next.x, next.y);
                if seen[next_index] || !world.is_walkable(next) {
                    continue;
                }
                seen[next_index] = true;
                queue.push_back(next);
            }
        }
        for y in 0..height {
            for x in 0..width {
                let pos = TilePos::new(x, y);
                if world.is_walkable(pos) {
                    assert!(seen[index(x, y)], "{id}: 可走格 {pos:?} 与玩家出生点不连通");
                }
            }
        }

        // 场景里的每个出生/波次坐标都要在界内并与玩家连通。
        let mut spawns = vec![scenario.player.clone()];
        for wave in &scenario.waves {
            spawns.extend(wave.enemies.iter().cloned());
        }
        for spawn in spawns {
            let pos = TilePos::new(spawn.at[0], spawn.at[1]);
            assert!(
                pos.x >= 0 && pos.y >= 0 && pos.x < width && pos.y < height,
                "{id}: {} 出生格 {pos:?} 越界（地图 {width}×{height}）",
                spawn.npc
            );
            assert!(
                seen[index(pos.x, pos.y)],
                "{id}: {} 出生格 {pos:?} 不可达",
                spawn.npc
            );
        }

        // Boss 区开阔：Boss 出生点 5×5 全部可走，玩家有绕后空间。
        let boss_spawn = scenario
            .waves
            .last()
            .and_then(|wave| wave.enemies.iter().find(|enemy| enemy.boss))
            .expect("末波应有 Boss");
        for dy in -2..=2 {
            for dx in -2..=2 {
                let pos = TilePos::new(boss_spawn.at[0] + dx, boss_spawn.at[1] + dy);
                assert!(
                    world.is_walkable(pos),
                    "{id}: Boss 区不够开阔，{pos:?} 不可走"
                );
            }
        }

        // 森林空地的截图夹具：occlusion 墙 `(14,6)` + 站位 `(14,5)`，aim_invalid 水面 `(15,9)`。
        if id == "forest_clearing" {
            let wall = TilePos::new(14, 6);
            assert!(
                world
                    .voxel_at(wall)
                    .is_some_and(|voxel| voxel.solid && voxel.occluder),
                "occlusion 夹具：{wall:?} 应是实体遮挡墙"
            );
            assert!(
                world.is_walkable(TilePos::new(14, 5)),
                "occlusion 夹具：(14,5) 应是墙正北的可走格"
            );
            let water = TilePos::new(15, 9);
            assert_eq!(
                world.cell(water).map(|cell| cell.material_class),
                Some(VoxelMaterialClass::Liquid),
                "aim_invalid 夹具：{water:?} 应是液体"
            );
        }
    }
}

// 未使用 import 的统一占位（编译期保留类型检查）。
#[expect(
    dead_code,
    reason = "保留类型检查占位；删掉会丢掉 VoxelLoader 的编译期检查"
)]
fn typecheck(_: &VoxelLoader) {}

// ---------------------------------------------------------------------------
// S6b：地表资产（颜色/元素/反应句柄）
// ---------------------------------------------------------------------------

#[test]
fn surfaces_load_with_element_reactions() {
    use content_data::loaders::surface_loader::{SurfaceAsset, surface_path};

    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let water: Handle<SurfaceAsset> = server.load(surface_path("water"));
    let charged: Handle<SurfaceAsset> = server.load(surface_path("charged"));
    let fire: Handle<SurfaceAsset> = server.load(surface_path("fire"));
    drive(&mut app, "地表资产装载", |app| {
        let assets = app.world().resource::<Assets<SurfaceAsset>>();
        assets.get(&water).is_some()
            && assets.get(&charged).is_some()
            && assets.get(&fire).is_some()
    });
    let assets = app.world().resource::<Assets<SurfaceAsset>>();
    let water = assets.get(&water).expect("water");
    let charged = assets.get(&charged).expect("charged");
    assert_eq!(water.element, "water");
    assert!(water.duration > 0.0);
    let reaction = water.reaction_for("shock").expect("水洼应配置电击反应");
    let converted = reaction.convert_to.as_ref().expect("应转化为带电地表");
    assert_eq!(
        assets.get(converted).map(|asset| asset.id.as_str()),
        Some("charged"),
        "转化句柄应指向 charged 地表"
    );
    assert_eq!(charged.element, "charged");
    let wet = reaction.apply_effect.as_ref().expect("应施加濡湿").clone();
    drive(&mut app, "濡湿效果装载", |app| {
        app.world()
            .resource::<Assets<EffectAsset>>()
            .get(&wet)
            .is_some()
    });
    let wet_id = app
        .world()
        .resource::<Assets<EffectAsset>>()
        .get(&wet)
        .map(|effect| effect.id.clone());
    assert_eq!(wet_id.as_deref(), Some("wet"), "濡湿效果应已加载");

    // 危险地表：fire 有周期伤害配置（伤害类型句柄 + 间隔 + 附带燃烧）。
    let (hazard_damage, hazard_interval, hazard_effect) = {
        let fire_asset = app
            .world()
            .resource::<Assets<SurfaceAsset>>()
            .get(&fire)
            .expect("fire 地表");
        let hazard = fire_asset.hazard.as_ref().expect("fire 应配置 hazard");
        (
            hazard.damage,
            hazard.interval,
            hazard.apply_effect.clone().expect("hazard 应附带燃烧效果"),
        )
    };
    assert_eq!(hazard_damage, 4);
    assert!((hazard_interval - 1.0).abs() < 1e-6);
    drive(&mut app, "hazard 附带效果装载", |app| {
        app.world()
            .resource::<Assets<EffectAsset>>()
            .get(&hazard_effect)
            .is_some()
    });
    assert!(
        app.world()
            .resource::<Assets<EffectAsset>>()
            .get(&hazard_effect)
            .is_some_and(|effect| effect.id == "burning"),
        "hazard 应附带燃烧效果"
    );
}

// ---------------------------------------------------------------------------
// 敌人反应：NPC 技能书里带 reaction 天赋（配合 AI profile 的 reaction_talents）
// ---------------------------------------------------------------------------

#[test]
fn themed_enemy_variants_load_with_signature_talents() {
    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let sentinel: Handle<ScenePatch> = server.load(content_asset::npc_path("ruin_sentinel"));
    let herald: Handle<ScenePatch> = server.load(content_asset::npc_path("abyss_herald"));
    let slam: Handle<ScenePatch> = server.load(talent_path("stone_slam"));
    let wave: Handle<ScenePatch> = server.load(talent_path("abyss_wave"));
    drive(&mut app, "主题敌人与天赋加载", |app| {
        let patches = app.world().resource::<Assets<ScenePatch>>();
        [&sentinel, &herald, &slam, &wave]
            .iter()
            .all(|handle| patches.get(*handle).is_some())
    });
    let patches = app.world().resource::<Assets<ScenePatch>>();
    assert!(patches.get(&sentinel).is_some(), "废墟石像场景应加载");
    assert!(patches.get(&herald).is_some(), "深渊使者场景应加载");
    assert!(patches.get(&slam).is_some(), "碎石重砸天赋应加载");
    assert!(patches.get(&wave).is_some(), "深渊波天赋应加载");
}

#[test]
fn enemy_npcs_carry_reaction_talents() {
    use bevy::scene::ScenePatchInstance;
    use combat_rules::combat::talent_instance::TalentOf;
    use talent::TalentId;

    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let wolf: Handle<ScenePatch> = server.load(content_asset::npc_path("wolf"));
    let archer: Handle<ScenePatch> = server.load(content_asset::npc_path("goblin_archer"));
    let guard: Handle<ScenePatch> = server.load(content_asset::npc_path("shield_guard"));
    drive(&mut app, "敌人 NPC ScenePatch 解析", |app| {
        let server = app.world().resource::<AssetServer>();
        let patches = app.world().resource::<Assets<ScenePatch>>();
        [&wolf, &archer, &guard].into_iter().all(|handle| {
            server.is_loaded_with_dependencies(handle)
                && patches
                    .get(handle)
                    .is_some_and(|patch| patch.resolved.is_some())
        })
    });
    let wolf_entity = app.world_mut().spawn(ScenePatchInstance(wolf)).id();
    let archer_entity = app.world_mut().spawn(ScenePatchInstance(archer)).id();
    let guard_entity = app.world_mut().spawn(ScenePatchInstance(guard)).id();
    drive(&mut app, "敌人天赋实例就绪", |app| {
        [wolf_entity, archer_entity, guard_entity]
            .into_iter()
            .all(|entity| instances_ready(app, entity))
    });

    let talent_ids_of = |app: &mut App, owner: Entity| -> Vec<String> {
        let mut query = app.world_mut().query::<(&TalentOf, &TalentId)>();
        query
            .iter(app.world())
            .filter(|(talent_of, _)| talent_of.0 == owner)
            .map(|(_, id)| id.0.clone())
            .collect()
    };
    let wolf_talents = talent_ids_of(&mut app, wolf_entity);
    assert!(
        wolf_talents.iter().any(|id| id == "dodge"),
        "狼应带闪避反应技（实际 {wolf_talents:?}）"
    );
    let archer_talents = talent_ids_of(&mut app, archer_entity);
    assert!(
        archer_talents.iter().any(|id| id == "dodge"),
        "弓手应带闪避（实际 {archer_talents:?}）"
    );
    let guard_talents = talent_ids_of(&mut app, guard_entity);
    assert!(
        guard_talents.iter().any(|id| id == "block")
            && guard_talents.iter().any(|id| id == "reflect"),
        "盾卫应带格挡/反射（实际 {guard_talents:?}）"
    );

    // 数据一致性：AI 档案里登记的反应技必须真的在这只敌人的技能书里，
    // 否则 `ai_react_system` 会静默跳过（回合永远等不到反应）。
    for (entity, talents) in [
        (wolf_entity, &wolf_talents),
        (archer_entity, &archer_talents),
        (guard_entity, &guard_talents),
    ] {
        let brain = app.world().get::<AiBrain>(entity).expect("敌人 AiBrain");
        let profiles = app.world().resource::<Assets<AiProfileAsset>>();
        let profile = profiles.get(&brain.profile).expect("AI 档案");
        let wired = profile.reaction_talents.iter().any(|handle| {
            let Some(path) = handle.path() else {
                return false;
            };
            let path = path.path().to_string_lossy();
            talents
                .iter()
                .any(|id| path.contains(&format!("talents/{id}.")))
        });
        assert!(
            wired,
            "AI 档案 {} 的反应技列表与本实体技能书不匹配（技能书 {talents:?}）",
            profile.id
        );
    }
}

// ---------------------------------------------------------------------------
// Boss 波：场景数据里有 boss 标记 + 按幕不同的 Boss 引用（森林余烬 / 岛图潮汐）
// ---------------------------------------------------------------------------

#[test]
fn boss_wave_is_defined_in_both_scenarios() {
    use content_data::loaders::scenario_loader::{ScenarioAsset, scenario_path};

    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let forest: Handle<ScenarioAsset> = server.load(scenario_path("forest_clearing"));
    let island: Handle<ScenarioAsset> = server.load(scenario_path("island_shallow"));
    drive(&mut app, "Boss 场景加载", |app| {
        let assets = app.world().resource::<Assets<ScenarioAsset>>();
        assets.get(&forest).is_some() && assets.get(&island).is_some()
    });
    let assets = app.world().resource::<Assets<ScenarioAsset>>();
    for (name, handle, expected_boss) in [
        ("forest_clearing", &forest, "ember_warlord"),
        ("island_shallow", &island, "tide_warlord"),
    ] {
        let scenario = assets.get(handle).expect("场景");
        assert_eq!(scenario.wave_count(), 6, "{name} 应扩到 6 波");
        let last = scenario.wave(5).expect("第 6 波");
        let boss = last
            .enemies
            .iter()
            .find(|enemy| enemy.boss)
            .unwrap_or_else(|| panic!("{name} 第 6 波应有 Boss 标记"));
        assert_eq!(boss.npc, expected_boss, "{name} Boss 应是 {expected_boss}");
        assert!(
            last.enemies.iter().filter(|enemy| enemy.boss).count() == 1,
            "{name} 第 6 波应只有一个 Boss"
        );
    }
}

// ---------------------------------------------------------------------------
// 装备物品 helper（武器/护甲/饰品判定）
// ---------------------------------------------------------------------------

#[test]
fn object_equipment_kind_helpers() {
    use content_data::loaders::object_loader::{ObjectAsset, object_path};

    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let sword: Handle<ObjectAsset> = server.load(object_path("iron_sword"));
    let ore: Handle<ObjectAsset> = server.load(object_path("iron_ore"));
    let armor: Handle<ObjectAsset> = server.load(object_path("leather_armor"));
    let ring: Handle<ObjectAsset> = server.load(object_path("ember_ring"));
    drive(&mut app, "装备物品加载", |app| {
        let assets = app.world().resource::<Assets<ObjectAsset>>();
        [&sword, &ore, &armor, &ring]
            .into_iter()
            .all(|handle| assets.get(handle).is_some())
    });
    let assets = app.world().resource::<Assets<ObjectAsset>>();
    assert!(assets.get(&sword).expect("sword").is_weapon());
    assert!(assets.get(&armor).expect("armor").is_armor());
    assert!(assets.get(&ring).expect("ring").is_accessory());
    assert!(!assets.get(&ore).expect("ore").is_equipment());
    assert!(assets.get(&sword).expect("sword").is_equipment());
}
// ---------------------------------------------------------------------------
// 幕间内容差异 + 平衡曲线回归锁
// ---------------------------------------------------------------------------

/// 取场景每一波的敌人 id 列表（保持配置顺序）。
fn wave_composition(scenario: &ScenarioAsset) -> Vec<Vec<String>> {
    (0..scenario.wave_count())
        .map(|index| {
            scenario
                .wave(index)
                .map(|wave| {
                    wave.enemies
                        .iter()
                        .map(|spawn| spawn.npc.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
        .collect()
}

#[test]
fn acts_have_distinct_wave_identities() {
    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let forest: Handle<ScenarioAsset> = server.load(scenario_path("forest_clearing"));
    let island: Handle<ScenarioAsset> = server.load(scenario_path("island_shallow"));
    drive(&mut app, "两张手写场景", |app| {
        loaded(app, &[forest.clone(), island.clone()])
    });
    let scenarios = app.world().resource::<Assets<ScenarioAsset>>();
    let forest = scenarios.get(&forest).expect("forest");
    let island = scenarios.get(&island).expect("island");
    let forest_waves = wave_composition(forest);
    let island_waves = wave_composition(island);

    assert_eq!(forest_waves.len(), 6, "森林应 6 波");
    assert_eq!(island_waves.len(), 6, "岛图应 6 波");
    // 森林：狼群 + 盾卫为主的近战压迫。
    assert_eq!(forest_waves[0], vec!["wolf", "wolf"], "森林第 1 波：双狼");
    assert!(
        forest_waves[2].iter().all(|npc| npc == "wolf"),
        "森林第 3 波：纯狼群（{:?}）",
        forest_waves[2]
    );
    // 岛图：远程 / 施法压制的身份（与森林不同）。
    assert_eq!(
        island_waves[0],
        vec!["goblin_archer", "wolf"],
        "岛图第 1 波：弓手 + 狼"
    );
    assert!(
        island_waves[1].iter().all(|npc| npc == "goblin_archer"),
        "岛图第 2 波：双弓手（{:?}）",
        island_waves[1]
    );
    let acolytes = island_waves
        .iter()
        .flatten()
        .filter(|npc| npc.as_str() == "ember_acolyte")
        .count();
    assert!(acolytes >= 3, "岛图应有 ≥3 名余烬侍僧（实际 {acolytes}）");
    assert_ne!(
        forest_waves, island_waves,
        "两张场景的波次编排必须不同（幕间要有变化）"
    );
    let forest_boss = forest_waves[5]
        .iter()
        .find(|npc| npc.as_str() == "ember_warlord");
    let island_boss = island_waves[5]
        .iter()
        .find(|npc| npc.as_str() == "tide_warlord");
    assert!(forest_boss.is_some(), "森林末波 Boss 应是余烬领主");
    assert!(
        island_boss.is_some(),
        "岛图末波 Boss 应是潮汐领主（换 Boss 而不只是换小怪）"
    );
    for (name, scenario) in [("forest", forest), ("island", island)] {
        let last = scenario.wave(scenario.wave_count() - 1).expect("末波");
        assert_eq!(
            last.enemies.iter().filter(|spawn| spawn.boss).count(),
            1,
            "{name} 末波应有且只有一个 Boss"
        );
    }
}

#[test]
fn balance_curve_is_locked() {
    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let npc_ids = [
        "player_pyromancer",
        "wolf",
        "goblin_archer",
        "shield_guard",
        "wolf_elite",
        "goblin_archer_elite",
        "shield_guard_elite",
        "ember_acolyte",
        "ember_warlord",
        "tide_warlord",
        "rift_warlord",
    ];
    let npcs: Vec<Handle<ScenePatch>> = npc_ids
        .iter()
        .map(|id| server.load(content_asset::npc_path(id)))
        .collect();
    drive(&mut app, "平衡数值 NPC", |app| {
        let server = app.world().resource::<AssetServer>();
        let patches = app.world().resource::<Assets<ScenePatch>>();
        npcs.iter().all(|handle| {
            server.is_loaded_with_dependencies(handle)
                && patches
                    .get(handle)
                    .is_some_and(|patch| patch.resolved.is_some())
        })
    });
    let actors: Vec<Entity> = npcs
        .iter()
        .map(|handle| {
            app.world_mut()
                .spawn(ScenePatchInstance(handle.clone()))
                .id()
        })
        .collect();
    drive(&mut app, "平衡数值派生链", |app| {
        actors.iter().all(|entity| {
            app.world().get::<Current<Health>>(*entity).is_some()
                && app
                    .world()
                    .get::<Final<Max<Health>>>(*entity)
                    .is_some_and(|max| max.value() > Milli::ZERO)
                && instances_ready(app, *entity)
        })
    });

    // ① 生命上限曲线：`25 + 最终体质 × 3.5`（见 `VitalsParams::default`）。
    //
    // 数值含装备加成：iron_sword +2 力量、leather_armor +2 体质（+7 HP）、
    // hunter_bow +2 敏捷。想改曲线必须同时更新这里与 `docs/design/平衡曲线-v1.md`。
    let expected_hp = [
        ("player_pyromancer", 88),   // con 17（146 轮 Hard 生存补强）
        ("wolf", 46),                // con 6
        ("goblin_archer", 46),       // con 6（弓不加体质）
        ("shield_guard", 109),       // con 22 + 皮甲 2
        ("wolf_elite", 60),          // con 10
        ("goblin_archer_elite", 53), // con 8
        ("shield_guard_elite", 137), // con 30 + 皮甲 2
        ("ember_acolyte", 67),       // con 12
        ("ember_warlord", 172),      // con 40 + 皮甲 2
        ("tide_warlord", 158),       // con 36 + 皮甲 2
        ("rift_warlord", 193),       // con 46 + 皮甲 2
    ];
    for (index, (name, hp)) in expected_hp.iter().enumerate() {
        let actual = app
            .world()
            .get::<Final<Max<Health>>>(actors[index])
            .expect("生命上限")
            .value()
            .to_int();
        assert_eq!(actual, *hp, "{name} 生命上限");
    }

    // ② 玩家法力上限（派生后实测值）。
    let mana = app
        .world()
        .get::<Final<Max<combat_rules::vitals::Mana>>>(actors[0])
        .expect("法力上限")
        .value()
        .to_int();
    assert_eq!(mana, 104, "玩家法力上限");

    // ③ 玩家技能曲线：基础伤害 / 法力消耗。
    let instances = app
        .world()
        .get::<TalentList>(actors[0])
        .expect("玩家天赋")
        .collection()
        .to_vec();
    let mut table: Vec<(String, i32, i32)> = Vec::new();
    for instance in &instances {
        let Some(id) = app.world().get::<TalentId>(*instance) else {
            continue;
        };
        let damage = app
            .world()
            .get::<TalentDamage>(*instance)
            .map_or(0, |damage| damage.base);
        let cost = app
            .world()
            .get::<talent::TalentCost>(*instance)
            .map_or(0, |cost| cost.0.base);
        table.push((id.0.clone(), damage, cost));
    }
    let expect = |id: &str, damage: i32, cost: i32| {
        let row = table
            .iter()
            .find(|(talent, _, _)| talent == id)
            .unwrap_or_else(|| panic!("技能表缺少 {id}"));
        assert_eq!((row.1, row.2), (damage, cost), "{id} 伤害/消耗");
    };
    expect("spark", 9, 6);
    expect("ignite", 10, 8);
    expect("shock", 12, 8);
    expect("detonate", 17, 12);
    expect("trample", 11, 9);
    expect("charge", 16, 12);
    expect("scorch", 11, 18);
    expect("conflagration", 18, 22);
    expect("fire_wall", 7, 16);
    expect("meteor", 22, 24);
    expect("execution_ember", 33, 20);
    expect("magma_step", 6, 8);
    assert_eq!(table.len(), 18, "玩家技能书 18 个（含召唤余烬精灵）");
}

#[test]
fn new_surfaces_and_reaction_chains_load() {
    use content_data::loaders::surface_loader::{SurfaceAsset, surface_path};

    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let ids = ["water", "fire", "charged", "steam", "ice", "oil", "acid"];
    let handles: Vec<Handle<SurfaceAsset>> =
        ids.iter().map(|id| server.load(surface_path(id))).collect();
    drive(&mut app, "七种地表资产装载", |app| {
        let assets = app.world().resource::<Assets<SurfaceAsset>>();
        handles.iter().all(|handle| assets.get(handle).is_some())
    });

    // 一次性把需要的字段取出来，避免和后面的 &mut app 冲突。
    let (
        reaction_count,
        to_steam_id,
        to_ice_id,
        wet,
        fire_frost,
        ignite,
        steam_frost,
        melt,
        acid_facts,
        fire_spread,
        oil_flammable,
        total_reactions,
    ) = {
        let assets = app.world().resource::<Assets<SurfaceAsset>>();
        let get = |index: usize| {
            assets
                .get(&handles[index])
                .unwrap_or_else(|| panic!("地表 {} 缺失", ids[index]))
        };
        let water = get(0);
        let fire = get(1);
        let steam = get(3);
        let ice = get(4);
        let oil = get(5);
        let surface_id = |handle: &Handle<SurfaceAsset>| {
            assets
                .get(handle)
                .map(|asset| asset.id.clone())
                .unwrap_or_default()
        };
        let to_steam = water.reaction_for("fire").expect("水 + 火");
        let to_ice = water.reaction_for("frost").expect("水 + 冰");
        (
            water.reactions.len(),
            to_steam
                .convert_to
                .as_ref()
                .map(surface_id)
                .unwrap_or_default(),
            to_ice
                .convert_to
                .as_ref()
                .map(surface_id)
                .unwrap_or_default(),
            to_steam.apply_effect.clone().expect("反应应施加濡湿"),
            fire.reaction_for("frost").is_some(),
            oil.reaction_for("fire").map(|reaction| {
                (
                    reaction.clear,
                    reaction.convert_to.is_none(),
                    reaction.damage.as_ref().map(|burst| burst.amount),
                    reaction.radius,
                )
            }),
            steam.reaction_for("frost").is_some(),
            ice.reaction_for("fire")
                .map(|reaction| (reaction.clear, reaction.convert_to.is_none())),
            {
                let acid = get(6);
                (
                    acid.reactions.len(),
                    acid.hazard.as_ref().map(|hazard| hazard.damage),
                    acid.reaction_for("shock").is_some(),
                )
            },
            fire.spread
                .as_ref()
                .map(|spread| (spread.interval, spread.radius)),
            oil.flammable,
            {
                let mut total = 0;
                for index in 0..ids.len() {
                    total += get(index).reactions.len();
                }
                total
            },
        )
    };

    // 水：电→带电 / 火→蒸汽 / 冰→冰面 三条反应。
    assert_eq!(reaction_count, 4, "水洼应有四条反应（电/火/冰/酸）");
    assert_eq!(to_steam_id, "steam", "水 + 火 应转成蒸汽");
    assert_eq!(to_ice_id, "ice", "水 + 冰 应转成冰面");
    // 火焰：被冰打灭（清除地面火焰）。
    assert!(fire_frost, "火焰地表应可被冰打灭");
    // 油火爆炸：清除油污 + 半径 1 爆发 8 点火焰伤害。
    let (clear, no_convert, burst, radius) = ignite.expect("油 + 火");
    assert!(clear, "油火应清除油污");
    assert!(no_convert, "油火不应转化成别的地表");
    assert_eq!(burst, Some(8), "油火应有 8 点爆发伤害");
    assert_eq!(radius, 1, "油火爆发半径 1");
    // 蒸汽遇冰 → 冰面；冰面遇火 → 清除 + 濡湿（不形成资产依赖环）。
    assert!(steam_frost, "蒸汽遇冰应成冰面");
    let (melt_clear, melt_no_convert) = melt.expect("冰 + 火");
    assert!(melt_clear, "冰面遇火应清除");
    assert!(melt_no_convert, "冰面遇火不应转回水（避免资产依赖环）");
    // 酸液：3 条反应 + hazard 3 酸/1s（附带破甲）。
    let (acid_reactions, acid_hazard, acid_shock) = acid_facts;
    assert_eq!(acid_reactions, 3, "酸液应有三条反应");
    assert_eq!(acid_hazard, Some(3), "酸液 hazard 每跳 3 点");
    assert!(acid_shock, "酸液 + 电应有反应");
    // 火势蔓延：火焰每秒判定半径 1，可燃地表（油污）会被点燃。
    assert_eq!(fire_spread, Some((1.5, 1)), "火焰应配置蔓延");
    assert!(oil_flammable, "油污应标记可燃");
    // 反应总数：7 种地表共 21 条（M5 目标 18 条已超过）。
    assert_eq!(total_reactions, 21, "7 种地表应有 21 条反应");

    // 濡湿效果确实能加载。
    drive(&mut app, "反应效果装载", |app| {
        app.world()
            .resource::<Assets<EffectAsset>>()
            .get(&wet)
            .is_some()
    });

    // 全部反应的 on_element 都是已存在的伤害类型 id。
    let damage_ids = ids_in("damage_types", ".damage.scn.json");
    let reactions: Vec<(String, Vec<String>)> = {
        let assets = app.world().resource::<Assets<SurfaceAsset>>();
        ids.iter()
            .zip(&handles)
            .filter_map(|(id, handle)| {
                assets.get(handle).map(|asset| {
                    (
                        (*id).to_string(),
                        asset
                            .reactions
                            .iter()
                            .map(|reaction| reaction.on_element.clone())
                            .collect(),
                    )
                })
            })
            .collect()
    };
    assert_eq!(reactions.len(), ids.len(), "六种地表都应加载");
    for (surface, elements) in reactions {
        for element in elements {
            assert!(
                damage_ids.iter().any(|id| id == &element),
                "{surface} 的反应元素 {element} 不是已知伤害类型"
            );
        }
    }
}

#[test]
fn shield_guard_and_bosses_spawn_with_armor_plates() {
    use combat_rules::combat::plates::ArmorPlates;

    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let cases = [
        ("shield_guard", "塔盾", 20, 8, "front", "sunder"),
        ("ember_warlord", "甲壳", 30, 20, "all", "sunder"),
        ("tide_warlord", "甲壳", 30, 20, "all", "sunder"),
        ("rift_warlord", "甲壳", 30, 20, "all", "sunder"),
        ("frost_matron", "冰甲", 18, 15, "front", "frozen"),
        ("venom_mother", "毒囊甲", 24, 18, "all", "weakness"),
        ("ember_sovereign", "王冠甲", 36, 25, "all", "sunder"),
    ];
    let mut spawned = Vec::new();
    for (id, _, _, _, _, _) in cases {
        let handle: Handle<ScenePatch> = server.load(content_asset::npc_path(id));
        spawned.push((id, app.world_mut().spawn(ScenePatchInstance(handle)).id()));
    }
    drive(&mut app, "NPC 护甲板组件应用", |app| {
        spawned
            .iter()
            .all(|(_, entity)| app.world().get::<ArmorPlates>(*entity).is_some())
    });
    for (id, name, hp, gold, side, effect_id) in cases {
        let entity = spawned
            .iter()
            .find(|(case_id, _)| *case_id == id)
            .map(|(_, entity)| *entity)
            .expect("entity");
        let plates = app.world().get::<ArmorPlates>(entity).expect("ArmorPlates");
        let plate = plates.first_unbroken().expect("至少一块护甲板");
        assert_eq!(plate.name, name, "{id} 部位名");
        assert_eq!(plate.max_hp.to_int(), hp, "{id} 部位耐久");
        assert_eq!(plate.break_gold, gold, "{id} 破板金币奖励");
        let expected_side = match side {
            "front" => combat_rules::combat::plates::PlateSide::Front,
            "back" => combat_rules::combat::plates::PlateSide::Back,
            _ => combat_rules::combat::plates::PlateSide::All,
        };
        assert_eq!(plate.side, expected_side, "{id} 护甲板覆盖方向");
        assert!((plate.percent() - 1.0).abs() < 1e-6, "{id} 生成时满耐久");
        // 破甲效果句柄在资产里存在（`sunder`）。
        let effect = plate.break_effect.as_ref().expect("破甲效果");
        let loaded = app
            .world()
            .resource::<Assets<EffectAsset>>()
            .get(effect)
            .map(|asset| asset.id.as_str());
        assert_eq!(loaded, Some(effect_id), "{id} 破甲效果应为 {effect_id}");
    }
}

#[test]
fn goblin_shaman_heals_allies_with_healer_profile() {
    use content_data::loaders::ai_loader::{AiProfileAsset, AiTarget};

    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let profile: Handle<AiProfileAsset> = server.load(ai_path("healer"));
    let npc: Handle<ScenePatch> = server.load(content_asset::npc_path("goblin_shaman"));
    drive(&mut app, "healer AI + 萨满 patch", |app| {
        let profiles = app.world().resource::<Assets<AiProfileAsset>>();
        let patches = app.world().resource::<Assets<ScenePatch>>();
        profiles.get(&profile).is_some()
            && patches
                .get(&npc)
                .is_some_and(|patch| patch.resolved.is_some())
    });
    let healer = app
        .world()
        .resource::<Assets<AiProfileAsset>>()
        .get(&profile)
        .expect("healer 档案");
    // 至少一个技能打友方（治疗），而且优先级最高（先救人再输出）。
    let ally_skill = healer
        .skills
        .iter()
        .find(|skill| skill.target == AiTarget::Ally)
        .expect("healer 应有 ally 目标技能");
    assert_eq!(ally_skill.priority, 20, "治疗优先级最高");
    assert!(
        healer
            .skills
            .iter()
            .any(|skill| skill.target == AiTarget::Enemy)
    );
    // 技能句柄指向 field_medic（loader 已解析）。
    let patches = app.world().resource::<Assets<ScenePatch>>();
    assert!(
        patches.get(&ally_skill.talent).is_some(),
        "治疗技能 patch 应加载"
    );
    // 萨满 NPC 的 ai_brain 指向 healer 档案：驱动场景生成后检查组件句柄一致。
    let shaman = app.world_mut().spawn(ScenePatchInstance(npc)).id();
    drive(&mut app, "萨满组件应用", |app| {
        app.world().get::<AiBrain>(shaman).is_some()
    });
    let brain = app.world().get::<AiBrain>(shaman).expect("AiBrain");
    assert_eq!(brain.profile.id(), profile.id(), "萨满应使用 healer 档案");
}

#[test]
fn warlord_profile_summons_wolves_and_bosses_use_it() {
    use content_data::loaders::ai_loader::AiProfileAsset;

    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let profile: Handle<AiProfileAsset> = server.load(ai_path("warlord"));
    let boss_npc: Handle<ScenePatch> = server.load(content_asset::npc_path("ember_warlord"));
    drive(&mut app, "warlord AI 档位", |app| {
        let profiles = app.world().resource::<Assets<AiProfileAsset>>();
        let patches = app.world().resource::<Assets<ScenePatch>>();
        profiles.get(&profile).is_some()
            && patches
                .get(&boss_npc)
                .is_some_and(|patch| patch.resolved.is_some())
    });
    let warlord = app
        .world()
        .resource::<Assets<AiProfileAsset>>()
        .get(&profile)
        .expect("warlord 档案")
        .clone();
    assert_eq!(warlord.summons.len(), 1, "军阀应有一条召唤配置");
    let summon = &warlord.summons[0];
    assert_eq!(summon.npc_id, "wolf");
    assert_eq!(summon.count, 2);
    assert!((summon.cooldown - 14.0).abs() < f32::EPSILON);
    assert!((summon.radius as i32 - 2).abs() == 0);
    // 召唤目标 patch 已加载。
    let patches = app.world().resource::<Assets<ScenePatch>>();
    assert!(patches.get(&summon.npc).is_some(), "召唤 NPC patch 应加载");
    // 6 位 Boss 的 ai_brain 都指向各自的 Boss 档位（前两位 + 裂隙用 warlord）。
    let bosses = ["ember_warlord", "tide_warlord", "rift_warlord"];
    let mut spawned = Vec::new();
    for id in bosses {
        let handle: Handle<ScenePatch> = server.load(content_asset::npc_path(id));
        spawned.push(app.world_mut().spawn(ScenePatchInstance(handle)).id());
    }
    drive(&mut app, "Boss AI 组件应用", |app| {
        spawned
            .iter()
            .all(|entity| app.world().get::<AiBrain>(*entity).is_some())
    });
    for entity in spawned {
        let brain = app.world().get::<AiBrain>(entity).expect("AiBrain");
        assert_eq!(brain.profile.id(), profile.id(), "Boss 应使用 warlord 档位");
    }
}

#[test]
fn ai_profiles_declare_front_and_back_roles() {
    use content_data::loaders::ai_loader::{AiProfileAsset, AiRole};

    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let ids = ids_in("ai", ".ai.scn.json");
    let handles: Vec<Handle<AiProfileAsset>> =
        ids.iter().map(|id| server.load(ai_path(id))).collect();
    drive(&mut app, "AI 档位 role 字段", |app| {
        loaded(app, &handles)
    });
    let assets = app.world().resource::<Assets<AiProfileAsset>>();
    let mut front = Vec::new();
    let mut back = Vec::new();
    for handle in &handles {
        let profile = assets.get(handle).expect("AI 档案");
        match profile.role {
            AiRole::Front => front.push(profile.id.clone()),
            AiRole::Back => back.push(profile.id.clone()),
            AiRole::Any => panic!("{} 未声明 role（成组协同需要前/后排）", profile.id),
        }
    }
    // 前排：近战/防御/军阀；后排：远程/施法/辅助/治疗。
    assert!(
        front.contains(&"melee".to_string()),
        "近战应为前排：{front:?}"
    );
    assert!(
        front.contains(&"defensive".to_string()),
        "防御守点应为前排：{front:?}"
    );
    assert!(
        back.contains(&"healer".to_string()),
        "治疗应为后排：{back:?}"
    );
    assert!(
        back.contains(&"caster".to_string()),
        "施法应为后排：{back:?}"
    );
    assert!(
        !front.is_empty() && !back.is_empty(),
        "应同时有前/后排（front={front:?} back={back:?}）"
    );
}

#[test]
fn cursed_objects_load_with_negative_modifiers() {
    use content_data::loaders::object_loader::{ObjectAsset, ObjectModifierOp, object_path};

    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let ids = [
        "blood_oath_ring",
        "ashen_crown",
        "greed_amulet",
        "blood_gauntlet",
        "frost_heart",
        "tower_helm",
    ];
    let handles: Vec<Handle<ObjectAsset>> =
        ids.iter().map(|id| server.load(object_path(id))).collect();
    drive(&mut app, "诅咒装备加载", |app| loaded(app, &handles));
    let assets = app.world().resource::<Assets<ObjectAsset>>();
    for (id, handle) in ids.iter().zip(&handles) {
        let object = assets.get(handle).unwrap_or_else(|| panic!("{id} 缺失"));
        assert!(object.is_equipment(), "{id} 应是装备");
        assert!(object.has_curse(), "{id} 应带诅咒");
        let curse = object.curse.as_ref().expect("curse");
        assert!(!curse.name.is_empty(), "{id} 诅咒应有名字");
        assert!(!curse.modifiers.is_empty(), "{id} 诅咒应有修正");
        // 诅咒必须是负收益（至少一条 add 负值）。
        assert!(
            curse
                .modifiers
                .iter()
                .any(|modifier| modifier.op == ObjectModifierOp::Add && modifier.value < 0.0),
            "{id} 诅咒应至少包含一条负修正：{curse:?}"
        );
        // 正词条也存在（诅咒装备 = 高收益 + 代价）。
        assert!(!object.modifiers.is_empty(), "{id} 应有正面词条");
    }
    // 六件诅咒装备覆盖武器/护甲/饰品与不同正负词条组合。
    let kinds: Vec<bool> = ids
        .iter()
        .zip(&handles)
        .map(|(_, handle)| assets.get(handle).is_some_and(ObjectAsset::is_equipment))
        .collect();
    assert!(kinds.iter().all(|ok| *ok));
}

#[test]
fn challenges_load_with_modifiers() {
    use content_data::loaders::challenge_loader::{ChallengeAsset, challenge_path};

    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let ids = [
        "glass_cannon",
        "swarm",
        "frenzy",
        "iron_hide",
        "blood_pact",
        "elite_hunt",
        "potion_ban",
    ];
    let handles: Vec<Handle<ChallengeAsset>> = ids
        .iter()
        .map(|id| server.load(challenge_path(id)))
        .collect();
    drive(&mut app, "挑战词条加载", |app| {
        let assets = app.world().resource::<Assets<ChallengeAsset>>();
        handles.iter().all(|handle| assets.get(handle).is_some())
    });
    let assets = app.world().resource::<Assets<ChallengeAsset>>();
    let glass = assets.get(&handles[0]).expect("glass_cannon");
    assert!((glass.player_damage_mult - 1.3).abs() < 1e-6);
    assert!((glass.player_hp_mult - 0.7).abs() < 1e-6);
    assert!((glass.ember_bonus - 0.25).abs() < 1e-6);
    let swarm = assets.get(&handles[1]).expect("swarm");
    assert_eq!(swarm.extra_enemies, 2);
    let hide = assets.get(&handles[3]).expect("iron_hide");
    assert!((hide.enemy_hp_mult - 1.4).abs() < 1e-6);
    assert!((hide.gold_mult - 1.3).abs() < 1e-6);
    // 精英狩猎：额外精英概率 + 金币/余烬加成。
    let hunt = assets.get(&handles[5]).expect("elite_hunt");
    assert!((hunt.elite_chance - 0.5).abs() < 1e-6);
    assert!((hunt.gold_mult - 1.3).abs() < 1e-6);
    assert!((hunt.ember_bonus - 0.35).abs() < 1e-6);
    // 禁药试炼：药水禁用 + 金币/余烬加成。
    let ban = assets.get(&handles[6]).expect("potion_ban");
    assert!(ban.no_potions, "potion_ban 应禁用主动药水");
    assert!((ban.gold_mult - 1.2).abs() < 1e-6);
    assert!((ban.ember_bonus - 0.25).abs() < 1e-6);
}

#[test]
fn events_load_with_rich_options() {
    use content_data::loaders::event_loader::{EventAsset, event_path};

    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let ids = [
        "shrine",
        "treasure",
        "gambler",
        "wanderer",
        "armory",
        "blood_altar",
        "cursed_bargain",
        "forgemaster",
        "ambush",
        "magma_forge",
        "frost_cache",
        "ruin_offering",
        "abyss_trial",
        "abyss_crown",
        "abyss_ascension",
        "abyss_echo",
        "abyss_hollow",
        "echo_chamber",
        "ember_rites",
        "frost_rites",
        "ruin_rites",
        "abyss_throne",
        "abyss_core",
        "void_feast",
        "void_rites",
        "abyss_zenith",
        "abyss_eternity",
        "void_communion",
        "abyss_tempest",
        "abyss_apex",
        "abyss_origin",
        "abyss_singularity",
        "void_apotheosis",
        "abyss_horizon",
        "void_requiem",
        "abyss_zenith_gate",
        "void_eternity_gate",
        "abyss_crown_final",
        "void_last_word",
        "abyss_last_light",
        "void_end",
        "abyss_dawn",
        "void_epilogue",
        "abyss_eclipse",
        "void_absolution",
        "abyss_requiem",
        "void_finale",
        "abyss_heart",
        "void_farewell",
        "abyss_core_final",
        "void_last_song",
        "abyss_soul",
        "void_lullaby",
        "abyss_vow",
        "void_covenant",
        "void_trial",
        "abyss_reward",
        "abyss_memory",
        "void_silence_final",
        "abyss_choice",
        "void_verdict",
        "abyss_crown_silence",
        "void_crown_silence",
        "abyss_final_whisper",
        "void_last_echo",
        "abyss_quiet",
        "void_quiet_final",
        "abyss_twilight",
        "void_twilight",
        "abyss_night",
        "void_night_final",
        "abyss_void_dawn",
        "void_dawn_final",
        "abyss_last_light_final",
        "void_last_light_final",
        "abyss_star",
        "void_star",
        "abyss_throne_star",
        "void_throne_star",
        "abyss_zenith_crown",
        "void_zenith_crown",
        "abyss_silent_throne",
        "void_silent_throne",
        "abyss_last_crown",
        "void_last_crown",
        "abyss_empyrean",
        "void_empyrean",
        "abyss_boundless",
        "void_boundless",
        "abyss_sublime",
        "void_sublime",
        "abyss_ascendant",
        "void_ascendant",
        "abyss_transcendent",
        "void_transcendent",
        "abyss_beatific",
        "void_beatific",
        "abyss_seraphic",
        "void_seraphic",
        "abyss_cherubic",
        "void_cherubic",
        "abyss_archangelic",
        "void_archangelic",
        "abyss_throne_everlasting",
        "void_throne_everlasting",
        "abyss_serene_throne",
        "void_serene_throne",
        "abyss_star_throne",
        "void_star_throne",
        "abyss_crown_star",
        "void_crown_star",
        "abyss_radiant_throne",
        "void_radiant_throne",
        "abyss_celestial_throne",
        "void_celestial_throne",
        "abyss_astral_throne",
        "void_astral_throne",
        "abyss_ethereal_throne",
        "void_ethereal_throne",
        "abyss_shimmer_throne",
        "void_shimmer_throne",
        "abyss_glimmer_throne",
        "void_glimmer_throne",
        "abyss_luminous_throne",
        "void_luminous_throne",
        "abyss_aurora_throne",
        "void_aurora_throne",
        "abyss_solar_throne",
        "void_solar_throne",
        "abyss_millennium_throne",
        "void_millennium_throne",
        "abyss_lunar_throne",
        "void_lunar_throne",
        "abyss_sidereal_throne",
        "void_sidereal_throne",
        "abyss_nebular_throne",
        "void_nebular_throne",
        "abyss_cometary_throne",
        "void_cometary_throne",
        "abyss_titan_throne",
        "void_titan_throne",
        "abyss_leviathan_throne",
        "void_leviathan_throne",
        "abyss_kraken_throne",
        "void_kraken_throne",
        "abyss_charybdis_throne",
        "void_charybdis_throne",
        "abyss_scylla_throne",
        "void_scylla_throne",
        "abyss_hydra_throne",
        "void_hydra_throne",
        "abyss_cerberus_throne",
        "void_cerberus_throne",
        "abyss_minotaur_throne",
        "void_minotaur_throne",
        "abyss_chimera_throne",
        "void_chimera_throne",
        "abyss_basilisk_throne",
        "void_basilisk_throne",
    ];
    let handles: Vec<Handle<EventAsset>> =
        ids.iter().map(|id| server.load(event_path(id))).collect();
    drive(&mut app, "事件加载", |app| {
        let assets = app.world().resource::<Assets<EventAsset>>();
        handles.iter().all(|handle| assets.get(handle).is_some())
    });
    let assets = app.world().resource::<Assets<EventAsset>>();
    for (id, handle) in ids.iter().zip(&handles) {
        let event = assets.get(handle).unwrap_or_else(|| panic!("{id} 缺失"));
        assert_eq!(&event.id, id);
        assert!(!event.title.is_empty(), "{id} 应有 ASCII 标题");
        assert!(event.options.len() >= 2, "{id} 至少两个选项");
        for option in &event.options {
            assert!(!option.label.is_empty());
            assert!(!option.detail.is_empty());
        }
    }
    // 覆盖三种效果形态：资源（金币/药水/生命）、状态效果、永久属性修正。
    let shrine = assets.get(&handles[0]).expect("shrine");
    assert!(shrine.options[0].effect.is_some(), "神龛祷告应施加效果");
    let treasure = assets.get(&handles[1]).expect("treasure");
    assert_eq!(treasure.options[0].gold, 25);
    let armory = assets.get(&handles[4]).expect("armory");
    assert!(
        !armory.options[0].modifiers.is_empty(),
        "军械库应有永久属性修正"
    );
    let altar = assets.get(&handles[5]).expect("blood_altar");
    assert!(altar.options[0].hp_cost > 0 && altar.options[0].potions > 0);
    // 诅咒交易：选项直接发放装备（loader 已解析成 ObjectAsset 句柄）。
    let bargain = assets.get(&handles[6]).expect("cursed_bargain");
    assert_eq!(bargain.options.len(), 5);
    assert!(
        bargain.options[0].object.is_some(),
        "TAKE CROWN 应带装备句柄"
    );
    assert!(
        bargain.options[2].object.is_some(),
        "TAKE GAUNTLET 应带装备句柄"
    );
    assert!(
        bargain.options[3].object.is_some() && !bargain.options[3].modifiers.is_empty(),
        "BLOOD FORGE 应同时发装备并扣属性"
    );
    assert!(bargain.options[4].object.is_none());
    // 铸造师：赌装备选项（gamble 标记）。
    let forge = assets.get(&handles[7]).expect("forgemaster");
    assert!(forge.options[0].gamble, "GAMBLE 选项应带 gamble 标记");
    assert!(forge.options[1].object.is_some(), "SAFE BLADE 应带装备句柄");
    // 伏击：召唤选项带 NPC id + 场景句柄。
    let ambush = assets.get(&handles[8]).expect("ambush");
    assert_eq!(ambush.options[0].spawn.as_deref(), Some("wolf_elite"));
    assert!(
        ambush.options[0].spawn_patch.is_some(),
        "spawn 应解析成 patch 句柄"
    );
}

#[test]
fn event_details_never_leak_object_ids() {
    use content_data::loaders::event_loader::{EventAsset, event_path};

    // 面板只展示 `detail` 原文（`EventOffer::option_line`），所以文案里不能出现
    // 内部对象 id（如 `blood_gauntlet`）：玩家看到的是 snake_case 标识符，
    // 与全英文大写的 UI 词面不一致。这里把 `data/events/` 全量与 `data/objects/`
    // 的 id 集合对一遍，防止新事件再手写出同样的文案。
    let object_ids = ids_in("objects", ".object.scn.json");
    let event_ids = ids_in("events", ".event.scn.json");

    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let handles: Vec<Handle<EventAsset>> = event_ids
        .iter()
        .map(|id| server.load(event_path(id)))
        .collect();
    drive(&mut app, "事件文案检查", |app| loaded(app, &handles));

    let assets = app.world().resource::<Assets<EventAsset>>();
    for (id, handle) in event_ids.iter().zip(&handles) {
        let event = assets.get(handle).unwrap_or_else(|| panic!("{id} 缺失"));
        for option in &event.options {
            for object_id in &object_ids {
                assert!(
                    !option.detail.contains(object_id.as_str()),
                    "事件 `{id}` 的选项 `{}` 在 detail 里暴露了内部 id `{object_id}`：{}",
                    option.label,
                    option.detail
                );
            }
        }
    }
}

#[test]
fn five_act_bosses_have_distinct_kits() {
    use content_data::loaders::ai_loader::AiProfileAsset;

    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    // 5 幕 Boss：前两幕手写场景，后三幕程序化地图按幕选。
    let bosses = [
        ("ember_warlord", "warlord"),
        ("tide_warlord", "warlord"),
        ("rift_warlord", "warlord"),
        ("frost_matron", "frost_matron"),
        ("venom_mother", "venom_mother"),
        ("ember_sovereign", "sovereign"),
    ];
    let mut spawned = Vec::new();
    for (id, _) in bosses {
        let handle: Handle<ScenePatch> = server.load(content_asset::npc_path(id));
        spawned.push((id, app.world_mut().spawn(ScenePatchInstance(handle)).id()));
    }
    drive(&mut app, "5 幕 Boss 装配", |app| {
        spawned.iter().all(|(_, entity)| {
            app.world()
                .get::<combat_rules::combat::plates::ArmorPlates>(*entity)
                .is_some()
        })
    });
    let handles: Vec<(&str, &str, Handle<AiProfileAsset>)> = spawned
        .iter()
        .map(|(id, entity)| {
            let brain = app.world().get::<AiBrain>(*entity).expect("AiBrain");
            let profile_id = bosses
                .iter()
                .find(|(case_id, _)| case_id == id)
                .map(|(_, profile)| *profile)
                .expect("profile id");
            (*id, profile_id, brain.profile.clone())
        })
        .collect();
    {
        let profiles = app.world().resource::<Assets<AiProfileAsset>>();
        for (id, expected, handle) in &handles {
            let profile = profiles
                .get(handle)
                .unwrap_or_else(|| panic!("{id} 的 AI 档位应已加载"));
            assert_eq!(profile.id, *expected, "{id} 应使用 {expected} AI 档位");
            // 主题差异：每个 Boss 档位都要配置技能（否则只是换皮）。
            assert!(!profile.skills.is_empty(), "{id} 的 AI 档位应配置技能");
        }
    }
    // 最终 Boss 数值最高。
    let last = spawned
        .iter()
        .find(|(id, _)| *id == "ember_sovereign")
        .map(|(_, entity)| *entity)
        .expect("sovereign");
    let plates = app
        .world()
        .get::<combat_rules::combat::plates::ArmorPlates>(last)
        .expect("ArmorPlates");
    assert_eq!(plates.total_hp().to_int(), 36, "最终 Boss 护甲板最厚");
}

#[test]
fn boss_profiles_unlock_phase_skills() {
    use content_data::loaders::ai_loader::AiProfileAsset;

    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let cases = [
        ("warlord", "shield_slam", "cleave"),
        ("frost_matron", "shatter_storm", "absolute_zero"),
        ("venom_mother", "plague_bloom", "drain_life"),
        ("sovereign", "sovereign_wrath", "meteor"),
    ];
    let mut handles = Vec::new();
    for (id, _, _) in cases {
        let handle: Handle<AiProfileAsset> = server.load(ai_path(id));
        handles.push((id, handle));
    }
    drive(&mut app, "Boss 阶段技能加载", |app| {
        let assets = app.world().resource::<Assets<AiProfileAsset>>();
        handles
            .iter()
            .all(|(_, handle)| assets.get(handle).is_some())
    });
    let assets = app.world().resource::<Assets<AiProfileAsset>>();
    for (id, phase2, phase3) in cases {
        let handle = handles
            .iter()
            .find(|(case_id, _)| *case_id == id)
            .map(|(_, handle)| handle.clone())
            .expect("handle");
        let profile = assets
            .get(&handle)
            .unwrap_or_else(|| panic!("{id} 档案应加载"));
        assert!(
            profile.phase_skills.len() >= 2,
            "{id} 应至少有两个阶段技能（第 50 幕核心形态额外加 core_nova）"
        );
        let skills_of = |phase: u8| -> Vec<String> {
            profile
                .skills_for_phase(phase)
                .map(|skill| {
                    skill
                        .talent
                        .path()
                        .map_or_else(String::new, |path| path.to_string())
                })
                .collect()
        };
        // 阶段 1 只包含基础技能；阶段 2/3 逐级解锁。
        let is = |paths: &[String], talent: &str| {
            let file = format!("{talent}.talent.scn.json");
            paths.iter().any(|path| {
                path.rsplit(['/', '\\'])
                    .next()
                    .is_some_and(|name| name == file)
            })
        };
        let phase1 = skills_of(1);
        assert!(!is(&phase1, phase2), "{id} 阶段 1 不应有 {phase2}");
        let phase2_skills = skills_of(2);
        assert!(is(&phase2_skills, phase2), "{id} 阶段 2 应有 {phase2}");
        assert!(!is(&phase2_skills, phase3), "{id} 阶段 2 还不应有 {phase3}");
        let phase3_skills = skills_of(3);
        assert!(is(&phase3_skills, phase3), "{id} 阶段 3 应有 {phase3}");
    }
}
#[test]
fn deep_variant_npcs_load_with_ai_profiles() {
    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let ids = ["ruin_guard", "ash_priest", "frost_stalker", "abyss_stalker"];
    let handles: Vec<Handle<ScenePatch>> = ids
        .iter()
        .map(|id| server.load(content_asset::npc_path(id)))
        .collect();
    for _ in 0..300 {
        app.update();
        let server = app.world().resource::<AssetServer>();
        let patches = app.world().resource::<Assets<ScenePatch>>();
        if handles.iter().all(|handle| {
            server.is_loaded_with_dependencies(handle)
                && patches
                    .get(handle)
                    .is_some_and(|patch| patch.resolved.is_some())
        }) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    {
        let server = app.world().resource::<AssetServer>();
        let patches = app.world().resource::<Assets<ScenePatch>>();
        for (id, handle) in ids.iter().zip(handles.iter()) {
            let loaded = server.is_loaded_with_dependencies(handle);
            let resolved = patches
                .get(handle)
                .is_some_and(|patch| patch.resolved.is_some());
            assert!(loaded, "{id} 资产未加载");
            assert!(resolved, "{id} ScenePatch 未解析");
        }
    }
    // NPC 资产加载已把 ai_brain 引用的 AI 档案作为依赖，无需重复加载。
}

#[test]
fn familiar_talent_effect_and_class_books_are_wired() {
    let data_dir = repo_data_dir();
    let root = Path::new(&data_dir);
    let effect_path = root.join("effects/familiar_bond.effect.scn.json");
    let talent_path = root.join("talents/summon_familiar.talent.scn.json");
    assert!(effect_path.exists(), "familiar_bond 效果文件应存在");
    assert!(talent_path.exists(), "summon_familiar 天赋文件应存在");
    let talent_text = std::fs::read_to_string(&talent_path).expect("读天赋");
    assert!(
        talent_text.contains("\"familiar_bond\""),
        "召唤余烬精灵应施加 familiar_bond"
    );
    let effect_text = std::fs::read_to_string(&effect_path).expect("读效果");
    assert!(
        effect_text.contains("\"duration\": 99999.0"),
        "契约持续整局"
    );
    for class in [
        "pyromancer",
        "warden",
        "ranger",
        "monk",
        "priest",
        "warlock",
        "shade",
    ] {
        let book = root.join(format!("npcs/player_{class}.npc.scn.json"));
        let text = std::fs::read_to_string(&book).expect("读职业技能书");
        assert!(
            text.contains("\"summon_familiar\""),
            "{class} 技能书应包含召唤余烬精灵"
        );
    }
}

#[test]
fn void_wraith_npc_and_ai_assets_load() {
    let mut app = build_app();
    let server = app.world().resource::<AssetServer>().clone();
    let patch = server.load(content_asset::npc_path("void_wraith"));
    let ai = server.load(ai_path("void_wraith"));
    drive(&mut app, "void_wraith 资产", |app| {
        let patches = app.world().resource::<Assets<ScenePatch>>();
        let ais = app.world().resource::<Assets<AiProfileAsset>>();
        patches.get(&patch).is_some() && ais.get(&ai).is_some()
    });
}
