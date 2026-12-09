//! 职业、分支与色觉模式。

use bevy::prelude::*;

/// 可玩职业（当前 2 个：法师 / 守卫）。
///
/// 职业只决定"用哪个 NPC 数据 + 哪套技能书"，规则与系统完全共用一套。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayerClass {
    /// 余烬法师：远程/元素，17 技能。
    #[default]
    Pyromancer,
    /// 余烬守卫：近战/格挡，7 技能。
    Warden,
    /// 余烬游侠：远程物理，7 技能。
    Ranger,
    /// 余烬武僧：徒手近战 + 连击门槛，7 技能。
    Monk,
    /// 余烬祭司：心智伤害 + 治疗/减益，7 技能。
    Priest,
    /// 余烬咒术师：持续伤害 + 吸血，7 技能。
    Warlock,
    /// 余烬影刃：高速近战/暴击/流血，7 技能。
    Shade,
}

impl PlayerClass {
    /// 全部职业（HUD / 文档 / 测试遍历用）。
    pub const ALL: [PlayerClass; 7] = [
        PlayerClass::Pyromancer,
        PlayerClass::Warden,
        PlayerClass::Ranger,
        PlayerClass::Monk,
        PlayerClass::Priest,
        PlayerClass::Warlock,
        PlayerClass::Shade,
    ];

    /// 稳定 id（存档/历史/CLI 用；与 `--class` 参数一致，小写）。
    pub fn id(self) -> &'static str {
        match self {
            PlayerClass::Pyromancer => "pyromancer",
            PlayerClass::Warden => "warden",
            PlayerClass::Ranger => "ranger",
            PlayerClass::Monk => "monk",
            PlayerClass::Priest => "priest",
            PlayerClass::Warlock => "warlock",
            PlayerClass::Shade => "shade",
        }
    }
    /// 数据里的 NPC id（`data/npcs/{id}.npc.scn.json`）。
    pub fn npc_id(self) -> &'static str {
        match self {
            PlayerClass::Pyromancer => "player_pyromancer",
            PlayerClass::Warden => "player_warden",
            PlayerClass::Ranger => "player_ranger",
            PlayerClass::Monk => "player_monk",
            PlayerClass::Priest => "player_priest",
            PlayerClass::Warlock => "player_warlock",
            PlayerClass::Shade => "player_shade",
        }
    }

    /// CLI / 日志里的短名。
    pub fn label(self) -> &'static str {
        match self {
            PlayerClass::Pyromancer => "PYROMANCER",
            PlayerClass::Warden => "WARDEN",
            PlayerClass::Ranger => "RANGER",
            PlayerClass::Monk => "MONK",
            PlayerClass::Priest => "PRIEST",
            PlayerClass::Warlock => "WARLOCK",
            PlayerClass::Shade => "SHADE",
        }
    }

    /// 从命令行参数解析（`--class warden`）。
    pub fn parse(raw: &str) -> Option<PlayerClass> {
        match raw.to_ascii_lowercase().as_str() {
            "pyromancer" | "mage" | "pyro" => Some(PlayerClass::Pyromancer),
            "warden" | "guard" => Some(PlayerClass::Warden),
            "ranger" | "hunter" | "archer" => Some(PlayerClass::Ranger),
            "monk" | "brawler" | "fist" => Some(PlayerClass::Monk),
            "priest" | "cleric" | "healer" => Some(PlayerClass::Priest),
            "warlock" | "hexer" | "summoner" => Some(PlayerClass::Warlock),
            "shade" | "rogue" | "assassin" => Some(PlayerClass::Shade),
            _ => None,
        }
    }
}

/// 职业分支：每个职业三条（首发两条 + 后续扩充的第三条）。
///
/// 分支只决定"额外送哪条签名天赋"（追加到技能书末尾），不引入新的规则系统。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BranchInfo {
    pub class: PlayerClass,
    /// 稳定 id（CLI `--branch <id>` / 日志用）。
    pub id: &'static str,
    /// HUD 标签。
    pub label: &'static str,
    /// 该分支送的签名天赋 id 列表（`data/talents/{id}.talent.scn.json`）。
    pub talents: &'static [&'static str],
}

