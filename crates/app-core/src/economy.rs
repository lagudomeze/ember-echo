//! 经济与掉落数值 helper。
//!
//! 负责：装备稀有度/词缀/掉落掷骰、诅咒等级与倍率、无尽深度奖励、余烬折算、
//! 药水/金币/主动道具库存。
//! 不负责：跨局档案与商店/事件目录结构（见 `meta` / `catalog`）。

use bevy::prelude::*;

/// 掉落装备稀有度（Boss 战利品用；决定额外词缀强度）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LootRarity {
    Common,
    Rare,
    Epic,
}

impl LootRarity {
    /// HUD/日志里的短标签。
    pub fn label(self) -> &'static str {
        match self {
            LootRarity::Common => "COMMON",
            LootRarity::Rare => "RARE",
            LootRarity::Epic => "EPIC",
        }
    }

    /// HUD 里的单字母标签（`GEAR iron_sword[R]`）。
    pub fn short(self) -> &'static str {
        match self {
            LootRarity::Common => "C",
            LootRarity::Rare => "R",
            LootRarity::Epic => "E",
        }
    }

    /// 词缀数值：普通 1 / 稀有 2 / 史诗 3。
    pub fn bonus(self) -> i32 {
        match self {
            LootRarity::Common => 1,
            LootRarity::Rare => 2,
            LootRarity::Epic => 3,
        }
    }
}

/// 掉落装备的随机词缀。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LootAffix {
    /// 强健：体质（每点 ≈ +3.5 HP）。
    Robust,
    /// 力量。
    Mighty,
    /// 敏捷。
    Swift,
    /// 法术强度（定点属性能量，按点数加）。
    Focused,
}

impl LootAffix {
    /// 全部词缀（随机池）。
    pub const ALL: [LootAffix; 4] = [
        LootAffix::Robust,
        LootAffix::Mighty,
        LootAffix::Swift,
        LootAffix::Focused,
    ];

    /// 属性修正用的属性名（与 `stat_modifiers` 的键一致）。
    pub fn stat(self) -> &'static str {
        match self {
            LootAffix::Robust => "constitution",
            LootAffix::Mighty => "strength",
            LootAffix::Swift => "dexterity",
            LootAffix::Focused => "spell_power",
        }
    }

    /// 日志短标签。
    pub fn label(self) -> &'static str {
        match self {
            LootAffix::Robust => "VITAL",
            LootAffix::Mighty => "MIGHT",
            LootAffix::Swift => "SWIFT",
            LootAffix::Focused => "FOCUS",
        }
    }
}

/// 一次掉落词缀掷骰结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LootRoll {
    pub rarity: LootRarity,
    pub affix: LootAffix,
}

/// 本局已装备的掉落品质（HUD 显示 `GEAR 武器[品质] / …` 用）。
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GearQuality {
    pub weapon: Option<LootRarity>,
    /// 副手（盾牌）掉落品质。
    pub offhand: Option<LootRarity>,
    pub armor: Option<LootRarity>,
    pub accessory: Option<LootRarity>,
}

/// 诅咒等级上限（同时穿 3 件以上诅咒装不再加层）。
pub const CURSE_TIER_MAX: u8 = 3;

/// 由已装备诅咒装备数量换算诅咒等级（0–3）。
pub fn curse_tier(equipped_curses: u32) -> u8 {
    equipped_curses.min(u32::from(CURSE_TIER_MAX)) as u8
}

/// 诅咒等级 → 击杀金币倍率（每级 +25%）。
pub fn curse_tier_gold_multiplier(tier: u8) -> f32 {
    1.0 + f32::from(tier.min(CURSE_TIER_MAX)) * 0.25
}

/// 诅咒等级 → 结算余烬倍率（每级 +10%）。
pub fn curse_tier_ember_multiplier(tier: u8) -> f32 {
    1.0 + f32::from(tier.min(CURSE_TIER_MAX)) * 0.10
}

/// 诅咒等级 → 掉落稀有度掷点加成（每级 +2，与无尽深度加成相加）。
pub fn curse_tier_loot_bonus(tier: u8) -> u32 {
    u32::from(tier.min(CURSE_TIER_MAX)) * 2
}

/// 诅咒等级 HUD 文案：`CURSE TIER 2/3`。
pub fn curse_tier_label(tier: u8) -> String {
    format!("CURSE TIER {}/{CURSE_TIER_MAX}", tier.min(CURSE_TIER_MAX))
}

