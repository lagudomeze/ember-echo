//! 事件/商店/挑战/奖励目录与文案 helper。
//!
//! 负责：幕间事件 id 轮转、事件选项色调/图标/预览、事件与商店面板数据、
//! 挑战词条解析与展示、清波奖励池、精英词缀速查表。
//! 不负责：数值结算（`economy`）与档案持久化（`meta`）。

use bevy::prelude::*;

/// 词缀速查表：`(标签, 效果文案)`，顺序固定（基础 5 + 深层 3）。
pub fn affix_reference() -> [(&'static str, &'static str); 8] {
    [
        ("EMPOWERED", "STR+2 ARM+2"),
        ("RALLYING", "STR+3 ARM+1"),
        ("VITAL", "CON+4 ARM+1"),
        ("SWIFT", "DEX+4 STR+1"),
        ("HARDENED", "ARM+3 WIL+2"),
        ("BLOODTHIRSTY", "STR+2 CON+2 (DEEP)"),
        ("VOLATILE", "STR+2 DEX+2 (DEEP)"),
        ("WARDED", "WIL+4 ARM+2 (DEEP)"),
    ]
}

pub const EVENT_IDS: [&str; 157] = [
    "shrine",
    "treasure",
    "gambler",
    "wanderer",
    "armory",
    "blood_altar",
    "cursed_bargain",
    "forgemaster",
    "ambush",
    "magma_forge",
    "frost_cache",
    "ruin_offering",
    "abyss_trial",
    "abyss_crown",
    "abyss_ascension",
    "echo_chamber",
    "ember_rites",
    "frost_rites",
    "ruin_rites",
    "abyss_throne",
    "abyss_core",
    "void_feast",
    "void_rites",
    "abyss_zenith",
    "abyss_eternity",
    "void_communion",
    "abyss_tempest",
    "abyss_apex",
    "abyss_origin",
    "abyss_singularity",
    "void_apotheosis",
    "abyss_horizon",
    "void_requiem",
    "abyss_zenith_gate",
    "void_eternity_gate",
    "abyss_crown_final",
    "void_last_word",
    "abyss_last_light",
    "void_end",
    "abyss_dawn",
    "void_epilogue",
    "abyss_eclipse",
    "void_absolution",
    "abyss_requiem",
    "void_finale",
    "abyss_heart",
    "void_farewell",
    "abyss_core_final",
    "void_last_song",
    "abyss_soul",
    "void_lullaby",
    "abyss_vow",
    "void_covenant",
    "void_trial",
    "abyss_reward",
    "abyss_memory",
    "void_silence_final",
    "abyss_choice",
    "void_verdict",
    "abyss_crown_silence",
    "void_crown_silence",
    "abyss_final_whisper",
    "void_last_echo",
    "abyss_quiet",
    "void_quiet_final",
    "abyss_twilight",
    "void_twilight",
    "abyss_night",
    "void_night_final",
    "abyss_void_dawn",
    "void_dawn_final",
    "abyss_last_light_final",
    "void_last_light_final",
    "abyss_star",
    "void_star",
    "abyss_throne_star",
    "void_throne_star",
    "abyss_zenith_crown",
    "void_zenith_crown",
    "abyss_silent_throne",
    "void_silent_throne",
    "abyss_last_crown",
    "void_last_crown",
    "abyss_empyrean",
    "void_empyrean",
    "abyss_boundless",
    "void_boundless",
    "abyss_sublime",
    "void_sublime",
    "abyss_ascendant",
    "void_ascendant",
    "abyss_transcendent",
    "void_transcendent",
    "abyss_beatific",
    "void_beatific",
    "abyss_seraphic",
    "void_seraphic",
    "abyss_cherubic",
    "void_cherubic",
    "abyss_archangelic",
    "void_archangelic",
    "abyss_throne_everlasting",
    "void_throne_everlasting",
    "abyss_serene_throne",
    "void_serene_throne",
    "abyss_star_throne",
    "void_star_throne",
    "abyss_crown_star",
    "void_crown_star",
    "abyss_radiant_throne",
    "void_radiant_throne",
    "abyss_celestial_throne",
    "void_celestial_throne",
    "abyss_astral_throne",
    "void_astral_throne",
    "abyss_ethereal_throne",
    "void_ethereal_throne",
    "abyss_shimmer_throne",
    "void_shimmer_throne",
    "abyss_glimmer_throne",
    "void_glimmer_throne",
    "abyss_luminous_throne",
    "void_luminous_throne",
    "abyss_aurora_throne",
    "void_aurora_throne",
    "abyss_solar_throne",
    "void_solar_throne",
    "abyss_millennium_throne",
    "void_millennium_throne",
    "abyss_lunar_throne",
    "void_lunar_throne",
    "abyss_sidereal_throne",
    "void_sidereal_throne",
    "abyss_nebular_throne",
    "void_nebular_throne",
    "abyss_cometary_throne",
    "void_cometary_throne",
    "abyss_titan_throne",
    "void_titan_throne",
    "abyss_leviathan_throne",
    "void_leviathan_throne",
    "abyss_kraken_throne",
    "void_kraken_throne",
    "abyss_charybdis_throne",
    "void_charybdis_throne",
    "abyss_scylla_throne",
    "void_scylla_throne",
    "abyss_hydra_throne",
    "void_hydra_throne",
    "abyss_cerberus_throne",
    "void_cerberus_throne",
    "abyss_minotaur_throne",
    "void_minotaur_throne",
    "abyss_chimera_throne",
    "void_chimera_throne",
    "abyss_basilisk_throne",
    "void_basilisk_throne",
];

