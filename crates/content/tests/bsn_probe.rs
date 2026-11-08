//! BSN / `ScenePatch` / `AssetLoader` 探针。
//!
//! 这份测试回答 `docs/design/_wip/bsn-probe.md` 里的 5 个问题（7 个 `#[test]`，Q1 有 3 条不同路径）：
//!
//! 1. `q1_*`：`ScenePatch` 作为自定义 `AssetLoader` 的 `Asset`：`ScenePatch::load_with` 与手工构造两条路，
//!    依赖跟踪 / `AssetEvent::LoadedWithDependencies` 何时触发。
//! 2. `q2_*`：`bsn!` 里能否塞**运行时求值**的 `Handle<T>`（不只是字符串字面量）。
//! 3. `q3_*`：私有 enum 的 `Scene` 实现：`register_dependencies` 资产路径 + resolve 里 `context.assets.load` 取 Handle，
//!    一个 loader 文件里多个组件合成同一实体是否稳定。
//! 4. `q4_*`：无头 App + `AssetPlugin { file_path }` + 复合扩展名（`npc.scn.json` / `scn.json`）的 loader 选择，
//!    以及「先 spawn `ScenePatchInstance` 再等依赖加载」的延迟生成。
//! 5. `q5_*`：`#[derive(SceneComponent)] + #[scene(Props)]` 在自定义 crate 可直接用（Props 只需 `Default`，
//!    不必 serde）；普通 `Default + Clone` 的 `Component` 也能在 `bsn!` 里直接 patch。
//!
//! 运行：`cargo test --offline -p content --test bsn_probe`

use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use bevy::app::TaskPoolPlugin;
use bevy::asset::io::Reader;
use bevy::asset::{
    Asset, AssetApp, AssetEvent, AssetLoader, AssetPath, AssetPlugin, AssetServer, Assets,
    AsyncReadExt, Handle, HandleTemplate, LoadContext, LoadFromPath, UntypedHandle,
};
use bevy::ecs::message::MessageReader;
use bevy::ecs::template::FromTemplate;
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::scene::{
    PatchFromTemplate, ResolveContext, ResolveSceneError, ResolvedScene, Scene, SceneComponent,
    SceneDependencies, ScenePatch, ScenePatchInstance, ScenePlugin, bsn,
};
use serde::Deserialize;

// =============================================================================
// 0. 测试基础设施：fixtures 目录、无头 App、等待循环、资产事件记录
// =============================================================================

/// 测试用资产根目录（绝对路径）。`AssetPlugin::file_path` 的 `FileAssetReader::new` 会做
/// `get_base_path().join(file_path)`，`join` 遇到绝对路径会整体替换，所以绝对路径可用。
fn fixtures_dir() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .to_string_lossy()
        .into_owned()
}

/// 带超时的 `app.update()` 循环：资产加载是异步的，测试必须"推进到条件成立"而不是死等。
/// 上限 10 秒（约几千帧），超时直接 panic 并给出可读信息。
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

fn entity_has<T: Component>(app: &App, entity: Entity) -> bool {
    app.world()
        .get_entity(entity)
        .ok()
        .and_then(|entity| entity.get::<T>())
        .is_some()
}

/// 记录 `LoadedWithDependencies`。
///
/// 坑：**不要用 `MessageReader` 的读取先后顺序去推断跨资产类型的事件顺序**——同一个系统里
/// 先读完 A 类型消息再读 B 类型消息，同帧到达时顺序永远是 A 再 B。要判断「依赖是否先就绪」，
/// 应该在收到父资产事件的时刻去查依赖资产的状态（这里查 `Assets<TalentAsset>` 是否已经有值）。
#[derive(Resource, Default)]
struct LoadEventLog {
    talent_loaded_with_deps: usize,
    scene_patch_loaded_with_deps: usize,
    /// 收到 `ScenePatch::LoadedWithDependencies` 的那一刻，依赖资产是否已在 `Assets` 里。
    talent_present_when_patch_loaded: bool,
}

