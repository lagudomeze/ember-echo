//! 制造领域集成测试（`task-5` 完成标准：`cargo test --offline -p content --test crafting_flow`）。
//!
//! 两类测试分开：
//! 1. **系统链**（①-⑤）：裸 `World + Schedule` + `Assets<RecipeAsset>`，不启动 App / 资产系统，
//!    用 `Time<Fixed>::from_hz(60.0)` 手推固定步长（`crates/game/src/lib.rs` 的 `step()` 写法）。
//! 2. **真实数据**（⑥）：无头 App（`TaskPoolPlugin + AssetPlugin{file_path: 仓库根 data}`）
//!    加载 `data/crafting/**` 全部文件并断言解析结果。
//!
//! 说明：本测试只注册制造领域自己的 loader，不注册 object loader（装备领域由另一工作流实现，
//! 避免并行开发互相锁死）。因此配方里的 object 依赖在测试里**不需要真正加载成功**：
//! 这里断言的是「loader 把 object id 解析成了带正确路径的 `Handle<ObjectAsset>`」。

use std::marker::PhantomData;
use std::path::Path;
use std::time::{Duration, Instant};

use bevy::app::TaskPoolPlugin;
use bevy::asset::{AssetApp, AssetPlugin, AssetServer, Assets, Handle};
use bevy::prelude::*;
use content::asset::{recipe_path, workbench_path};
use content::components::Attributes;
use content::crafting::components::{CraftingJob, Inventory, KnownRecipes, Workbench};
use content::crafting::loader::{IngredientSlot, RecipeByproduct, RecipeLoader, WorkbenchLoader};
use content::crafting::{
    CraftCompleted, CraftFailReason, CraftFailed, CraftRequest, RecipeAsset, RecipeInput,
    RecipeKind, RecipeOutput, RecipeSkill, RecipeUnlock, WorkbenchAsset, WorkbenchKind,
    add_crafting_systems, init_crafting_messages,
};
use content::loaders::object_loader::ObjectAsset;
use prototype::prelude::Random;

// =============================================================================
// 0. 测试脚手架
// =============================================================================

/// 假 object 句柄：制造系统只按句柄判等/记账，从不读 `Assets<ObjectAsset>`，
/// 所以测试用稳定 uuid 的弱句柄即可（不依赖装备领域的数据文件是否就绪）。
fn object_handle(seed: u128) -> Handle<ObjectAsset> {
    Handle::Uuid(bevy::asset::uuid::Uuid::from_u128(seed), PhantomData)
}

fn input(slot: IngredientSlot, object: Handle<ObjectAsset>, count: u32) -> RecipeInput {
    RecipeInput {
        slot,
        object,
        count,
    }
}

fn output(object: Handle<ObjectAsset>, count: u32) -> RecipeOutput {
    RecipeOutput { object, count }
}

fn byproduct(object: Handle<ObjectAsset>, count: u32, chance: f32) -> RecipeByproduct {
    RecipeByproduct {
        object,
        count,
        chance,
    }
}

#[expect(clippy::too_many_arguments, reason = "测试辅助函数显式列出场景组成")]
fn make_recipe(
    id: &str,
    kind: RecipeKind,
    tier: u8,
    target: Option<IngredientSlot>,
    inputs: Vec<RecipeInput>,
    output: RecipeOutput,
    byproducts: Vec<RecipeByproduct>,
    workbench: WorkbenchKind,
    skill_level: u32,
    time: f32,
) -> RecipeAsset {
    RecipeAsset {
        id: id.to_string(),
        name: id.to_string(),
        kind,
        tier,
        target,
        inputs,
        output,
        byproducts,
        workbench,
        skill: RecipeSkill {
            kind,
            level: skill_level,
        },
        time,
        description: String::new(),
    }
}

/// 裸 World：`Time<Fixed>`（60Hz）+ `Assets<RecipeAsset>`（手动塞配方）+ 随机源 + 制造消息。
fn test_world() -> World {
    let mut world = World::new();
    world.insert_resource(Time::<Fixed>::from_hz(60.0));
    world.insert_resource(Assets::<RecipeAsset>::default());
    world.insert_resource(Random::from_seed(7));
    init_crafting_messages(&mut world);
    world
}

