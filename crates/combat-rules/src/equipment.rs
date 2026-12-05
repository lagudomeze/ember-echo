//! 装备：`Loadout` 里的句柄 → 关系实体 + `Adjust<T>` 修正。
//!
//! 数据只描述"改哪个属性、怎么改、多少"（`ObjectAsset.modifiers`），
//! 真正的累加交给机制层：`adjust::Adjust` + `recompute::Final<T>`。
//! 属性链的关系组是 `(&Equipment,)`，所以挂在装备实体上的
//! `Adjust<Strength>` 会自动进入 `Final<Strength>`，再级联到派生属性。
//!
//! 关系：`EquipOf(角色)` ←→ `Equipment(Vec<Entity>)`；收集的是**关系目标**上
//! 的 `Adjust`（`adjust::EntitySpec` 的约定）。

use adjust::{Adjust, restore_empty};
use bevy::asset::Handle;
use bevy::prelude::*;
use value::Milli;

use crate::attributes::{Accuracy, Armor, Evasion};
use crate::combat::plates::{ArmorPlates, Plate, PlateSide};
use crate::components::Loadout;
use crate::stat_modifiers::{StatOp, insert_stat_modifier};
use content_data::loaders::object_loader::{EquipSlot, ObjectAsset, ObjectKind, ObjectModifierOp};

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
    /// 是否诅咒装备（HUD 标记/日志用）。
    pub cursed: bool,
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
    actors: Query<
        (
            Entity,
            &Loadout,
            Option<&Equipment>,
            Option<&EquipmentPlates>,
        ),
        Changed<Loadout>,
    >,
    objects: Res<Assets<ObjectAsset>>,
) {
    for (actor, loadout, current, had_equipment_plates) in &actors {
        if let Some(equipment) = current {
            for entity in equipment.collection() {
                commands.entity(*entity).try_despawn();
            }
        }
        // 护甲板来自装备（盾牌）：每次 Loadout 变化都整体重建，卸下即移除。
        let mut plates = Vec::new();
        for handle in loadout.all() {
            let Some(object) = objects.get(handle) else {
                // 资产还没加载完：`Loadout` 不变就不会重试，这里只记录。
                warn!("装备 {:?} 尚未加载", handle.path());
                continue;
            };
            if let Some(spec) = &object.plate {
                plates.push(
                    Plate::with_gold(spec.name.clone(), spec.hp, None, 1, spec.break_gold)
                        .with_side(plate_side(spec.side)),
                );
            }
            let mut entity = commands.spawn((
                EquipOf(actor),
                EquippedItem {
                    source: handle.clone(),
                    kind: object.kind,
                    slot: object.slot,
                    cursed: object.has_curse(),
                },
            ));
            apply_object(&mut entity, object);
        }
        let mut actor_commands = commands.entity(actor);
        if plates.is_empty() {
            // 只清理**装备提供过**的护甲板：NPC 数据自带的护甲板不能被装备同步抹掉。
            if had_equipment_plates.is_some() {
                actor_commands.remove::<(EquipmentPlates, ArmorPlates)>();
            }
        } else {
            actor_commands.insert((EquipmentPlates, ArmorPlates::new(plates)));
        }
    }
}

/// 装备域方向 → 战斗规则方向。
fn plate_side(side: content_data::loaders::object_loader::PlateSideSpec) -> PlateSide {
    use content_data::loaders::object_loader::PlateSideSpec;
    match side {
        PlateSideSpec::Front => PlateSide::Front,
        PlateSideSpec::Back => PlateSide::Back,
        PlateSideSpec::All => PlateSide::All,
    }
}

/// 标记：角色身上的护甲板由装备提供（卸下时只清理这类护甲板）。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct EquipmentPlates;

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
    // 同一属性可能出现在多条词条里（正词条 + 诅咒是典型情况）；`Adjust<T>` 是单个
    // 组件，逐条 insert 会互相覆盖，所以先把 `add` 类词条按属性合并，再一次性写入。
    let mut adds: std::collections::HashMap<&str, f32> = std::collections::HashMap::new();
    let curse_modifiers = object
        .curse
        .as_ref()
        .map_or(&[][..], |curse| curse.modifiers.as_slice())
        .iter();
    for modifier in object.modifiers.iter().chain(curse_modifiers) {
        match modifier.op {
            ObjectModifierOp::Add => {
                *adds.entry(modifier.stat.as_str()).or_default() += modifier.value;
            }
            _ => apply_modifier(entity, modifier),
        }
    }
    for (stat, value) in adds {
        if value.abs() < f32::EPSILON {
            continue;
        }
        insert_stat_modifier(entity, stat, StatOp::Add, value);
    }
}

/// 词条名 → 具体属性类型（解释逻辑在 [`crate::stat_modifiers`]，装备与状态效果共用）。
fn apply_modifier(
    entity: &mut EntityCommands,
    modifier: &content_data::loaders::object_loader::ModifierSpec,
) {
    let op = match modifier.op {
        ObjectModifierOp::Set => StatOp::Set,
        ObjectModifierOp::Add => StatOp::Add,
        ObjectModifierOp::Mul => StatOp::Mul,
        ObjectModifierOp::More => StatOp::More,
    };
    insert_stat_modifier(entity, &modifier.stat, op, modifier.value);
}

/// 固定值修正（`+N`）。
fn flat<T: Component>(value: i32) -> Adjust<T> {
    Adjust::flat(Milli::from_int(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attributes::Strength;
    use adjust::Modifier;
    use value::Factor;

    /// 测试用：把装备词条运算映射成共享的 `StatOp`。
    fn adjust<T: Component>(op: ObjectModifierOp, value: f32) -> Adjust<T> {
        let op = match op {
            ObjectModifierOp::Set => StatOp::Set,
            ObjectModifierOp::Add => StatOp::Add,
            ObjectModifierOp::Mul => StatOp::Mul,
            ObjectModifierOp::More => StatOp::More,
        };
        crate::stat_modifiers::adjust::<T>(op, value)
    }

    #[test]
    fn modifier_ops_map_to_adjust() {
        assert!(matches!(
            adjust::<Strength>(ObjectModifierOp::Add, 2.0).modifier(),
            Modifier::Flat(_)
        ));
        match adjust::<Strength>(ObjectModifierOp::Mul, 0.5).modifier() {
            Modifier::More(factor) => {
                assert_eq!(factor, Factor::from_percent(50), "mul 的 value 是倍率本身")
            }
            other => panic!("应为 More，实际 {other:?}"),
        }
        // `more` 0.1 = ×1.1
        match adjust::<Strength>(ObjectModifierOp::More, 0.1).modifier() {
            Modifier::More(factor) => assert_eq!(factor, Factor::from_percent(110)),
            other => panic!("应为 More，实际 {other:?}"),
        }
    }
}