fn collect_asset_events(
    mut patch_events: MessageReader<AssetEvent<ScenePatch>>,
    mut talent_events: MessageReader<AssetEvent<TalentAsset>>,
    talents: Res<Assets<TalentAsset>>,
    mut log: ResMut<LoadEventLog>,
) {
    for event in patch_events.read() {
        if matches!(event, AssetEvent::LoadedWithDependencies { .. }) {
            log.scene_patch_loaded_with_deps += 1;
            // 如果 ScenePatch 真的等到了依赖，那么此刻 TalentAsset 必然已经被加载进 Assets。
            log.talent_present_when_patch_loaded |= !talents.is_empty();
        }
    }
    for event in talent_events.read() {
        if matches!(event, AssetEvent::LoadedWithDependencies { .. }) {
            log.talent_loaded_with_deps += 1;
        }
    }
}

/// 无头 App：`TaskPoolPlugin`（异步 IO / 任务池）+ `AssetPlugin`（资产根 = fixtures 绝对路径）
/// + `ScenePlugin`（`init_asset::<ScenePatch>()`、`ScenePatchInstance` 观察者、SpawnScene 调度）。
fn probe_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        AssetPlugin {
            file_path: fixtures_dir(),
            ..default()
        },
        ScenePlugin,
    ));
    app.init_asset::<TalentAsset>()
        .register_asset_loader(TalentLoader)
        .register_asset_loader(NpcSceneLoader)
        .register_asset_loader(HeroSceneLoader)
        .register_asset_loader(ManualSceneLoader)
        .register_asset_loader(ManualNoDepsFieldSceneLoader)
        .init_resource::<LoadEventLog>()
        .add_systems(Update, collect_asset_events);
    app.finish();
    app.cleanup();
    app
}

// =============================================================================
// 1. 资产类型 + loader（TalentAsset 作为 scene 的依赖资产）
// =============================================================================

/// 领域资产：技能数据。被 `.scn.json` 依赖（模拟 TalentAsset/EffectAsset 这类二级资产）。
#[derive(Asset, TypePath, Debug, Clone, PartialEq, Deserialize)]
struct TalentAsset {
    name: String,
    power: i32,
}

#[derive(TypePath)]
struct TalentLoader;

impl AssetLoader for TalentLoader {
    type Asset = TalentAsset;
    type Settings = ();
    type Error = io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        _load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut content = String::new();
        reader.read_to_string(&mut content).await?;
        serde_json::from_str(&content)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    fn extensions(&self) -> &[&str] {
        // 复合扩展名也只是一个字符串，与 "talent.json" 完全匹配。
        &["talent.json"]
    }
}

// =============================================================================
// 2. 组件：SceneComponent（带 Props）/ 普通 Component / 带 Handle 的 FromTemplate 组件
// =============================================================================

/// Q5：`SceneComponent` + `#[scene(Props)]`：Props 只需要 `Default`（derive 里会
/// `Props::default()` 再按 `@field: value` 逐字段赋值），**不需要 serde**。
#[derive(Default, SceneComponent, Debug, Clone, Copy)]
#[scene(HealthProps)]
struct Health;

/// `Health` 这个 "scene component" 的 Props：只有 `Default` 的硬性要求。
/// serde 只是为了让私有 enum 能从 JSON 反序列化，跟 `SceneComponent` 本身无关。
#[derive(Debug, Default, Clone, Copy, Deserialize)]
struct HealthProps {
    max: f32,
}

/// `SceneComponent::scene` 的默认实现调用 `Self::scene(props)`（这个 inherent 函数必须自己写）。
impl Health {
    fn scene(props: HealthProps) -> impl Scene {
        let max = props.max;
        bsn! {
            HealthValue { max: {max}, current: {max} }
        }
    }
}

/// Q5 对照组：Props 派生**只有 `Default`**（完全不 serde），证明 serde 不是 `SceneComponent`
/// 的硬性要求；`Default` 是，因为 `@Comp { @field: v }` 的代码生成是
/// `let mut props = Props::default(); props.field = v.into();`。
#[derive(Default, SceneComponent, Debug, Clone, Copy)]
#[scene(ManaProps)]
struct Mana;

#[derive(Debug, Default)]
struct ManaProps {
    amount: f32,
}

impl Mana {
    fn scene(props: ManaProps) -> impl Scene {
        let amount = props.amount;
        bsn! {
            ManaValue(amount)
        }
    }
}

#[derive(Default, Component, Debug, Clone, Copy, PartialEq)]
struct ManaValue(f32);

#[derive(Default, Component, Debug, Clone, Copy, PartialEq)]
struct HealthValue {
    max: f32,
    current: f32,
}