fn crafting_schedule() -> Schedule {
    let mut schedule = Schedule::default();
    add_crafting_systems(&mut schedule);
    schedule
}

/// 推进一步固定步长，然后跑一次调度（与 `crates/game/src/lib.rs` 的测试写法一致）。
fn step(world: &mut World, schedule: &mut Schedule) {
    let timestep = world.resource::<Time<Fixed>>().timestep();
    world.resource_mut::<Time<Fixed>>().advance_by(timestep);
    schedule.run(world);
}

/// 取走某类消息（`Messages<M>` 双缓冲全量 drain；`Message` 类型都在 `bevy::prelude`）。
fn drain<M: Message>(world: &mut World) -> Vec<M> {
    world
        .resource_mut::<Messages<M>>()
        .drain()
        .collect::<Vec<_>>()
}

/// 仓库根 `data/` 绝对路径（`AssetPlugin.file_path`）。
fn data_dir() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .to_string_lossy()
        .into_owned()
}

/// 带超时的 `app.update()` 循环（资产加载是异步的；上限 10 秒，绝不死等）。
fn drive(app: &mut App, what: &str, mut done: impl FnMut(&App) -> bool) {
    const TIMEOUT: Duration = Duration::from_secs(10);
    let start = Instant::now();
    loop {
        app.update();
        if done(app) {
            return;
        }
        assert!(start.elapsed() < TIMEOUT, "等待超时（{TIMEOUT:?}）：{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

// =============================================================================
// ① 完整流程：CraftRequest -> CraftingJob -> 扣材料 / 加产物 -> CraftCompleted
// =============================================================================

#[test]
fn craft_flow_start_progress_completed() {
    let mut world = test_world();
    let mut schedule = crafting_schedule();

    let iron_ore = object_handle(1);
    let cured_leather = object_handle(2);
    let iron_sword = object_handle(3);

    let recipe = make_recipe(
        "recipe_iron_sword",
        RecipeKind::Smithing,
        1,
        None,
        vec![
            input(IngredientSlot::Ore, iron_ore.clone(), 3),
            input(IngredientSlot::Leather, cured_leather.clone(), 1),
        ],
        output(iron_sword.clone(), 1),
        // 必定产出的副产物：验证 byproducts 真的进背包。
        vec![byproduct(iron_ore.clone(), 1, 1.0)],
        WorkbenchKind::Forge,
        1,
        2.0,
    );
    let recipe_handle = world.resource_mut::<Assets<RecipeAsset>>().add(recipe);

    let actor = world
        .spawn((
            Inventory::from_stacks([(iron_ore.clone(), 5), (cured_leather.clone(), 1)]),
            KnownRecipes {
                unlocked: vec![recipe_handle.clone()],
            },
            Attributes::default(),
        ))
        .id();
    let bench = world.spawn(Workbench::new(WorkbenchKind::Forge, 1)).id();

    world.write_message(CraftRequest {
        actor,
        workbench: bench,
        recipe: recipe_handle.clone(),
    });

    // 第一步：start_system 写入 CraftingJob（材料此时还没被扣）。
    step(&mut world, &mut schedule);
    let job = world
        .get::<CraftingJob>(actor)
        .expect("craft_start_system 应写入 CraftingJob");
    assert_eq!(job.time, 2.0);
    assert!(
        world
            .get::<Inventory>(actor)
            .expect("应有 Inventory")
            .has(&iron_ore, 5),
        "开工不扣材料（完成时才扣）"
    );
    assert!(
        drain::<CraftCompleted>(&mut world).is_empty(),
        "开工当步不应完成"
    );

    // 推进到完成（2.0s @ 60Hz = 120 步；多给一截余量，但有硬上限）。
    let mut steps = 0;
    while world.get::<CraftingJob>(actor).is_some() {
        assert!(steps < 300, "制造任务 300 步内必须完成（2.0s = 120 步）");
        step(&mut world, &mut schedule);
        steps += 1;
    }
    assert!(steps >= 100, "2.0s 的配方不可能在 {steps} 步内完成");

    // 扣材料 + 加产物 + 副产物。
    let inventory = world.get::<Inventory>(actor).expect("应有 Inventory");
    assert_eq!(inventory.count_of(&iron_sword), 1, "产物应进背包");
    assert_eq!(
        inventory.count_of(&iron_ore),
        3,
        "5 - 3 + 1（必出副产物）= 3"
    );
    assert_eq!(inventory.count_of(&cured_leather), 0, "材料应被扣光");

    // 观测消息：恰好一条 CraftCompleted，没有 CraftFailed。
    let completed = drain::<CraftCompleted>(&mut world);
    assert_eq!(completed.len(), 1, "应恰好发一条 CraftCompleted");
    assert_eq!(completed[0].actor, actor);
    assert_eq!(completed[0].output, iron_sword);
    assert_eq!(completed[0].count, 1);
    assert!(
        drain::<CraftFailed>(&mut world).is_empty(),
        "成功流程不应有 CraftFailed"
    );
}

// =============================================================================
// ② 材料不足 -> CraftFailed(MissingIngredients)，背包不动、不写 Job
// =============================================================================

#[test]
fn craft_fails_when_ingredients_missing() {
    let mut world = test_world();
    let mut schedule = crafting_schedule();

    let iron_ore = object_handle(10);
    let iron_sword = object_handle(11);
    let recipe = make_recipe(
        "recipe_iron_sword",
        RecipeKind::Smithing,
        1,
        None,
        vec![input(IngredientSlot::Ore, iron_ore.clone(), 3)],
        output(iron_sword, 1),
        vec![],
        WorkbenchKind::Forge,
        1,
        1.0,
    );
    let recipe_handle = world.resource_mut::<Assets<RecipeAsset>>().add(recipe);

    // 只有 1 个矿，配方要 3 个。
    let actor = world
        .spawn((
            Inventory::from_stacks([(iron_ore.clone(), 1)]),
            KnownRecipes {
                unlocked: vec![recipe_handle.clone()],
            },
            Attributes::default(),
        ))
        .id();
    let bench = world.spawn(Workbench::new(WorkbenchKind::Forge, 1)).id();

    world.write_message(CraftRequest {
        actor,
        workbench: bench,
        recipe: recipe_handle,
    });
    step(&mut world, &mut schedule);

    assert!(
        world.get::<CraftingJob>(actor).is_none(),
        "材料不足不应写 CraftingJob"
    );
    let failures = drain::<CraftFailed>(&mut world);
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].actor, actor);
    assert_eq!(failures[0].reason, CraftFailReason::MissingIngredients);
    assert_eq!(
        world
            .get::<Inventory>(actor)
            .expect("应有 Inventory")
            .count_of(&iron_ore),
        1,
        "失败不扣材料"
    );
}

// =============================================================================
// ③ 工作台不匹配：种类错 / tier 不足
// =============================================================================

#[test]
fn craft_fails_on_workbench_kind_mismatch() {
    let mut world = test_world();
    let mut schedule = crafting_schedule();

    let ore = object_handle(20);
    let potion = object_handle(21);
    // 炼金配方要炼金台。
    let recipe = make_recipe(
        "recipe_minor_healing_potion",
        RecipeKind::Alchemy,
        1,
        None,
        vec![input(IngredientSlot::Essence, ore.clone(), 1)],
        output(potion, 1),
        vec![],
        WorkbenchKind::AlchemyTable,
        1,
        1.0,
    );
    let recipe_handle = world.resource_mut::<Assets<RecipeAsset>>().add(recipe);

    let actor = world
        .spawn((
            Inventory::from_stacks([(ore, 1)]),
            KnownRecipes {
                unlocked: vec![recipe_handle.clone()],
            },
            Attributes::default(),
        ))
        .id();
    // 放到锻炉上做炼金。
    let bench = world.spawn(Workbench::new(WorkbenchKind::Forge, 1)).id();

    world.write_message(CraftRequest {
        actor,
        workbench: bench,
        recipe: recipe_handle,
    });
    step(&mut world, &mut schedule);

    assert!(world.get::<CraftingJob>(actor).is_none());
    let failures = drain::<CraftFailed>(&mut world);
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].reason, CraftFailReason::WorkbenchKindMismatch);
}