/// 全部分支（7 职业 × 3）。
pub const BRANCHES: [BranchInfo; 21] = [
    BranchInfo {
        class: PlayerClass::Pyromancer,
        id: "ember",
        label: "EMBER",
        talents: &["ember_burst", "oil_flask"],
    },
    BranchInfo {
        class: PlayerClass::Pyromancer,
        id: "inferno",
        label: "INFERNO",
        talents: &["inferno_wave"],
    },
    BranchInfo {
        class: PlayerClass::Pyromancer,
        id: "ash",
        label: "ASH",
        talents: &["cinder_ring"],
    },
    BranchInfo {
        class: PlayerClass::Warden,
        id: "iron",
        label: "IRON",
        talents: &["iron_guard"],
    },
    BranchInfo {
        class: PlayerClass::Warden,
        id: "bulwark",
        label: "BULWARK",
        talents: &["shield_wall"],
    },
    BranchInfo {
        class: PlayerClass::Warden,
        id: "ironclad",
        label: "IRONCLAD",
        talents: &["retaliate"],
    },
    BranchInfo {
        class: PlayerClass::Ranger,
        id: "hunt",
        label: "HUNT",
        talents: &["piercing_arrow"],
    },
    BranchInfo {
        class: PlayerClass::Ranger,
        id: "trapper",
        label: "TRAPPER",
        talents: &["snare_trap"],
    },
    BranchInfo {
        class: PlayerClass::Ranger,
        id: "falcon",
        label: "FALCON",
        talents: &["volley"],
    },
    BranchInfo {
        class: PlayerClass::Monk,
        id: "fist",
        label: "FIST",
        talents: &["palm_strike"],
    },
    BranchInfo {
        class: PlayerClass::Monk,
        id: "flow",
        label: "FLOW",
        talents: &["flowing_water"],
    },
    BranchInfo {
        class: PlayerClass::Monk,
        id: "storm",
        label: "STORM",
        talents: &["thunder_palm"],
    },
    BranchInfo {
        class: PlayerClass::Priest,
        id: "ash",
        label: "ASH",
        talents: &["ash_ward"],
    },
    BranchInfo {
        class: PlayerClass::Priest,
        id: "mercy",
        label: "MERCY",
        talents: &["benediction"],
    },
    BranchInfo {
        class: PlayerClass::Priest,
        id: "light",
        label: "LIGHT",
        talents: &["radiance"],
    },
    BranchInfo {
        class: PlayerClass::Warlock,
        id: "hex",
        label: "HEX",
        talents: &["soul_rot"],
    },
    BranchInfo {
        class: PlayerClass::Warlock,
        id: "soul",
        label: "SOUL",
        talents: &["soul_harvest"],
    },
    BranchInfo {
        class: PlayerClass::Warlock,
        id: "void",
        label: "VOID",
        talents: &["void_rift"],
    },
    BranchInfo {
        class: PlayerClass::Shade,
        id: "umbra",
        label: "UMBRA",
        talents: &["umbra_veil"],
    },
    BranchInfo {
        class: PlayerClass::Shade,
        id: "venom",
        label: "VENOM",
        talents: &["toxic_bloom"],
    },
    BranchInfo {
        class: PlayerClass::Shade,
        id: "shadow",
        label: "SHADOW",
        talents: &["shadow_clone"],
    },
];

impl PlayerClass {
    /// 该职业的两条分支（顺序即 `--branch` 索引）。
    pub fn branches(self) -> [BranchInfo; 3] {
        let mut out = [BranchInfo {
            class: self,
            id: "",
            label: "",
            talents: &[],
        }; 3];
        let mut index = 0;
        for branch in BRANCHES {
            if branch.class == self && index < 3 {
                out[index] = branch;
                index += 1;
            }
        }
        out
    }
}

/// 玩家选择的分支（资源；0/1 索引，默认分支 A）。
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BranchChoice(pub usize);

impl BranchChoice {
    /// 取该职业下选中的分支信息（越界回退到 0）。
    pub fn resolve(self, class: PlayerClass) -> BranchInfo {
        let branches = class.branches();
        branches[self.0.min(branches.len() - 1)]
    }
}

/// 解析 `--branch`：接受分支 id / 序号（`0`/`1`）。未知返回 `None`。
pub fn parse_branch(class: PlayerClass, raw: &str) -> Option<usize> {
    let raw = raw.trim().to_ascii_lowercase();
    if raw == "0" {
        return Some(0);
    }
    if raw == "1" {
        return Some(1);
    }
    if raw == "2" {
        return Some(2);
    }
    class.branches().iter().position(|branch| branch.id == raw)
}

/// HUD 标题用：`PYROMANCER / EMBER`（分支缺失时只显示职业）。
pub fn class_branch_label(class: PlayerClass, choice: BranchChoice) -> String {
    let branch = choice.resolve(class);
    if branch.label.is_empty() {
        class.label().to_string()
    } else {
        format!("{} / {}", class.label(), branch.label)
    }
}

/// 玩家选择的职业（资源；默认法师，`--class` 可覆盖）。
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ClassChoice(pub PlayerClass);

/// 色觉模式（M5 无障碍）：影响伤害数字/连击/评级的配色，并给伤害数字加类型字母。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorVision {
    /// 默认配色。
    #[default]
    Default,
    /// 红绿色弱：红/绿/橙改用蓝-黄-白系区分。
    Deuteranopia,
    /// 蓝黄色弱：蓝/黄/绿改用红-青-白系区分。
    Tritanopia,
}

impl ColorVision {
    /// 全部模式（切换循环用）。
    pub const ALL: [ColorVision; 3] = [
        ColorVision::Default,
        ColorVision::Deuteranopia,
        ColorVision::Tritanopia,
    ];

    /// 下一个模式（`C` 键循环）。
    pub fn next(self) -> ColorVision {
        match self {
            ColorVision::Default => ColorVision::Deuteranopia,
            ColorVision::Deuteranopia => ColorVision::Tritanopia,
            ColorVision::Tritanopia => ColorVision::Default,
        }
    }