/// 下一幕索引（0 起）→ 幕间事件 id（确定性轮转；第 1 幕前没有事件，无尽里持续轮转）。
///
/// 不写死死表：按"进入的幕序号"在 [`EVENT_IDS`] 上轮转，新增内容只要加数据 + 改数组。
pub fn event_id_for(next_act: usize) -> Option<&'static str> {
    if next_act == 0 {
        return None;
    }
    Some(EVENT_IDS[(next_act - 1) % EVENT_IDS.len()])
}

/// 事件选项的"收益方向"（HUD 上色用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EventTone {
    /// 中性（纯说明/无收益）。
    #[default]
    Neutral,
    /// 有益（金币/药水/回血/装备/增益）。
    Good,
    /// 有代价（扣血/扣金币/扣属性/伏击/赌装备）。
    Bad,
    /// 混合（有得有失，如血祭坛）。
    Mixed,
}

impl EventTone {
    /// 由选项的收益/代价字段判定色调（纯函数）。
    pub fn classify(gold: i32, potions: i32, heal: i32, hp_cost: i32, gimmick: bool) -> EventTone {
        let benefit = gold > 0 || potions > 0 || heal > 0 || gimmick;
        let cost = gold < 0 || hp_cost > 0;
        match (benefit, cost) {
            (true, true) => EventTone::Mixed,
            (true, false) => EventTone::Good,
            (false, true) => EventTone::Bad,
            (false, false) => EventTone::Neutral,
        }
    }
}

/// 事件选项的 ASCII 图标（纯函数；HUD 字体只支持 ASCII）。
///
/// 优先级：装备 > 血代价 > 扣金币 > 得金币 > 药水 > 回血 > 伏击/其它。
pub fn event_option_icon(
    gold: i32,
    potions: i32,
    heal: i32,
    hp_cost: i32,
    equipment: bool,
    ambush: bool,
) -> &'static str {
    if equipment {
        "[EQ]"
    } else if hp_cost > 0 {
        "[HP-]"
    } else if gold < 0 {
        "[G-]"
    } else if gold > 0 {
        "[G+]"
    } else if potions > 0 {
        "[P+]"
    } else if heal > 0 {
        "[HP+]"
    } else if ambush {
        "[!]"
    } else {
        "[?]"
    }
}

