//! 单位、属性与装备。
//!
//! 这里把 ToME4 的“属性 → 派生 → 装备修正”用 `prototype::{resolve, derived}` 拼出来：
//!
//! - 六项主属性是 [`BaseStat`]（ZST + `Raw<T>`，可被装备 [`Adjust`]）；
//! - 命中 / 闪避 / 护甲 / 最大生命 / 三系强度 / 三系豁免是 [`Computed`]；
//! - 装备是关系实体：`EquipOf(actor)` + `Adjust<某个属性>`。
//!
//! HP / 耐力 / 法力都实现 `prototype::resource::Pool`，
//! 用 `Pool::recompute` 重算上限并顺手截断当前值；
//! 悖论实现 `Gauge`——机制层只存 current/target 与 diff。
//!
//! 注意：`BaseStat` / `Computed` 的 `recompute` 只支持 `Flat / Incr / More`，**不支持 `Set`**；
//! 并且它用默认累加器，不读属性自己的 `AccumulatorSpec` / `Bounds`。
//! 这两点会在“完备性”结论里列为缺口。

use core::marker::PhantomData;

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use prototype::action::DecisionSlot;
use prototype::random::Chance;
use prototype::relationship::restore_empty;
use prototype::derived::{Computed, InputSources, NoParams};
use prototype::resolve::{Adjust, BaseStat, Final};
use prototype::resource::{Gauge, Pool, Current};
use prototype::spatial::{Footprint, TilePos};
use prototype::value::{Factor, Value};

use crate::math::{add, mul_factor};

// ---------------------------------------------------------------------------
// 伤害类型与阵营
// ---------------------------------------------------------------------------

/// ToME4 的伤害类型（简化到流程验证需要的 8 种）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(usize)]
pub enum DamageType {
    Physical = 0,
    Fire,
    Cold,
    Lightning,
    Acid,
    Arcane,
    Mind,
    Blight,
}

impl DamageType {
    pub const COUNT: usize = 8;

    pub const ALL: [DamageType; Self::COUNT] = [
        DamageType::Physical,
        DamageType::Fire,
        DamageType::Cold,
        DamageType::Lightning,
        DamageType::Acid,
        DamageType::Arcane,
        DamageType::Mind,
        DamageType::Blight,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    /// 伤害类型走哪一系强度 / 豁免。
    pub const fn power_kind(self) -> PowerKind {
        match self {
            DamageType::Physical => PowerKind::Physical,
            DamageType::Mind => PowerKind::Mind,
            _ => PowerKind::Spell,
        }
    }
}

/// ToME4 的三系强度 / 豁免。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PowerKind {
    Physical,
    Spell,
    Mind,
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Faction {
    Player,
    Hostile,
    Neutral,
}

// ---------------------------------------------------------------------------
// 资源池：HP / 耐力 / 法力共用 Pool，悖论用 Gauge
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Health;

impl Pool for Health {
    type MaxInputSources = (Constitution,);
    type MaxAdjustSources = (Equipment,);
    type MaxParams = NoParams;

