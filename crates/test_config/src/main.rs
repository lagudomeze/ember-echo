//! 配置化场景组合的可行性验证。
//!
//! 目标：证明"大 scene 由小 scene 拼成"这件事可以完全落在配置里。
//!
//! ```text
//! hero ──include──▶ mage ──include──▶ base_unit
//!   ├─ name                       ├─ attributes(6/8/10)   ├─ health 100
//!   ├─ faction                    └─ mana 80              ├─ attributes(10/10/10)
//!   └─ health 200（覆盖 base）                              └─ speed 250
//! ```
//!
//! 资产发布方式：
//!
//! - **场景本体**（`ScenePatch`）是 `.scn.json` 的**主资产**——
//!   `Handle<ScenePatch>` 的 `AssetId` 能经 `AssetServer::get_path` 还原成
//!   `(领域, id)`，路径本身就是身份；
//! - **展示信息**（`SceneMeta`）作为同一文件上的**标记子资产**单独加载，
//!   两者互不耦合。

mod asset;
mod items;
mod units;

use bevy::prelude::*;

use asset::{AssetType, SceneAsset, SceneLayers, SceneMeta, apply_scene_layers};
use items::{ItemDamage, ItemSlot};
use units::{
    Constitution, Dexterity, DisplayName, Faction, HealthValue, ManaValue, Strength, Valo,
};

/// 本次演示要生成的内容：`(领域, id)`。
const SPAWN_PLAN: [(AssetType, &str); 2] = [(AssetType::Unit, "hero"), (AssetType::Item, "sword")];

#[derive(Resource)]
struct DemoScenes {
    /// 场景本体（主资产）。
    scenes: Vec<Handle<SceneAsset>>,
    /// 展示信息（标记子资产）——单独保留句柄，避免资产被卸载。
    metas: Vec<Handle<SceneMeta>>,
}

#[derive(Resource, Default)]
struct DemoState {
    spawned: bool,
    meta_logged: bool,
}

fn load_assets(mut commands: Commands, assets: Res<AssetServer>) {
    let scenes = SPAWN_PLAN
        .iter()
        .map(|(ty, id)| assets.load::<SceneAsset>(ty.path(id)))
        .collect();
    let metas = SPAWN_PLAN
        .iter()
        .map(|(ty, id)| assets.load::<SceneMeta>(ty.meta_path(id)))
        .collect();
    commands.insert_resource(DemoScenes { scenes, metas });
}

/// 场景本体就绪后生成实体。
fn spawn_when_ready(
    mut commands: Commands,
    server: Res<AssetServer>,
    scenes: Res<Assets<SceneAsset>>,
    demo: Res<DemoScenes>,
    mut state: ResMut<DemoState>,
) {
    if state.spawned {
        return;
    }
    if !demo
        .scenes
        .iter()
        .all(|handle| scenes.get(handle).is_some())
    {
        return;
    }
    for handle in &demo.scenes {
        // 身份由路径承载：Handle → AssetId → 路径 → (领域, id)。
        // 不需要额外注册表就能知道"这个场景是谁"。
        if let Some(path) = server.get_path(handle.id())
            && let Some((ty, id)) = AssetType::parse_path(&path)
        {
            info!("🌱 生成 {}/{}", ty.dir(), id);
        }
        commands.spawn(SceneLayers(vec![handle.clone()]));
    }
    state.spawned = true;
}

/// 展示信息与场景本体分开读取。
fn log_meta(demo: Res<DemoScenes>, metas: Res<Assets<SceneMeta>>, mut state: ResMut<DemoState>) {
    if state.meta_logged {
        return;
    }
    let all: Option<Vec<&SceneMeta>> = demo.metas.iter().map(|handle| metas.get(handle)).collect();
    let Some(all) = all else {
        return;
    };
    for meta in all {
        info!("📦 meta: {} ({})", meta.name, meta.id);
    }
    state.meta_logged = true;
}