#[test]
fn craft_fails_when_workbench_tier_too_low() {
    let mut world = test_world();
    let mut schedule = crafting_schedule();

    let ore = object_handle(30);
    let essence = object_handle(31);
    let ring = object_handle(32);
    // tier 2 的附魔配方。
    let recipe = make_recipe(
        "recipe_ember_heart",
        RecipeKind::Enchanting,
        2,
        Some(IngredientSlot::Essence),
        vec![
            input(IngredientSlot::Essence, essence, 4),
            input(IngredientSlot::Catalyst, ore, 1),
        ],
        output(ring, 1),
        vec![],
        WorkbenchKind::EnchantingAltar,
        1,
        1.0,
    );
    let recipe_handle = world.resource_mut::<Assets<RecipeAsset>>().add(recipe);

    let actor = world
        .spawn((
            Inventory::from_stacks([(object_handle(30), 4), (object_handle(31), 1)]),
            KnownRecipes {
                unlocked: vec![recipe_handle.clone()],
            },
            Attributes::default(),
        ))
        .id();
    // 祭坛 tier 1 < 配方 tier 2。
    let bench = world
        .spawn(Workbench::new(WorkbenchKind::EnchantingAltar, 1))
        .id();

    world.write_message(CraftRequest {
        actor,
        workbench: bench,
        recipe: recipe_handle,
    });
    step(&mut world, &mut schedule);

    assert!(world.get::<CraftingJob>(actor).is_none());
    let failures = drain::<CraftFailed>(&mut world);
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].reason, CraftFailReason::WorkbenchTierTooLow);
}

