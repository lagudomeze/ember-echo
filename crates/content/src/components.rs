//! 运行时组件：跨领域共享的语义状态。
//!
//! 这里的组件都**不依赖具体资产领域的行为**：需要资产的地方只持有 `Handle<T>`，
//! 资产怎么解析由对应 loader 负责。本 v1 新增组件已与用户确认（见
//! `docs/design/配置化内容层-v1.md` §3）。

use bevy::asset::{Handle, HandleTemplate};
use bevy::ecs::template::{FromTemplate, OptionTemplate};
use bevy::prelude::*;
use bevy::scene::SceneComponent;
use serde::Deserialize;

use crate::loaders::ai_loader::AiProfileAsset;
use crate::loaders::effect_loader::EffectAsset;
use crate::loaders::object_loader::ObjectAsset;

// ---------------------------------------------------------------------------
// 生命 / 属性 / 阵营
// ---------------------------------------------------------------------------

/// 生命值。伤害结算的最终落点。
///
/// 配置侧只写 `max`（`current` 由 `Health::new` 补齐），见 [`HealthProps`]。
#[derive(SceneComponent, Debug, Clone, Copy, PartialEq, Eq)]
#[scene(HealthProps)]
pub struct Health {
    pub max: i32,
    pub current: i32,
}

/// `health` 指令的配置形态。
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct HealthProps {
    #[serde(default = "HealthProps::default_max")]
    pub max: i32,
}

impl Default for HealthProps {
    fn default() -> Self {
        Self {
            max: Self::default_max(),
        }
    }
}

impl HealthProps {
    fn default_max() -> i32 {
        1
    }
}

impl Health {
    pub const fn new(max: i32) -> Self {
        Self { max, current: max }
    }

    /// 从配置构建：`current` 总是由 `max` 补齐。
    pub fn scene(props: HealthProps) -> impl Scene {
        let health = Self::new(props.max);
        bsn! { health }
    }

    /// 扣血并夹到 0，返回实际扣掉的值。
    pub fn take_damage(&mut self, amount: i32) -> i32 {
        let amount = amount.max(0);
        let applied = amount.min(self.current);
        self.current -= applied;
        applied
    }

    /// 治疗并夹到上限，返回实际回复的值。
    pub fn heal(&mut self, amount: i32) -> i32 {
        let amount = amount.max(0);
        let applied = amount.min(self.max - self.current);
        self.current += applied;
        applied
    }

    pub fn is_dead(&self) -> bool {
        self.current <= 0
    }
}

impl Default for Health {
    fn default() -> Self {
        Self::new(1)
    }
}

/// 主属性 + 等级。技能伤害曲线、装备需求都从这里取输入。
#[derive(SceneComponent, Debug, Clone, Copy, PartialEq, Eq)]
#[scene(AttributesProps)]
pub struct Attributes {
    pub level: u32,
    pub strength: i32,
    pub dexterity: i32,
    pub constitution: i32,
    pub willpower: i32,
}

/// `attributes` 指令的配置形态（省略项取职业默认 10 级 1）。
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct AttributesProps {
    #[serde(default = "AttributesProps::default_level")]
    pub level: u32,
    #[serde(default = "AttributesProps::default_attribute")]
    pub strength: i32,
    #[serde(default = "AttributesProps::default_attribute")]
    pub dexterity: i32,
    #[serde(default = "AttributesProps::default_attribute")]
    pub constitution: i32,
    #[serde(default = "AttributesProps::default_attribute")]
    pub willpower: i32,
}

impl Default for AttributesProps {
    fn default() -> Self {
        Self {
            level: Self::default_level(),
            strength: Self::default_attribute(),
            dexterity: Self::default_attribute(),
            constitution: Self::default_attribute(),
            willpower: Self::default_attribute(),
        }
    }
}

impl AttributesProps {
    fn default_level() -> u32 {
        1
    }

    fn default_attribute() -> i32 {
        10
    }
}

