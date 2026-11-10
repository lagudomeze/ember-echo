//! `unit` 领域：示例组件 + 私有指令 enum。
//!
//! 这里刻意覆盖几种不同的指令形态：
//!
//! | 指令 | 特点 |
//! |---|---|
//! | `health` | 一条指令 → 一个组件，且字段由 props 派生（`current = max`） |
//! | `attributes` | **一条指令 → 三个组件**（力量/敏捷/体质） |
//! | `speed` | 最简：元组结构体 |
//! | `mana` | 最简，用来演示"被后声明的覆盖" |
//! | `name` | 含 `String` 的组件 |
//! | `faction` | 含枚举的组件 |

use bevy::asset::AssetLoader;
use bevy::prelude::*;
use bevy::scene::{
    ResolveContext, ResolveSceneError, Scene, SceneComponent, SceneDependencies, bsn,
};
use serde::Deserialize;

use crate::asset::{AssetType, SceneDomain};

// ---------------------------------------------------------------------------
// health：一条指令 → 一个组件，派生字段
// ---------------------------------------------------------------------------

#[derive(Default, SceneComponent, Debug, Clone, Copy)]
#[scene(HealthProps)]
pub(crate) struct Health;

/// 真正挂在实体上的组件（`SceneComponent` 的描述符本身不进实体）。
#[derive(Component, Default, Debug, Clone, Copy)]
pub(crate) struct HealthValue {
    pub(crate) max: f32,
    pub(crate) current: f32,
}

#[derive(Deserialize, Default, Debug, Clone, Copy)]
pub(crate) struct HealthProps {
    pub(crate) max: f32,
}

impl Health {
    fn scene(props: HealthProps) -> impl Scene {
        // 配置只写 max，current 由构造补齐。
        let value = HealthValue {
            max: props.max,
            current: props.max,
        };
        bsn! { value }
    }
}

// ---------------------------------------------------------------------------
// attributes：一条指令 → 三个组件
// ---------------------------------------------------------------------------

#[derive(Default, SceneComponent, Debug, Clone, Copy)]
#[scene(AttributesProps)]
pub(crate) struct Attributes;

#[derive(Component, Default, Debug, Clone, Copy, PartialEq)]
pub(crate) struct Strength(pub(crate) f32);
#[derive(Component, Default, Debug, Clone, Copy, PartialEq)]
pub(crate) struct Dexterity(pub(crate) f32);
#[derive(Component, Default, Debug, Clone, Copy, PartialEq)]
pub(crate) struct Constitution(pub(crate) f32);

#[derive(Deserialize, Default, Debug, Clone, Copy)]
pub(crate) struct AttributesProps {
    pub(crate) strength: f32,
    pub(crate) dexterity: f32,
    pub(crate) constitution: f32,
}

impl Attributes {
    fn scene(props: AttributesProps) -> impl Scene {
        // `bsn!` 的参数要先落成局部变量，不能直接写字段访问。
        let strength = props.strength;
        let dexterity = props.dexterity;
        let constitution = props.constitution;
        (
            bsn! { Strength(strength) },
            bsn! { Dexterity(dexterity) },
            bsn! { Constitution(constitution) },
        )
    }
}

// ---------------------------------------------------------------------------
// speed / mana：最简形态
// ---------------------------------------------------------------------------

#[derive(Default, SceneComponent, Debug, Clone, Copy)]
#[scene(SpeedProps)]
pub(crate) struct Speed;

#[derive(Component, Default, Debug, Clone, Copy, PartialEq)]
pub(crate) struct Valo(pub(crate) f32);

#[derive(Deserialize, Default, Debug, Clone, Copy)]
pub(crate) struct SpeedProps {
    pub(crate) val: f32,
}

impl Speed {
    fn scene(props: SpeedProps) -> impl Scene {
        let value = Valo(props.val);
        bsn! { value }
    }
}

#[derive(Default, SceneComponent, Debug, Clone, Copy)]
#[scene(ManaProps)]
pub(crate) struct Mana;

#[derive(Component, Default, Debug, Clone, Copy, PartialEq)]
pub(crate) struct ManaValue(pub(crate) f32);

#[derive(Deserialize, Default, Debug, Clone, Copy)]
pub(crate) struct ManaProps {
    pub(crate) max: f32,
}

impl Mana {
    fn scene(props: ManaProps) -> impl Scene {
        let value = ManaValue(props.max);
        bsn! { value }
    }
}

// ---------------------------------------------------------------------------
// name：含 String 的组件
// ---------------------------------------------------------------------------

#[derive(Default, SceneComponent, Debug, Clone)]
#[scene(NameProps)]
pub(crate) struct NameComp;

#[derive(Component, Default, Debug, Clone, PartialEq)]
pub(crate) struct DisplayName(pub(crate) String);

#[derive(Deserialize, Default, Debug, Clone)]
pub(crate) struct NameProps {
    pub(crate) text: String,
}