// =============================================================================
// ④ 附魔 target 缺失 -> CraftFailed(MissingTarget)
// =============================================================================

#[test]
fn craft_fails_when_enchant_target_missing() {
    let mut world = test_world();
    let mut schedule = crafting_schedule();

    let ore = object_handle(40);
    let essence = object_handle(41);
    let ring = object_handle(42);

    // 变体 A：kind = enchanting 但 target = null（"没有可附魔的目标"）。
    let recipe_without_target = make_recipe(
        "recipe_ember_ring",
        RecipeKind::Enchanting,
        1,
        None,
        vec![input(IngredientSlot::Essence, essence.clone(), 1)],
        output(ring.clone(), 1),
        vec![],
        WorkbenchKind::EnchantingAltar,
        1,
        1.0,
    );
    // 变体 B：target 槽是 Tool，但材料清单里没有 tool 槽。
    let recipe_without_target_input = make_recipe(
        "recipe_ember_ring_b",
        RecipeKind::Enchanting,
        1,
        Some(IngredientSlot::Tool),
        vec![input(IngredientSlot::Ore, ore.clone(), 1)],
        output(ring.clone(), 1),
        vec![],
        WorkbenchKind::EnchantingAltar,
        1,
        1.0,
    );

    let (recipe_a, recipe_b) = {
        let mut recipes = world.resource_mut::<Assets<RecipeAsset>>();
        (
            recipes.add(recipe_without_target),
            recipes.add(recipe_without_target_input),
        )
    };

    let actor = world
        .spawn((
            Inventory::from_stacks([(ore.clone(), 5), (essence.clone(), 5)]),
            KnownRecipes {
                unlocked: vec![recipe_a.clone(), recipe_b.clone()],
            },
            Attributes::default(),
        ))
        .id();
    // 祭坛 tier 2 足够。
    let bench = world
        .spawn(Workbench::new(WorkbenchKind::EnchantingAltar, 2))
        .id();

    world.write_message(CraftRequest {
        actor,
        workbench: bench,
        recipe: recipe_a,
    });
    world.write_message(CraftRequest {
        actor,
        workbench: bench,
        recipe: recipe_b,
    });
    step(&mut world, &mut schedule);

    assert!(
        world.get::<CraftingJob>(actor).is_none(),
        "target 缺失的附魔配方不应开工"
    );
    let failures = drain::<CraftFailed>(&mut world);
    assert_eq!(failures.len(), 2, "两条请求都应失败");
    assert!(
        failures
            .iter()
            .all(|failure| failure.reason == CraftFailReason::MissingTarget),
        "两条都应是 MissingTarget，实际：{failures:?}"
    );
}