impl Attributes {
    pub fn scene(props: AttributesProps) -> impl Scene {
        let attributes = Self {
            level: props.level,
            strength: props.strength,
            dexterity: props.dexterity,
            constitution: props.constitution,
            willpower: props.willpower,
        };
        bsn! { attributes }
    }
}

impl Default for Attributes {
    fn default() -> Self {
        Self {
            level: 1,
            strength: 10,
            dexterity: 10,
            constitution: 10,
            willpower: 10,
        }
    }
}

/// 阵营。react/打断/选敌只看这个。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Faction {
    Player,
    #[default]
    Hostile,
    Neutral,
}

impl Faction {
    pub const fn is_hostile_to(self, other: Faction) -> bool {
        matches!(
            (self, other),
            (Faction::Player, Faction::Hostile)
                | (Faction::Hostile, Faction::Player)
                | (Faction::Neutral, Faction::Hostile)
                | (Faction::Hostile, Faction::Neutral)
        )
    }
}

// ---------------------------------------------------------------------------
// 施法资源
// ---------------------------------------------------------------------------

/// 施法/反应资源。`ResourceCost` 的运行时落点。
#[derive(SceneComponent, Debug, Clone, Copy, PartialEq, Default)]
#[scene(CasterResourcesProps)]
pub struct CasterResources {
    pub mana: i32,
    pub max_mana: i32,
    pub stamina: i32,
    pub max_stamina: i32,
    /// 回复的小数累加器（每帧回复不足 1 点时先攒着；不参与配置）。
    pub mana_frac: f32,
    pub stamina_frac: f32,
}

/// `caster_resources` 指令的配置形态：只写上限，当前值由 [`CasterResources::new`] 补齐。
#[derive(Debug, Clone, Copy, Deserialize, Default)]
pub struct CasterResourcesProps {
    #[serde(default)]
    pub max_mana: i32,
    #[serde(default)]
    pub max_stamina: i32,
}

impl CasterResources {
    pub fn scene(props: CasterResourcesProps) -> impl Scene {
        let resources = Self::new(props.max_mana, props.max_stamina);
        bsn! { resources }
    }
}

impl CasterResources {
    pub const fn new(max_mana: i32, max_stamina: i32) -> Self {
        Self {
            mana: max_mana,
            max_mana,
            stamina: max_stamina,
            max_stamina,
            mana_frac: 0.0,
            stamina_frac: 0.0,
        }
    }

    /// 每秒按上限百分比回复（`mana_pct_per_sec = 0.03` 即 3%/秒）。
    pub fn regen(&mut self, dt: f32, mana_pct_per_sec: f32, stamina_pct_per_sec: f32) {
        self.mana_frac += self.max_mana as f32 * mana_pct_per_sec * dt;
        let mana_whole = self.mana_frac.floor();
        self.mana_frac -= mana_whole;
        self.mana = (self.mana + mana_whole as i32).min(self.max_mana).max(0);

        self.stamina_frac += self.max_stamina as f32 * stamina_pct_per_sec * dt;
        let stamina_whole = self.stamina_frac.floor();
        self.stamina_frac -= stamina_whole;
        self.stamina = (self.stamina + stamina_whole as i32)
            .min(self.max_stamina)
            .max(0);
    }

    /// 花法力；不够返回 false 且不扣。
    pub fn spend_mana(&mut self, amount: i32) -> bool {
        if self.mana < amount {
            return false;
        }
        self.mana -= amount;
        true
    }

    /// 花耐力；不够返回 false 且不扣。
    pub fn spend_stamina(&mut self, amount: i32) -> bool {
        if self.stamina < amount {
            return false;
        }
        self.stamina -= amount;
        true
    }

    pub fn restore_mana(&mut self, amount: i32) {
        self.mana = (self.mana + amount).min(self.max_mana);
    }

    pub fn restore_stamina(&mut self, amount: i32) {
        self.stamina = (self.stamina + amount).min(self.max_stamina);
    }
}

