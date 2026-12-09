//! 数据型领域 loader 集成测试：`effects` / `damage_types` / `objects` / `ai`。
//!
//! 覆盖：
//! 1. 无头 `App`（`TaskPoolPlugin + AssetPlugin`）加载仓库根 `data/damage_types/*` +
//!    `data/effects/*` 共 16 个真实数据文件，断言数量与关键字段；
//!    同时验证 `effect.tick.damage_type` 被解析成 `Handle<DamageTypeAsset>`（跨领域依赖）。
//! 2. `objects`：加载 `tests/fixtures/objects/iron_sword.object.scn.json`（真实 `data/objects/`
//!    由另一工作流写，测试用 fixture 避免争抢）。
//! 3. `ai`：加载 `tests/fixtures/ai/probe.ai.scn.json`，验证 `skills[].talent` /
//!    `reaction_talents[]` 被解析成 `Handle<ScenePatch>`（依赖同时也是 fixture）。
//! 4. 各 serde enum 的取值解析（snake_case / `ring1` 兼容 alias / 非法值报错）。
//!
//! 运行：`cargo test --offline -p content --test loaders_domains`
//!
//! 等待策略与 `bsn_probe.rs` 一致：异步加载靠**限时** `app.update()` 循环推进，绝不死等。

use std::path::Path;
use std::time::{Duration, Instant};

use bevy::app::TaskPoolPlugin;
use bevy::asset::{AssetApp, AssetPlugin, AssetServer, Assets, Handle};
use bevy::prelude::*;
use bevy::scene::ScenePatch;

use content_data::loaders::ai_loader::{AiLoader, AiProfileAsset};
use content_data::loaders::damage_loader::{DamageLoader, DamageTypeAsset, PowerKind};
use content_data::loaders::effect_loader::{
    AmountKind, EffectAsset, EffectLoader, EffectTick, ModifierOp, Stacking,
};
use content_data::loaders::object_loader::{
    EquipSlot, ObjectAsset, ObjectKind, ObjectLoader, ObjectModifierOp,
};
use talent::TalentLoader;

// =============================================================================
// 0. 测试基础设施
// =============================================================================

/// 仓库根 `data/` 绝对路径（`CARGO_MANIFEST_DIR` = `crates/content-bootstrap`）。
fn repo_data_dir() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .to_string_lossy()
        .into_owned()
}

/// `crates/content-bootstrap/tests/fixtures/` 绝对路径（与 `bsn_probe.rs` 共用资产根）。
fn fixtures_dir() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .to_string_lossy()
        .into_owned()
}

/// 限时 `app.update()` 循环：资产加载是异步的，推进到条件成立；超时 panic。
fn drive(app: &mut App, what: &str, mut done: impl FnMut(&App) -> bool) {
    const TIMEOUT: Duration = Duration::from_secs(10);
    let start = Instant::now();
    loop {
        app.update();
        if done(app) {
            return;
        }
        assert!(start.elapsed() < TIMEOUT, "等待超时（{TIMEOUT:?}）：{what}");
        // 让 IoTaskPool 的读盘线程有机会推进。
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// 真实数据 App：资产根 = 仓库根 `data/`，只注册伤害类型 + 效果两个 loader。
fn data_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        AssetPlugin {
            file_path: repo_data_dir(),
            ..default()
        },
    ));
    app.init_asset::<DamageTypeAsset>()
        .register_asset_loader(DamageLoader)
        .init_asset::<EffectAsset>()
        .register_asset_loader(EffectLoader);
    app.finish();
    app.cleanup();
    app
}

/// fixtures App：资产根 = `tests/fixtures/`，注册 object + talent + ai + damage_type loader。
fn fixtures_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        AssetPlugin {
            file_path: fixtures_dir(),
            ..default()
        },
    ));
    app.init_asset::<ObjectAsset>()
        .register_asset_loader(ObjectLoader)
        .init_asset::<ScenePatch>()
        .register_asset_loader(TalentLoader)
        .init_asset::<DamageTypeAsset>()
        .register_asset_loader(DamageLoader)
        .init_asset::<AiProfileAsset>()
        .register_asset_loader(AiLoader);
    app.finish();
    app.cleanup();
    app
}

// =============================================================================
// 1. 真实数据：damage_types + effects
// =============================================================================

const DAMAGE_IDS: [&str; 8] = [
    "physical", "fire", "frost", "shock", "acid", "poison", "mental", "true",
];
const EFFECT_IDS: [&str; 8] = [
    "burning", "wet", "frozen", "stagger", "sunder", "mark", "bleed", "weakness",
];