/// 英雄身上的组件（多到要别名）。
type HeroParts<'w, 's> = Query<
    'w,
    's,
    (
        &'static HealthValue,
        &'static Valo,
        &'static Strength,
        &'static Dexterity,
        &'static Constitution,
        &'static ManaValue,
        &'static DisplayName,
        &'static Faction,
    ),
    Added<HealthValue>,
>;

fn verify_hero(parts: HeroParts) {
    for (health, speed, strength, dexterity, constitution, mana, name, faction) in &parts {
        info!("🎉 hero 实体已生成");
        info!("   health    max={} current={}", health.max, health.current);
        info!("   speed     {}", speed.0);
        info!(
            "   str/dex/con {}/{}/{}",
            strength.0, dexterity.0, constitution.0
        );
        info!("   mana      {}", mana.0);
        info!("   name      {}", name.0);
        info!("   faction   {faction:?}");

        // base_unit 给 100，hero 后声明 → 覆盖成 200
        assert_eq!(health.max, 200.0, "hero 应覆盖 base_unit 的 health");
        assert_eq!(health.current, 200.0, "current 跟着 max 派生");
        // base_unit 给 10/10/10，mage 后声明 → 覆盖成 6/8/10
        assert_eq!(strength.0, 6.0, "mage 应覆盖 base_unit 的 strength");
        assert_eq!(dexterity.0, 8.0);
        assert_eq!(constitution.0, 10.0);
        // 没人覆盖 speed → 保留 base_unit 的值
        assert_eq!(
            speed.0, 300.0,
            "第二个父（beast_race）比第一个父晚 → 覆盖 base 的 250"
        );
        // mage 新增
        assert_eq!(mana.0, 60.0, "beast_race 覆盖 mage 的 80");
        assert_eq!(name.0, "英雄");
        assert_eq!(*faction, Faction::Player);

        info!("✅ hero 覆盖语义验证通过");
    }
}

type ItemParts<'w, 's> = Query<'w, 's, (&'static ItemDamage, &'static ItemSlot), Added<ItemDamage>>;

fn verify_item(items: ItemParts) {
    for (damage, slot) in &items {
        info!("🎉 item 实体已生成：damage={} slot={}", damage.0, slot.0);
        assert_eq!(damage.0, 11);
        assert_eq!(slot.0, "main_hand");
        info!("✅ 第二个领域（item）独立工作");
    }
}

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .init_asset::<SceneAsset>()
        .init_asset::<SceneMeta>()
        .register_asset_loader(units::UnitLoader)
        .register_asset_loader(items::ItemLoader)
        .init_resource::<DemoState>()
        .add_systems(Startup, load_assets)
        .add_systems(
            Update,
            (
                spawn_when_ready,
                apply_scene_layers,
                log_meta,
                verify_hero,
                verify_item,
            ),
        )
        .run();
}

// ---------------------------------------------------------------------------
// 运行时验证：无头 App 跑真实资产，确认覆盖语义在 Bevy 里成立
// ---------------------------------------------------------------------------