/// 幕数 → 该幕敌人生成时的「empower」层数（纯函数；第 1-2 幕无加成）。
///
/// 普通 5 幕封顶 3 层；**无尽深度每 2 幕再 +1**（第 6 幕 4 层、第 8 幕 5 层…），
/// 上限 10 层，避免无限堆叠到数值失控。
pub fn act_enemy_power_stacks(act: u32) -> u8 {
    let base = match act {
        0..=2 => 0,
        3 => 1,
        4 => 2,
        _ => 3,
    };
    // 深渊里程碑：第 10/15 幕额外各 +1 层压迫（配合深层 Boss/事件）。
    let milestone = u8::from(act >= 10) + u8::from(act >= 15);
    (base + endless_depth(act).div_ceil(2) as u8 + milestone).min(10)
}

/// 无尽深度（第 5 幕之后每多一幕 +1；普通 5 幕局恒为 0）。
pub fn endless_depth(act: u32) -> u32 {
    act.saturating_sub(5)
}

/// 无尽深度奖励倍率（金币与结算余烬共用）：每深 1 幕 +12%，无上限但线性。
pub fn depth_reward_multiplier(act: u32) -> f32 {
    1.0 + 0.12 * endless_depth(act) as f32
}

/// 无尽深度掉落加成（加到稀有度掷点上，单位 = 百分点点数）：每深 1 幕 +3。
///
/// 掷点区间见 `app-sim` 的稀有度表（0-59 普通 / 60-89 稀有 / 90+ 史诗）。
pub fn depth_loot_bonus(act: u32) -> u32 {
    (endless_depth(act) * 3).min(30)
}

/// 一局结束折算的余烬收入（纯函数）：金币收入 / 4。
pub fn embers_earned(gold_earned: u32) -> u32 {
    gold_earned / 4
}

/// 治疗药水库存（酒馆购买；F 键饮用）。
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Potions(pub u32);

/// 药水库存上限。
pub const POTION_CAP: u32 = 3;

/// 本局金币（击杀获得；波间商店消费）。
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Gold(pub u32);

/// 主动道具库存（火焰瓶 / 束缚陷阱；`G` / `V` 使用）。
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Consumables {
    pub fire_flasks: u32,
    pub traps: u32,
}

/// 主动道具库存上限。
pub const CONSUMABLE_CAP: u32 = 3;

impl Consumables {
    /// HUD 文案：`FLASK 1  TRAP 2`。
    pub fn hud_label(self) -> String {
        format!("FLASK {}  TRAP {}", self.fire_flasks, self.traps)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn endless_depth_rewards_scale_linearly() {
        use crate::{depth_loot_bonus, depth_reward_multiplier, endless_depth};

        assert_eq!(endless_depth(0), 0);
        assert_eq!(endless_depth(5), 0, "普通 5 幕没有深度");
        assert_eq!(endless_depth(6), 1);
        assert_eq!(endless_depth(9), 4);
        assert!((depth_reward_multiplier(5) - 1.0).abs() < 1e-6);
        assert!((depth_reward_multiplier(6) - 1.12).abs() < 1e-6);
        assert!((depth_reward_multiplier(10) - 1.60).abs() < 1e-6);
        assert_eq!(depth_loot_bonus(5), 0);
        assert_eq!(depth_loot_bonus(6), 3);
        assert_eq!(depth_loot_bonus(20), 30, "掉落加成封顶 30 点");
    }

    #[test]
    fn curse_tier_clamps_and_scales_rewards() {
        use crate::{
            CURSE_TIER_MAX, curse_tier, curse_tier_ember_multiplier, curse_tier_gold_multiplier,
            curse_tier_label,
        };
        assert_eq!(curse_tier(0), 0);
        assert_eq!(curse_tier(2), 2);
        assert_eq!(curse_tier(9), CURSE_TIER_MAX, "超过上限封顶");
        assert!((curse_tier_gold_multiplier(0) - 1.0).abs() < 1e-6);
        assert!(
            (curse_tier_gold_multiplier(3) - 1.75).abs() < 1e-6,
            "三级 +75%"
        );
        assert!(
            (curse_tier_ember_multiplier(3) - 1.30).abs() < 1e-6,
            "三级 +30%"
        );
        assert_eq!(curse_tier_label(0), "CURSE TIER 0/3");
        assert_eq!(curse_tier_label(2), "CURSE TIER 2/3");
        assert_eq!(curse_tier_label(9), "CURSE TIER 3/3");
        assert_eq!(crate::curse_tier_loot_bonus(0), 0);
        assert_eq!(crate::curse_tier_loot_bonus(2), 4);
        assert_eq!(crate::curse_tier_loot_bonus(9), 6, "封顶 3 级");
    }
}