// =============================================================================
// ④b 已知配方 / 技能等级 / 已在制造中 三条校验
// =============================================================================

#[test]
fn craft_fails_when_recipe_not_known_or_skill_too_low() {
    let mut world = test_world();
    let mut schedule = crafting_schedule();

    let ore = object_handle(50);
    let sword = object_handle(51);
    let recipe = make_recipe(
        "recipe_iron_sword",
        RecipeKind::Smithing,
        1,
        None,
        vec![input(IngredientSlot::Ore, ore.clone(), 1)],
        output(sword, 1),
        vec![],
        WorkbenchKind::Forge,
        3,
        1.0,
    );
    let recipe_handle = world.resource_mut::<Assets<RecipeAsset>>().add(recipe);
    let bench = world.spawn(Workbench::new(WorkbenchKind::Forge, 1)).id();

    // A：KnownRecipes 里没有这条配方。
    let ignorant = world
        .spawn((
            Inventory::from_stacks([(ore.clone(), 5)]),
            KnownRecipes::default(),
            Attributes::default(),
        ))
        .id();
    // B：知道配方，但等级 1 < 技能需求 3。
    let weak = world
        .spawn((
            Inventory::from_stacks([(ore.clone(), 5)]),
            KnownRecipes {
                unlocked: vec![recipe_handle.clone()],
            },
            Attributes {
                level: 1,
                ..default()
            },
        ))
        .id();

    world.write_message(CraftRequest {
        actor: ignorant,
        workbench: bench,
        recipe: recipe_handle.clone(),
    });
    world.write_message(CraftRequest {
        actor: weak,
        workbench: bench,
        recipe: recipe_handle.clone(),
    });
    step(&mut world, &mut schedule);

    let failures = drain::<CraftFailed>(&mut world);
    assert_eq!(failures.len(), 2);
    assert_eq!(failures[0].actor, ignorant);
    assert_eq!(failures[0].reason, CraftFailReason::RecipeNotKnown);
    assert_eq!(failures[1].actor, weak);
    assert_eq!(failures[1].reason, CraftFailReason::SkillLevelTooLow);

    // C：等级够了再请求 -> 成功开工；同一 actor 再请求 -> JobInProgress。
    let strong = world
        .spawn((
            Inventory::from_stacks([(ore.clone(), 5)]),
            KnownRecipes {
                unlocked: vec![recipe_handle.clone()],
            },
            Attributes {
                level: 3,
                ..default()
            },
        ))
        .id();
    world.write_message(CraftRequest {
        actor: strong,
        workbench: bench,
        recipe: recipe_handle.clone(),
    });
    step(&mut world, &mut schedule);
    assert!(world.get::<CraftingJob>(strong).is_some(), "等级够应能开工");

    world.write_message(CraftRequest {
        actor: strong,
        workbench: bench,
        recipe: recipe_handle,
    });
    step(&mut world, &mut schedule);
    let failures = drain::<CraftFailed>(&mut world);
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].reason, CraftFailReason::JobInProgress);
}

// =============================================================================
// ⑤ 配方解锁去重（RecipeUnlock -> KnownRecipes）
// =============================================================================

