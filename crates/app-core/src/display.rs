//! 窗口显示名映射。
//!
//! 内容数据（`data/`）用中文创作与维护，但 Bevy 0.20 默认字体只有 ASCII 子集、且
//! cosmic-text 的 ICU 分词数据缺 CJK 模型（窗口会给每帧中文文本刷
//! `ICU4X data error: No segmentation model for complex script` 告警）。
//!
//! M1 的折中：**数据保持中文，表现层统一用 ASCII 显示**。等 M2 引入 CJK 像素字体
//! （如 Fusion Pixel）后，删掉本模块的映射、直接用内容名即可。
//!
//! 只影响显示，不写回任何组件/资源。

/// 已知单位/技能中文名 → ASCII 显示名；已是 ASCII 的原样返回，未知中文回退 `"unit"`。
pub fn display_name(raw: &str) -> String {
    let mapped = match raw {
        "余烬法师" => "Pyromancer",
        "余烬守卫" => "Warden",
        "余烬游侠" => "Ranger",
        "余烬武僧" => "Monk",
        "余烬祭司" => "Priest",
        "余烬咒术师" => "Warlock",
        "塔盾" => "Tower Shield",
        "甲壳" => "Carapace",
        "皮甲" => "Leather Armor",
        "咒火" => "Hex Bolt",
        "汲魂" => "Drain Life",
        "瘟疫" => "Plague",
        "惩戒" => "Smite",
        "治疗术" => "Mend",
        "诅咒" => "Curse",
        "审判" => "Judgement",
        "直拳" => "Jab",
        "回旋踢" => "Roundhouse",
        "疾风连击" => "Flurry",
        "速射" => "Quick Shot",
        "瞄准射击" => "Aimed Shot",
        "猎人印记" => "Hunter Mark",
        "狼" => "Wolf",
        "精英狼" => "Elite Wolf",
        "哥布林弓手" => "Goblin Archer",
        "精英哥布林弓手" => "Elite Archer",
        "盾卫" => "Shield Guard",
        "精英盾卫" => "Elite Guard",
        "余烬领主" => "Ember Warlord",
        "潮汐领主" => "Tide Warlord",
        "裂隙领主" => "Rift Warlord",
        "余烬侍僧" => "Ember Acolyte",
        "训练木桩" => "Training Dummy",
        "敌人" => "Enemy",
        "火花" => "Spark",
        "火球" => "Fireball",
        "点燃" => "Ignite",
        "拦截" => "Intercept",
        "守卫横扫" => "Guard Cleave",
        "撕咬" => "Bite",
        "短弓射击" => "Shortbow Shot",
        "盾击" => "Shield Bash",
        "木盾" => "Wooden Buckler",
        "冰甲" => "Ice Plate",
        "毒囊甲" => "Venom Sac",
        "王冠甲" => "Crown Plate",
        "霜语主母" => "Frost Matron",
        "毒母" => "Venom Mother",
        "余烬君主" => "Ember Sovereign",
        "余烬暴君" => "Cinder Tyrant",
        "冰川女巫" => "Glacier Matron",
        "废墟巨像" => "Ruin Colossus",
        "废墟石像" => "Ruin Sentinel",
        "深渊使者" => "Abyss Herald",
        "深渊爬行者" => "Abyss Spawn",
        "深渊猎手" => "Abyss Stalker",
        "灰烬祭司" => "Ash Priest",
        "余烬猎犬" => "Ember Hound",
        "霜刃潜行者" => "Frost Stalker",
        "霜灵" => "Frost Wisp",
        "哥布林萨满" => "Goblin Shaman",
        "废墟守卫" => "Ruin Guard",
        "虚空织法者" => "Void Weaver",
        "虚空怨灵" => "Void Wraith",
        "焦土" => "Scorch",
        "碎冰风暴" => "Shatter Storm",
        "绝对零度" => "Absolute Zero",
        "疫病绽放" => "Plague Bloom",
        "君主之怒" => "Sovereign Wrath",
        _ => "",
    };
    if !mapped.is_empty() {
        mapped.to_string()
    } else if raw.is_ascii() && !raw.is_empty() {
        raw.to_string()
    } else {
        "unit".to_string()
    }
}

/// 技能显示名：优先中文名映射，其次 ASCII 名，最后用技能 id。
pub fn display_talent(name: &str, id: &str) -> String {
    let mapped = display_name(name);
    if mapped != "unit" {
        mapped
    } else if id.is_ascii() && !id.is_empty() {
        id.to_string()
    } else {
        "skill".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_names_are_ascii() {
        assert_eq!(display_name("余烬法师"), "Pyromancer");
        assert_eq!(display_name("狼"), "Wolf");
        assert_eq!(display_name("盾卫"), "Shield Guard");
        assert!(display_name("哥布林弓手").is_ascii());
        assert!(display_name("守卫横扫").is_ascii());
    }

    #[test]
    fn ascii_passthrough_and_unknown_fallback() {
        assert_eq!(display_name("wolf"), "wolf");
        assert_eq!(display_name("未知中文"), "unit");
        assert_eq!(display_name(""), "unit");
    }

    #[test]
    fn talent_uses_id_fallback() {
        assert_eq!(display_talent("火花", "spark"), "Spark");
        assert_eq!(display_talent("未知", "meteor"), "meteor");
        assert_eq!(display_talent("", ""), "skill");
    }

    #[test]
    fn new_boss_and_phase_names_map_to_ascii() {
        assert_eq!(display_name("霜语主母"), "Frost Matron");
        assert_eq!(display_name("毒母"), "Venom Mother");
        assert_eq!(display_name("余烬君主"), "Ember Sovereign");
        assert_eq!(display_name("余烬暴君"), "Cinder Tyrant");
        assert_eq!(display_name("冰川女巫"), "Glacier Matron");
        assert_eq!(display_name("废墟巨像"), "Ruin Colossus");
        assert_eq!(display_name("废墟石像"), "Ruin Sentinel");
        assert_eq!(display_name("深渊使者"), "Abyss Herald");
        assert_eq!(display_name("深渊爬行者"), "Abyss Spawn");
        assert_eq!(display_name("深渊猎手"), "Abyss Stalker");
        assert_eq!(display_name("灰烬祭司"), "Ash Priest");
        assert_eq!(display_name("余烬猎犬"), "Ember Hound");
        assert_eq!(display_name("霜刃潜行者"), "Frost Stalker");
        assert_eq!(display_name("霜灵"), "Frost Wisp");
        assert_eq!(display_name("哥布林萨满"), "Goblin Shaman");
        assert_eq!(display_name("废墟守卫"), "Ruin Guard");
        assert_eq!(display_name("虚空织法者"), "Void Weaver");
        assert_eq!(display_name("虚空怨灵"), "Void Wraith");
        assert_eq!(display_name("焦土"), "Scorch");
        assert_eq!(display_name("木盾"), "Wooden Buckler");
        assert_eq!(display_name("冰甲"), "Ice Plate");
        assert_eq!(display_name("碎冰风暴"), "Shatter Storm");
        assert_eq!(display_name("君主之怒"), "Sovereign Wrath");
    }
}
