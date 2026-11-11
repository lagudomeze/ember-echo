//! 装备：`Loadout` 里的句柄 → 关系实体 + `Adjust<T>` 修正。
//!
//! 数据只描述"改哪个属性、怎么改、多少"（`ObjectAsset.modifiers`），
//! 真正的累加交给 `prototype::base::Adjust` + `Final<T>`：
//! 属性链的 `AdjustSources` 是 `(Equipment,)`，所以挂在装备实体上的
//! `Adjust<Strength>` 会自动进入 `Final<Strength>`，再级联到派生属性。
//!
//! 关系：`EquipOf(角色)` ←→ `Equipment(Vec<Entity>)`，与 `prototype` 的
//! 关系修正机制一致（`AdjustSources` 收集的是**关系目标**上的 `Adjust`）。

use core::marker::PhantomData;

use bevy::asset::Handle;
use bevy::prelude::*;
use prototype::base::Adjust;
use prototype::relationship::restore_empty;
use prototype::value::{Factor, Value};

use crate::attributes::{
    Accuracy, Armor, Constitution, Cunning, Dexterity, Evasion, Magic, MindPower, MindSave,
    PhysicalPower, PhysicalSave, SpellPower, SpellSave, Strength, Willpower,
};
use crate::components::Loadout;
use crate::loaders::object_loader::{EquipSlot, ObjectAsset, ObjectKind, ObjectModifierOp};

// ---------------------------------------------------------------------------
// 关系
// ---------------------------------------------------------------------------

/// 装备实体指向它的穿戴者。
#[derive(Component, Debug, Clone, Copy)]
#[relationship(relationship_target = Equipment)]
pub struct EquipOf(pub Entity);

/// 穿戴者身上的装备实体列表（关系目标）。
#[derive(Component, Default, Debug, Clone)]
#[relationship_target(relationship = EquipOf)]
#[component(on_remove = restore_empty::<Equipment>)]
pub struct Equipment(Vec<Entity>);

/// 一件已装备的物品（表现层/调试用；数值在 `Adjust` 组件上）。
#[derive(Component, Debug, Clone)]
pub struct EquippedItem {
    pub source: Handle<ObjectAsset>,
    pub kind: ObjectKind,
    pub slot: EquipSlot,
}

// ---------------------------------------------------------------------------
// 同步
// ---------------------------------------------------------------------------

/// `Loadout` 变化 → 重建装备实体。
///
/// 先 despawn 旧装备再生成新的：`Adjust` 是"该实体的全部修正"，
/// 增量更新容易残留（换掉武器后旧武器的 +2 力量还在）。
pub fn sync_equipment(
    mut commands: Commands,
    actors: Query<(Entity, &Loadout, Option<&Equipment>), Changed<Loadout>>,
    objects: Res<Assets<ObjectAsset>>,
) {
    for (actor, loadout, current) in &actors {
        if let Some(equipment) = current {
            for entity in equipment.collection() {
                commands.entity(*entity).try_despawn();
            }
        }
        for handle in loadout.all() {
            let Some(object) = objects.get(handle) else {
                // 资产还没加载完：`Loadout` 不变就不会重试，这里只记录。
                warn!("装备 {:?} 尚未加载", handle.path());
                continue;
            };
            let mut entity = commands.spawn((
                EquipOf(actor),
                EquippedItem {
                    source: handle.clone(),
                    kind: object.kind,
                    slot: object.slot,
                },
            ));
            apply_object(&mut entity, object);
        }
    }
}

/// 把物品的数值转成关系实体上的 `Adjust<T>`。
fn apply_object(entity: &mut EntityCommands, object: &ObjectAsset) {
    if object.accuracy != 0 {
        entity.insert(flat::<Accuracy>(object.accuracy));
    }
    if object.evasion != 0 {
        entity.insert(flat::<Evasion>(object.evasion));
    }
    if object.armor != 0 {
        entity.insert(flat::<Armor>(object.armor));
    }
    for modifier in &object.modifiers {
        apply_modifier(entity, modifier);
    }
}

/// 词条名 → 具体属性类型。这是属性名唯一的**解释处**（配置只写字符串）。
fn apply_modifier(
    entity: &mut EntityCommands,
    modifier: &crate::loaders::object_loader::ModifierSpec,
) {
    macro_rules! stat {
        ($name:literal, $ty:ty) => {
            if modifier.stat == $name {
                entity.insert(adjust::<$ty>(modifier.op, modifier.value));
                return;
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
    warn!("未知的装备修正属性 `{}`（已忽略）", modifier.stat);
}

/// 词条运算 → `Adjust`。`Set` 在 `Adjust` 里没有对应（机制层不支持覆盖），按 `Flat` 处理。
fn adjust<T: Component>(op: ObjectModifierOp, value: f32) -> Adjust<T> {
    match op {
        ObjectModifierOp::Set | ObjectModifierOp::Add => {
            Adjust::Flat(Value::from_int(value.round() as i32), PhantomData)
        }
        // `mul` 的 `value` 是**倍率本身**（`0.5` = ×0.5）。
        ObjectModifierOp::Mul => {
            Adjust::More(Factor::new((value * 100.0).round() as i32), PhantomData)
        }
        // `more` 的 `value` 是**增量**（`0.1` = ×1.1）。
        ObjectModifierOp::More => Adjust::More(
            Factor::new(((1.0 + value) * 100.0).round() as i32),
            PhantomData,
        ),
    }
}

/// 固定值修正（`+N`）。
fn flat<T: Component>(value: i32) -> Adjust<T> {
    Adjust::Flat(Value::from_int(value), PhantomData)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifier_ops_map_to_adjust() {
        assert!(matches!(
            adjust::<Strength>(ObjectModifierOp::Add, 2.0),
            Adjust::Flat(_, _)
        ));
        assert!(matches!(
            adjust::<Strength>(ObjectModifierOp::More, 0.1),
            Adjust::More(_, _)
        ));
        match adjust::<Strength>(ObjectModifierOp::Mul, 0.5) {
            Adjust::More(factor, _) => assert_eq!(factor.raw(), 50, "mul 的 value 是倍率本身"),
            _ => panic!("应为 More"),
        }
        // `more` 0.1 = ×1.1
        match adjust::<Strength>(ObjectModifierOp::More, 0.1) {
            Adjust::More(factor, _) => assert_eq!(factor.raw(), 110),
            _ => panic!("应为 More"),
        }
    }
}