#[test]
fn recipe_unlock_deduplicates() {
    let mut world = test_world();
    let mut schedule = crafting_schedule();

    let recipe_a = world.resource_mut::<Assets<RecipeAsset>>().add(make_recipe(
        "recipe_a",
        RecipeKind::Smithing,
        1,
        None,
        vec![],
        output(object_handle(60), 1),
        vec![],
        WorkbenchKind::Forge,
        1,
        1.0,
    ));
    let recipe_b = world.resource_mut::<Assets<RecipeAsset>>().add(make_recipe(
        "recipe_b",
        RecipeKind::Alchemy,
        1,
        None,
        vec![],
        output(object_handle(61), 1),
        vec![],
        WorkbenchKind::AlchemyTable,
        1,
        1.0,
    ));
    let actor = world.spawn(KnownRecipes::default()).id();

    // 同一条配方发 3 次 -> 只解锁一次。
    for _ in 0..3 {
        world.write_message(RecipeUnlock {
            actor,
            recipe: recipe_a.clone(),
        });
    }
    step(&mut world, &mut schedule);
    assert_eq!(
        world
            .get::<KnownRecipes>(actor)
            .expect("应有 KnownRecipes")
            .len(),
        1,
        "同一配方重复解锁必须去重"
    );

    // 再解锁另一条 + 一条重复 -> 长度 2，顺序稳定（先 A 后 B）。
    world.write_message(RecipeUnlock {
        actor,
        recipe: recipe_b.clone(),
    });
    world.write_message(RecipeUnlock {
        actor,
        recipe: recipe_a.clone(),
    });
    step(&mut world, &mut schedule);
    let known = world.get::<KnownRecipes>(actor).expect("应有 KnownRecipes");
    assert_eq!(known.len(), 2);
    assert!(known.knows(&recipe_a));
    assert!(known.knows(&recipe_b));
    assert_eq!(known.unlocked[0], recipe_a);
    assert_eq!(known.unlocked[1], recipe_b);
}

// =============================================================================
// ⑥ 无头 App + 真实 data/crafting 数据：8 配方 + 3 工作台全部可解析
// =============================================================================

/// 真实数据里的 8 条配方 id（内容清单 §8.2；文件名 = `{id}.recipe.scn.json`）。
const RECIPE_IDS: [&str; 8] = [
    "recipe_iron_sword",
    "recipe_iron_helmet",
    "recipe_leather_armor",
    "recipe_minor_healing_potion",
    "recipe_ember_oil_flask",
    "recipe_frost_flask",
    "recipe_ember_ring",
    "recipe_ember_heart",
];

/// 真实数据里的 3 个工作台 id（内容清单 §8.3）。
const WORKBENCH_IDS: [&str; 3] = ["forge", "alchemy_table", "enchanting_altar"];

fn headless_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        AssetPlugin {
            file_path: data_dir(),
            ..default()
        },
    ));
    // 只注册制造领域的 loader；object 依赖留给装备领域（测试里不要求依赖加载成功）。
    app.init_asset::<ObjectAsset>()
        .init_asset::<RecipeAsset>()
        .register_asset_loader(RecipeLoader)
        .init_asset::<WorkbenchAsset>()
        .register_asset_loader(WorkbenchLoader);
    app.finish();
    app.cleanup();
    app
}

