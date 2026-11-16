//! 战斗派生值的读取视图。

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use recompute::{Computable, Final, NoParams};
use value::Milli;

/// 命中：`accuracy vs evasion` 的攻方。
#[derive(Component, Debug, Clone, Copy)]
pub struct Accuracy;
/// 闪避：`accuracy vs evasion` 的守方。
#[derive(Component, Debug, Clone, Copy)]
pub struct Evasion;
/// 护甲：物理伤害的平减来源。
#[derive(Component, Debug, Clone, Copy)]
pub struct Armor;
/// 物理强度：物理伤害公式与状态强度的输入。
#[derive(Component, Debug, Clone, Copy)]
pub struct PhysicalPower;
/// 法术强度：法术伤害公式与状态强度的输入。
#[derive(Component, Debug, Clone, Copy)]
pub struct SpellPower;
/// 精神强度：精神伤害公式与状态强度的输入。
#[derive(Component, Debug, Clone, Copy)]
pub struct MindPower;
/// 物理豁免：抵抗物理控制/减益。
#[derive(Component, Debug, Clone, Copy)]
pub struct PhysicalSave;
/// 法术豁免：抵抗法术控制/减益。
#[derive(Component, Debug, Clone, Copy)]
pub struct SpellSave;
/// 精神豁免：抵抗精神控制/减益。
#[derive(Component, Debug, Clone, Copy)]
pub struct MindSave;
/// 抗性：v0 先用一个统一值，后续按元素拆。
#[derive(Component, Debug, Clone, Copy)]
pub struct Resist;

/// 一次读取所有派生值；缺失的字段为 `None`。
#[derive(QueryData)]
pub struct StatView {
    pub accuracy: Option<&'static Final<Accuracy>>,
    pub evasion: Option<&'static Final<Evasion>>,
    pub armor: Option<&'static Final<Armor>>,
    pub physical_power: Option<&'static Final<PhysicalPower>>,
    pub spell_power: Option<&'static Final<SpellPower>>,
    pub mind_power: Option<&'static Final<MindPower>>,
    pub physical_save: Option<&'static Final<PhysicalSave>>,
    pub spell_save: Option<&'static Final<SpellSave>>,
    pub mind_save: Option<&'static Final<MindSave>>,
    pub resist: Option<&'static Final<Resist>>,
}

pub fn accuracy(view: &StatViewItem<'_, '_>) -> Option<Milli> {
    view.accuracy.map(|value| value.value())
}

pub fn evasion(view: &StatViewItem<'_, '_>) -> Option<Milli> {
    view.evasion.map(|value| value.value())
}

pub fn armor(view: &StatViewItem<'_, '_>) -> Option<Milli> {
    view.armor.map(|value| value.value())
}

pub fn physical_power(view: &StatViewItem<'_, '_>) -> Option<Milli> {
    view.physical_power.map(|value| value.value())
}

pub fn spell_power(view: &StatViewItem<'_, '_>) -> Option<Milli> {
    view.spell_power.map(|value| value.value())
}

pub fn mind_power(view: &StatViewItem<'_, '_>) -> Option<Milli> {
    view.mind_power.map(|value| value.value())
}

pub fn physical_save(view: &StatViewItem<'_, '_>) -> Option<Milli> {
    view.physical_save.map(|value| value.value())
}

pub fn spell_save(view: &StatViewItem<'_, '_>) -> Option<Milli> {
    view.spell_save.map(|value| value.value())
}

pub fn mind_save(view: &StatViewItem<'_, '_>) -> Option<Milli> {
    view.mind_save.map(|value| value.value())
}

pub fn resist(view: &StatViewItem<'_, '_>) -> Option<Milli> {
    view.resist.map(|value| value.value())
}

/// 物理强度重算的输入（v0 的示例用）。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct BasePower(pub Milli);

impl Computable for PhysicalPower {
    type Input = &'static BasePower;
    type InputFilter = Changed<BasePower>;
    type Params = NoParams;

    fn compute_base<'w, 's>(
        input: &<Self::Input as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Milli {
        input.0
    }
}