/// 事件选项的机械代价预览（纯函数）：`HP -10  GOLD +20  POT +2  EQUIP  AMBUSH`。
pub fn event_option_preview(
    gold: i32,
    potions: i32,
    heal: i32,
    hp_cost: i32,
    equipment: bool,
    ambush: bool,
    modifiers: usize,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if hp_cost > 0 {
        parts.push(format!("HP -{hp_cost}"));
    }
    if heal > 0 {
        parts.push(format!("HP +{heal}"));
    }
    if gold != 0 {
        parts.push(format!("GOLD {:+}", gold));
    }
    if potions != 0 {
        parts.push(format!("POT {:+}", potions));
    }
    if modifiers > 0 {
        parts.push(format!("STAT x{modifiers}"));
    }
    if equipment {
        parts.push("EQUIP".to_string());
    }
    if ambush {
        parts.push("AMBUSH".to_string());
    }
    if parts.is_empty() {
        "-".to_string()
    } else {
        parts.join("  ")
    }
}

/// 幕间事件面板（`app-sim` 从事件资产填好后，HUD 只读展示）。
#[derive(Resource, Debug, Default, Clone)]
pub struct EventOffer {
    /// 事件 id（`data/events/{id}.event.scn.json`）。
    pub event_id: Option<String>,
    /// 面板标题（资产里的 ASCII 标题）。
    pub title: String,
    /// 正文说明（ASCII）。
    pub body: String,
    /// 选项文案 `(label, detail)`，与 `resolve_event` 的下标一一对应。
    pub options: Vec<(String, String)>,
    /// 每个选项的色调（与 `options` 同下标；HUD 上色）。
    pub tones: Vec<EventTone>,
    /// 每个选项的 ASCII 图标（与 `options` 同下标；HUD 行首展示）。
    pub icons: Vec<&'static str>,
    /// 每个选项的机械代价预览（与 `options` 同下标；如 `HP -10  GOLD +20`）。
    pub previews: Vec<String>,
    /// 每个选项的锁定原因（空串 = 可选；如 `NEED 20G`）。
    pub locked: Vec<String>,
    pub active: bool,
}

impl EventOffer {
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// 该选项是否被资源条件锁住（金币/药水不足）。
    pub fn option_locked(&self, index: usize) -> bool {
        self.locked
            .get(index)
            .is_some_and(|reason| !reason.is_empty())
    }

    /// 一行选项文案：`1  PRAY - gain 30s empower`。
    pub fn option_line(&self, index: usize) -> String {
        self.options
            .get(index)
            .map_or_else(String::new, |(label, detail)| {
                let base = match self.icons.get(index) {
                    Some(icon) => format!("{} {icon} {label} - {detail}", index + 1),
                    None => format!("{}  {label} - {detail}", index + 1),
                };
                let base = match self.previews.get(index) {
                    Some(preview) if !preview.is_empty() => format!("{base}  |  {preview}"),
                    _ => base,
                };
                match self.locked.get(index) {
                    Some(reason) if !reason.is_empty() => format!("{base}   [LOCKED: {reason}]"),
                    _ => base,
                }
            })
    }

    pub fn clear(&mut self) {
        self.active = false;
        self.event_id = None;
        self.title.clear();
        self.body.clear();
        self.options.clear();
        self.tones.clear();
        self.icons.clear();
        self.previews.clear();
        self.locked.clear();
    }
}

/// 本局启用的挑战词条 id（资源；`--challenge glass_cannon,swarm`）。
///
/// 只存 id：词条数值由 app-sim 从 `data/challenges/*.challenge.scn.json` 加载装配。
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct ChallengeChoice(pub Vec<String>);

impl ChallengeChoice {
    /// 解析逗号分隔的 id 列表（去空白、去重、忽略空项）。
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        let mut ids: Vec<String> = raw
            .split(',')
            .map(|id| id.trim().to_ascii_lowercase())
            .filter(|id| !id.is_empty())
            .collect();
        ids.dedup();
        ids.sort();
        ids.dedup();
        Self(ids)
    }

    /// 是否启用某词条。
    pub fn contains(&self, id: &str) -> bool {
        self.0.iter().any(|challenge| challenge == id)
    }

    /// 词条数量（HUD 显示用）。
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// 无尽模式开关（`--endless`）：打穿 5 幕后继续生成递增幕，死亡才结算。
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EndlessMode(pub bool);