#[test]
fn loads_real_crafting_data_from_repo_data_dir() {
    let mut app = headless_app();
    let asset_server = app.world().resource::<AssetServer>().clone();

    let recipe_handles: Vec<Handle<RecipeAsset>> = RECIPE_IDS
        .iter()
        .map(|id| asset_server.load(recipe_path(id)))
        .collect();
    let workbench_handles: Vec<Handle<WorkbenchAsset>> = WORKBENCH_IDS
        .iter()
        .map(|id| asset_server.load(workbench_path(id)))
        .collect();

    drive(&mut app, "data/crafting 的 8 配方 + 3 工作台", |app| {
        let recipes = app.world().resource::<Assets<RecipeAsset>>();
        let workbenches = app.world().resource::<Assets<WorkbenchAsset>>();
        recipes.len() == RECIPE_IDS.len() && workbenches.len() == WORKBENCH_IDS.len()
    });

    // 工作台：kind/tier/recipe_kinds 解析正确。
    let workbenches = app.world().resource::<Assets<WorkbenchAsset>>();
    let forge = workbenches
        .get(&workbench_handles[0])
        .expect("forge 应已加载");
    assert_eq!(forge.id, "forge");
    assert_eq!(forge.kind, WorkbenchKind::Forge);
    assert_eq!(forge.tier, 1);
    assert_eq!(forge.recipe_kinds, vec![RecipeKind::Smithing]);
    assert_eq!(forge.craft_speed, 1.0);

    let altar = workbenches
        .get(&workbench_handles[2])
        .expect("enchanting_altar 应已加载");
    assert_eq!(altar.kind, WorkbenchKind::EnchantingAltar);
    assert_eq!(altar.tier, 2, "附魔祭坛 tier 2（内容清单 §8.3）");
    assert_eq!(altar.craft_speed, 0.8);

    // 配方：smthing 3 / alchemy 3 / enchanting 2。
    let recipes = app.world().resource::<Assets<RecipeAsset>>();
    let mut kinds = [0usize; 4];
    for handle in &recipe_handles {
        let recipe = recipes
            .get(handle)
            .unwrap_or_else(|| panic!("配方应已加载: {handle:?}"));
        match recipe.kind {
            RecipeKind::Smithing => kinds[0] += 1,
            RecipeKind::Alchemy => kinds[1] += 1,
            RecipeKind::Enchanting => kinds[2] += 1,
            RecipeKind::Cooking => kinds[3] += 1,
        }
        // 每条配方的 object 引用都必须解析成 objects/{id}.object.scn.json 路径。
        for input in &recipe.inputs {
            let path = input
                .object
                .path()
                .expect("材料 handle 应由 loader 用 object_path 生成（带路径）");
            assert!(
                path.path().to_string_lossy().starts_with("objects/"),
                "材料路径应在 objects/ 下：{}",
                path.path().to_string_lossy()
            );
        }
        let output_path = recipe
            .output
            .object
            .path()
            .expect("产物 handle 应由 loader 生成（带路径）");
        assert!(output_path.path().to_string_lossy().starts_with("objects/"));
    }
    assert_eq!(kinds[0], 3, "smithing 配方 3 条");
    assert_eq!(kinds[1], 3, "alchemy 配方 3 条");
    assert_eq!(kinds[2], 2, "enchanting 配方 2 条");
    assert_eq!(kinds[3], 0, "v1 没有 cooking 配方");

    // 逐条断言关键字段（内容清单 §8.2）。
    let iron_sword = recipes
        .get(&recipe_handles[0])
        .expect("recipe_iron_sword 应已加载");
    assert_eq!(iron_sword.id, "recipe_iron_sword");
    assert_eq!(iron_sword.name, "锻造铁剑");
    assert_eq!(iron_sword.kind, RecipeKind::Smithing);
    assert_eq!(iron_sword.tier, 1);
    assert_eq!(iron_sword.workbench, WorkbenchKind::Forge);
    assert_eq!(iron_sword.time, 6.0);
    assert_eq!(iron_sword.target, None);
    assert_eq!(iron_sword.skill.level, 1);
    assert_eq!(iron_sword.inputs.len(), 2);
    assert_eq!(iron_sword.inputs[0].slot, IngredientSlot::Ore);
    assert_eq!(iron_sword.inputs[0].count, 3);
    assert_eq!(
        iron_sword.inputs[0]
            .object
            .path()
            .expect("应带路径")
            .path()
            .to_string_lossy(),
        "objects/iron_ore.object.scn.json"
    );
    assert_eq!(iron_sword.inputs[1].slot, IngredientSlot::Leather);
    assert_eq!(iron_sword.inputs[1].count, 1);
    assert_eq!(iron_sword.output.count, 1);
    assert_eq!(
        iron_sword
            .output
            .object
            .path()
            .expect("应带路径")
            .path()
            .to_string_lossy(),
        "objects/iron_sword.object.scn.json"
    );
    assert_eq!(iron_sword.byproducts.len(), 1);
    assert_eq!(iron_sword.byproducts[0].count, 1);
    assert_eq!(iron_sword.byproducts[0].chance, 0.25);

    // 附魔配方：target 槽已声明（内容清单 §8.2 只有 enchanting 需要 target）。
    let ember_ring = recipes
        .get(&recipe_handles[6])
        .expect("recipe_ember_ring 应已加载");
    assert_eq!(ember_ring.kind, RecipeKind::Enchanting);
    assert_eq!(ember_ring.target, Some(IngredientSlot::Essence));
    assert_eq!(ember_ring.time, 8.0);

    let ember_heart = recipes
        .get(&recipe_handles[7])
        .expect("recipe_ember_heart 应已加载");
    assert_eq!(ember_heart.kind, RecipeKind::Enchanting);
    assert_eq!(ember_heart.tier, 2);
    assert_eq!(ember_heart.target, Some(IngredientSlot::Catalyst));
    assert_eq!(ember_heart.time, 20.0);
    assert_eq!(ember_heart.skill.level, 2);
}
