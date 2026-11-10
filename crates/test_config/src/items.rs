//! `item` 领域：第二个领域，用来验证"每个 loader 只认识自己的组件"。
//!
//! 与 `unit` 领域完全平行：自己的后缀、自己的目录、自己的指令 enum。
//! `unit` 文件 include 一个 `item` 会在解析期被拒绝（见 `asset.rs` 的测试）。

use bevy::asset::AssetLoader;
use bevy::prelude::*;
use bevy::scene::{
    ResolveContext, ResolveSceneError, Scene, SceneComponent, SceneDependencies, bsn,
};
use serde::Deserialize;

use crate::asset::{AssetType, SceneDomain};

#[derive(Default, SceneComponent, Debug, Clone, Copy)]
#[scene(DamageProps)]
pub(crate) struct Damage;

#[derive(Component, Default, Debug, Clone, Copy, PartialEq)]
pub(crate) struct ItemDamage(pub(crate) i32);

#[derive(Deserialize, Default, Debug, Clone, Copy)]
pub(crate) struct DamageProps {
    pub(crate) base: i32,
}

impl Damage {
    fn scene(props: DamageProps) -> impl Scene {
        let value = ItemDamage(props.base);
        bsn! { value }
    }
}

#[derive(Default, SceneComponent, Debug, Clone)]
#[scene(SlotProps)]
pub(crate) struct SlotComp;

#[derive(Component, Default, Debug, Clone, PartialEq)]
pub(crate) struct ItemSlot(pub(crate) String);

#[derive(Deserialize, Default, Debug, Clone)]
pub(crate) struct SlotProps {
    pub(crate) slot: String,
}

impl SlotComp {
    fn scene(props: SlotProps) -> impl Scene {
        let value = ItemSlot(props.slot);
        bsn! { value }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ItemComp {
    Damage(DamageProps),
    Slot(SlotProps),
}

impl Scene for ItemComp {
    fn resolve(
        self,
        context: &mut ResolveContext<'_>,
        scene: &mut bevy::scene::ResolvedScene,
    ) -> Result<(), ResolveSceneError> {
        match self {
            Self::Damage(props) => Damage::scene(props).resolve(context, scene),
            Self::Slot(props) => SlotComp::scene(props).resolve(context, scene),
        }
    }

    fn register_dependencies(&self, dependencies: &mut SceneDependencies) {
        match self {
            Self::Damage(props) => Damage::scene(*props).register_dependencies(dependencies),
            Self::Slot(props) => SlotComp::scene(props.clone()).register_dependencies(dependencies),
        }
    }
}

impl SceneDomain for ItemComp {
    const TYPE: AssetType = AssetType::Item;
}

/// `items/{id}.item.scn.json` 的 loader。
const EXTENSIONS: [&str; 1] = [AssetType::Item.suffix()];
#[derive(Default, TypePath)]
pub(crate) struct ItemLoader;

impl AssetLoader for ItemLoader {
    type Asset = crate::asset::SceneAsset;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(
        &self,
        reader: &mut dyn bevy::asset::io::Reader,
        _settings: &Self::Settings,
        load_context: &mut bevy::asset::LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        crate::asset::load_domain::<ItemComp>(load_context, reader).await
    }

    fn extensions(&self) -> &[&str] {
        &EXTENSIONS
    }
}