#[test]
fn loads_real_damage_types_and_effects() {
    let mut app = data_app();
    let asset_server = app.world().resource::<AssetServer>().clone();

    let damage_handles: Vec<Handle<DamageTypeAsset>> = DAMAGE_IDS
        .iter()
        .map(|id| asset_server.load(content_asset::damage_path(id)))
        .collect();
    let effect_handles: Vec<Handle<EffectAsset>> = EFFECT_IDS
        .iter()
        .map(|id| asset_server.load(content_asset::effect_path(id)))
        .collect();

    drive(&mut app, "damage_types + effects 加载", |_app| {
        damage_handles
            .iter()
            .all(|handle| asset_server.is_loaded_with_dependencies(handle))
            && effect_handles
                .iter()
                .all(|handle| asset_server.is_loaded_with_dependencies(handle))
    });

    // ---- damage_types：数量 + 关键字段 ----
    {
        let damage_assets = app.world().resource::<Assets<DamageTypeAsset>>();
        assert_eq!(
            damage_assets.len(),
            DAMAGE_IDS.len(),
            "8 个 damage_types 文件应全部加载进 Assets"
        );

        let fire = damage_assets
            .get(&damage_handles[1])
            .expect("fire.damage.scn.json 应已加载");
        assert_eq!(fire.id, "fire");
        assert_eq!(fire.name, "火焰");
        assert_eq!(fire.power_kind, PowerKind::Spell);
        assert_eq!(fire.resist_key.as_deref(), Some("fire_res"));
        assert!(!fire.environmental);

        let physical = damage_assets
            .get(&damage_handles[0])
            .expect("physical.damage.scn.json 应已加载");
        assert_eq!(physical.power_kind, PowerKind::Physical);
        assert_eq!(physical.resist_key.as_deref(), Some("physical_res"));

        let mental = damage_assets
            .get(&damage_handles[6])
            .expect("mental.damage.scn.json 应已加载");
        assert_eq!(mental.power_kind, PowerKind::Mind);

        let true_damage = damage_assets
            .get(&damage_handles[7])
            .expect("true.damage.scn.json 应已加载");
        assert!(
            true_damage.environmental,
            "真实/环境伤害必须标 environmental=true"
        );
        assert!(
            true_damage.resist_key.is_none(),
            "真实/环境伤害不吃抗性（resist_key=null）"
        );
    }

    // ---- effects：数量 + 关键字段 + tick 的跨领域依赖 ----
    {
        let effect_assets = app.world().resource::<Assets<EffectAsset>>();
        let damage_assets = app.world().resource::<Assets<DamageTypeAsset>>();
        assert_eq!(
            effect_assets.len(),
            EFFECT_IDS.len(),
            "8 个 effects 文件应全部加载进 Assets"
        );

        let by_id = |id: &str| {
            let index = EFFECT_IDS
                .iter()
                .position(|candidate| *candidate == id)
                .expect("id 必须在测试清单里");
            effect_assets
                .get(&effect_handles[index])
                .unwrap_or_else(|| panic!("{id}.effect.scn.json 应已加载"))
        };

        let burning = by_id("burning");
        assert_eq!(burning.name, "燃烧");
        assert_eq!(burning.stacking, Stacking::Stack);
        assert_eq!(burning.max_stacks, 3);
        assert!((burning.duration - 4.0).abs() < f32::EPSILON);
        assert_eq!(burning.consumed_by.as_deref(), Some("detonate"));
        match &burning.tick {
            EffectTick::DamageOverTime {
                damage_type,
                amount,
                amount_kind,
                interval,
            } => {
                assert_eq!(*amount, 3);
                assert_eq!(*amount_kind, AmountKind::MaxHpPct);
                assert!(
                    (*interval - 1.0).abs() < f32::EPSILON,
                    "燃烧 tick 间隔 = 1.0s"
                );
                let resolved = damage_assets
                    .get(damage_type)
                    .expect("tick.damage_type 必须解析成已加载的 DamageTypeAsset");
                assert_eq!(resolved.id, "fire");
                assert_eq!(resolved.power_kind, PowerKind::Spell);
            }
            other => panic!("burning.tick 应是 DamageOverTime，实际 {other:?}"),
        }
        assert_eq!(burning.modifiers.len(), 1);
        assert_eq!(burning.modifiers[0].stat, "fire_damage");
        assert_eq!(burning.modifiers[0].op, ModifierOp::More);
        assert!((burning.modifiers[0].value - 0.1).abs() < f32::EPSILON);

        let wet = by_id("wet");
        assert!(matches!(wet.tick, EffectTick::None));
        assert_eq!(wet.stacking, Stacking::Refresh);
        assert_eq!(wet.modifiers.len(), 2);
        assert!(wet.consumed_by.is_none());

        let frozen = by_id("frozen");
        match &frozen.tick {
            EffectTick::Control { control } => assert_eq!(control, "frozen"),
            other => panic!("frozen.tick 应是 Control，实际 {other:?}"),
        }

        let stagger = by_id("stagger");
        assert_eq!(stagger.max_stacks, 2);
        assert_eq!(stagger.modifiers.len(), 1);
        assert_eq!(stagger.modifiers[0].stat, "interrupt_chance_taken");
        assert_eq!(stagger.modifiers[0].op, ModifierOp::Mul);
        assert_eq!(stagger.consumed_by.as_deref(), Some("execution_ember"));

        // 破甲用 `tick.kind = stat_modifier` 表达（单一修正型效果）。
        let sunder = by_id("sunder");
        assert_eq!(sunder.max_stacks, 3);
        match &sunder.tick {
            EffectTick::StatModifier { stat, op, value } => {
                assert_eq!(stat, "armor");
                assert_eq!(*op, ModifierOp::Mul);
                assert!((*value - 0.75).abs() < f32::EPSILON);
            }
            other => panic!("sunder.tick 应是 StatModifier，实际 {other:?}"),
        }

        // 所有 DamageOverTime 的伤害类型句柄都必须能解析（依赖图正确）。
        // 注意 Bevy 0.20 的 `Assets::iter()` 产出 `(AssetId<A>, &A)`。
        for (_, effect) in effect_assets.iter() {
            if let EffectTick::DamageOverTime { damage_type, .. } = &effect.tick {
                assert!(
                    damage_assets.get(damage_type).is_some(),
                    "效果 {} 的 damage_type 依赖未解析",
                    effect.id
                );
            }
        }
    }
}