/// Q5：普通 `Component`，只派生 `Default + Clone` 就能在 `bsn!` 里 `PlainComp { a: 7 }`。
#[derive(Default, Component, Debug, Clone, PartialEq)]
struct PlainComp {
    a: u32,
    b: f32,
}

/// Q2：带 `Handle<T>` 字段的组件必须 `#[derive(FromTemplate)]`（生成
/// `TalentRefTemplate { talent: HandleTemplate<TalentAsset> }`），不能靠 `Default + Clone`
/// 的 blanket impl —— 因为 `Handle<T>` 不是 `Unpin`，含 Handle 的结构体也就不是 `Unpin`。
#[derive(Component, FromTemplate, Debug)]
struct TalentRef {
    talent: Handle<TalentAsset>,
}

#[derive(Default, Component, Debug, Clone, PartialEq)]
struct NpcData {
    name: String,
    level: u32,
}

#[derive(Default, Component, Debug, Clone, PartialEq)]
struct HeroData {
    title: String,
}

/// 用于证明「路径 → loader」确实由复合扩展名选中，而不是按类型猜的。
#[derive(Default, Component, Debug, Clone)]
struct LoadedByNpcLoader;

#[derive(Default, Component, Debug, Clone)]
struct LoadedByHeroLoader;

// =============================================================================
// 3. Q3/Q1 的核心：私有 enum 实现 Scene（参照 crates/test_config/src/main.rs）
// =============================================================================

#[derive(Debug, Clone, Deserialize)]
struct NpcProps {
    name: String,
    level: u32,
}

#[derive(Debug, Clone, Deserialize)]
struct HeroProps {
    title: String,
}

#[derive(Debug, Clone, Deserialize)]
struct TalentRefProps {
    /// 资产根相对路径（不是相对于当前 .scn.json 文件所在目录！）。
    path: String,
}

/// 私有 enum：JSON 里每个数组元素是一个组件条目。这是 `test_config` 模式的泛化。
#[derive(Debug, Clone, Deserialize)]
enum UnitComp {
    Health(HealthProps),
    Npc(NpcProps),
    Hero(HeroProps),
    TalentRef(TalentRefProps),
}

impl Scene for UnitComp {
    fn resolve(
        self,
        context: &mut ResolveContext<'_>,
        scene: &mut ResolvedScene,
    ) -> Result<(), ResolveSceneError> {
        match self {
            UnitComp::Health(props) => Health::scene(props).resolve(context, scene),
            UnitComp::Npc(props) => bsn! {
                NpcData { name: {props.name}, level: {props.level} }
            }
            .resolve(context, scene),
            UnitComp::Hero(props) => bsn! {
                HeroData { title: {props.title} }
            }
            .resolve(context, scene),
            UnitComp::TalentRef(props) => {
                // 依赖在 register_dependencies 里登记过，所以 resolve 时它一定已加载：
                // 这里只是"取 Handle"，真正的加载/等待由 ScenePatch::load_with 负责。
                // 注意：`AssetServer::load` 只对 `&'static str` / `String` 有 From<AssetPath> 实现，
                // 传运行时 `&str` 会要求 'static —— 用 `AssetPath::from(String)`。
                let handle: Handle<TalentAsset> = context.assets.load(AssetPath::from(props.path));
                // Q2：运行时求值的 Handle 直接塞进 bsn! 的组件字段（靠 `.into()` 转
                // HandleTemplate::Handle）。这是本探针最关键的写法之一。
                bsn! {
                    TalentRef { talent: {handle} }
                }
                .resolve(context, scene)
            }
        }
    }

    fn register_dependencies(&self, dependencies: &mut SceneDependencies) {
        // 有资产依赖的变体在这里登记「类型 + 资产根相对路径」；没有依赖的什么都不做。
        if let UnitComp::TalentRef(props) = self {
            dependencies.register::<TalentAsset>(AssetPath::from(props.path.clone()));
        }
    }
}

/// 把多个组件合成**同一个实体**：逐个 resolve 到同一个 `ResolvedScene`。
struct UnitComps(Vec<UnitComp>);

impl Scene for UnitComps {
    fn resolve(
        self,
        context: &mut ResolveContext<'_>,
        scene: &mut ResolvedScene,
    ) -> Result<(), ResolveSceneError> {
        for comp in self.0 {
            comp.resolve(context, scene)?;
        }
        Ok(())
    }

    fn register_dependencies(&self, dependencies: &mut SceneDependencies) {
        for comp in &self.0 {
            comp.register_dependencies(dependencies);
        }
    }
}