    fn max_base<'w, 's>(
        inputs: <<Self::MaxInputSources as InputSources>::QueryData as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Value {
        let (con,) = inputs;
        add(
            Value::from_int(25),
            mul_factor(*con.val(), Factor::new(350)),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamina;

impl Pool for Stamina {
    type MaxInputSources = (Willpower,);
    type MaxAdjustSources = (Equipment,);
    type MaxParams = NoParams;

    fn max_base<'w, 's>(
        inputs: <<Self::MaxInputSources as InputSources>::QueryData as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Value {
        let (wil,) = inputs;
        add(
            Value::from_int(100),
            mul_factor(*wil.val(), Factor::new(200)),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mana;

impl Pool for Mana {
    type MaxInputSources = (Magic, Willpower);
    type MaxAdjustSources = (Equipment,);
    type MaxParams = NoParams;

    fn max_base<'w, 's>(
        inputs: <<Self::MaxInputSources as InputSources>::QueryData as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Value {
        let (mag, wil) = inputs;
        add(
            Value::from_int(50),
            add(
                mul_factor(*mag.val(), Factor::new(300)),
                mul_factor(*wil.val(), Factor::new(200)),
            ),
        )
    }
}

pub type HealthPool = Current<Health>;
pub type StaminaPool = Current<Stamina>;
pub type ManaPool = Current<Mana>;

/// 默认资源池上限（本实验统一 100；内容表可按职业覆盖）。
pub const DEFAULT_POOL_MAX: Value = Value::from_int(100);
/// 悖论默认目标：ToME4 的 raw paradox 从 0 开始，目标值由 Spacetime Tuning 设定。
pub const DEFAULT_PARADOX_TARGET: Value = Value::ZERO;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paradox;

impl Gauge for Paradox {}

// ---------------------------------------------------------------------------
// 运行时组件
// ---------------------------------------------------------------------------

/// 参与命中、伤害、豁免的数值快照。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CombatStats {
    pub accuracy: Value,
    pub evasion: Value,
    pub physical_power: Value,
    pub spell_power: Value,
    pub mind_power: Value,
    pub physical_save: Value,
    pub spell_save: Value,
    pub mind_save: Value,
    pub armor: Value,
    pub armor_pen: Value,
    /// 护甲韧性：最多吸收这一击的百分之多少（`Factor::new(30)` = 30%）。
    pub hardiness: Factor,
    pub crit_chance: Chance,
    pub crit_mult: Factor,
    /// 动作速度倍率：`Factor::BASE` = 正常；`200` = 动作时间减半。
    pub speed: Factor,
}

impl Default for CombatStats {
    fn default() -> Self {
        Self {
            accuracy: Value::from_int(15),
            evasion: Value::from_int(8),
            physical_power: Value::from_int(10),
            spell_power: Value::from_int(10),
            mind_power: Value::from_int(10),
            physical_save: Value::from_int(10),
            spell_save: Value::from_int(10),
            mind_save: Value::from_int(10),
            armor: Value::ZERO,
            armor_pen: Value::ZERO,
            hardiness: Factor::new(30),
            crit_chance: Chance::from_percent(5),
            crit_mult: Factor::new(160),
            speed: Factor::BASE,
        }
    }
}

impl CombatStats {
    pub const fn power(&self, kind: PowerKind) -> Value {
        match kind {
            PowerKind::Physical => self.physical_power,
            PowerKind::Spell => self.spell_power,
            PowerKind::Mind => self.mind_power,
        }
    }

    pub const fn save(&self, kind: PowerKind) -> Value {
        match kind {
            PowerKind::Physical => self.physical_save,
            PowerKind::Spell => self.spell_save,
            PowerKind::Mind => self.mind_save,
        }
    }

    pub fn with_all_powers(mut self, power: Value) -> Self {
        self.physical_power = power;
        self.spell_power = power;
        self.mind_power = power;
        self
    }

    pub fn with_all_saves(mut self, save: Value) -> Self {
        self.physical_save = save;
        self.spell_save = save;
        self.mind_save = save;
        self
    }
}

/// 抗性：存的是**伤害倍率**（`Factor::BASE` = 0% 抗性，`Factor::new(30)` = 70% 抗性）。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resistances {
    values: [Factor; DamageType::COUNT],
}

impl Default for Resistances {
    fn default() -> Self {
        Self {
            values: [Factor::BASE; DamageType::COUNT],
        }
    }
}

impl Resistances {
    pub const fn get(&self, kind: DamageType) -> Factor {
        self.values[kind.index()]
    }

    pub fn set(&mut self, kind: DamageType, multiplier: Factor) {
        self.values[kind.index()] = multiplier;
    }

    pub fn with(mut self, kind: DamageType, multiplier: Factor) -> Self {
        self.set(kind, multiplier);
        self
    }

    /// 设置“抗性百分比”：`percent = 70` → 承伤 ×0.3。
    pub fn with_resist(mut self, kind: DamageType, percent: i32) -> Self {
        self.set(kind, Factor::percent(-percent));
        self
    }

    /// 乘法叠加一层抗性：60% + 30% → 承伤 ×0.4 × ×0.7 = ×0.28（72%）。
    pub fn stack_resist(&mut self, kind: DamageType, percent: i32) {
        let extra = Factor::percent(-percent);
        let current = self.get(kind);
        self.set(kind, current * extra);
    }
}

/// 抗性穿透：百分点（`Factor::new(20)` = 抵掉 20% 抗性）。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Penetrations {
    values: [Factor; DamageType::COUNT],
}

impl Default for Penetrations {
    fn default() -> Self {
        Self {
            values: [Factor::ZERO; DamageType::COUNT],
        }
    }
}

impl Penetrations {
    pub const fn get(&self, kind: DamageType) -> Factor {
        self.values[kind.index()]
    }

    pub fn set(&mut self, kind: DamageType, points: Factor) {
        self.values[kind.index()] = points;
    }

    pub fn with(mut self, kind: DamageType, points: Factor) -> Self {
        self.set(kind, points);
        self
    }
}

/// 平减（damage reduction）：作用于抗性之后的最终伤害。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DamageReduction {
    values: [Value; DamageType::COUNT],
}

impl Default for DamageReduction {
    fn default() -> Self {
        Self {
            values: [Value::ZERO; DamageType::COUNT],
        }
    }
}

impl DamageReduction {
    pub const fn get(&self, kind: DamageType) -> Value {
        self.values[kind.index()]
    }

    pub fn set(&mut self, kind: DamageType, value: Value) {
        self.values[kind.index()] = value;
    }

    pub fn with(mut self, kind: DamageType, value: Value) -> Self {
        self.set(kind, value);
        self
    }
}

/// 亲和：把一部分伤害转成治疗（`Factor::new(30)` = 转化 30%）。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Affinity {
    values: [Factor; DamageType::COUNT],
}

impl Default for Affinity {
    fn default() -> Self {
        Self {
            values: [Factor::ZERO; DamageType::COUNT],
        }
    }
}

impl Affinity {
    pub const fn get(&self, kind: DamageType) -> Factor {
        self.values[kind.index()]
    }

    pub fn set(&mut self, kind: DamageType, portion: Factor) {
        self.values[kind.index()] = portion;
    }

    pub fn with(mut self, kind: DamageType, portion: Factor) -> Self {
        self.set(kind, portion);
        self
    }
}

/// 死亡标记。死亡后的单位不再被结算，但实体保留（掉落 / 尸体由上层决定）。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dead;

/// 朝向：用于格挡 / 反射的正面判定。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facing {
    pub dx: i32,
    pub dy: i32,
}

impl Facing {
    pub const fn new(dx: i32, dy: i32) -> Self {
        Self { dx, dy }
    }

    pub fn towards(from: TilePos, to: TilePos) -> Self {
        Self::new((to.x - from.x).signum(), (to.y - from.y).signum())
    }

    /// 攻击者是否在正面 180° 内。
    pub fn is_front(self, defender: TilePos, attacker: TilePos) -> bool {
        let dx = (attacker.x - defender.x).signum();
        let dy = (attacker.y - defender.y).signum();
        self.dx * dx + self.dy * dy >= 0
    }
}

// ---------------------------------------------------------------------------
// 装备关系
// ---------------------------------------------------------------------------

#[derive(Component, Debug, Clone, Copy)]
#[relationship(relationship_target = Equipment)]
pub struct EquipOf(pub Entity);

#[derive(Component, Default, Debug)]
#[relationship_target(relationship = EquipOf)]
#[component(on_remove = restore_empty::<Equipment>)]
pub struct Equipment(Vec<Entity>);

// ---------------------------------------------------------------------------
// 主属性：ToME4 的六项
// ---------------------------------------------------------------------------

macro_rules! base_stat {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct $name;

        impl BaseStat for $name {
            type AdjustSources = (Equipment,);
        }
    };
}

base_stat! {
    /// 力量：护甲与物理强度。
    Strength
}

base_stat! {
    /// 敏捷：命中、闪避、速度。
    Dexterity
}

base_stat! {
    /// 体质：最大生命与物理豁免。
    Constitution
}

base_stat! {
    /// 魔力：法术强度与法术豁免。
    Magic
}

base_stat! {
    /// 意志：精神强度与精神豁免。
    Willpower
}

base_stat! {
    /// 灵巧：精神强度、命中与暴击。
    Cunning
}

// ---------------------------------------------------------------------------
// 二级属性
// ---------------------------------------------------------------------------

macro_rules! derived_marker {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Component, Debug, Clone, Copy)]
        pub struct $name;
    };
}

