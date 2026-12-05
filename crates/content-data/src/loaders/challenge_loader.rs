//! 挑战词条领域：`data/challenges/{id}.challenge.scn.json`（全局增益/代价，开局选中生效）。
//!
//! 词条不写代码分支：只描述数值杠杆（玩家伤害/生命倍率、敌人生命/伤害倍率、
//! 每波额外敌人、金币倍率、结算余烬加成），由 app-sim 在开局统一装配。

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, LoadContext};
use bevy::reflect::TypePath;
use serde::Deserialize;

/// 挑战词条资产。
#[derive(Asset, TypePath, Debug, Clone, PartialEq)]
pub struct ChallengeAsset {
    /// 稳定英文 id（= 文件名前缀）。
    pub id: String,
    /// 中文显示名。
    pub name: String,
    /// 一句话描述（HUD/日志）。
    pub description: String,
    /// 玩家伤害倍率（1.0 = 不变）。
    pub player_damage_mult: f32,
    /// 玩家生命倍率（1.0 = 不变）。
    pub player_hp_mult: f32,
    /// 敌人生命倍率。
    pub enemy_hp_mult: f32,
    /// 敌人伤害倍率。
    pub enemy_damage_mult: f32,
    /// 每波额外敌人数量。
    pub extra_enemies: u8,
    /// 击杀金币倍率。
    pub gold_mult: f32,
    /// 结算余烬加成（0.25 = +25%）。
    pub ember_bonus: f32,
    /// 额外精英化概率（0..=1；每波普通敌人按此概率获得精英词缀）。
    pub elite_chance: f32,
    /// 禁用主动药水（`--challenge potion_ban`）。
    pub no_potions: bool,
}

impl Default for ChallengeAsset {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            description: String::new(),
            player_damage_mult: 1.0,
            player_hp_mult: 1.0,
            enemy_hp_mult: 1.0,
            enemy_damage_mult: 1.0,
            extra_enemies: 0,
            gold_mult: 1.0,
            ember_bonus: 0.0,
            elite_chance: 0.0,
            no_potions: false,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ChallengeFile {
    behavior: Option<Group>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Group {
    description: String,
    player_damage_mult: f32,
    player_hp_mult: f32,
    enemy_hp_mult: f32,
    enemy_damage_mult: f32,
    extra_enemies: u8,
    gold_mult: f32,
    ember_bonus: f32,
    elite_chance: f32,
    no_potions: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ChallengeMeta {
    id: String,
    name: String,
}

fn mult(value: f32) -> f32 {
    if value <= 0.0 { 1.0 } else { value }
}

impl ChallengeFile {
    fn build(self, meta: ChallengeMeta) -> ChallengeAsset {
        let group = self.behavior.unwrap_or_default();
        ChallengeAsset {
            id: meta.id,
            name: meta.name,
            description: group.description,
            player_damage_mult: mult(group.player_damage_mult),
            player_hp_mult: mult(group.player_hp_mult),
            enemy_hp_mult: mult(group.enemy_hp_mult),
            enemy_damage_mult: mult(group.enemy_damage_mult),
            extra_enemies: group.extra_enemies,
            gold_mult: mult(group.gold_mult),
            ember_bonus: group.ember_bonus.max(0.0),
            elite_chance: group.elite_chance.clamp(0.0, 1.0),
            no_potions: group.no_potions,
        }
    }
}

/// 挑战词条 loader：`&["challenge.scn.json"]`。
#[derive(TypePath)]
pub struct ChallengeLoader;

impl AssetLoader for ChallengeLoader {
    type Asset = ChallengeAsset;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let (meta, merged) = content_asset::compose_scene_file(
            load_context,
            "challenges",
            "challenge.scn.json",
            reader,
        )
        .await?;
        let meta: ChallengeMeta =
            serde_json::from_value(meta).map_err(content_asset::invalid_data)?;
        let file: ChallengeFile =
            serde_json::from_value(merged).map_err(content_asset::invalid_data)?;
        if meta.id.trim().is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "challenge: id 不能为空",
            ));
        }
        Ok(file.build(meta))
    }

    fn extensions(&self) -> &[&str] {
        &["challenge.scn.json"]
    }
}

/// 转发 `content_asset::challenge_path`：`challenges/{id}.challenge.scn.json`。
pub fn challenge_path(id: &str) -> bevy::asset::AssetPath<'static> {
    content_asset::challenge_path(id)
}