// =============================================================================
// 4. Q1：三种 loader
// =============================================================================

/// Q1-A：官方推荐路 —— `ScenePatch::load_with(load_context, scene)`。
/// `LoadContext` 本身实现了 `LoadFromPath`，所以在 `AssetLoader::load` 里可以直接用。
#[derive(TypePath)]
struct NpcSceneLoader;

impl AssetLoader for NpcSceneLoader {
    type Asset = ScenePatch;
    type Settings = ();
    type Error = io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut content = String::new();
        reader.read_to_string(&mut content).await?;
        let comps: Vec<UnitComp> = serde_json::from_str(&content)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let scene = (bsn! { LoadedByNpcLoader }, UnitComps(comps));
        Ok(ScenePatch::load_with(load_context, scene))
    }

    fn extensions(&self) -> &[&str] {
        &["npc.scn.json"]
    }
}

/// Q4 用：普通 `scn.json` 扩展名的 loader（与复合扩展名 loader 共存、互不抢文件）。
#[derive(TypePath)]
struct HeroSceneLoader;

impl AssetLoader for HeroSceneLoader {
    type Asset = ScenePatch;
    type Settings = ();
    type Error = io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut content = String::new();
        reader.read_to_string(&mut content).await?;
        let comps: Vec<UnitComp> = serde_json::from_str(&content)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let scene = (bsn! { LoadedByHeroLoader }, UnitComps(comps));
        Ok(ScenePatch::load_with(load_context, scene))
    }

    fn extensions(&self) -> &[&str] {
        &["scn.json"]
    }
}

/// Q1-B：手工构造 `ScenePatch { scene, dependencies, resolved }`。
///
/// 三条事实（源码 `bevy_scene-0.20.1/src/scene_patch.rs`）：
/// - 三个字段都是 `pub`，场景侧可以自己拼；
/// - `dependencies` 字段上有 `#[dependency]`，`Asset` derive 生成的 `visit_dependencies`
///   会让 `LoadContext::finish()` 把这些 handle 也登记成资产依赖；
/// - 真正**触发加载**的是 `LoadContext::load` / `load_from_path_erased`（与 `load_with` 内部走同一条）。
///
/// 所以手工构造可行，只要依赖 handle 是从 `load_context` 里拿的（或者塞进 `dependencies` 字段）。
#[derive(TypePath)]
struct ManualSceneLoader;

impl AssetLoader for ManualSceneLoader {
    type Asset = ScenePatch;
    type Settings = ();
    type Error = io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut content = String::new();
        reader.read_to_string(&mut content).await?;
        let comps: Vec<UnitComp> = serde_json::from_str(&content)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;

        let scene = UnitComps(comps);

        // 先枚举依赖，再逐个从 LoadContext 发起加载（返回 UntypedHandle）。
        let mut dependencies = SceneDependencies::default();
        scene.register_dependencies(&mut dependencies);
        let dependencies: Vec<UntypedHandle> = dependencies
            .iter()
            .map(|dependency| {
                load_context.load_from_path_erased(dependency.type_id, dependency.path.clone())
            })
            .collect();

        Ok(ScenePatch {
            scene: Some(Box::new(scene)),
            dependencies,
            resolved: None,
        })
    }

    fn extensions(&self) -> &[&str] {
        &["manual.scn.json"]
    }
}

/// Q1-B2（对照组）：手工构造时 `dependencies` 字段**留空**，依赖只通过
/// `LoadContext::load` 发起。用来证明「`LoadContext::load` 自身就会登记依赖」是
/// 触发 `LoadedWithDependencies` 的主路径，`dependencies` 字段（`#[dependency]` 的
/// `visit_dependencies`）是第二重保险 / 用于资产 introspection。
#[derive(TypePath)]
struct ManualNoDepsFieldSceneLoader;

impl AssetLoader for ManualNoDepsFieldSceneLoader {
    type Asset = ScenePatch;
    type Settings = ();
    type Error = io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut content = String::new();
        reader.read_to_string(&mut content).await?;
        let comps: Vec<UnitComp> = serde_json::from_str(&content)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;

        let scene = UnitComps(comps);

        // 只调用 load_from_path_erased 让依赖开始加载；**不**回填 dependencies 字段。
        let mut dependencies = SceneDependencies::default();
        scene.register_dependencies(&mut dependencies);
        for dependency in dependencies.iter() {
            let _handle: UntypedHandle =
                load_context.load_from_path_erased(dependency.type_id, dependency.path.clone());
        }