// =============================================================================
// 2. objects fixture
// =============================================================================

#[test]
fn loads_object_fixture() {
    let mut app = fixtures_app();
    let asset_server = app.world().resource::<AssetServer>().clone();

    let handle: Handle<ObjectAsset> = asset_server.load("objects/iron_sword.object.scn.json");
    drive(&mut app, "iron_sword.object.scn.json 加载", |_app| {
        asset_server.is_loaded_with_dependencies(&handle)
    });

    let objects = app.world().resource::<Assets<ObjectAsset>>();
    let sword = objects.get(&handle).expect("铁剑 fixture 应已加载");
    assert_eq!(sword.id, "iron_sword");
    assert_eq!(sword.name, "铁剑");
    assert_eq!(sword.kind, ObjectKind::Weapon);
    assert_eq!(sword.slot, EquipSlot::MainHand);
    assert_eq!(sword.tier, 1);
    assert_eq!(sword.requires_level, 1);
    assert_eq!(sword.damage, 11);
    assert_eq!(sword.armor, 0);
    assert_eq!(sword.accuracy, 2);
    assert_eq!(sword.evasion, 0);
    assert_eq!(sword.quality, 1);
    assert!(sword.material_tag.is_none());
    assert!(sword.magic_tag.is_none());
    assert_eq!(sword.description, "第一幕制式武器");
    assert_eq!(sword.modifiers.len(), 1);
    assert_eq!(sword.modifiers[0].stat, "strength");
    assert_eq!(sword.modifiers[0].op, ObjectModifierOp::Add);
    assert!((sword.modifiers[0].value - 2.0).abs() < f32::EPSILON);
}

// =============================================================================
// 3. ai fixture（跨领域引用 talent；talent 依赖 damage_type）
// =============================================================================