// ---------------------------------------------------------------------------
// 状态效果
// ---------------------------------------------------------------------------

/// 一条挂在单位身上的状态。
#[derive(Debug, Clone)]
pub struct StatusEntry {
    pub effect: Handle<EffectAsset>,
    pub stacks: u8,
    pub remaining: f32,
    /// 周期 tick 的累加器（由 status_system 维护）。
    pub tick_accum: f32,
}

/// 单位身上的状态效果列表。效果域的数据由 `EffectAsset` 提供，这里只存运行时状态。
#[derive(Component, Debug, Clone, Default)]
pub struct StatusEffects {
    pub entries: Vec<StatusEntry>,
}

impl StatusEffects {
    /// 施加/叠层：同一 `Handle` 按 `stacking`/`max_stacks` 规则合并（规则由 status_system 解释）。
    pub fn apply(
        &mut self,
        effect: Handle<EffectAsset>,
        stacks: u8,
        stacking: StackRule,
        max_stacks: u8,
    ) {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.effect.id() == effect.id())
        {
            entry.stacks = match stacking {
                StackRule::Refresh => stacks.max(entry.stacks),
                StackRule::Stack => (entry.stacks + stacks).min(max_stacks),
                StackRule::Replace => stacks.min(max_stacks),
            };
        } else {
            self.entries.push(StatusEntry {
                effect,
                stacks: stacks.min(max_stacks),
                remaining: 0.0,
                tick_accum: 0.0,
            });
        }
    }
}

/// `StatusEffects::apply` 用的叠层规则（与 effect 领域 `Stacking` 一一映射，
/// 但**不跨领域 match**：由 status_system 在读取 `EffectAsset` 后翻译成本枚举）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackRule {
    Refresh,
    Stack,
    Replace,
}

// ---------------------------------------------------------------------------
// 战斗数值（M1 新增，用户已确认）
// ---------------------------------------------------------------------------

/// 战斗数值快照：命中/闪避、三系强度/豁免、护甲、暴击、速度。
///
/// 由场景配置（`combat_stats` 组件指令）或装备修正写入；伤害管线只读它。
#[derive(SceneComponent, Debug, Clone, Copy, PartialEq)]
#[scene(CombatStatsProps)]
pub struct CombatStats {
    pub accuracy: i32,
    pub evasion: i32,
    pub physical_power: i32,
    pub spell_power: i32,
    pub mind_power: i32,
    pub physical_save: i32,
    pub spell_save: i32,
    pub mind_save: i32,
    pub armor: i32,
    pub armor_pen: i32,
    /// 护甲韧性：最多吸收这一击的百分比（0.0..=1.0）。
    pub hardiness: f32,
    /// 暴击率（0.0..=1.0）。
    pub crit_chance: f32,
    /// 暴击倍率（1.6 = 160% 伤害）。
    pub crit_mult: f32,
    /// 行动速度倍率（1.0 = 正常；v1 仅存值，行动调度后续接）。
    pub speed: f32,
}

impl Default for CombatStats {
    fn default() -> Self {
        Self {
            accuracy: 15,
            evasion: 8,
            physical_power: 10,
            spell_power: 10,
            mind_power: 10,
            physical_save: 10,
            spell_save: 10,
            mind_save: 10,
            armor: 0,
            armor_pen: 0,
            hardiness: 0.30,
            crit_chance: 0.05,
            crit_mult: 1.6,
            speed: 1.0,
        }
    }
}

impl CombatStats {
    /// 从配置构建：只覆盖写出来的字段，其余取 [`CombatStats::default`]。
    pub fn scene(props: CombatStatsProps) -> impl Scene {
        let stats = props.build();
        bsn! { stats }
    }
}

