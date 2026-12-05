//! NPC 场景领域：`data/npcs/{id}.npc.scn.json`（场景型，产出 `ScenePatch`）。
//!
//! 沿用 `crates/test_config` 的「配置 → 私有 enum → Scene → ScenePatch」模式：
//! 顶层是组件指令数组，`NpcComp` 的 match 只允许出现在本文件；每个变体把一种配置
//! 转成实体组件。跨领域引用只登记/加载句柄（talent / ai / object）。
//!
//! 可配置组件走 `SceneComponent`：配置形态（`*Props`）与构建方式（`C::scene`）都定义在
//! 组件自己旁边，本文件的每个变体只有一行分发。含 `Handle` 的组件（`TalentLoadout` /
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

use crate::loaders::ai_loader::AiProfileAsset;
use crate::loaders::object_loader::ObjectAsset;
use combat_rules::attributes::{self, AttributesProps};
use combat_rules::combat::lethal_save::LethalSave;
use combat_rules::combat::plates::{ArmorPlates, Plate};
use combat_rules::combat::talent_instance::TalentLoadout;
use combat_rules::components::{
    AiBrain, CombatStats, CombatStatsProps, DamageReduction, Faction, Loadout, Penetrations,
    ReductionEntry, ResistEntry, Resistances,
};
use combat_rules::skill::trigger::{
    TriggerAction, TriggerEvent, TriggerSpec, TriggerState, TriggerTarget, Triggers,
};
use content_asset::{ai_path, effect_path, insert_component, object_path, read_json, talent_path};
use content_data::loaders::effect_loader::EffectAsset;

/// NPC 资产路径：`npcs/{id}.npc.scn.json`。
pub fn npc_asset_path(id: &str) -> AssetPath<'static> {
    content_asset::npc_path(id)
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
    TalentBook(TalentLoadoutProps),
    AiBrain(AiBrainProps),
    Loadout(LoadoutProps),
    /// M1 战斗数值（字段均可省略，省略项用 `CombatStats::default()`）。
    CombatStats(CombatStatsProps),
    /// `[{ "key": "fire", "percent": 0.2 }]`
    Resistances(Vec<ResistEntry>),
    /// 被动触发（`on`: hit/miss/kill；`effect` 施加 / `remove` 移除）。
    Triggers(Vec<TriggerProps>),
    /// 九命：致命伤害拦截一次（`{ "min_hp": 1, "max_hp": 4 }`）。
    LethalSave(LethalSaveProps),
    /// 部位护甲：`[{ "name": "盾牌", "hp": 20, "break_effect": "sunder", "break_stacks": 2 }]`
    ArmorPlates(Vec<PlateProps>),
    /// `[{ "key": "fire", "percent": 0.1 }]`
    Penetrations(Vec<ResistEntry>),
    /// `[{ "key": "physical", "value": 2 }]`
    DamageReduction(Vec<ReductionEntry>),
}

/// 一条部位护甲配置。
#[derive(Debug, Clone, Deserialize)]
struct PlateProps {
    /// 部位名（中文，表现层映射 ASCII）。
    name: String,
    /// 耐久（必须 > 0）。
    hp: i32,
    /// 破碎时施加的效果 id（可选）。
    #[serde(default)]
    break_effect: Option<String>,
    /// 破碎时施加的层数（缺省 1）。
    #[serde(default = "default_break_stacks")]
    break_stacks: u8,
    /// 破碎时给击败者的额外金币（缺省 0）。
    #[serde(default)]
    break_gold: i32,
    /// 覆盖方向：`front`（只挡正面，盾牌）/ `back` / `all`（缺省）。
    #[serde(default)]
    side: PlateSideProps,
}

/// 护甲板覆盖方向（JSON 形态；未知值在反序列化时报错）。
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PlateSideProps {
    Front,
    Back,
    #[default]
    All,
}

fn default_break_stacks() -> u8 {
    1
}

/// 九命配置（缺省 1..=4）。
#[derive(Debug, Clone, Copy, Default, Deserialize)]
struct LethalSaveProps {
    #[serde(default = "default_save_min")]
    min_hp: i32,
    #[serde(default = "default_save_max")]
    max_hp: i32,
}

fn default_save_min() -> i32 {
    1
}