#[cfg(test)]
mod runtime_tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use bevy::app::TaskPoolPlugin;
    use bevy::asset::{AssetPlugin, AssetServer};
    use bevy::scene::ScenePlugin;

    use super::*;

    fn assets_dir() -> String {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .to_string_lossy()
            .into_owned()
    }

    fn build_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            TaskPoolPlugin::default(),
            bevy::time::TimePlugin,
            AssetPlugin {
                file_path: assets_dir(),
                ..default()
            },
            ScenePlugin,
        ));
        app.init_asset::<SceneAsset>()
            .init_asset::<SceneMeta>()
            .register_asset_loader(units::UnitLoader)
            .register_asset_loader(items::ItemLoader)
            .init_resource::<DemoState>()
            .add_systems(Startup, load_assets)
            .add_systems(
                Update,
                (
                    spawn_when_ready,
                    apply_scene_layers,
                    log_meta,
                    verify_hero,
                    verify_item,
                ),
            );
        app.finish();
        app.cleanup();
        app
    }

    /// 限时 `update()` 直到条件成立（资产加载 + 场景生成都是异步的）。
    fn drive(app: &mut App, what: &str, mut done: impl FnMut(&mut App) -> bool) {
        let start = Instant::now();
        loop {
            app.update();
            if done(app) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "等待超时：{what}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn hero_scene_spawns_with_overrides_applied() {
        let mut app = build_app();
        drive(&mut app, "hero 实体", |app| {
            let world = app.world_mut();
            let mut query = world.query::<&HealthValue>();
            query.iter(world).next().is_some()
        });

        let world = app.world_mut();
        let mut query = world.query::<(&HealthValue, &Strength, &Valo, &DisplayName)>();
        let (health, strength, speed, name) = query.single(world).expect("只应生成一个 hero");
        assert_eq!(health.max, 200.0, "hero 应覆盖 base_unit 的 health");
        assert_eq!(health.current, 200.0, "current 由 props 派生");
        assert_eq!(strength.0, 6.0, "mage 应覆盖 base_unit 的 strength");
        assert_eq!(
            speed.0, 300.0,
            "第二个父（beast_race）比第一个父晚 → 覆盖 base 的 250"
        );
        assert_eq!(name.0, "英雄");
    }

    #[test]
    fn item_domain_spawns_independently() {
        let mut app = build_app();
        drive(&mut app, "item 实体", |app| {
            let world = app.world_mut();
            let mut query = world.query::<&ItemDamage>();
            query.iter(world).next().is_some()
        });

        let world = app.world_mut();
        let mut query = world.query::<(&ItemDamage, &ItemSlot)>();
        let (damage, slot) = query.single(world).expect("只应生成一个 item");
        assert_eq!(damage.0, 11);
        assert_eq!(slot.0, "main_hand");
    }

    #[test]
    fn meta_is_a_separate_asset() {
        let mut app = build_app();
        drive(&mut app, "hero 实体", |app| {
            if app.world().resource::<Assets<SceneMeta>>().len() < 2 {
                return false;
            }
            let world = app.world_mut();
            let mut query = world.query::<&DisplayName>();
            query.iter(world).next().is_some()
        });

        let world = app.world_mut();
        let metas = world.resource::<Assets<SceneMeta>>();
        let hero = metas
            .iter()
            .find(|(_, meta)| meta.id == "hero")
            .map(|(_, meta)| meta)
            .expect("hero meta");
        assert_eq!(hero.name, "勇者（资产展示名）");

        // meta 只存在于资产里，实体上的 DisplayName 来自 `name` 指令。
        let mut query = world.query::<&DisplayName>();
        assert_eq!(query.single(world).expect("hero 实体").0, "英雄");
    }

    #[test]
    fn handle_identity_round_trips_through_the_path() {
        let mut app = build_app();
        drive(&mut app, "scene 资产", |app| {
            let demo = app.world().resource::<DemoScenes>();
            let scenes = app.world().resource::<Assets<SceneAsset>>();
            demo.scenes
                .iter()
                .all(|handle| scenes.get(handle).is_some())
        });

        let world = app.world_mut();
        let server = world.resource::<AssetServer>();
        let demo = world.resource::<DemoScenes>();

        for (index, expected) in SPAWN_PLAN.iter().enumerate() {
            let handle = &demo.scenes[index];
            // ① Handle → AssetId → 路径
            let path = server
                .get_path(handle.id())
                .unwrap_or_else(|| panic!("{} 的路径应可还原", expected.1));
            // ② 路径 → (领域, id)
            assert_eq!(
                AssetType::parse_path(&path),
                Some((expected.0, expected.1.to_string())),
                "路径应还原出身份"
            );
            // ③ 反向：(领域, id) → 路径 → AssetId 一致
            let back = server
                .get_path_id(expected.0.path(expected.1))
                .expect("路径应能查到 id");
            assert_eq!(back, handle.id().untyped());
        }
    }
}
