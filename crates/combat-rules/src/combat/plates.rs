//! 部位护甲（Armor Plates）：可破坏的护甲板/甲壳/盾牌。
//!
//! ## 为什么放在 combat-rules 而不是表现层
//!
//! 护甲板要**在扣血之前**吸收伤害，并在破碎的同一帧施加破甲效果
//! （与九命 `LethalSave` 同理：跨系统往返会先扣血再回写，出现"先破甲后掉血"的错序）。
//! 所以吸收逻辑内联在 `damage_system`，本模块只提供组件与纯逻辑，对外广播
//! [`PlateBroken`] 供 HUD/日志演出。
//!
//! 数据来自 NPC 场景（`data/npcs/*.npc.scn.json` 的 `armor_plates`），
//! 每条板子有名字、耐久、破碎时施加的状态效果。

use bevy::prelude::*;
use content_data::loaders::effect_loader::EffectAsset;
use value::Milli;

/// 命中方向（相对目标朝向）：正面 / 侧面 / 背面。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitSide {
    Front,
    Flank,
    Back,
}

/// 护甲板覆盖的方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlateSide {
    /// 只挡正面（盾牌）。
    Front,
    /// 只挡背面（背甲）。
    Back,
    /// 全向覆盖（甲壳）。
    #[default]
    All,
}

impl PlateSide {
    /// 这块板子是否覆盖该命中方向（侧面只有全向甲能挡）。
    pub fn covers(self, side: HitSide) -> bool {
        match self {
            PlateSide::All => true,
            PlateSide::Front => side == HitSide::Front,
            PlateSide::Back => side == HitSide::Back,
        }
    }
}

/// 一块护甲板（部位）。
#[derive(Debug, Clone, PartialEq)]
pub struct Plate {
    /// 部位名（数据里的中文名，表现层用 `display_name` 映射 ASCII）。
    pub name: String,
    /// 剩余耐久。
    pub hp: Milli,
    /// 最大耐久（HUD 比例用）。
    pub max_hp: Milli,
    /// 是否已破碎。
    pub broken: bool,
    /// 破碎时给**拥有者**施加的状态效果。
    pub break_effect: Option<Handle<EffectAsset>>,
    /// 破碎时施加的层数。
    pub break_stacks: u8,
    /// 破碎时给**击败者**的额外金币（0 = 无奖励）。
    pub break_gold: i32,
    /// 覆盖方向（默认全向）。
    pub side: PlateSide,
}

impl Plate {
    /// 新建一块满耐久护甲板。
    pub fn new(
        name: impl Into<String>,
        hp: i32,
        break_effect: Option<Handle<EffectAsset>>,
        break_stacks: u8,
    ) -> Self {
        Self::with_gold(name, hp, break_effect, break_stacks, 0)
    }

    /// 带破碎金币奖励的构造（数据层用）。
    pub fn with_gold(
        name: impl Into<String>,
        hp: i32,
        break_effect: Option<Handle<EffectAsset>>,
        break_stacks: u8,
        break_gold: i32,
    ) -> Self {
        let hp = Milli::from_int(hp.max(1));
        Self {
            name: name.into(),
            hp,
            max_hp: hp,
            broken: false,
            break_effect,
            break_stacks: break_stacks.max(1),
            break_gold: break_gold.max(0),
            side: PlateSide::All,
        }
    }

    /// 只覆盖指定方向的护甲板（盾牌只挡正面、背甲只挡背面）。
    #[must_use]
    pub fn with_side(mut self, side: PlateSide) -> Self {
        self.side = side;
        self
    }

    /// 剩余耐久比例（0..=1）。
    pub fn percent(&self) -> f32 {
        if self.max_hp <= Milli::ZERO {
            return 0.0;
        }
        (self.hp.to_f32() / self.max_hp.to_f32()).clamp(0.0, 1.0)
    }
}

/// 一个单位身上的护甲板列表（顺序 = 被击中的优先顺序）。
#[derive(Component, Debug, Clone, Default, PartialEq)]
pub struct ArmorPlates {
    pub plates: Vec<Plate>,
}

/// 一块护甲板破碎（表现层：日志/音效/闪白）。
#[derive(Message, Debug, Clone, PartialEq)]
pub struct PlateBroken {
    pub unit: Entity,
    /// 破碎的部位名。
    pub name: String,
}

impl ArmorPlates {
    /// 按数据构造（`hp <= 0` 的板子会被忽略）。
    #[must_use]
    pub fn new(plates: Vec<Plate>) -> Self {
        Self {
            plates: plates
                .into_iter()
                .filter(|plate| !plate.broken && plate.hp > Milli::ZERO)
                .collect(),
        }
    }

    /// 是否还有未破碎的护甲板。
    pub fn has_armor(&self) -> bool {
        self.plates.iter().any(|plate| !plate.broken)
    }

    /// 第一块未破碎护甲板。
    pub fn first_unbroken(&self) -> Option<&Plate> {
        self.plates.iter().find(|plate| !plate.broken)
    }