/// `combat_stats` 指令的配置形态：字段全可省略。
///
/// 用 `Option` 而不是 `#[serde(default)]` 直接落到最终值，是为了让"没写"与
/// "显式写 0"含义不同——前者取默认值，后者就是 0（木桩常需要）。
#[derive(Debug, Clone, Copy, Deserialize, Default)]
#[serde(default)]
pub struct CombatStatsProps {
    pub accuracy: Option<i32>,
    pub evasion: Option<i32>,
    pub physical_power: Option<i32>,
    pub spell_power: Option<i32>,
    pub mind_power: Option<i32>,
    pub physical_save: Option<i32>,
    pub spell_save: Option<i32>,
    pub mind_save: Option<i32>,
    pub armor: Option<i32>,
    pub armor_pen: Option<i32>,
    pub hardiness: Option<f32>,
    pub crit_chance: Option<f32>,
    pub crit_mult: Option<f32>,
    pub speed: Option<f32>,
}

impl CombatStatsProps {
    fn build(self) -> CombatStats {
        let default = CombatStats::default();
        CombatStats {
            accuracy: self.accuracy.unwrap_or(default.accuracy),
            evasion: self.evasion.unwrap_or(default.evasion),
            physical_power: self.physical_power.unwrap_or(default.physical_power),
            spell_power: self.spell_power.unwrap_or(default.spell_power),
            mind_power: self.mind_power.unwrap_or(default.mind_power),
            physical_save: self.physical_save.unwrap_or(default.physical_save),
            spell_save: self.spell_save.unwrap_or(default.spell_save),
            mind_save: self.mind_save.unwrap_or(default.mind_save),
            armor: self.armor.unwrap_or(default.armor),
            armor_pen: self.armor_pen.unwrap_or(default.armor_pen),
            hardiness: self.hardiness.unwrap_or(default.hardiness),
            crit_chance: self.crit_chance.unwrap_or(default.crit_chance),
            crit_mult: self.crit_mult.unwrap_or(default.crit_mult),
            speed: self.speed.unwrap_or(default.speed),
        }
    }
}

/// 抗性/穿透条目：按伤害类型的 `resist_key` 字符串查表（不引入类型下标 enum）。
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ResistEntry {
    pub key: String,
    /// 抗性/穿透百分比（0.30 = 30%）。
    pub percent: f32,
}

impl ResistEntry {
    pub fn new(key: impl Into<String>, percent: f32) -> Self {
        Self {
            key: key.into(),
            percent,
        }
    }
}

/// 抗性：按 key 乘法/加法解释由伤害管线决定（v1 取 抗性-穿透）。
#[derive(SceneComponent, Debug, Clone, Default, PartialEq)]
#[scene(Vec<ResistEntry>)]
pub struct Resistances {
    pub entries: Vec<ResistEntry>,
}

impl Resistances {
    /// 配置形态就是一个条目数组。
    pub fn scene(entries: Vec<ResistEntry>) -> impl Scene {
        let resistances = Self { entries };
        bsn! { resistances }
    }

    pub fn get(&self, key: &str) -> f32 {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.key == key)
            .map_or(0.0, |entry| entry.percent)
    }

    pub fn with(mut self, key: impl Into<String>, percent: f32) -> Self {
        self.entries.push(ResistEntry::new(key, percent));
        self
    }
}

/// 穿透：按 key 抵消目标抗性。
#[derive(SceneComponent, Debug, Clone, Default, PartialEq)]
#[scene(Vec<ResistEntry>)]
pub struct Penetrations {
    pub entries: Vec<ResistEntry>,
}

impl Penetrations {
    /// 配置形态就是一个条目数组。
    pub fn scene(entries: Vec<ResistEntry>) -> impl Scene {
        let penetrations = Self { entries };
        bsn! { penetrations }
    }

    pub fn get(&self, key: &str) -> f32 {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.key == key)
            .map_or(0.0, |entry| entry.percent)
    }

    pub fn with(mut self, key: impl Into<String>, percent: f32) -> Self {
        self.entries.push(ResistEntry::new(key, percent));
        self
    }
}

/// 平减条目（最终伤害扣固定值）。
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ReductionEntry {
    pub key: String,
    pub value: i32,
}