derived_marker! {
    /// 命中：`15 + 0.6 × DEX`。
    Accuracy
}

derived_marker! {
    /// 闪避：`8 + 0.5 × DEX`。
    Evasion
}

derived_marker! {
    /// 护甲：`0.3 × STR`。
    Armor
}

derived_marker! {
    /// 物理强度：`10 + 0.8 × STR`。
    PhysicalPower
}

derived_marker! {
    /// 法术强度：`10 + 0.8 × MAG`。
    SpellPower
}

derived_marker! {
    /// 精神强度：`10 + 0.6 × CUN + 0.2 × WIL`。
    MindPower
}

derived_marker! {
    /// 物理豁免：`10 + 0.4 × CON + 0.2 × STR`。
    PhysicalSave
}

derived_marker! {
    /// 法术豁免：`10 + 0.4 × MAG + 0.2 × WIL`。
    SpellSave
}

derived_marker! {
    /// 精神豁免：`10 + 0.4 × CUN + 0.2 × WIL`。
    MindSave
}

impl Computed for Accuracy {
    type AdjustSources = (Equipment,);
    type InputSources = (Dexterity,);
    type Params = NoParams;

    fn base<'w, 's>(
        inputs: <<Self::InputSources as InputSources>::QueryData as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Value {
        let (dex,) = inputs;
        add(Value::from_int(15), mul_factor(*dex.val(), Factor::new(60)))
    }
}

impl Computed for Evasion {
    type AdjustSources = (Equipment,);
    type InputSources = (Dexterity,);
    type Params = NoParams;

