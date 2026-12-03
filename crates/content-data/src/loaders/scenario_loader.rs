//! 场景领域：`data/scenes/{id}.scene.scn.json`（地图 + 出生点 + 波次编排）。
//!
//! 场景是**纯数据**：引用体素 id 与 NPC id，不构造实体、不依赖运行时组件，
//! 所以放内容数据层。`app-sim` 的 `ArenaPlugin` 读它来决定：
//!
//! - 体素地图用哪张（`voxel`）；
//! - 玩家出生在哪（`player`）；
//! - 敌人波次怎么排（`waves`：每波的 NPC 与出生格）。
//!
//! 文件形态（`meta` + 多个 `scenes` 合并成一个对象，见 `content_asset::compose_scene_file`）：
//!
//! ```json
//! {
//!   "meta": { "id": "forest_clearing" },
//!   "scenes": [
//!     { "name": "Forest Clearing", "voxel": "forest_clearing" },
//!     { "player": { "npc": "player_pyromancer", "at": [3, 12] } },
//!     { "waves": [
//!         { "log": "Wave 1: 2 wolves", "enemies": [
//!             { "npc": "wolf", "at": [18, 3] } ] }
//!     ] }
//!   ]
//! }
//! ```

use std::io;

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, AssetPath, LoadContext};
use bevy::reflect::TypePath;
use serde::Deserialize;

/// 一个出生格：`npc` 是内容 id，`at` 是格子坐标 `[x, y]`。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SpawnSpec {
    /// NPC 内容 id（对应 `data/npcs/{id}.npc.scn.json`）。
    pub npc: String,
    /// 出生格 `[x, y]`。
    pub at: [i32; 2],
    /// 是否 Boss（HUD 显示 Boss 血条；同波通常只应有一个）。
    #[serde(default)]
    pub boss: bool,
}

/// 一波敌人。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WaveSpec {
    /// 进波时的战斗日志文案（空则不写日志）。
    #[serde(default)]
    pub log: String,
    /// 这一波的敌人清单。
    pub enemies: Vec<SpawnSpec>,
}

/// 场景资产：一张地图 + 玩家出生点 + 波次编排。
#[derive(Asset, TypePath, Debug, Clone, Deserialize)]
pub struct ScenarioAsset {
    /// 稳定 id（= 文件名 `{id}.scene.scn.json` 的 `{id}`）。
    pub id: String,
    /// 显示名（日志/结算用）。
    #[serde(default)]
    pub name: String,
    /// 体素地图 id（对应 `data/voxel/{id}.voxel.scn.json`）。
    pub voxel: String,
    /// 玩家出生配置。
    pub player: SpawnSpec,
    /// 波次：按顺序生成，最后一波清空 = CLEAR。
    pub waves: Vec<WaveSpec>,
}

impl ScenarioAsset {
    /// 第 `index` 波（0 起）的敌人生成点。
    pub fn wave(&self, index: usize) -> Option<&WaveSpec> {
        self.waves.get(index)
    }

    /// 总波数。
    pub fn wave_count(&self) -> usize {
        self.waves.len()
    }
}

/// 场景资产 loader：`&["scene.scn.json"]`。
#[derive(TypePath)]
pub struct ScenarioLoader;

impl AssetLoader for ScenarioLoader {
    type Asset = ScenarioAsset;
    type Settings = ();
    type Error = io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let asset: ScenarioAsset =
            content_asset::read_composed_json(load_context, "scenes", "scene.scn.json", reader)
                .await?;
        validate(&asset)?;
        Ok(asset)
    }

    fn extensions(&self) -> &[&str] {
        &["scene.scn.json"]
    }
}

/// 内容校验：id/地图/波次缺失要在加载期报错，而不是运行时静默跳过。
fn validate(asset: &ScenarioAsset) -> io::Result<()> {
    let invalid = |message: String| io::Error::new(io::ErrorKind::InvalidData, message);
    if asset.id.trim().is_empty() {
        return Err(invalid("scenario: id 不能为空".to_string()));
    }
    if asset.voxel.trim().is_empty() {
        return Err(invalid(format!(
            "{}: voxel 不能为空（要指向 data/voxel/{{id}}.voxel.scn.json）",
            asset.id
        )));
    }
    if asset.player.npc.trim().is_empty() {
        return Err(invalid(format!("{}: player.npc 不能为空", asset.id)));
    }
    if asset.waves.is_empty() {
        return Err(invalid(format!("{}: waves 至少要有 1 波", asset.id)));
    }
    for (index, wave) in asset.waves.iter().enumerate() {
        if wave.enemies.is_empty() {
            return Err(invalid(format!(
                "{}: 第 {} 波没有敌人（会导致立即 CLEAR）",
                asset.id,
                index + 1
            )));
        }
        for spawn in &wave.enemies {
            if spawn.npc.trim().is_empty() {
                return Err(invalid(format!(
                    "{}: 第 {} 波有 enemy 缺少 npc",
                    asset.id,
                    index + 1
                )));
            }
        }
    }
    Ok(())
}

/// 转发 `content_asset::scenario_path`：`scenes/{id}.scene.scn.json`。
pub fn scenario_path(id: &str) -> AssetPath<'static> {
    content_asset::scenario_path(id)
}

#[cfg(test)]
mod tests {
    use super::{ScenarioAsset, SpawnSpec, WaveSpec, validate};

    fn sample() -> ScenarioAsset {
        ScenarioAsset {
            id: "demo".to_string(),
            name: "Demo".to_string(),
            voxel: "forest_clearing".to_string(),
            player: SpawnSpec {
                npc: "player_pyromancer".to_string(),
                at: [3, 12],
                boss: false,
            },
            waves: vec![WaveSpec {
                log: "Wave 1".to_string(),
                enemies: vec![SpawnSpec {
                    npc: "wolf".to_string(),
                    at: [18, 3],
                    boss: false,
                }],
            }],
        }
    }

    #[test]
    fn valid_scenario_passes_validation() {
        assert!(validate(&sample()).is_ok());
    }

    #[test]
    fn scenario_without_waves_is_rejected() {
        let mut scenario = sample();
        scenario.waves.clear();
        assert!(validate(&scenario).is_err(), "没有波次会导致立即 CLEAR");
    }

    #[test]
    fn empty_wave_is_rejected() {
        let mut scenario = sample();
        scenario.waves[0].enemies.clear();
        assert!(validate(&scenario).is_err());
    }

    #[test]
    fn scenario_wave_accessor_is_bounded() {
        let scenario = sample();
        assert_eq!(scenario.wave_count(), 1);
        assert!(scenario.wave(0).is_some());
        assert!(scenario.wave(1).is_none());
    }
}