fn default_save_max() -> i32 {
    4
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct FactionProps {
    #[serde(default)]
    kind: Faction,
}

/// 一条被动触发配置（JSON 形态）。
#[derive(Debug, Clone, Deserialize)]
struct TriggerProps {
    on: TriggerEventProps,
    /// 施加的效果 id（与 `remove` 二选一）。
    #[serde(default)]
    effect: Option<String>,
    /// 移除的效果 id。
    #[serde(default)]
    remove: Option<String>,
    #[serde(default)]
    target: TriggerTargetProps,
    /// 只认直接攻击（忽略 DoT/环境）。
    #[serde(default)]
    direct_only: bool,
    /// 同一目标只触发一次。
    #[serde(default)]
    once_per_target: bool,
    /// 内置 CD（秒）。
    #[serde(default)]
    internal_cooldown: f32,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum TriggerEventProps {
    Hit,
    Miss,
    Kill,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum TriggerTargetProps {
    #[default]
    SelfUnit,
    Other,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct TalentLoadoutProps {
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

            NpcComp::LethalSave(props) => {
                insert_component(scene, LethalSave::new(props.min_hp, props.max_hp));
                Ok(())
            }
            NpcComp::ArmorPlates(props) => {
                let plates = props
                    .into_iter()
                    .map(|plate| {
                        let break_effect = plate
                            .break_effect
                            .as_deref()
                            .map(|id| context.assets.load::<EffectAsset>(effect_path(id)));
                        let side = match plate.side {
                            PlateSideProps::Front => combat_rules::combat::plates::PlateSide::Front,
                            PlateSideProps::Back => combat_rules::combat::plates::PlateSide::Back,
                            PlateSideProps::All => combat_rules::combat::plates::PlateSide::All,
                        };
                        Plate::with_gold(
                            plate.name,
                            plate.hp,
                            break_effect,
                            plate.break_stacks,
                            plate.break_gold,
                        )
                        .with_side(side)
                    })
                    .collect();
                insert_component(scene, ArmorPlates::new(plates));
                Ok(())
            }
            NpcComp::Triggers(props) => {
                let mut specs = Vec::with_capacity(props.len());
                for trigger in &props {
                    let action = match (&trigger.effect, &trigger.remove) {
                        (Some(id), _) => TriggerAction::Apply(context.assets.load(effect_path(id))),
                        (None, Some(id)) => {
                            TriggerAction::Remove(context.assets.load(effect_path(id)))
                        }
                        (None, None) => continue,
                    };
                    let event = match trigger.on {
                        TriggerEventProps::Hit => TriggerEvent::Hit,
                        TriggerEventProps::Miss => TriggerEvent::Miss,
                        TriggerEventProps::Kill => TriggerEvent::Kill,
                    };
                    let target = match trigger.target {
                        TriggerTargetProps::SelfUnit => TriggerTarget::SelfUnit,
                        TriggerTargetProps::Other => TriggerTarget::Other,
                    };
                    specs.push(TriggerSpec {
                        event,
                        action,
                        target,
                        direct_only: trigger.direct_only,
                        once_per_target: trigger.once_per_target,
                        internal_cooldown: trigger.internal_cooldown,
                    });
                }
                insert_component(scene, Triggers::new(specs));
                insert_component(scene, TriggerState::default());
                Ok(())
            }
            NpcComp::TalentBook(props) => {
                let handles: Vec<Handle<ScenePatch>> = props
                    .talents
                    .iter()
                    .map(|id| context.assets.load(talent_path(id)))
                    .collect();
                insert_component(scene, TalentLoadout(handles));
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
                        offhand: None,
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
                    dependencies.register::<ScenePatch>(talent_path(id));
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
            NpcComp::Triggers(props) => {
                for trigger in props {
                    for id in [&trigger.effect, &trigger.remove].into_iter().flatten() {
                        dependencies.register::<EffectAsset>(effect_path(id));
                    }
                }
            }
            NpcComp::Name(_)
            | NpcComp::Attributes(_)
            | NpcComp::Faction(_)
            | NpcComp::CombatStats(_)
            | NpcComp::Resistances(_)
            | NpcComp::Penetrations(_)
            | NpcComp::DamageReduction(_)
            | NpcComp::LethalSave(_) => {}
            NpcComp::ArmorPlates(plates) => {
                for plate in plates {
                    if let Some(effect) = &plate.break_effect {
                        dependencies.register::<EffectAsset>(effect_path(effect));
                    }
                }
            }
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
        let file: content_asset::SceneFile = read_json(reader).await?;
        let (includes, entries) = content_asset::split_includes(&file, "npcs", "npc.scn.json")?;
        let components: Vec<NpcComp> = entries
            .iter()
            .map(|value| serde_json::from_value(value.clone()))
            .collect::<Result<_, _>>()
            .map_err(content_asset::invalid_data)?;
        // 框架组件：所有 NPC 都自动带
        // - `Effects`（效果列表，关系目标）与 `Facing`（朝向）；
        // - 生命/耐力/法力三个池（上限由主属性派生，配置不写）。
        // 配置只描述内容，不重复写基础设施。
        let effects = combat_rules::effects::Effects::default();
        let facing = combat_rules::components::Facing::default();
        let regen = combat_rules::components::ResourceRegen::default();
        Ok(ScenePatch::load_with(
            load_context,
            (
                // include 的场景先落地，自己的组件最后覆盖。
                content_asset::MergeIntoEntity {
                    includes,
                    units: components,
                },
                content_asset::component_scene(effects),
                content_asset::component_scene(facing),
                content_asset::component_scene(regen),
                content_asset::bundle_scene(combat_rules::vitals::bundle()),
            ),
        ))
    }

    fn extensions(&self) -> &[&str] {
        &["npc.scn.json"]
    }
}