        Ok(ScenePatch {
            scene: Some(Box::new(scene)),
            dependencies: Vec::new(),
            resolved: None,
        })
    }

    fn extensions(&self) -> &[&str] {
        &["manual.nodeps.scn.json"]
    }
}

// =============================================================================
// 5. 五个问题对应的测试
// =============================================================================

/// Q1（推荐路）：`ScenePatch::load_with` + `LoadContext` 依赖跟踪。
///
/// 断言：`ScenePatch` 的 `dependencies` 里有 1 个依赖 handle；收到它的
/// `LoadedWithDependencies` 时依赖资产（TalentAsset）已经就绪；随后
/// `ScenePlugin::resolve_scene_patches` 把 `scene` 消费掉并填上 `resolved`。
#[test]
fn q1_load_with_tracks_dependencies_and_triggers_loaded_with_dependencies() {
    let mut app = probe_app();
    let asset_server = app.world().resource::<AssetServer>().clone();

    let handle: Handle<ScenePatch> = asset_server.load("npcs/wolf.npc.scn.json");

    drive(
        &mut app,
        "ScenePatch + TalentAsset 加载并 resolve",
        |app| {
            asset_server.is_loaded_with_dependencies(&handle)
                && app
                    .world()
                    .resource::<Assets<ScenePatch>>()
                    .get(&handle)
                    .is_some_and(|patch| patch.resolved.is_some())
        },
    );

    let log = app.world().resource::<LoadEventLog>();
    assert!(
        log.talent_loaded_with_deps > 0,
        "TalentAsset 必须触发 LoadedWithDependencies"
    );
    assert!(
        log.scene_patch_loaded_with_deps > 0,
        "ScenePatch 必须在全部依赖就绪后触发 LoadedWithDependencies"
    );
    assert!(
        log.talent_present_when_patch_loaded,
        "收到 ScenePatch 的 LoadedWithDependencies 时，依赖 TalentAsset 必须已经加载完成"
    );

    let patches = app.world().resource::<Assets<ScenePatch>>();
    let patch = patches.get(&handle).expect("ScenePatch 应已在 Assets 里");
    assert_eq!(
        patch.dependencies.len(),
        1,
        "load_with 会把 Scene::register_dependencies 的路径变成 dependencies 里的 handle"
    );
    let dependency_id = patch.dependencies[0].id();
    assert!(
        asset_server.is_loaded_with_dependencies(dependency_id),
        "dependencies 里的 TalentAsset 必须是已加载状态"
    );
    assert!(
        patch.resolved.is_some(),
        "ScenePlugin 应已 resolve 该 ScenePatch"
    );
    assert!(
        patch.scene.is_none(),
        "resolve 会 take 掉 scene：resolve 只做一次"
    );
}

/// Q1（手工构造路）：字段全 `pub`，可以自己拼 `ScenePatch`；`dependencies` 字段里的
/// handle 会被 `#[dependency]` 登记，依赖加载完成后同样触发 `LoadedWithDependencies`。
#[test]
fn q1_manual_scene_patch_construction_also_tracks_dependencies() {
    let mut app = probe_app();
    let asset_server = app.world().resource::<AssetServer>().clone();

    let handle: Handle<ScenePatch> = asset_server.load("manual/wolf.manual.scn.json");

    drive(
        &mut app,
        "手工构造的 ScenePatch 加载并 resolve",
        |app| {
            asset_server.is_loaded_with_dependencies(&handle)
                && app
                    .world()
                    .resource::<Assets<ScenePatch>>()
                    .get(&handle)
                    .is_some_and(|patch| patch.resolved.is_some())
        },
    );

    let patches = app.world().resource::<Assets<ScenePatch>>();
    let patch = patches
        .get(&handle)
        .expect("手工构造的 ScenePatch 应已写入");
    assert_eq!(
        patch.dependencies.len(),
        1,
        "手工构造的 dependencies 字段应含 1 个 TalentAsset 依赖"
    );
    assert!(
        patch.resolved.is_some(),
        "依赖加载完成后 ScenePlugin 会 resolve 手工构造的 patch"
    );

    // 真正能 spawn，并且依赖的 TalentAsset 已经加载好。
    let entity = app
        .world_mut()
        .spawn(ScenePatchInstance(handle.clone()))
        .id();
    drive(&mut app, "手工构造 ScenePatch 的实体生成", |app| {
        entity_has::<TalentRef>(app, entity)
    });

    let talent_ref = app
        .world()
        .entity(entity)
        .get::<TalentRef>()
        .expect("应有 TalentRef 组件");
    let talents = app.world().resource::<Assets<TalentAsset>>();
    let talent = talents
        .get(&talent_ref.talent)
        .expect("resolve 时依赖 TalentAsset 必须已经加载完成");
    assert_eq!(talent.power, 12);
}