impl EndlessMode {
    /// 无尽第 N 个额外幕的地图 id（`gen:<seed>`，种子随幕号递增）。
    pub fn extra_act_map(self, act_index: usize) -> String {
        format!("gen:{}", 1000 + act_index * 97)
    }
}

/// 本局挑战词条的展示名（app-sim 加载词条后写入，HUD 只读）。
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct ChallengeLabels(pub Vec<String>);

impl ChallengeLabels {
    /// HUD 文案：`TRIALS 2: 玻璃大炮, 虫群`。
    pub fn hud_label(&self) -> String {
        if self.0.is_empty() {
            return "TRIALS -".to_string();
        }
        format!("TRIALS {}: {}", self.0.len(), self.0.join(", "))
    }
}

/// 商店可购买项。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShopItem {
    /// 回复生命。
    Heal { amount: i32, cost: u32 },
    /// 永久成长（本局）。
    Might {
        strength: i32,
        armor: i32,
        cost: u32,
    },
    /// 购买治疗药水（库存，最多 [`crate::POTION_CAP`] 瓶）。
    Potion { count: u32, cost: u32 },
    /// 购买火焰瓶（`G` 投掷：范围灼烧 + 火地表）。
    FireFlask { cost: u32 },
    /// 购买束缚陷阱（`V` 放置：敌人踩中冻结）。
    Trap { cost: u32 },
}

impl ShopItem {
    /// 价格。
    pub fn cost(&self) -> u32 {
        match self {
            ShopItem::Heal { cost, .. }
            | ShopItem::Might { cost, .. }
            | ShopItem::Potion { cost, .. }
            | ShopItem::FireFlask { cost }
            | ShopItem::Trap { cost } => *cost,
        }
    }
}

/// 波间商店（`app-sim` 生成与结算，HUD 只读展示）。
#[derive(Resource, Debug, Default, Clone)]
pub struct ShopOffer {
    pub items: Vec<ShopItem>,
    pub cleared_wave: u32,
}

impl ShopOffer {
    pub fn is_active(&self) -> bool {
        !self.items.is_empty()
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}

/// 清波奖励选项（`app-sim` 生成与结算，HUD 只读展示）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RewardOption {
    /// 立刻回复生命。
    Heal { amount: i32 },
    /// 指定技能 +1 级。
    UpgradeTalent { talent: Entity },
    /// 获得限时战斗增益（力量/护甲提升，持续 `seconds` 秒）。
    Empower { seconds: u32 },
    /// 永久成长（本局有效）：力量/护甲各 +N。
    Growth { strength: i32, armor: i32 },
    /// 永久祝福（本局有效，可叠加）。
    Boon { boon: BoonKind },
}

/// 清波奖励里的"永久祝福"（本局有效，可叠加）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoonKind {
    /// 生机：生命上限 +15%。
    Vigor,
    /// 专注：法术强度 +10%、命中 +2。
    Focus,
}

impl BoonKind {
    /// 全部祝福（奖励池用）。
    pub const ALL: [BoonKind; 2] = [BoonKind::Vigor, BoonKind::Focus];

    /// 数据里的效果 id（`data/effects/{id}.effect.scn.json`）。
    pub fn effect_id(self) -> &'static str {
        match self {
            BoonKind::Vigor => "boon_vigor",
            BoonKind::Focus => "boon_focus",
        }
    }

    /// 奖励行文案（ASCII）。
    pub fn label(self) -> &'static str {
        match self {
            BoonKind::Vigor => "VIGOR  +3 CON (+10 HP)",
            BoonKind::Focus => "FOCUS  +10% SPELL, +2 ACCURACY",
        }
    }
}