    fn base<'w, 's>(
        inputs: <<Self::InputSources as InputSources>::QueryData as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Value {
        let (dex,) = inputs;
        add(Value::from_int(8), mul_factor(*dex.val(), Factor::new(50)))
    }
}

impl Computed for Armor {
    type AdjustSources = (Equipment,);
    type InputSources = (Strength,);
    type Params = NoParams;

    fn base<'w, 's>(
        inputs: <<Self::InputSources as InputSources>::QueryData as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Value {
        let (str,) = inputs;
        mul_factor(*str.val(), Factor::new(30))
    }
}

impl Computed for PhysicalPower {
    type AdjustSources = (Equipment,);
    type InputSources = (Strength,);
    type Params = NoParams;

    fn base<'w, 's>(
        inputs: <<Self::InputSources as InputSources>::QueryData as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Value {
        let (str,) = inputs;
        add(Value::from_int(10), mul_factor(*str.val(), Factor::new(80)))
    }
}

impl Computed for SpellPower {
    type AdjustSources = (Equipment,);
    type InputSources = (Magic,);
    type Params = NoParams;

    fn base<'w, 's>(
        inputs: <<Self::InputSources as InputSources>::QueryData as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Value {
        let (mag,) = inputs;
        add(Value::from_int(10), mul_factor(*mag.val(), Factor::new(80)))
    }
}

impl Computed for MindPower {
    type AdjustSources = (Equipment,);
    type InputSources = (Cunning, Willpower);
    type Params = NoParams;

    fn base<'w, 's>(
        inputs: <<Self::InputSources as InputSources>::QueryData as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Value {
        let (cun, wil) = inputs;
        add(
            Value::from_int(10),
            add(
                mul_factor(*cun.val(), Factor::new(60)),
                mul_factor(*wil.val(), Factor::new(20)),
            ),
        )
    }
}

impl Computed for PhysicalSave {
    type AdjustSources = (Equipment,);
    type InputSources = (Constitution, Strength);
    type Params = NoParams;