    /// HUD/日志里的短标签。
    pub fn label(self) -> &'static str {
        match self {
            ColorVision::Default => "DEFAULT",
            ColorVision::Deuteranopia => "DEUTERANOPIA",
            ColorVision::Tritanopia => "TRITANOPIA",
        }
    }

    /// 是否启用了无障碍配色（伤害数字加类型字母）。
    pub fn assist(self) -> bool {
        !matches!(self, ColorVision::Default)
    }

    /// 从命令行解析（`--colorblind deu|tri`）。
    pub fn parse(raw: &str) -> Option<ColorVision> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "default" | "off" | "none" => Some(ColorVision::Default),
            "deuteranopia" | "deu" | "deutan" | "rg" | "red-green" => {
                Some(ColorVision::Deuteranopia)
            }
            "tritanopia" | "tri" | "tritan" | "by" | "blue-yellow" => Some(ColorVision::Tritanopia),
            _ => None,
        }
    }
}

/// 色觉设置（资源；`C` 键循环，持久化在 meta 档案里）。
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ColorMode(pub ColorVision);

/// 命令行覆盖（`--colorblind`）：存在时优先于档案里的记忆值。
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColorModeOverride(pub ColorVision);

#[cfg(test)]
mod tests {
    #[test]
    fn player_class_ids_labels_and_parse() {
        use crate::PlayerClass;

        assert_eq!(PlayerClass::default(), PlayerClass::Pyromancer);
        assert_eq!(PlayerClass::Pyromancer.npc_id(), "player_pyromancer");
        assert_eq!(PlayerClass::Warden.npc_id(), "player_warden");
        assert_eq!(PlayerClass::Warden.label(), "WARDEN");
        assert_eq!(PlayerClass::ALL.len(), 7);
        // CLI 解析：大小写不敏感 + 常见别名 + 未知回退。
        assert_eq!(PlayerClass::parse("warden"), Some(PlayerClass::Warden));
        assert_eq!(PlayerClass::parse("WARDEN"), Some(PlayerClass::Warden));
        assert_eq!(PlayerClass::parse("guard"), Some(PlayerClass::Warden));
        assert_eq!(PlayerClass::parse("mage"), Some(PlayerClass::Pyromancer));
        assert_eq!(PlayerClass::parse("ranger"), Some(PlayerClass::Ranger));
        assert_eq!(PlayerClass::parse("hunter"), Some(PlayerClass::Ranger));
        assert_eq!(PlayerClass::parse("monk"), Some(PlayerClass::Monk));
        assert_eq!(PlayerClass::parse("priest"), Some(PlayerClass::Priest));
        assert_eq!(PlayerClass::parse("warlock"), Some(PlayerClass::Warlock));
        assert_eq!(PlayerClass::parse("necromancer"), None);
    }

    #[test]
    fn branches_cover_every_class_and_parse() {
        use crate::{BRANCHES, BranchChoice, PlayerClass, class_branch_label, parse_branch};

        assert_eq!(BRANCHES.len(), 21, "7 职业 × 3 分支");
        for class in PlayerClass::ALL {
            let branches = class.branches();
            assert_eq!(branches.len(), 3, "{} 应有三条分支", class.label());
            assert_ne!(branches[0].id, branches[1].id, "分支 id 不能相同");
            assert_eq!(branches[0].class, class);
            assert_eq!(branches[1].class, class);
            // 每个分支都要有一条签名天赋 id。
            for branch in branches {
                assert!(!branch.talents.is_empty(), "{} 分支缺天赋", branch.id);
                assert!(!branch.label.is_empty());
            }
            // 解析：id / 序号，未知返回 None。
            let first = branches[0].id;
            assert_eq!(parse_branch(class, first), Some(0));
            assert_eq!(parse_branch(class, "1"), Some(1));
            assert_eq!(parse_branch(class, "not-a-branch"), None);
            // HUD 标签带分支。
            assert!(
                class_branch_label(class, BranchChoice(1)).contains(branches[1].label),
                "{} 的标题应包含分支标签",
                class.label()
            );
        }
    }

    #[test]
    fn color_vision_cycles_and_parses() {
        use crate::ColorVision;

        assert_eq!(ColorVision::ALL.len(), 3);
        assert_eq!(ColorVision::Default.next(), ColorVision::Deuteranopia);
        assert_eq!(ColorVision::Deuteranopia.next(), ColorVision::Tritanopia);
        assert_eq!(ColorVision::Tritanopia.next(), ColorVision::Default);
        assert!(!ColorVision::Default.assist());
        assert!(ColorVision::Deuteranopia.assist());
        assert_eq!(ColorVision::parse("deu"), Some(ColorVision::Deuteranopia));
        assert_eq!(ColorVision::parse("tritan"), Some(ColorVision::Tritanopia));
        assert_eq!(ColorVision::parse("off"), Some(ColorVision::Default));
        assert_eq!(ColorVision::parse("nope"), None);
        assert_eq!(ColorVision::Deuteranopia.label(), "DEUTERANOPIA");
    }
}