/// Q1-B2（对照）：手工构造时 `dependencies` 字段留空，仅靠 `LoadContext::load` 发起依赖加载，
/// `LoadedWithDependencies` 是否仍然等依赖？结论：会——`LoadContext::dependencies` 自身就是
/// 依赖跟踪主路径，`dependencies` 字段只是第二重登记（`#[dependency]` + `visit_dependencies`）。
#[test]
fn q1_manual_scene_patch_waits_for_deps_loaded_via_load_context_only() {
    let mut app = probe_app();
    let asset_server = app.world().resource::<AssetServer>().clone();

    // 测试侧自己持有一个强 handle：否则依赖资产加载完之后没有任何强 handle，
    // 会被 AssetServer 当作 Unused 回收，`Assets<TalentAsset>` 里就查不到了
    // （这本身就是 `ScenePatch::dependencies` 字段的一个隐藏作用：持有强 handle、保活）。
    let witness: Handle<TalentAsset> = asset_server.load("talents/bite.talent.json");

    let handle: Handle<ScenePatch> = asset_server.load("manual/wolf.manual.nodeps.scn.json");

    drive(
        &mut app,
        "无 dependencies 字段的手工 ScenePatch 加载并 resolve",
        |app| {
            asset_server.is_loaded_with_dependencies(&handle)
                && asset_server.is_loaded_with_dependencies(&witness)
                && app
                    .world()
                    .resource::<Assets<ScenePatch>>()
                    .get(&handle)
                    .is_some_and(|patch| patch.resolved.is_some())
        },
    );

    let log = app.world().resource::<LoadEventLog>();
    assert!(
        log.talent_present_when_patch_loaded,
        "即使 dependencies 字段为空，LoadContext::load 登记的依赖也必须先加载完"
    );

    let patches = app.world().resource::<Assets<ScenePatch>>();
    let patch = patches
        .get(&handle)
        .expect("手工构造的 ScenePatch 应已写入");
    assert!(
        patch.dependencies.is_empty(),
        "这个对照组刻意不回填 dependencies 字段"
    );
    assert!(patch.resolved.is_some());

    let entity = app
        .world_mut()
        .spawn(ScenePatchInstance(handle.clone()))
        .id();
    drive(&mut app, "对照组实体生成", |app| {
        entity_has::<TalentRef>(app, entity)
    });
    let talent_ref = app
        .world()
        .entity(entity)
        .get::<TalentRef>()
        .expect("应有 TalentRef 组件");
    let talents = app.world().resource::<Assets<TalentAsset>>();
    assert!(
        talents.get(&talent_ref.talent).is_some(),
        "依赖必须已就绪（witness 强 handle 保证它没有被回收）"
    );
}

