//! AI 档位领域：`data/ai/{id}.ai.scn.json`（纯数据，无私有行为 enum）。
//!
//! 字段规范见 `docs/design/配置化内容层-v1.md` §2.6：
//! `id` / `name` / `aggression` / `preferred_range` / `flee_hp_pct` / `reaction_chance` /
//! `skills`（`talent` + `priority` + `range`）/ `reaction_talents`。
//!
//! `skills[].talent` 与 `reaction_talents[]` 在 JSON 里只写 talent id，由 loader 用
//! `LoadContext::load(talent_path(id))` 解析成 `Handle<TalentAsset>`；依赖会登记进资产图，
//! `LoadedWithDependencies` 会等 talent 资产就绪。

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, Handle, LoadContext};
use bevy::reflect::TypePath;
use serde::Deserialize;

use crate::loaders::talent_loader::TalentAsset;

/// 一条技能偏好：用哪个技能、优先级、期望施放距离。
#[derive(Debug, Clone)]
pub struct AiSkill {
    /// 技能引用（loader 解析成句柄；AI 只认句柄，不认路径）。
    pub talent: Handle<TalentAsset>,
    /// 优先级，越大越先考虑。
    pub priority: i32,
    /// 已废弃：运行时以 `TalentAsset.targeting.range` 为准。
    /// 保留字段只为兼容旧 JSON（loader 仍解析，但 AI 不再消费）。
    pub range: i32,
}

/// AI 档位资产（melee / ranged / defensive / support …）。
#[derive(Asset, TypePath, Debug, Clone)]
pub struct AiProfileAsset {
    /// 稳定英文 id（= 文件名前缀）。
    pub id: String,
    /// 中文显示名。
    pub name: String,
    /// 进攻性 0.0..=1.0（越高越主动接近/交战）。
    /// 已解析未消费：当前走位只由 `preferred_range` / `flee_hp_pct` 决定。
    pub aggression: f32,
    /// 理想站位距离（格）。
    pub preferred_range: i32,
    /// 撤退阈值（HP 百分比，`0.20` = 20%）。
    pub flee_hp_pct: f32,
    /// 使用反应技的概率（0.0..=1.0）。
    pub reaction_chance: f32,
    /// 技能优先级列表。
    pub skills: Vec<AiSkill>,
    /// 可用的反应技句柄列表。
    pub reaction_talents: Vec<Handle<TalentAsset>>,
}

impl Default for AiProfileAsset {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            aggression: 0.0,
            preferred_range: 1,
            flee_hp_pct: 0.0,
            reaction_chance: 0.0,
            skills: Vec::new(),
            reaction_talents: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// raw serde 结构（Handle 不能直接从 JSON 读，先读 id 字符串再解析成句柄）
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct RawAiSkill {
    /// talent id，如 `beast_bite`。
    talent: String,
    #[serde(default)]
    priority: i32,
    #[serde(default)]
    range: i32,
}

#[derive(Debug, Deserialize)]
struct RawAiProfile {
    id: String,
    name: String,
    #[serde(default)]
    aggression: f32,
    #[serde(default = "default_preferred_range")]
    preferred_range: i32,
    #[serde(default)]
    flee_hp_pct: f32,
    #[serde(default)]
    reaction_chance: f32,
    #[serde(default)]
    skills: Vec<RawAiSkill>,
    #[serde(default)]
    reaction_talents: Vec<String>,
}

fn default_preferred_range() -> i32 {
    1
}

// ---------------------------------------------------------------------------
// loader
// ---------------------------------------------------------------------------

/// `data/ai/{id}.ai.scn.json` 的 loader（复合扩展名精确匹配）。
#[derive(Debug, TypePath)]
pub struct AiLoader;

impl AssetLoader for AiLoader {
    type Asset = AiProfileAsset;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let raw: RawAiProfile = crate::asset::read_json(reader).await?;

        let skills = raw
            .skills
            .into_iter()
            .map(|skill| AiSkill {
                // 资产根相对路径；`LoadContext::load` 会把依赖登记进资产图。
                talent: load_context.load(crate::asset::talent_path(&skill.talent)),
                priority: skill.priority,
                range: skill.range,
            })
            .collect();

        let reaction_talents = raw
            .reaction_talents
            .iter()
            .map(|id| load_context.load::<TalentAsset>(crate::asset::talent_path(id)))
            .collect();

        Ok(AiProfileAsset {
            id: raw.id,
            name: raw.name,
            aggression: raw.aggression,
            preferred_range: raw.preferred_range,
            flee_hp_pct: raw.flee_hp_pct,
            reaction_chance: raw.reaction_chance,
            skills,
            reaction_talents,
        })
    }

    fn extensions(&self) -> &[&str] {
        &["ai.scn.json"]
    }
}

// ---------------------------------------------------------------------------
// raw 解析单测（raw 类型是私有的）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_ai_profile_parses_contract_example_shape() {
        let raw: RawAiProfile = serde_json::from_str(
            r#"{
                "id": "melee", "name": "近战",
                "aggression": 0.8, "preferred_range": 1, "flee_hp_pct": 0.2,
                "reaction_chance": 0.3,
                "skills": [ { "talent": "beast_bite", "priority": 10, "range": 1 } ],
                "reaction_talents": [ "block" ]
            }"#,
        )
        .expect("契约 §2.6 示例应可解析");
        assert_eq!(raw.id, "melee");
        assert_eq!(raw.preferred_range, 1);
        assert_eq!(raw.skills.len(), 1);
        assert_eq!(raw.skills[0].talent, "beast_bite");
        assert_eq!(raw.skills[0].priority, 10);
        assert_eq!(raw.reaction_talents, vec!["block".to_string()]);
    }

    #[test]
    fn raw_ai_profile_defaults_optional_fields() {
        let raw: RawAiProfile =
            serde_json::from_str(r#"{ "id": "probe", "name": "探针" }"#).expect("最少字段应可解析");
        assert_eq!(raw.preferred_range, 1);
        assert!(raw.skills.is_empty());
        assert!(raw.reaction_talents.is_empty());
    }
}
