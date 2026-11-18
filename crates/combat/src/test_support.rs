//! 测试用的 App 与 JSON 资产加载器。

use std::marker::PhantomData;

use bevy_app::{App, TaskPoolPlugin};
use bevy_asset::io::Reader;
use bevy_asset::{
    Asset, AssetApp, AssetLoader, AssetPlugin, AssetServer, AsyncReadExt, Handle, LoadContext,
};
use bevy_reflect::TypePath;
use bevy_scene::ScenePlugin;
use recompute::NoParams;
use serde::de::DeserializeOwned;

use crate::derived::DerivedParams;
use crate::pools::VitalsParams;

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

/// 带资源根、场景插件和参数资产加载器的测试 App。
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
pub fn load<'a, T: Asset>(app: &'a mut App, path: &'static str) -> Handle<T> {
    let server = app.world().resource::<AssetServer>().clone();
    let handle = server.load(path);
    while !server.is_loaded(&handle) {
        app.update();
    }
    handle
}
