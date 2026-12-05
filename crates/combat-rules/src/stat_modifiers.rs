//! 属性修正的唯一解释处：字符串属性名 → 具体属性类型 → `Adjust<T>`。
//!
//! 装备词条（`ObjectAsset.modifiers`）与状态效果（`EffectAsset.modifiers`）都只写
//! 字符串属性名，本模块负责把名字映射成属性类型，并统一 `set/add/mul/more` 的语义：
//!
//! | op | `Adjust<T>` | 说明 |
//! |---|---|---|
//! | `set` | `Adjust::flat` | 机制层没有覆盖语义，按加法处理（与装备一致） |
//! | `add` | `Adjust::flat` | `value` 是加法值（四舍五入到整数） |
//! | `mul` | `Adjust::more(factor)` | `value` 是**倍率本身**（0.5 = ×0.5） |
//! | `more` | `Adjust::more(factor)` | `value` 是**增量**（0.1 = ×1.1） |
//!
//! 未建模的属性名（如 `fire_damage`）只 warn 一次；调用方据此决定是否算作
//! "有修正"（例如状态效果仍然可以只有周期伤害，不因未建模词条而失效）。

use adjust::Adjust;
use bevy::prelude::*;
use value::{Factor, Milli};

use crate::attributes::{
    Accuracy, Armor, Constitution, Cunning, Dexterity, Evasion, Magic, MindPower, MindSave,
    PhysicalPower, PhysicalSave, SpellPower, SpellSave, Strength, Willpower,
};

/// 修正运算（与配置里的 `set/add/mul/more` 一一对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatOp {
    Set,
    Add,
    Mul,
    More,
}

/// 属性名 → `Adjust<T>`。返回 `false` 表示属性名未建模（已 warn）。
pub fn insert_stat_modifier(
    entity: &mut EntityCommands,
    stat: &str,
    op: StatOp,
    value: f32,
) -> bool {
    macro_rules! stat {
        ($name:literal, $ty:ty) => {
            if stat == $name {
                // 命令在 flush 时目标可能已被同一帧 despawn（敌人刚死）：用 try_insert 静默跳过。
                entity.try_insert(adjust::<$ty>(op, value));
                return true;
            }
        };
    }

    stat!("strength", Strength);
    stat!("dexterity", Dexterity);
    stat!("constitution", Constitution);
    stat!("magic", Magic);
    stat!("willpower", Willpower);
    stat!("cunning", Cunning);
    stat!("accuracy", Accuracy);
    stat!("evasion", Evasion);
    stat!("armor", Armor);
    stat!("physical_power", PhysicalPower);
    stat!("spell_power", SpellPower);
    stat!("mind_power", MindPower);
    stat!("physical_save", PhysicalSave);
    stat!("spell_save", SpellSave);
    stat!("mind_save", MindSave);

    // 例如 `fire_damage`：语义上属于伤害类型，尚未建模成可修正属性。
    warn!("未知的修正属性 `{stat}`（已忽略）");
    false
}

/// 清掉实体上所有已建模的属性修正（用于状态效果换层/重算）。
pub fn remove_stat_modifiers(entity: &mut EntityCommands) {
    entity.remove::<Adjust<Strength>>();
    entity.remove::<Adjust<Dexterity>>();
    entity.remove::<Adjust<Constitution>>();
    entity.remove::<Adjust<Magic>>();
    entity.remove::<Adjust<Willpower>>();
    entity.remove::<Adjust<Cunning>>();
    entity.remove::<Adjust<Accuracy>>();
    entity.remove::<Adjust<Evasion>>();
    entity.remove::<Adjust<Armor>>();
    entity.remove::<Adjust<PhysicalPower>>();
    entity.remove::<Adjust<SpellPower>>();
    entity.remove::<Adjust<MindPower>>();
    entity.remove::<Adjust<PhysicalSave>>();
    entity.remove::<Adjust<SpellSave>>();
    entity.remove::<Adjust<MindSave>>();
}

/// 词条运算 → `Adjust<T>`。
pub fn adjust<T: Component>(op: StatOp, value: f32) -> Adjust<T> {
    match op {
        StatOp::Set | StatOp::Add => Adjust::flat(Milli::from_int(value.round() as i32)),
        // `mul` 的 `value` 是倍率本身（0.5 = ×0.5）。
        StatOp::Mul => Adjust::more(Factor::from_percent((value * 100.0).round() as i32)),
        // `more` 的 `value` 是增量（0.1 = ×1.1）。
        StatOp::More => Adjust::more(Factor::from_percent(((1.0 + value) * 100.0).round() as i32)),
    }
}

#[cfg(test)]
mod tests {
    use super::StatOp;
    use crate::attributes::Strength;
    use adjust::Modifier;

    #[test]
    fn mul_value_is_multiplier_itself() {
        // 与装备一致：`mul 0.5` = ×0.5，`more 0.1` = ×1.1。
        match super::adjust::<Strength>(StatOp::Mul, 0.5).modifier() {
            Modifier::More(factor) => {
                assert_eq!(factor, value::Factor::from_percent(50), "mul 是倍率本身");
            }
            other => panic!("应为 More，实际 {other:?}"),
        }
        match super::adjust::<Strength>(StatOp::More, 0.1).modifier() {
            Modifier::More(factor) => assert_eq!(factor, value::Factor::from_percent(110)),
            other => panic!("应为 More，实际 {other:?}"),
        }
    }
}
