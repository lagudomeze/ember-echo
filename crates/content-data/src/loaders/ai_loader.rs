//! AI 档位领域：`data/ai/{id}.ai.scn.json`（纯数据，无私有行为 enum）。
//!
//! 字段规范见 `docs/design/配置化内容层-v1.md` §2.6：
//! `id` / `name` / `aggression` / `preferred_range` / `flee_hp_pct` / `reaction_chance` /
//! `skills`（`talent` + `priority` + `range`）/ `reaction_talents`。
//!
//! `skills[].talent` 与 `reaction_talents[]` 在 JSON 里只写 talent id，由 loader 用
//! `LoadContext::load(talent_path(id))` 解析成 `Handle<ScenePatch>`（天赋定义实体）；
//! 依赖会登记进资产图，`LoadedWithDependencies` 会等 talent 就绪。

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, Handle, LoadContext};
use bevy::reflect::TypePath;
use bevy::scene::ScenePatch;
use serde::Deserialize;

use std::io;

/// 技能的目标类型（决定 AI 选谁当目标）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AiTarget {
    /// 打玩家（默认）。
    #[default]
    Enemy,
    /// 治疗/增益最残的友方（含自己）。
    Ally,
    /// 只对自己（自愈/自增益）。
    SelfOnly,
}

/// 一条技能偏好：用哪个技能、优先级、期望施放距离。
#[derive(Debug, Clone)]
pub struct AiSkill {
    /// 技能引用（loader 解析成句柄；AI 只认句柄，不认路径）。
    pub talent: Handle<ScenePatch>,
    /// 优先级，越大越先考虑。
    pub priority: i32,
    /// 已废弃：运行时以定义实体的 `targeting.range` 为准。
    /// 保留字段只为兼容旧 JSON（loader 仍解析，但 AI 不再消费）。
    pub range: i32,
    /// 目标类型（`enemy` / `ally` / `self`）。
    pub target: AiTarget,
}

/// 站位角色（成组协同）：前排会主动挡在"后排友方 ↔ 玩家"之间。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiRole {
    /// 无所谓（默认）。
    #[default]
    Any,
    /// 前排：挡住威胁后排的路线。
    Front,
    /// 后排：保持距离，由前排保护。
    Back,
}

/// 召唤行为：每隔 `cooldown` 秒在施法者周围召唤 `count` 个 `npc`。
#[derive(Debug, Clone)]
pub struct AiSummon {
    /// 要召唤的 NPC id（日志/立绘查表用）。
    pub npc_id: String,
    /// 要召唤的 NPC（loader 解析成场景 patch 句柄）。
    pub npc: Handle<ScenePatch>,
    /// 冷却（秒）。
    pub cooldown: f32,
    /// 一次召唤数量。
    pub count: u8,
    /// 召唤落点半径（切比雪夫格）。
    pub radius: u8,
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
    /// 站位角色（成组协同：前排挡线 / 后排保持距离）。
    pub role: AiRole,
    /// 技能优先级列表。
    pub skills: Vec<AiSkill>,
    /// 可用的反应技句柄列表。
    pub reaction_talents: Vec<Handle<ScenePatch>>,
    /// 召唤行为（空 = 不召唤）。
    pub summons: Vec<AiSummon>,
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
            role: AiRole::Any,
            skills: Vec::new(),
            reaction_talents: Vec::new(),
            summons: Vec::new(),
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
    /// `enemy`（默认）/ `ally` / `self`。
    #[serde(default)]
    target: Option<String>,
}

/// `meta` 字段。
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct AiMeta {
    id: String,
    name: String,
}

