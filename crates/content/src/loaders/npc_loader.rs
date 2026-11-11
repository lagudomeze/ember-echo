//! NPC 场景领域：`data/npcs/{id}.npc.scn.json`（场景型，产出 `ScenePatch`）。
//!
//! 沿用 `crates/test_config` 的「配置 → 私有 enum → Scene → ScenePatch」模式：
//! 顶层是组件指令数组，`NpcComp` 的 match 只允许出现在本文件；每个变体把一种配置
//! 转成实体组件。跨领域引用只登记/加载句柄（talent / ai / object）。
//!
//! 可配置组件走 `SceneComponent`：配置形态（`*Props`）与构建方式（`C::scene`）都定义在
//! 组件自己旁边，本文件的每个变体只有一行分发。含 `Handle` 的组件（`TalentBook` /
//! `AiBrain` / `Loadout`）因为 `Handle` 不是 `Unpin`、拿不到 `bsn!` 的 blanket
//! `Template`，改走 [`insert_component`]；`Name` 与枚举 `Faction` 是外部/枚举类型，
//! 无法 impl `SceneComponent`，保持手写 `bsn!`。

use std::io;

use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, AssetPath, Handle, LoadContext};
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::scene::{
    ResolveContext, ResolveSceneError, ResolvedScene, Scene, SceneDependencies, ScenePatch, bsn,
};
use serde::Deserialize;

use crate::asset::{
    ai_path, insert_component, object_path, read_json, talent_path,
};
use crate::attributes::{self, AttributesProps};
use crate::combat::talent_book::TalentBook;
use crate::components::{
    AiBrain, CombatStats, CombatStatsProps, DamageReduction, Faction, Loadout, Penetrations,
    ReductionEntry, ResistEntry, Resistances,
};
use crate::loaders::ai_loader::AiProfileAsset;
use crate::loaders::object_loader::ObjectAsset;
use crate::loaders::talent_loader::TalentAsset;

/// NPC 资产路径：`npcs/{id}.npc.scn.json`。
pub fn npc_asset_path(id: &str) -> AssetPath<'static> {
    crate::asset::npc_path(id)
}

// ---------------------------------------------------------------------------
// 私有 enum：只属于 NPC 场景领域
// ---------------------------------------------------------------------------