impl NameComp {
    fn scene(props: NameProps) -> impl Scene {
        let value = DisplayName(props.text);
        bsn! { value }
    }
}

// ---------------------------------------------------------------------------
// faction：含枚举的组件
// ---------------------------------------------------------------------------

#[derive(Component, Default, Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Faction {
    #[default]
    Player,
    Hostile,
}

#[derive(Default, Debug, Clone, Copy, Deserialize)]
pub(crate) struct FactionProps {
    pub(crate) kind: Faction,
}

#[derive(Default, SceneComponent, Debug, Clone, Copy)]
#[scene(FactionProps)]
pub(crate) struct FactionComp;

impl FactionComp {
    fn scene(props: FactionProps) -> impl Scene {
        let value = props.kind;
        bsn! { value }
    }
}

// ---------------------------------------------------------------------------
// 领域指令 enum（只包含本领域的组件）
// ---------------------------------------------------------------------------

/// 领域私有 enum：`include` 不在这里——它在类型化之前已被展开掉。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum UnitComp {
    Health(HealthProps),
    Attributes(AttributesProps),
    Speed(SpeedProps),
    Mana(ManaProps),
    Name(NameProps),
    Faction(FactionProps),
}

impl Scene for UnitComp {
    fn resolve(
        self,
        context: &mut ResolveContext<'_>,
        scene: &mut bevy::scene::ResolvedScene,
    ) -> Result<(), ResolveSceneError> {
        match self {
            Self::Health(props) => Health::scene(props).resolve(context, scene),
            Self::Attributes(props) => Attributes::scene(props).resolve(context, scene),
            Self::Speed(props) => Speed::scene(props).resolve(context, scene),
            Self::Mana(props) => Mana::scene(props).resolve(context, scene),
            Self::Name(props) => NameComp::scene(props).resolve(context, scene),
            Self::Faction(props) => FactionComp::scene(props).resolve(context, scene),
        }
    }

    fn register_dependencies(&self, dependencies: &mut SceneDependencies) {
        match self {
            Self::Health(props) => Health::scene(*props).register_dependencies(dependencies),
            Self::Attributes(props) => {
                Attributes::scene(*props).register_dependencies(dependencies);
            }
            Self::Speed(props) => Speed::scene(*props).register_dependencies(dependencies),
            Self::Mana(props) => Mana::scene(*props).register_dependencies(dependencies),
            Self::Name(props) => NameComp::scene(props.clone()).register_dependencies(dependencies),
            Self::Faction(props) => {
                FactionComp::scene(*props).register_dependencies(dependencies);
            }
        }
    }
}

impl SceneDomain for UnitComp {
    const TYPE: AssetType = AssetType::Unit;
}

/// `units/{id}.unit.scn.json` 的 loader。
const EXTENSIONS: [&str; 1] = [AssetType::Unit.suffix()];
#[derive(Default, TypePath)]
pub(crate) struct UnitLoader;

impl AssetLoader for UnitLoader {
    type Asset = crate::asset::SceneAsset;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(
        &self,
        reader: &mut dyn bevy::asset::io::Reader,
        _settings: &Self::Settings,
        load_context: &mut bevy::asset::LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        crate::asset::load_domain::<UnitComp>(load_context, reader).await
    }

    fn extensions(&self) -> &[&str] {
        &EXTENSIONS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn deserialize_all(scenes: &[Value]) -> Result<Vec<UnitComp>, serde_json::Error> {
        scenes
            .iter()
            .map(|value| serde_json::from_value(value.clone()))
            .collect()
    }

    #[test]
    fn every_directive_deserializes() {
        let scenes = vec![
            json!({ "health": { "max": 100.0 } }),
            json!({ "attributes": { "strength": 1.0, "dexterity": 2.0, "constitution": 3.0 } }),
            json!({ "speed": { "val": 250.0 } }),
            json!({ "mana": { "max": 80.0 } }),
            json!({ "name": { "text": "狼" } }),
            json!({ "faction": { "kind": "hostile" } }),
        ];
        let units = deserialize_all(&scenes).expect("六种指令都应可解析");
        assert_eq!(units.len(), 6);
        assert!(matches!(units[0], UnitComp::Health(_)));
        assert!(matches!(units[1], UnitComp::Attributes(_)));
        assert!(matches!(units[5], UnitComp::Faction(_)));
    }

    #[test]
    fn unknown_directive_is_rejected() {
        let error =
            deserialize_all(&[json!({ "teleport": { "x": 1 } })]).expect_err("未知指令应失败");
        assert!(error.to_string().contains("teleport"), "实际：{error}");
    }

    #[test]
    fn extends_is_not_a_domain_variant() {
        // `extends` 是信封字段，不进 `scenes`；写进 scenes 会被当成未知指令。
        let error = deserialize_all(&[json!({ "extends": { "type": "unit", "id": "x" } })])
            .expect_err("extends 不应进入领域 enum");
        assert!(error.to_string().contains("extends"), "实际：{error}");
    }
}