    fn base<'w, 's>(
        inputs: <<Self::InputSources as InputSources>::QueryData as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Value {
        let (con, str) = inputs;
        add(
            Value::from_int(10),
            add(
                mul_factor(*con.val(), Factor::new(40)),
                mul_factor(*str.val(), Factor::new(20)),
            ),
        )
    }
}

impl Computed for SpellSave {
    type AdjustSources = (Equipment,);
    type InputSources = (Magic, Willpower);
    type Params = NoParams;

    fn base<'w, 's>(
        inputs: <<Self::InputSources as InputSources>::QueryData as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Value {
        let (mag, wil) = inputs;
        add(
            Value::from_int(10),
            add(
                mul_factor(*mag.val(), Factor::new(40)),
                mul_factor(*wil.val(), Factor::new(20)),
            ),
        )
    }
}

impl Computed for MindSave {
    type AdjustSources = (Equipment,);
    type InputSources = (Cunning, Willpower);
    type Params = NoParams;

    fn base<'w, 's>(
        inputs: <<Self::InputSources as InputSources>::QueryData as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Value {
        let (cun, wil) = inputs;
        add(
            Value::from_int(10),
            add(
                mul_factor(*cun.val(), Factor::new(40)),
                mul_factor(*wil.val(), Factor::new(20)),
            ),
        )
    }
}

/// 把 `Final<Computed>` 缓存同步进 [`CombatStats`] / [`Health`]。
///
/// `Computed` 一次只能算一个 `Value`，不可能直接产出整个 `CombatStats`；
/// 这不是 bug，而是机制层的刻意约束（避免 Computed 之间成环）。
#[derive(QueryData)]
#[query_data(mutable)]
pub struct CombatStatsView {
    pub accuracy: &'static Final<Accuracy>,
    pub evasion: &'static Final<Evasion>,
    pub armor: &'static Final<Armor>,
    pub physical_power: &'static Final<PhysicalPower>,
    pub spell_power: &'static Final<SpellPower>,
    pub mind_power: &'static Final<MindPower>,
    pub physical_save: &'static Final<PhysicalSave>,
    pub spell_save: &'static Final<SpellSave>,
    pub mind_save: &'static Final<MindSave>,
    pub stats: &'static mut CombatStats,
}

pub fn sync_combat_stats(mut query: Query<CombatStatsView>) {
    for mut view in &mut query {
        view.stats.accuracy = *view.accuracy.val();
        view.stats.evasion = *view.evasion.val();
        view.stats.armor = *view.armor.val();
        view.stats.physical_power = *view.physical_power.val();
        view.stats.spell_power = *view.spell_power.val();
        view.stats.mind_power = *view.mind_power.val();
        view.stats.physical_save = *view.physical_save.val();
        view.stats.spell_save = *view.spell_save.val();
        view.stats.mind_save = *view.mind_save.val();
    }
}
/// 生命值归零 → 打 [`Dead`] 标记。
///
/// 本实验不 despawn：尸体 / 掉落 / 复活都留给上层。
pub fn death_check(mut commands: Commands, query: Query<(Entity, &HealthPool), Without<Dead>>) {
    for (entity, health) in &query {
        if health.current().raw() <= 0 {
            commands.entity(entity).insert(Dead);
        }
    }
}

// ---------------------------------------------------------------------------
// 生成单位
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct ActorConfig {
    pub faction: Faction,
    pub position: TilePos,
    pub strength: Value,
    pub dexterity: Value,
    pub constitution: Value,
    pub magic: Value,
    pub willpower: Value,
    pub cunning: Value,
    pub stats: CombatStats,
    pub resistances: Resistances,
    pub penetrations: Penetrations,
    pub damage_reduction: DamageReduction,
    pub affinity: Affinity,
}

impl Default for ActorConfig {
    fn default() -> Self {
        Self {
            faction: Faction::Hostile,
            position: TilePos::new(0, 0),
            strength: Value::from_int(10),
            dexterity: Value::from_int(10),
            constitution: Value::from_int(10),
            magic: Value::from_int(10),
            willpower: Value::from_int(10),
            cunning: Value::from_int(10),
            stats: CombatStats::default(),
            resistances: Resistances::default(),
            penetrations: Penetrations::default(),
            damage_reduction: DamageReduction::default(),
            affinity: Affinity::default(),
        }
    }
}

/// 生成一个带完整属性链与资源池的单位。
///
/// 玩家阵营会自动带一个空的 [`DecisionSlot`]：槽位空 → 模拟暂停。
pub fn spawn_actor(world: &mut World, config: ActorConfig) -> Entity {
    let max_hp = add(
        Value::from_int(25),
        mul_factor(config.constitution, Factor::new(350)),
    );

    let entity = world
        .spawn((
            Footprint::single(config.position),
            config.faction,
            Facing::new(0, 1),
            Strength::bundle(config.strength),
            Dexterity::bundle(config.dexterity),
            Constitution::bundle(config.constitution),
            Magic::bundle(config.magic),
        ))
        .insert((
            Willpower::bundle(config.willpower),
            Cunning::bundle(config.cunning),
            Equipment::default(),
            Accuracy.bundle(),
            Evasion.bundle(),
        ))
        .insert((
            Armor.bundle(),
            PhysicalPower.bundle(),
            SpellPower.bundle(),
            MindPower.bundle(),
            PhysicalSave.bundle(),
        ))
        .insert((
            SpellSave.bundle(),
            MindSave.bundle(),
            Health::bundle(max_hp),
            Stamina::bundle(DEFAULT_POOL_MAX),
            Mana::bundle(DEFAULT_POOL_MAX),
            Paradox::bundle(Value::ZERO, DEFAULT_PARADOX_TARGET),
            config.stats,
            config.resistances,
        ))
        .insert((
            config.penetrations,
            config.damage_reduction,
            config.affinity,
        ))
        .id();

    if config.faction == Faction::Player {
        world.entity_mut(entity).insert(DecisionSlot::empty());
    }

    entity
}

/// 给单位挂一件装备；`adjust` 是 `prototype::stats::Adjust` 的四种修正之一。
///
/// 例：`Adjust::<Accuracy>::Flat(Value::from_int(10), PhantomData)`。
pub fn attach_equipment<T>(world: &mut World, actor: Entity, adjust: Adjust<T>) -> Entity
where
    T: Send + Sync + 'static,
    Adjust<T>: Component,
{
    world.spawn((EquipOf(actor), adjust)).id()
}

/// 空装备修正的构造辅助（避免调用处写 `PhantomData`）。
pub fn flat<T>(value: Value) -> Adjust<T> {
    Adjust::Flat(value, PhantomData)
}

pub fn increased<T>(factor: Factor) -> Adjust<T> {
    Adjust::Incr(factor, PhantomData)
}

pub fn more<T>(factor: Factor) -> Adjust<T> {
    Adjust::More(factor, PhantomData)
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::schedule::{IntoScheduleConfigs, Schedule, SystemSet};
    use prototype::resource::Max;

    #[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
    enum TestSet {
        Recompute,
        Pools,
    }

    fn recompute_schedule() -> Schedule {
        let mut schedule = Schedule::default();
        schedule.configure_sets((TestSet::Recompute, TestSet::Pools).chain());
        schedule.add_systems(
            (
                Strength::recompute,
                Dexterity::recompute,
                Constitution::recompute,
                Magic::recompute,
                Willpower::recompute,
                Cunning::recompute,
                Accuracy::recompute,
                Evasion::recompute,
                Armor::recompute,
                PhysicalPower::recompute,
                SpellPower::recompute,
                MindPower::recompute,
                PhysicalSave::recompute,
                SpellSave::recompute,
                MindSave::recompute,
                sync_combat_stats,
            )
                .chain()
                .in_set(TestSet::Recompute),
        );
        schedule.add_systems(
            (
                Health::recompute,
                Stamina::recompute,
                Mana::recompute,
            )
                .chain()
                .in_set(TestSet::Pools),
        );
        schedule
    }

    fn health_max(world: &World, actor: Entity) -> Value {
        *world
            .get::<Final<Max<Health>>>(actor)
            .expect("Health max")
            .val()
    }

    fn stamina_max(world: &World, actor: Entity) -> Value {
        *world
            .get::<Final<Max<Stamina>>>(actor)
            .expect("Stamina max")
            .val()
    }

    fn mana_max(world: &World, actor: Entity) -> Value {
        *world
            .get::<Final<Max<Mana>>>(actor)
            .expect("Mana max")
            .val()
    }

    fn health_current(world: &World, actor: Entity) -> Value {
        world.get::<HealthPool>(actor).expect("Health").current()
    }

    fn stamina_current(world: &World, actor: Entity) -> Value {
        world.get::<StaminaPool>(actor).expect("Stamina").current()
    }

    fn mana_current(world: &World, actor: Entity) -> Value {
        world.get::<ManaPool>(actor).expect("Mana").current()
    }

    fn world() -> World {
        let mut world = World::new();
        world.insert_resource(NoParams);
        world
    }

    #[test]
    fn six_primary_stats_feed_combat_stats() {
        let mut world = world();
        let actor = spawn_actor(&mut world, ActorConfig::default());

        recompute_schedule().run(&mut world);

        let stats = world.get::<CombatStats>(actor).unwrap();
        assert_eq!(stats.accuracy, Value::from_int(21), "15 + 0.6×10");
        assert_eq!(stats.evasion, Value::from_int(13), "8 + 0.5×10");
        assert_eq!(stats.armor, Value::from_int(3), "0.3×10");
        assert_eq!(stats.physical_power, Value::from_int(18), "10 + 0.8×10");
        assert_eq!(stats.spell_power, Value::from_int(18), "10 + 0.8×10");
        assert_eq!(
            stats.mind_power,
            Value::from_int(18),
            "10 + 0.6×10 + 0.2×10"
        );
        assert_eq!(
            stats.physical_save,
            Value::from_int(16),
            "10 + 0.4×10 + 0.2×10"
        );

        assert_eq!(health_max(&world, actor), Value::from_int(60), "25 + 3.5×10");
        assert_eq!(health_current(&world, actor), Value::from_int(60));

        assert_eq!(
            stamina_max(&world, actor),
            Value::from_int(120),
            "100 + 2×10"
        );
        assert_eq!(stamina_current(&world, actor), Value::from_int(100));

        assert_eq!(
            mana_max(&world, actor),
            Value::from_int(100),
            "50 + 3×10 + 2×10"
        );
        assert_eq!(mana_current(&world, actor), Value::from_int(100));
    }

    #[test]
    fn max_hp_reads_resolved_constitution() {
        let mut world = world();
        let actor = spawn_actor(&mut world, ActorConfig::default());
        attach_equipment(&mut world, actor, flat::<Constitution>(Value::from_int(10)));
        world.flush();

        recompute_schedule().run(&mut world);

        assert_eq!(
            health_max(&world, actor),
            Value::from_int(95),
            "CON 10 → 20，25 + 3.5×20 = 95；Computed 读的是 Final<Constitution>"
        );
    }

    #[test]
    fn max_hp_modifier_adjusts_max_and_clamps_current() {
        let mut world = world();
        let actor = spawn_actor(&mut world, ActorConfig::default());

        // 60 → 80：当前值保持不变
        attach_equipment(&mut world, actor, flat::<Max<Health>>(Value::from_int(20)));
        world.flush();
        recompute_schedule().run(&mut world);
        assert_eq!(health_max(&world, actor), Value::from_int(80));
        assert_eq!(health_current(&world, actor), Value::from_int(60));

        // 再 -30：max 变 50，当前值被截到 50
        attach_equipment(&mut world, actor, flat::<Max<Health>>(Value::from_int(-30)));
        world.flush();
        recompute_schedule().run(&mut world);
        assert_eq!(health_max(&world, actor), Value::from_int(50));
        assert_eq!(
            health_current(&world, actor),
            Value::from_int(50),
            "max 调小后当前值自动截断"
        );
    }

    #[test]
    fn equipment_adjusts_derived_stat() {
        let mut world = world();
        let actor = spawn_actor(&mut world, ActorConfig::default());
        attach_equipment(&mut world, actor, flat::<Accuracy>(Value::from_int(10)));
        world.flush();

        recompute_schedule().run(&mut world);

        assert_eq!(
            world.get::<CombatStats>(actor).unwrap().accuracy,
            Value::from_int(31),
            "21（敏捷）+ 10（装备）"
        );
    }

    #[test]
    fn equipment_adjusts_base_stat_and_cascades() {
        let mut world = world();
        let actor = spawn_actor(&mut world, ActorConfig::default());
        attach_equipment(&mut world, actor, flat::<Strength>(Value::from_int(10)));
        world.flush();

        recompute_schedule().run(&mut world);

        assert_eq!(
            world.get::<Final<Strength>>(actor).unwrap().val(),
            &Value::from_int(20)
        );
        assert_eq!(
            world.get::<CombatStats>(actor).unwrap().armor,
            Value::from_int(6),
            "0.3 × 20"
        );
    }

    #[test]
    fn player_has_empty_decision_slot_and_monster_does_not() {
        let mut world = world();
        let player = spawn_actor(
            &mut world,
            ActorConfig {
                faction: Faction::Player,
                ..Default::default()
            },
        );
        let monster = spawn_actor(&mut world, ActorConfig::default());

        assert!(world.get::<DecisionSlot>(player).is_some());
        assert!(world.get::<DecisionSlot>(monster).is_none());
    }

    #[test]
    fn facing_front_is_180_degrees() {
        let defender = TilePos::new(5, 5);
        let facing = Facing::new(1, 0); // 面向 +x

        assert!(facing.is_front(defender, TilePos::new(7, 5)));
        assert!(facing.is_front(defender, TilePos::new(7, 7)));
        assert!(!facing.is_front(defender, TilePos::new(3, 5)));
    }

    #[test]
    fn resistances_stack_multiplicatively() {
        let mut resistances = Resistances::default();
        resistances.stack_resist(DamageType::Fire, 60);
        resistances.stack_resist(DamageType::Fire, 30);

        assert_eq!(
            resistances.get(DamageType::Fire),
            Factor::new(28),
            "×0.4 × ×0.7 = ×0.28（72% 抗性）"
        );
    }

    #[test]
    fn health_stamina_mana_share_one_pool_abstraction() {
        use prototype::resource::PoolViewMut;

        let mut world = world();
        let actor = spawn_actor(&mut world, ActorConfig::default());
        recompute_schedule().run(&mut world);

        assert_eq!(stamina_current(&world, actor), Value::from_int(100));
        assert_eq!(mana_current(&world, actor), Value::from_int(100));
        assert_eq!(health_current(&world, actor), Value::from_int(60));

        {
            let mut query = world.query::<PoolViewMut<Stamina>>();
            let mut stamina = query.single_mut(&mut world).unwrap();
            assert!(stamina.spend(Value::from_int(30)));
            assert_eq!(stamina.current(), Value::from_int(70));
        }

        {
            let mut query = world.query::<PoolViewMut<Mana>>();
            let mut mana = query.single_mut(&mut world).unwrap();
            assert!(mana.spend(Value::from_int(40)));
            mana.restore(Value::from_int(10));
            assert_eq!(mana.current(), Value::from_int(70));
        }
    }

    #[test]
    fn paradox_is_an_unbounded_gauge_moved_by_the_upper_layer() {
        use prototype::resource::GaugeViewMut;

        let mut world = world();
        let _actor = spawn_actor(&mut world, ActorConfig::default());

        let mut query = world.query::<GaugeViewMut<Paradox>>();
        let mut paradox = query.single_mut(&mut world).unwrap();

        assert_eq!(paradox.current(), Value::ZERO);
        assert_eq!(paradox.target(), Value::ZERO);

        paradox.set_target(Value::from_int(300));
        assert_eq!(paradox.diff(), Value::from_int(300));

        let diff = paradox.diff();
        let step = if diff > Value::from_int(10) {
            Value::from_int(10)
        } else {
            diff
        };
        paradox.add(step);
        assert_eq!(paradox.current(), Value::from_int(10));

        paradox.add(Value::from_int(1000));
        assert_eq!(
            paradox.current(),
            Value::from_int(1010),
            "无上限，可以直接超过 target"
        );
    }
}