#[test]
fn loads_ai_fixture_and_resolves_talent_handles() {
    let mut app = fixtures_app();
    let asset_server = app.world().resource::<AssetServer>().clone();

    let ai_handle: Handle<AiProfileAsset> = asset_server.load("ai/probe.ai.scn.json");
    drive(&mut app, "probe.ai.scn.json 及其 talent 依赖", |_app| {
        asset_server.is_loaded_with_dependencies(&ai_handle)
    });

    let profiles = app.world().resource::<Assets<AiProfileAsset>>();
    let profile = profiles.get(&ai_handle).expect("AI fixture 应已加载");
    assert_eq!(profile.id, "probe");
    assert_eq!(profile.name, "探针 AI");
    assert!((profile.aggression - 0.75).abs() < f32::EPSILON);
    assert_eq!(profile.preferred_range, 2);
    assert!((profile.flee_hp_pct - 0.15).abs() < f32::EPSILON);
    assert!((profile.reaction_chance - 0.5).abs() < f32::EPSILON);

    assert_eq!(profile.skills.len(), 1);
    assert_eq!(profile.skills[0].priority, 5);
    assert_eq!(profile.skills[0].range, 2);
    assert_eq!(profile.reaction_talents.len(), 1);

    // 依赖的天赋 `ScenePatch` 必须真的加载好（`LoadedWithDependencies` 等了它）。
    let talents = app.world().resource::<Assets<ScenePatch>>();
    assert!(
        talents.get(&profile.skills[0].talent).is_some(),
        "skills[0].talent 的 Handle<ScenePatch> 应能解析"
    );
    assert!(
        talents.get(&profile.reaction_talents[0]).is_some(),
        "reaction_talents[0] 的 Handle<ScenePatch> 应能解析"
    );
}

// =============================================================================
// 4. 私有 enum 的 serde 解析
// =============================================================================

#[test]
fn domain_enums_parse_contract_snake_case() {
    for (raw, expected) in [
        (r#""physical""#, PowerKind::Physical),
        (r#""spell""#, PowerKind::Spell),
        (r#""mind""#, PowerKind::Mind),
    ] {
        assert_eq!(serde_json::from_str::<PowerKind>(raw).unwrap(), expected);
    }
    // 契约只有三种强度系；"none" 不是合法枚举值（真实伤害用 environmental 标记）。
    assert!(serde_json::from_str::<PowerKind>(r#""none""#).is_err());

    for (raw, expected) in [
        (r#""weapon""#, ObjectKind::Weapon),
        (r#""armor""#, ObjectKind::Armor),
        (r#""accessory""#, ObjectKind::Accessory),
        (r#""consumable""#, ObjectKind::Consumable),
        (r#""material""#, ObjectKind::Material),
        (r#""quest""#, ObjectKind::Quest),
    ] {
        assert_eq!(serde_json::from_str::<ObjectKind>(raw).unwrap(), expected);
    }

    for (raw, expected) in [
        (r#""main_hand""#, EquipSlot::MainHand),
        (r#""off_hand""#, EquipSlot::OffHand),
        (r#""head""#, EquipSlot::Head),
        (r#""body""#, EquipSlot::Body),
        (r#""hands""#, EquipSlot::Hands),
        (r#""feet""#, EquipSlot::Feet),
        (r#""ring""#, EquipSlot::Ring),
        (r#""amulet""#, EquipSlot::Amulet),
        (r#""none""#, EquipSlot::None),
        // 内容清单 §5.1 的旧写法：兼容成 Ring。
        (r#""ring1""#, EquipSlot::Ring),
        (r#""ring2""#, EquipSlot::Ring),
    ] {
        assert_eq!(serde_json::from_str::<EquipSlot>(raw).unwrap(), expected);
    }

    for (raw, expected) in [
        (r#""set""#, ObjectModifierOp::Set),
        (r#""add""#, ObjectModifierOp::Add),
        (r#""mul""#, ObjectModifierOp::Mul),
        (r#""more""#, ObjectModifierOp::More),
    ] {
        assert_eq!(
            serde_json::from_str::<ObjectModifierOp>(raw).unwrap(),
            expected
        );
    }

    for (raw, expected) in [
        (r#""refresh""#, Stacking::Refresh),
        (r#""stack""#, Stacking::Stack),
        (r#""replace""#, Stacking::Replace),
    ] {
        assert_eq!(serde_json::from_str::<Stacking>(raw).unwrap(), expected);
    }

    for (raw, expected) in [
        (r#""flat""#, AmountKind::Flat),
        (r#""max_hp_pct""#, AmountKind::MaxHpPct),
        (r#""current_hp_pct""#, AmountKind::CurrentHpPct),
    ] {
        assert_eq!(serde_json::from_str::<AmountKind>(raw).unwrap(), expected);
    }

    for (raw, expected) in [
        (r#""set""#, ModifierOp::Set),
        (r#""add""#, ModifierOp::Add),
        (r#""mul""#, ModifierOp::Mul),
        (r#""more""#, ModifierOp::More),
    ] {
        assert_eq!(serde_json::from_str::<ModifierOp>(raw).unwrap(), expected);
    }
}