/// Q2：`bsn!` 的组件字段可以注入**运行时求值**的 `Handle<T>`（不止字符串字面量）。
///
/// 原理：`bsn!` 对字段值统一生成 `{expr}.into()`；带 `Handle<T>` 字段的组件（derive
/// `FromTemplate`）字段模板类型是 `HandleTemplate<T>`，而 bevy_asset 提供了
/// `impl From<Handle<T>> for HandleTemplate<T>`（`HandleTemplate::Handle` 变体）。
#[test]
fn q2_bsn_accepts_runtime_handle_expressions() {
    let mut app = probe_app();
    let asset_server = app.world().resource::<AssetServer>().clone();
    let talent_handle: Handle<TalentAsset> = asset_server.load("talents/bite.talent.json");

    // 写法 1：运行时 Handle 表达式。
    let entity = app
        .world_mut()
        .spawn_scene(bsn! {
            TalentRef { talent: {talent_handle.clone()} }
        })
        .expect("运行时 Handle 的 scene 应能立即 resolve + spawn")
        .id();
    let injected = app
        .world()
        .entity(entity)
        .get::<TalentRef>()
        .expect("应有 TalentRef 组件");
    assert_eq!(
        injected.talent.id(),
        talent_handle.id(),
        "运行时 Handle 应原样进入组件字段（HandleTemplate::Handle 变体）"
    );

    // 写法 1b：不在 bsn! 里写字面量，而是用 `PatchFromTemplate::patch` 在 resolve 期
    // 直接改写组件模板（等价于「先用默认模板插入，再 patch 字段」）。
    let patched_handle = talent_handle.clone();
    let patched_scene = TalentRef::patch(move |template, _context| {
        template.talent = HandleTemplate::Handle(patched_handle.clone());
    });
    let patched_entity = app
        .world_mut()
        .spawn_scene(patched_scene)
        .expect("PatchFromTemplate 的模板 patch 应能 spawn")
        .id();
    let patched = app
        .world()
        .entity(patched_entity)
        .get::<TalentRef>()
        .expect("应有 TalentRef 组件");
    assert_eq!(patched.talent.id(), talent_handle.id());

    // 写法 2：字符串字面量 → HandleTemplate::Path → spawn 时 AssetServer::load。
    let entity2 = app
        .world_mut()
        .spawn_scene(bsn! {
            TalentRef { talent: "talents/bite.talent.json" }
        })
        .expect("字符串字面量路径的 scene 也应能 spawn")
        .id();
    let literal = app
        .world()
        .entity(entity2)
        .get::<TalentRef>()
        .expect("应有 TalentRef 组件");
    let path = literal
        .talent
        .path()
        .expect("HandleTemplate::Path 生成的 handle 应带路径")
        .path()
        .to_string_lossy()
        .into_owned();
    assert_eq!(path, "talents/bite.talent.json");
}

/// Q3：私有 enum 的 Scene：`register_dependencies` 登记路径、resolve 里
/// `context.assets.load(path)` 取 Handle；一个文件里的多个组件稳定合成同一实体。
#[test]
fn q3_private_enum_scene_merges_components_with_asset_handle() {
    let mut app = probe_app();
    let asset_server = app.world().resource::<AssetServer>().clone();
    let handle: Handle<ScenePatch> = asset_server.load("npcs/wolf.npc.scn.json");

    drive(&mut app, "NPC scene 加载", |app| {
        asset_server.is_loaded_with_dependencies(&handle)
            && app
                .world()
                .resource::<Assets<ScenePatch>>()
                .get(&handle)
                .is_some_and(|patch| patch.resolved.is_some())
    });

    // 连续生成 3 个实例：验证「多组件合成同一实体」在重复 spawn 时稳定。
    let entities: Vec<Entity> = (0..3)
        .map(|_| {
            app.world_mut()
                .spawn(ScenePatchInstance(handle.clone()))
                .id()
        })
        .collect();

    drive(&mut app, "NPC scene 实例生成", |app| {
        entities
            .iter()
            .all(|entity| entity_has::<TalentRef>(app, *entity))
    });

    let talents = app.world().resource::<Assets<TalentAsset>>();
    for entity in entities {
        let entity_ref = app.world().entity(entity);

        let health = entity_ref
            .get::<HealthValue>()
            .expect("Health 变体应生成 HealthValue");
        assert_eq!((health.max, health.current), (32.0, 32.0));

        let npc = entity_ref.get::<NpcData>().expect("Npc 变体应生成 NpcData");
        assert_eq!(npc.name, "wolf");
        assert_eq!(npc.level, 3);

        let talent_ref = entity_ref
            .get::<TalentRef>()
            .expect("TalentRef 变体应生成 TalentRef");
        let talent = talents
            .get(&talent_ref.talent)
            .expect("register_dependencies + resolve 的顺序应保证依赖已加载");
        assert_eq!(talent.name, "bite");
        assert_eq!(talent.power, 7);
    }
}

