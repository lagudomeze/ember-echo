//! 集成测试共享夹具：无头 App（资源根 + 场景插件 + JSON loader）与固定时钟。
//!
//! 放在 `tests/common/` 是 Rust 的标准做法：`tests/` 下每个 `.rs` 是独立的
//! 测试二进制，共享代码放子模块（`mod common;`），不会被当成测试本身编译。
//!
//! 每个测试二进制只用到其中一个子集，未用到的函数在别的二进制里是预期的；
//! 逐函数加 `#[expect(dead_code)]` 会把“谁用了谁”写死在共享文件里，所以这里
//! 只对**测试夹具**统一放行（`src/` 里的生产代码仍然禁止 `#[allow]`）。
#![allow(dead_code, reason = "集成测试共享夹具，按测试二进制取子集使用")]

use std::marker::PhantomData;
use std::time::Duration;

use bevy_app::{App, TaskPoolPlugin};
use bevy_asset::io::Reader;
use bevy_asset::{
    Asset, AssetApp, AssetLoader, AssetPlugin, AssetServer, AsyncReadExt, Handle, LoadContext,
};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::Schedule;
use bevy_reflect::TypePath;
use bevy_scene::ScenePlugin;
use bevy_time::{Fixed, Time};
use combat::{DerivedParams, VitalsParams};
use recompute::NoParams;
use serde::de::DeserializeOwned;

const ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");

#[derive(TypePath)]
struct JsonLoader<T>(PhantomData<T>);

impl<T> AssetLoader for JsonLoader<T>
where
    T: Asset + DeserializeOwned,
{
    type Asset = T;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        _load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut text = String::new();
        reader.read_to_string(&mut text).await?;
        serde_json::from_str(&text)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    }

    fn extensions(&self) -> &[&str] {
        &["json"]
    }
}

/// 带资源根、场景插件和参数资产加载器的无头 App。
pub fn app() -> App {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        AssetPlugin {
            file_path: ASSETS.to_string(),
            ..Default::default()
        },
        ScenePlugin,
    ));
    app.init_asset::<NoParams>();
    app.init_asset::<VitalsParams>()
        .register_asset_loader(JsonLoader::<VitalsParams>(PhantomData));
    app.init_asset::<DerivedParams>()
        .register_asset_loader(JsonLoader::<DerivedParams>(PhantomData));
    app.finish();
    app.cleanup();
    app
}

/// 加载资产并推进 App 直到就绪。
pub fn load<T: Asset>(app: &mut App, path: &'static str) -> Handle<T> {
    let server = app.world().resource::<AssetServer>().clone();
    let handle = server.load(path);
    while !server.is_loaded(&handle) {
        app.update();
    }
    handle
}

/// 测试用固定时钟：项目约定 60Hz（Bevy 默认 64Hz，不符合
/// `docs/design/调度与暂停规范-v1.md`）。
pub fn fixed_time() -> Time<Fixed> {
    Time::<Fixed>::from_hz(60.0)
}

/// 手动推进固定时钟；生产由 `FixedMainLoop` 按 timestep 推进，测试才直接推。
pub fn advance(world: &mut World, delta: Duration) {
    world.resource_mut::<Time<Fixed>>().advance_by(delta);
}

/// 推进一步固定步（一个 timestep）再跑一遍 schedule。
pub fn step(world: &mut World, schedule: &mut Schedule) {
    let timestep = world.resource::<Time<Fixed>>().timestep();
    advance(world, timestep);
    schedule.run(world);
}