/// 当前待选奖励（空 = 没有奖励在进行中）。
///
/// `app-sim` 在清波后写入，玩家用数字键 1/2 选择；`app-hud` 只读渲染。
#[derive(Resource, Debug, Default, Clone)]
pub struct RewardOffer {
    /// 两个候选（最多 2 个；空 = 无奖励）。
    pub options: Vec<RewardOption>,
    /// 奖励对应的是第几波清空（日志/调试用）。
    pub cleared_wave: u32,
}

impl RewardOffer {
    /// 是否有待选奖励。
    pub fn is_active(&self) -> bool {
        !self.options.is_empty()
    }

    /// 清空（结算后调用）。
    pub fn clear(&mut self) {
        self.options.clear();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn challenge_choice_parses_and_dedups() {
        use crate::ChallengeChoice;

        let choice = ChallengeChoice::parse(" glass_cannon , swarm ,glass_cannon,");
        assert_eq!(choice.0, vec!["glass_cannon", "swarm"]);
        assert!(choice.contains("swarm"));
        assert!(!choice.contains("frenzy"));
        assert_eq!(choice.len(), 2);
        assert!(ChallengeChoice::parse("").is_empty());
    }

    #[test]
    fn event_option_preview_lists_mechanical_deltas() {
        use crate::event_option_preview;
        assert_eq!(event_option_preview(0, 0, 0, 0, false, false, 0), "-");
        assert_eq!(
            event_option_preview(20, 2, 0, 10, false, false, 0),
            "HP -10  GOLD +20  POT +2"
        );
        assert_eq!(
            event_option_preview(0, 0, 10, 0, true, false, 0),
            "HP +10  EQUIP"
        );
        assert_eq!(
            event_option_preview(-15, 0, 0, 0, false, true, 1),
            "GOLD -15  STAT x1  AMBUSH"
        );
    }

    #[test]
    fn event_option_icons_prioritize_equipment_and_costs() {
        use crate::event_option_icon;
        assert_eq!(event_option_icon(0, 0, 0, 0, true, false), "[EQ]");
        assert_eq!(event_option_icon(0, 0, 10, 5, false, false), "[HP-]");
        assert_eq!(event_option_icon(-10, 2, 0, 0, false, false), "[G-]");
        assert_eq!(event_option_icon(20, 0, 0, 0, false, false), "[G+]");
        assert_eq!(event_option_icon(0, 2, 0, 0, false, false), "[P+]");
        assert_eq!(event_option_icon(0, 0, 10, 0, false, false), "[HP+]");
        assert_eq!(event_option_icon(0, 0, 0, 0, false, true), "[!]");
        assert_eq!(event_option_icon(0, 0, 0, 0, false, false), "[?]");
    }

    #[test]
    fn affix_reference_lists_eight_with_effects() {
        use crate::affix_reference;
        let rows = affix_reference();
        assert_eq!(rows.len(), 8, "基础 5 + 深层 3");
        assert_eq!(rows[0].0, "EMPOWERED");
        assert_eq!(rows[5].0, "BLOODTHIRSTY");
        assert!(rows[5].1.contains("STR+2"), "嗜血效果：{}", rows[5].1);
        // 深层 3 个都标注 (DEEP)，基础 5 个不标注。
        for (label, detail) in rows.iter().take(5) {
            assert!(!detail.contains("DEEP"), "{label} 不应标注 DEEP：{detail}");
        }
        for (label, detail) in rows.iter().skip(5) {
            assert!(detail.contains("DEEP"), "{label} 应标注 DEEP：{detail}");
        }
    }

    #[test]
    fn event_tones_classify_benefit_and_cost() {
        use crate::EventTone;
        assert_eq!(EventTone::classify(20, 0, 0, 0, false), EventTone::Good);
        assert_eq!(EventTone::classify(0, 0, 0, 10, false), EventTone::Bad);
        assert_eq!(EventTone::classify(-12, 0, 0, 0, false), EventTone::Bad);
        assert_eq!(
            EventTone::classify(20, 2, 0, 10, false),
            EventTone::Mixed,
            "有得有失"
        );
        assert_eq!(EventTone::classify(0, 0, 0, 0, false), EventTone::Neutral);
    }
}