/// 合并后的字段组。
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct AiFile {
    behavior: Option<BehaviorGroup>,
    skills: Option<Vec<RawAiSkill>>,
    reaction_talents: Option<Vec<String>>,
    summons: Option<Vec<RawSummon>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawSummon {
    npc: String,
    cooldown: f32,
    count: u8,
    radius: u8,
}

fn default_preferred_range() -> i32 {
    1
}

#[derive(Debug, Deserialize)]
#[serde(default)]
struct BehaviorGroup {
    aggression: f32,
    #[serde(default = "default_preferred_range")]
    preferred_range: i32,
    flee_hp_pct: f32,
    reaction_chance: f32,
    #[serde(default)]
    role: AiRole,
}

impl Default for BehaviorGroup {
    fn default() -> Self {
        Self {
            aggression: 0.0,
            preferred_range: default_preferred_range(),
            flee_hp_pct: 0.0,
            reaction_chance: 0.0,
            role: AiRole::Any,
        }
    }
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
    type Error = io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let (meta, merged) =
            content_asset::compose_scene_file(load_context, "ai", "ai.scn.json", reader).await?;
        let meta: AiMeta = serde_json::from_value(meta).map_err(content_asset::invalid_data)?;
        let file: AiFile = serde_json::from_value(merged).map_err(content_asset::invalid_data)?;
        let behavior = file.behavior.unwrap_or_default();

        let skills = file
            .skills
            .unwrap_or_default()
            .into_iter()
            .map(|skill| {
                let target = match skill.target.as_deref() {
                    None | Some("enemy") => AiTarget::Enemy,
                    Some("ally") => AiTarget::Ally,
                    Some("self") => AiTarget::SelfOnly,
                    Some(other) => {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!("ai: 未知技能目标 '{other}'（只支持 enemy/ally/self）"),
                        ));
                    }
                };
                Ok(AiSkill {
                    // 资产根相对路径；`LoadContext::load` 会把依赖登记进资产图。
                    talent: load_context.load(content_asset::talent_path(&skill.talent)),
                    priority: skill.priority,
                    range: skill.range,
                    target,
                })
            })
            .collect::<io::Result<Vec<_>>>()?;

        let reaction_talents = file
            .reaction_talents
            .unwrap_or_default()
            .iter()
            .map(|id| load_context.load::<ScenePatch>(content_asset::talent_path(id)))
            .collect();

        let summons = file
            .summons
            .unwrap_or_default()
            .into_iter()
            .map(|summon| {
                if summon.cooldown <= 0.0 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "ai: summon.cooldown 必须 > 0",
                    ));
                }
                Ok(AiSummon {
                    npc_id: summon.npc.clone(),
                    npc: load_context.load::<ScenePatch>(content_asset::npc_path(&summon.npc)),
                    cooldown: summon.cooldown,
                    count: summon.count.max(1),
                    radius: summon.radius.min(4),
                })
            })
            .collect::<io::Result<Vec<_>>>()?;

        Ok(AiProfileAsset {
            id: meta.id,
            name: meta.name,
            aggression: behavior.aggression,
            preferred_range: behavior.preferred_range,
            flee_hp_pct: behavior.flee_hp_pct,
            reaction_chance: behavior.reaction_chance,
            role: behavior.role,
            skills,
            reaction_talents,
            summons,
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
    fn ai_file_parses_grouped_shape() {
        let file: AiFile = serde_json::from_str(
            r#"{
                "behavior": { "aggression": 0.8, "preferred_range": 1,
                              "flee_hp_pct": 0.2, "reaction_chance": 0.3 },
                "skills": [ { "talent": "beast_bite", "priority": 10, "range": 1 } ],
                "reaction_talents": [ "block" ]
            }"#,
        )
        .expect("分组形状应可解析");
        let behavior = file.behavior.expect("behavior");
        assert!((behavior.aggression - 0.8).abs() < f32::EPSILON);
        assert_eq!(behavior.preferred_range, 1);
        let skills = file.skills.expect("skills");
        assert_eq!(skills[0].talent, "beast_bite");
        assert_eq!(skills[0].priority, 10);
        assert_eq!(file.reaction_talents.unwrap(), vec!["block".to_string()]);
    }

    #[test]
    fn ai_file_defaults_optional_fields() {
        let file: AiFile = serde_json::from_str("{}").expect("空对象应可解析");
        assert!(file.behavior.is_none());
        assert!(file.skills.is_none());
        assert!(file.reaction_talents.is_none());
        assert_eq!(
            BehaviorGroup::default().preferred_range,
            1,
            "缺少 behavior 时理想站位默认 1 格"
        );
    }

    #[test]
    fn skill_target_parses_ally_and_self() {
        let file: AiFile = serde_json::from_str(
            r#"{
                "skills": [
                    { "talent": "field_medic", "priority": 20, "target": "ally" },
                    { "talent": "heal_self", "priority": 5, "target": "self" },
                    { "talent": "shadow_bolt", "priority": 10 }
                ]
            }"#,
        )
        .expect("JSON 应可解析");
        let skills = file.skills.expect("skills");
        assert_eq!(skills[0].target.as_deref(), Some("ally"));
        assert_eq!(skills[1].target.as_deref(), Some("self"));
        assert_eq!(skills[2].target, None, "缺省 target = 打玩家");
    }

    #[test]
    fn summon_entries_parse() {
        let file: AiFile = serde_json::from_str(
            r#"{
                "summons": [
                    { "npc": "wolf", "cooldown": 14.0, "count": 2, "radius": 2 }
                ]
            }"#,
        )
        .expect("JSON 应可解析");
        let summons = file.summons.expect("summons");
        assert_eq!(summons.len(), 1);
        assert_eq!(summons[0].npc, "wolf");
        assert!((summons[0].cooldown - 14.0).abs() < f32::EPSILON);
        assert_eq!(summons[0].count, 2);
        assert_eq!(summons[0].radius, 2);
    }

    #[test]
    fn behavior_role_parses_front_and_back() {
        let file: AiFile = serde_json::from_str(
            r#"{
                "behavior": { "role": "front", "preferred_range": 1, "aggression": 0.8 },
                "summons": []
            }"#,
        )
        .expect("JSON 应可解析");
        let behavior = file.behavior.expect("behavior");
        assert_eq!(behavior.role, AiRole::Front);
        let file: AiFile =
            serde_json::from_str(r#"{ "behavior": { "role": "back" } }"#).expect("JSON 应可解析");
        assert_eq!(file.behavior.expect("behavior").role, AiRole::Back);
        // 缺省 = Any。
        let file: AiFile = serde_json::from_str("{}").expect("空对象");
        assert_eq!(BehaviorGroup::default().role, AiRole::Any);
        assert!(file.behavior.is_none());
    }
}