/// 一条 NPC 组件指令。新增一种可配置组件 = 加一个变体（只改本文件）。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
enum NpcComp {
    Name(String),
    Attributes(AttributesProps),
    Faction(FactionProps),
    TalentBook(TalentBookProps),
    AiBrain(AiBrainProps),
    Loadout(LoadoutProps),
    /// M1 战斗数值（字段均可省略，省略项用 `CombatStats::default()`）。
    CombatStats(CombatStatsProps),
    /// `[{ "key": "fire", "percent": 0.2 }]`
    Resistances(Vec<ResistEntry>),
    /// `[{ "key": "fire", "percent": 0.1 }]`
    Penetrations(Vec<ResistEntry>),
    /// `[{ "key": "physical", "value": 2 }]`
    DamageReduction(Vec<ReductionEntry>),
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct FactionProps {
    #[serde(default)]
    kind: Faction,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct TalentBookProps {
    #[serde(default)]
    talents: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct AiBrainProps {
    #[serde(default)]
    profile: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct LoadoutProps {
    #[serde(default)]
    weapon: Option<String>,
    #[serde(default)]
    armor: Option<String>,
    #[serde(default)]
    accessory: Option<String>,
}

// ---------------------------------------------------------------------------
// 私有 enum → Scene
// ---------------------------------------------------------------------------

impl Scene for NpcComp {
    fn resolve(
        self,
        context: &mut ResolveContext<'_>,
        scene: &mut ResolvedScene,
    ) -> Result<(), ResolveSceneError> {
        match self {
            NpcComp::Name(text) => {
                let name = Name::new(text);
                bsn! { name }.resolve(context, scene)
            }
            NpcComp::Attributes(props) => attributes::scene(props).resolve(context, scene),
            NpcComp::Faction(props) => {
                let faction = props.kind;
                bsn! { faction }.resolve(context, scene)
            }
            NpcComp::TalentBook(props) => {
                let handles: Vec<Handle<TalentAsset>> = props
                    .talents
                    .iter()
                    .map(|id| context.assets.load(talent_path(id)))
                    .collect();
                let book = TalentBook::from_handles(handles);
                insert_component(scene, book);
                Ok(())
            }
            NpcComp::AiBrain(props) => {
                let Some(id) = props.profile else {
                    return Ok(());
                };
                let handle = context.assets.load::<AiProfileAsset>(ai_path(&id));
                insert_component(scene, AiBrain { profile: handle });
                Ok(())
            }
            NpcComp::Loadout(props) => {
                let weapon = props
                    .weapon
                    .as_deref()
                    .map(|id| context.assets.load::<ObjectAsset>(object_path(id)));
                let armor = props
                    .armor
                    .as_deref()
                    .map(|id| context.assets.load::<ObjectAsset>(object_path(id)));
                let accessory = props
                    .accessory
                    .as_deref()
                    .map(|id| context.assets.load::<ObjectAsset>(object_path(id)));
                insert_component(
                    scene,
                    Loadout {
                        weapon,
                        armor,
                        accessory,
                    },
                );
                Ok(())
            }
            NpcComp::CombatStats(props) => CombatStats::scene(props).resolve(context, scene),
            NpcComp::Resistances(entries) => Resistances::scene(entries).resolve(context, scene),
            NpcComp::Penetrations(entries) => Penetrations::scene(entries).resolve(context, scene),
            NpcComp::DamageReduction(entries) => {
                DamageReduction::scene(entries).resolve(context, scene)
            }
        }
    }

    fn register_dependencies(&self, dependencies: &mut SceneDependencies) {
        match self {
            NpcComp::TalentBook(props) => {
                for id in &props.talents {
                    dependencies.register::<TalentAsset>(talent_path(id));
                }
            }
            NpcComp::AiBrain(props) => {
                if let Some(id) = &props.profile {
                    dependencies.register::<AiProfileAsset>(ai_path(id));
                }
            }
            NpcComp::Loadout(props) => {
                for id in [&props.weapon, &props.armor, &props.accessory]
                    .into_iter()
                    .flatten()
                {
                    dependencies.register::<ObjectAsset>(object_path(id));
                }
            }
            NpcComp::Name(_)
            | NpcComp::Attributes(_)
            | NpcComp::Faction(_)
            | NpcComp::CombatStats(_)
            | NpcComp::Resistances(_)
            | NpcComp::Penetrations(_)
            | NpcComp::DamageReduction(_) => {}
        }
    }
}

// ---------------------------------------------------------------------------
// loader
// ---------------------------------------------------------------------------

/// NPC 场景 loader：产出 `ScenePatch`，用 `ScenePatchInstance(handle)` 生成实体。
#[derive(TypePath)]
pub struct NpcSceneLoader;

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
        let file: crate::asset::SceneFile = read_json(reader).await?;
        let (includes, entries) = crate::asset::split_includes(&file, "npcs", "npc.scn.json")?;
        let components: Vec<NpcComp> = entries
            .iter()
            .map(|value| serde_json::from_value(value.clone()))
            .collect::<Result<_, _>>()
            .map_err(crate::asset::invalid_data)?;
        // 框架组件：所有 NPC 都自动带
        // - `Effects`（效果列表，关系目标）与 `Facing`（朝向）；
        // - 生命/耐力/法力三个池（上限由主属性派生，配置不写）。
        // 配置只描述内容，不重复写基础设施。
        let effects = crate::effects::Effects::default();
        let facing = crate::components::Facing::default();
        let regen = crate::components::ResourceRegen::default();
        Ok(ScenePatch::load_with(
            load_context,
            (
                // include 的场景先落地，自己的组件最后覆盖。
                crate::asset::MergeIntoEntity {
                    includes,
                    units: components,
                },
                crate::asset::component_scene(effects),
                crate::asset::component_scene(facing),
                crate::asset::component_scene(regen),
                crate::asset::bundle_scene(crate::vitals::bundle()),
            ),
        ))
    }

    fn extensions(&self) -> &[&str] {
        &["npc.scn.json"]
    }
}
