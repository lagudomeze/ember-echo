//! NPC 场景领域：`data/npcs/{id}.npc.scn.json`（场景型，产出 `ScenePatch`）。
//!
//! 沿用 `crates/test_config` 的「配置 → 私有 enum → Scene → ScenePatch」模式：
//! 顶层是组件指令数组，`NpcComp` 的 match 只允许出现在本文件；每个变体把一种配置
//! 转成实体组件。跨领域引用只登记/加载句柄（talent / ai / object）。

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
    SceneComponents, ai_path, insert_component, object_path, read_json, talent_path,
};
use crate::combat::talent_book::TalentBook;
use crate::components::{
    AiBrain, Attributes, CasterResources, CombatStats, DamageReduction, Faction, Health, Loadout,
    Penetrations, ReductionEntry, ResistEntry, Resistances,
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
    Health(HealthProps),
    Attributes(AttributesProps),
    Faction(FactionProps),
    TalentBook(TalentBookProps),
    AiBrain(AiBrainProps),
    Loadout(LoadoutProps),
    CasterResources(CasterResourcesProps),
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
struct HealthProps {
    #[serde(default = "default_max")]
    max: i32,
}

fn default_max() -> i32 {
    1
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct AttributesProps {
    #[serde(default = "default_level")]
    level: u32,
    #[serde(default = "default_attribute")]
    strength: i32,
    #[serde(default = "default_attribute")]
    dexterity: i32,
    #[serde(default = "default_attribute")]
    constitution: i32,
    #[serde(default = "default_attribute")]
    willpower: i32,
}

fn default_level() -> u32 {
    1
}

fn default_attribute() -> i32 {
    10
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

#[derive(Debug, Clone, Copy, Deserialize)]
struct CasterResourcesProps {
    #[serde(default)]
    max_mana: i32,
    #[serde(default)]
    max_stamina: i32,
}

/// M1 战斗数值；未写的字段用默认值（不写 0，避免"忘了写"变成无属性木桩）。
#[derive(Debug, Clone, Copy, Deserialize, Default)]
#[serde(default)]
struct CombatStatsProps {
    accuracy: Option<i32>,
    evasion: Option<i32>,
    physical_power: Option<i32>,
    spell_power: Option<i32>,
    mind_power: Option<i32>,
    physical_save: Option<i32>,
    spell_save: Option<i32>,
    mind_save: Option<i32>,
    armor: Option<i32>,
    armor_pen: Option<i32>,
    hardiness: Option<f32>,
    crit_chance: Option<f32>,
    crit_mult: Option<f32>,
    speed: Option<f32>,
}

impl CombatStatsProps {
    fn build(self) -> CombatStats {
        let default = CombatStats::default();
        CombatStats {
            accuracy: self.accuracy.unwrap_or(default.accuracy),
            evasion: self.evasion.unwrap_or(default.evasion),
            physical_power: self.physical_power.unwrap_or(default.physical_power),
            spell_power: self.spell_power.unwrap_or(default.spell_power),
            mind_power: self.mind_power.unwrap_or(default.mind_power),
            physical_save: self.physical_save.unwrap_or(default.physical_save),
            spell_save: self.spell_save.unwrap_or(default.spell_save),
            mind_save: self.mind_save.unwrap_or(default.mind_save),
            armor: self.armor.unwrap_or(default.armor),
            armor_pen: self.armor_pen.unwrap_or(default.armor_pen),
            hardiness: self.hardiness.unwrap_or(default.hardiness),
            crit_chance: self.crit_chance.unwrap_or(default.crit_chance),
            crit_mult: self.crit_mult.unwrap_or(default.crit_mult),
            speed: self.speed.unwrap_or(default.speed),
        }
    }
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
            NpcComp::Health(props) => {
                let health = Health::new(props.max);
                bsn! { health }.resolve(context, scene)
            }
            NpcComp::Attributes(props) => {
                let attributes = Attributes {
                    level: props.level,
                    strength: props.strength,
                    dexterity: props.dexterity,
                    constitution: props.constitution,
                    willpower: props.willpower,
                };
                bsn! { attributes }.resolve(context, scene)
            }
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
            NpcComp::CasterResources(props) => {
                let resources = CasterResources::new(props.max_mana, props.max_stamina);
                bsn! { resources }.resolve(context, scene)
            }
            NpcComp::CombatStats(props) => {
                insert_component(scene, props.build());
                Ok(())
            }
            NpcComp::Resistances(entries) => {
                insert_component(scene, Resistances { entries });
                Ok(())
            }
            NpcComp::Penetrations(entries) => {
                insert_component(scene, Penetrations { entries });
                Ok(())
            }
            NpcComp::DamageReduction(entries) => {
                insert_component(scene, DamageReduction { entries });
                Ok(())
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
            | NpcComp::Health(_)
            | NpcComp::Attributes(_)
            | NpcComp::Faction(_)
            | NpcComp::CasterResources(_)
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
        let components: Vec<NpcComp> = read_json(reader).await?;
        // 框架组件：所有 NPC 都自动带 `StatusEffects`（效果落点）与 `Facing`（朝向），
        // 配置只描述内容，不重复写基础设施。
        let status_effects = crate::components::StatusEffects::default();
        let facing = crate::components::Facing::default();
        Ok(ScenePatch::load_with(
            load_context,
            (
                crate::asset::component_scene(status_effects),
                crate::asset::component_scene(facing),
                SceneComponents(components),
            ),
        ))
    }

    fn extensions(&self) -> &[&str] {
        &["npc.scn.json"]
    }
}