    /// 吸收伤害：从第一块未破碎的板子开始扣，返回 `(穿透到生命的伤害, 本次破碎的板子下标)`。
    ///
    /// 单次伤害只会打碎**一块**板子：溢出部分继续结算到生命，不做跨板连续吸收，
    /// 这样"一击破盾 + 掉血"的节奏可预期（多段小伤害则逐段磨盾）。
    pub fn absorb(&mut self, side: HitSide, damage: Milli) -> (Milli, Option<usize>) {
        if damage <= Milli::ZERO {
            return (damage, None);
        }
        // 只挡该方向（或全向）的板子才能吸收：打背面会绕过正面盾。
        let Some(index) = self
            .plates
            .iter()
            .position(|plate| !plate.broken && plate.hp > Milli::ZERO && plate.side.covers(side))
        else {
            return (damage, None);
        };
        let plate_hp = self.plates[index].hp;
        if damage < plate_hp {
            self.plates[index].hp = plate_hp - damage;
            return (Milli::ZERO, None);
        }
        self.plates[index].hp = Milli::ZERO;
        self.plates[index].broken = true;
        (damage - plate_hp, Some(index))
    }

    /// 是否所有板子都已破碎（破板联动的判定用；没有板子也算 false）。
    pub fn all_broken(&self) -> bool {
        !self.plates.is_empty() && self.plates.iter().all(|plate| plate.broken)
    }

    /// 全部板子的总耐久（存档/展示用）。
    pub fn total_hp(&self) -> Milli {
        self.plates
            .iter()
            .filter(|plate| !plate.broken)
            .fold(Milli::ZERO, |sum, plate| sum + plate.hp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absorb_damage_into_plate_then_overflow() {
        let mut armor = ArmorPlates::new(vec![Plate::new("盾牌", 20, None, 1)]);
        // 小伤害：全部被盾吸收。
        let (overflow, broken) = armor.absorb(HitSide::Front, Milli::from_int(12));
        assert_eq!(overflow, Milli::ZERO);
        assert_eq!(broken, None, "12 < 20 不应破盾");
        assert!(armor.has_armor());
        assert_eq!(armor.first_unbroken().map(Plate::percent), Some(0.4));
        // 第二击 15：打穿盾（剩 8），溢出 7 到生命。
        let (overflow, broken) = armor.absorb(HitSide::Front, Milli::from_int(15));
        assert_eq!(overflow, Milli::from_int(7), "溢出应继续结算");
        assert_eq!(broken, Some(0), "第一块板破碎");
        assert!(!armor.has_armor(), "破盾后没有护甲");
        // 之后的伤害全部穿透。
        let (overflow, broken) = armor.absorb(HitSide::Front, Milli::from_int(9));
        assert_eq!(overflow, Milli::from_int(9));
        assert_eq!(broken, None);
    }

    #[test]
    fn absorb_ignores_zero_and_empty() {
        let mut armor = ArmorPlates::new(vec![Plate::new("甲壳", 5, None, 1)]);
        assert_eq!(
            armor.absorb(HitSide::Front, Milli::ZERO),
            (Milli::ZERO, None)
        );
        assert_eq!(
            armor.absorb(HitSide::Front, Milli::from_int(-3)),
            (Milli::from_int(-3), None)
        );
        let mut empty = ArmorPlates::default();
        assert_eq!(
            empty.absorb(HitSide::Front, Milli::from_int(10)),
            (Milli::from_int(10), None)
        );
    }

    #[test]
    fn side_gated_absorption_lets_back_attacks_bypass_front_shield() {
        use super::{HitSide, PlateSide};
        let mut armor = ArmorPlates::new(vec![
            Plate::new("塔盾", 20, None, 1).with_side(PlateSide::Front),
        ]);
        // 正面：盾吸收。
        let (overflow, broken) = armor.absorb(HitSide::Front, Milli::from_int(12));
        assert_eq!((overflow, broken), (Milli::ZERO, None));
        assert_eq!(armor.first_unbroken().map(Plate::percent), Some(0.4));
        // 背面：绕过正面盾，直接穿透（盾耐久不变）。
        let (overflow, broken) = armor.absorb(HitSide::Back, Milli::from_int(15));
        assert_eq!(overflow, Milli::from_int(15), "背面应直接穿透");
        assert_eq!(broken, None);
        assert_eq!(armor.first_unbroken().map(Plate::percent), Some(0.4));
        // 侧面：只有全向甲能挡；这里也穿透。
        let (overflow, _) = armor.absorb(HitSide::Flank, Milli::from_int(5));
        assert_eq!(overflow, Milli::from_int(5));
        // 全向甲（默认）挡一切方向。
        let mut any = ArmorPlates::new(vec![Plate::new("甲壳", 10, None, 1)]);
        assert_eq!(
            any.absorb(HitSide::Back, Milli::from_int(4)),
            (Milli::ZERO, None)
        );
    }
}
