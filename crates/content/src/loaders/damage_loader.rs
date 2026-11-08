//! 伤害类型领域：`data/damage_types/{id}.damage.scn.json`。
//!
//! 字段规范见 `docs/design/配置化内容层-v1.md` §2.3：
//! `id` / `name` / `power_kind` / `resist_key` / `environmental`。
//!
//! `PowerKind` 是**领域私有 enum**：match 只允许出现在本文件和伤害结算里。
//! 本领域没有跨资产引用，所以 `DamageTypeAsset` 可以整体直接 serde。

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, AssetPath, LoadContext};
use bevy::reflect::TypePath;
use serde::Deserialize;

/// 伤害强度系：决定伤害吃哪一套强度/豁免公式。
///
/// 写在 JSON 里是 `physical` / `spell` / `mind`。
/// 真实/环境伤害（`true`）也必须有强度系字段，数据里填 `physical` 并以
/// `environmental: true` 表示"跳过抗性/走环境管线"，结算侧先看 `environmental`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerKind {
    #[default]
    Physical,
    Spell,
    Mind,
}

/// 伤害类型资产。
#[derive(Asset, TypePath, Debug, Clone, Deserialize)]
pub struct DamageTypeAsset {
    /// 稳定英文 id（= 文件名前缀）。
    pub id: String,
    /// 中文显示名。
    pub name: String,
    /// 强度系（`PowerKind`）。
    pub power_kind: PowerKind,
    /// 抗性字段 key（如 `fire_res`）；`null` = 不吃抗性（真实/环境伤害）。
    #[serde(default)]
    pub resist_key: Option<String>,
    /// 环境伤害：跳过抗性与命中判定，只吃平减/环境管线。
    #[serde(default)]
    pub environmental: bool,
}

impl Default for DamageTypeAsset {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            power_kind: PowerKind::default(),
            resist_key: None,
            environmental: false,
        }
    }
}

/// `data/damage_types/{id}.damage.scn.json` 的 loader（复合扩展名精确匹配）。
#[derive(Debug, TypePath)]
pub struct DamageLoader;

impl AssetLoader for DamageLoader {
    type Asset = DamageTypeAsset;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        _load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        crate::asset::read_json(reader).await
    }

    fn extensions(&self) -> &[&str] {
        &["damage.scn.json"]
    }
}

/// 转发 `crate::asset::damage_path`：`damage_types/{id}.damage.scn.json`。
///
/// 领域内保留同名 helper 方便 effect/talent 等 loader 按领域引用；实际拼路径只有
/// `crate::asset` 一个实现（Lead 统一维护）。
pub fn damage_path(id: &str) -> AssetPath<'static> {
    crate::asset::damage_path(id)
}