/// Q4：无头 App + 绝对 `file_path` + 复合扩展名 loader 选择 + 延迟生成。
///
/// - `hero.scn.json` 命中 `&["scn.json"]`；
/// - `npcs/wolf.npc.scn.json` 的 `get_full_extension()` 是 `"npc.scn.json"`，命中复合扩展名
///   `&["npc.scn.json"]`（先按完整扩展名匹配，再回退到次级扩展名）；
/// - `ScenePatchInstance` 可以先于资产加载 spawn，等 `LoadedWithDependencies` 后自动补上。
#[test]
fn q4_headless_app_compound_extension_and_deferred_spawn() {
    let mut app = probe_app();
    let asset_server = app.world().resource::<AssetServer>().clone();

    // 1) 先 spawn 实例、后等资产：走 ScenePlugin 的 WaitingScenes 延迟生成路径。
    let npc_handle: Handle<ScenePatch> = asset_server.load("npcs/wolf.npc.scn.json");
    let npc_entity = app
        .world_mut()
        .spawn(ScenePatchInstance(npc_handle.clone()))
        .id();
    drive(&mut app, "延迟生成的 NPC 实体", |app| {
        entity_has::<LoadedByNpcLoader>(app, npc_entity)
    });
    assert!(
        entity_has::<NpcData>(&app, npc_entity),
        "wolf.npc.scn.json 应该被 NpcSceneLoader（复合扩展名）加载"
    );
    assert!(
        !entity_has::<LoadedByHeroLoader>(&app, npc_entity),
        "复合扩展名应精确匹配，不能落到 scn.json 的 loader"
    );

    // 2) 普通 scn.json loader：同一个 App 里两个 ScenePatch loader 共存不冲突。
    let hero_handle: Handle<ScenePatch> = asset_server.load("hero.scn.json");
    drive(&mut app, "hero.scn.json 加载并 resolve", |app| {
        asset_server.is_loaded_with_dependencies(&hero_handle)
            && app
                .world()
                .resource::<Assets<ScenePatch>>()
                .get(&hero_handle)
                .is_some_and(|patch| patch.resolved.is_some())
    });
    let hero_entity = app
        .world_mut()
        .spawn(ScenePatchInstance(hero_handle.clone()))
        .id();
    drive(&mut app, "hero 实体生成", |app| {
        entity_has::<LoadedByHeroLoader>(app, hero_entity)
    });

    let hero = app.world().entity(hero_entity);
    assert_eq!(
        hero.get::<HeroData>().expect("应有 HeroData").title,
        "Ember"
    );
    assert_eq!(
        hero.get::<HealthValue>().expect("应有 HealthValue").max,
        100.0
    );
    assert!(
        !entity_has::<LoadedByNpcLoader>(&app, hero_entity),
        "hero.scn.json 不能被 npc.scn.json 的 loader 抢走"
    );
}

/// Q5：`SceneComponent` derive + `#[scene(Props)]` 在自定义 crate 里可用；
/// 普通 `Default + Clone` 的 `Component` 也能直接 `Comp { field: value }`（并支持多次 patch 合并）。
#[test]
fn q5_scene_component_derive_and_plain_component_in_bsn() {
    let mut app = probe_app();

    // `@Health { @max: 42.0 }`：Props 只需要 Default（HealthProps 里 serde 只是为 JSON 反序列化）。
    let entity = app
        .world_mut()
        .spawn_scene(bsn! {
            @Health { @max: 42.0 }
        })
        .expect("SceneComponent 的 @ 语法应能 resolve + spawn")
        .id();
    let world = app.world();
    assert!(
        world.entity(entity).get::<Health>().is_some(),
        "SceneComponent 自身应被自动加上"
    );
    let health = world
        .entity(entity)
        .get::<HealthValue>()
        .expect("Props 应传进 scene，生成 HealthValue");
    assert_eq!((health.max, health.current), (42.0, 42.0));

    // 对照组：Props 只有 Default（无 serde）也能工作。
    let mana_entity = app
        .world_mut()
        .spawn_scene(bsn! {
            @Mana { @amount: 5.0 }
        })
        .expect("只有 Default 的 Props 也应能工作")
        .id();
    let mana = app
        .world()
        .entity(mana_entity)
        .get::<ManaValue>()
        .expect("应有 ManaValue");
    assert_eq!(mana.0, 5.0);

    // 普通 Component（Default + Clone）：直接 patch，多次赋值按顺序合并。
    let plain_entity = app
        .world_mut()
        .spawn_scene(bsn! {
            PlainComp { a: 7 }
            PlainComp { b: 2.5 }
        })
        .expect("普通 Default + Clone 组件应能在 bsn! 里使用")
        .id();
    let plain = app
        .world()
        .entity(plain_entity)
        .get::<PlainComp>()
        .expect("应有 PlainComp");
    assert_eq!(
        (plain.a, plain.b),
        (7, 2.5),
        "两次 patch 应合并：未提及字段保留默认值/前一次的值"
    );
}
