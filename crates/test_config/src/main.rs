use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, AsyncReadExt, LoadContext};
use bevy::prelude::*;
use bevy::scene::{
    ResolveContext, ResolveSceneError, ResolvedScene, Scene, SceneComponent, SceneDependencies,
    ScenePatch, ScenePatchInstance, bsn,
};
use serde::Deserialize;

// ==========================================
// 1. 定义基础组件 (Component)
// ==========================================
#[derive(Default, SceneComponent, Debug, Clone, Copy)]
#[scene(HealthProps)]

struct Health;

#[derive(Default, Component, Debug, Clone, Copy)]
struct Health2 {
    max: f32,
    current: f32,
}

#[derive(Debug, Deserialize, Default, Clone, Copy)]

struct HealthProps {
    max: f32,
}

impl Health {
    fn scene(prop: HealthProps) -> impl Scene {
        info!("Health scene build");
        // 将 Prop 转化为具体的场景模板
        let max = prop.max;
        bsn! {
            Health2 { max: max, current: max }
        }
    }
}

#[derive(Default, SceneComponent, Debug, Clone, Copy)]
#[scene(SpeedProps)]
struct Speed;

#[derive(Default, Component, Debug, Clone, Copy)]
struct Valo(f32);

#[derive(Debug, Deserialize, Default, Clone, Copy)]
struct SpeedProps {
    val: f32,
}

impl Speed {
    fn scene(prop: SpeedProps) -> impl Scene {
        info!("speed scene build");
        // 将 Prop 转化为具体的场景模板
        let val = prop.val;
        bsn! {
            Valo(val)
        }
    }
}

// ==========================================
// 3. 定义 UnitComp 枚举
// ==========================================
#[derive(Debug, Clone, Deserialize)]
enum UnitComp {
    Health(<Health as SceneComponent>::Props), // f32
    Speed(<Speed as SceneComponent>::Props),   // f32
}

// ==========================================
// 4. 为 UnitComp 实现 Scene
// ==========================================
impl Scene for UnitComp {
    fn resolve(
        self,
        context: &mut ResolveContext<'_>,
        scene: &mut ResolvedScene,
    ) -> Result<(), ResolveSceneError> {
        match self {
            UnitComp::Health(prop) => Health::scene(prop).resolve(context, scene),
            UnitComp::Speed(prop) => Speed::scene(prop).resolve(context, scene),
        }
    }

    fn register_dependencies(&self, deps: &mut SceneDependencies) {
        match self {
            UnitComp::Health(prop) => Health::scene(*prop).register_dependencies(deps),
            UnitComp::Speed(prop) => Speed::scene(*prop).register_dependencies(deps),
        }
    }
}

pub struct UnitComps(Vec<UnitComp>);

// ==========================================
// 5. 为 Vec<UnitComp> 实现 Scene (将列表合并为单实体)
// ==========================================
impl Scene for UnitComps {
    fn resolve(
        self,
        context: &mut ResolveContext<'_>,
        scene: &mut ResolvedScene,
    ) -> Result<(), ResolveSceneError> {
        // 遍历列表，将所有组件都融入同一个 ResolvedScene
        for comp in self.0 {
            comp.resolve(context, scene)?;
        }
        Ok(())
    }

    fn register_dependencies(&self, deps: &mut SceneDependencies) {
        for comp in &self.0 {
            comp.register_dependencies(deps);
        }
    }
}

// ==========================================
// 6. 定义 AssetLoader
// ==========================================
#[derive(Default, TypePath)]
struct UnitSceneLoader;

impl AssetLoader for UnitSceneLoader {
    type Asset = ScenePatch;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut content = String::new();
        reader.read_to_string(&mut content).await?;

        let comps: Vec<UnitComp> = serde_json::from_str(&content).unwrap();

        // 直接将 Vec<UnitComp> 作为 Scene 传给 ScenePatch
        Ok(ScenePatch::load_with(load_context, UnitComps(comps)))
    }

    fn extensions(&self) -> &[&str] {
        &["scn.json"]
    }
}

// ==========================================
// 7. 游戏逻辑与系统
// ==========================================
#[derive(Resource)]
struct HeroSceneAsset(Handle<ScenePatch>);

fn load_assets(mut commands: Commands, asset_server: Res<AssetServer>) {
    info!("🚀 发起资产加载");
    let handle = asset_server.load("hero.scn.json");
    commands.insert_resource(HeroSceneAsset(handle));
}

fn spawn_and_verify(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    hero_asset: Res<HeroSceneAsset>,
    time: Res<Time>,
    mut timer: Local<Timer>,
    mut spawn_count: Local<usize>, // 记录已生成的数量
) {
    // 如果已经生成了 10 个，直接退出
    if *spawn_count >= 10 {
        return;
    }

    // 初始化定时器：每 1 秒触发一次，循环模式
    if *timer == Timer::default() {
        *timer = Timer::from_seconds(1.0, TimerMode::Repeating);
    }

    // 检查时间是否过去了一秒
    if timer.tick(time.delta()).just_finished() {
        // 检查依赖是否全部就绪
        if asset_server.is_loaded_with_dependencies(&hero_asset.0) {
            info!("✅ 生成第 {} 个实体...", *spawn_count + 1);

            // 使用 ScenePatchInstance 包裹 Handle 生成实体
            commands.spawn(ScenePatchInstance(hero_asset.0.clone()));

            // 增加计数器
            *spawn_count += 1;

            if *spawn_count == 10 {
                info!("🛑 已达到最大生成数量 (10)，停止生成。");
            }
        } else {
            info!("⏱️ 资产尚未加载完毕，等待下一次检查...");
        }
    }
}

// 验证系统：打印刚刚生成的实体的组件
fn verify_entities(query: Query<(Entity, &Health2, &Valo), Added<Health2>>) {
    for (entity, health, speed) in &query {
        info!("🎉 成功生成实体! ID: {:?}", entity);
        info!(
            "   -> Health: max = {}, current = {}",
            health.max, health.current
        );
        info!("   -> Speed:  {}", speed.0);
    }
}

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .init_asset::<ScenePatch>()
        .register_asset_loader(UnitSceneLoader)
        .add_systems(Startup, load_assets)
        // 确保在加载完成后生成
        .add_systems(Update, (spawn_and_verify, verify_entities))
        .run();
}