/// 平减：抗性之后扣固定数值。
#[derive(SceneComponent, Debug, Clone, Default, PartialEq)]
#[scene(Vec<ReductionEntry>)]
pub struct DamageReduction {
    pub entries: Vec<ReductionEntry>,
}

impl DamageReduction {
    /// 配置形态就是一个条目数组。
    pub fn scene(entries: Vec<ReductionEntry>) -> impl Scene {
        let reduction = Self { entries };
        bsn! { reduction }
    }

    pub fn get(&self, key: &str) -> i32 {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.key == key)
            .map_or(0, |entry| entry.value)
    }

    pub fn with(mut self, key: impl Into<String>, value: i32) -> Self {
        self.entries.push(ReductionEntry {
            key: key.into(),
            value,
        });
        self
    }
}

/// 朝向：格挡/反射的正面判定用。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facing {
    pub dx: i32,
    pub dy: i32,
}

impl Default for Facing {
    fn default() -> Self {
        Self { dx: 0, dy: 1 }
    }
}

impl Facing {
    pub const fn new(dx: i32, dy: i32) -> Self {
        Self { dx, dy }
    }

    pub fn towards(from: prototype::spatial::TilePos, to: prototype::spatial::TilePos) -> Self {
        Self::new((to.x - from.x).signum(), (to.y - from.y).signum())
    }

    /// 攻击者是否在正面 180° 内。
    pub fn is_front(
        self,
        defender: prototype::spatial::TilePos,
        attacker: prototype::spatial::TilePos,
    ) -> bool {
        let dx = (attacker.x - defender.x).signum();
        let dy = (attacker.y - defender.y).signum();
        self.dx * dx + self.dy * dy >= 0
    }
}

// ---------------------------------------------------------------------------
// 场景配置引用的领域句柄
// ---------------------------------------------------------------------------

/// NPC 的 AI 档位引用。场景配置里写 `ai/<id>.ai.scn.json` 的 id，由 npc loader 解析成句柄。
#[derive(Component, FromTemplate, Debug, Clone)]
pub struct AiBrain {
    pub profile: Handle<AiProfileAsset>,
}

/// NPC/玩家的装备引用。场景配置里写 object id，由 npc loader 解析成句柄。
#[derive(Component, FromTemplate, Debug, Clone, Default)]
pub struct Loadout {
    #[template(OptionTemplate<HandleTemplate<ObjectAsset>>)]
    pub weapon: Option<Handle<ObjectAsset>>,
    #[template(OptionTemplate<HandleTemplate<ObjectAsset>>)]
    pub armor: Option<Handle<ObjectAsset>>,
    #[template(OptionTemplate<HandleTemplate<ObjectAsset>>)]
    pub accessory: Option<Handle<ObjectAsset>>,
}

impl Loadout {
    /// 已装备的全部物品句柄（顺序固定：武器 → 护甲 → 饰品）。
    pub fn all(&self) -> impl Iterator<Item = &Handle<ObjectAsset>> {
        self.weapon
            .iter()
            .chain(self.armor.iter())
            .chain(self.accessory.iter())
    }
}

#[cfg(test)]
mod regen_tests {
    use super::*;

    #[test]
    fn caster_resources_regen_accumulates_fractions() {
        let mut resources = CasterResources::new(80, 40);
        resources.mana = 10;
        // 80 * 3%/s = 2.4/s；dt=1/60 → 0.04/帧，需要多帧才攒出 1 点。
        for _ in 0..25 {
            resources.regen(1.0 / 60.0, 0.03, 0.03);
        }
        assert_eq!(resources.mana, 11, "25 帧 ≈ 1 点法力");
        resources.mana = 0;
        for _ in 0..600 {
            resources.regen(1.0 / 60.0, 0.03, 0.03);
        }
        assert_eq!(resources.mana, 24, "80 法力上限 × 3%/s × 10s = 24 点");
    }
}
