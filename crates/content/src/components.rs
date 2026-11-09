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

// 生命/耐力/法力已迁到 `crate::vitals`（实现 `prototype::resource::Pool`）：
// 上限由主属性派生，配置不再写 `health.max`。

// 主属性与等级已移出本文件：六项主属性是 `attributes` 模块的 `BaseStat` 组件，
// 等级是那里的 `Level`；派生值（命中/闪避/…）由 `attributes` 的 `Computed` 链算出。
// 这里只保留跨领域共享的语义状态与战斗快照。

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

/// 资源回复的小数累加器（每帧回复不足 1 点时先攒着）。
///
/// 法力/耐力的**当前值与上限在 `crate::vitals` 的两个池里**；这里只存
/// "这一帧还差多少点才够 1 点"的余数，不参与配置。
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct ResourceRegen {
    pub mana_frac: f32,
    pub stamina_frac: f32,
}

impl ResourceRegen {
    /// 按上限百分比累积并返回可以并入池的整数点数。
    ///
    /// `max` 是池的上限；`pct_per_sec = 0.03` 表示每秒回 3%。
    pub fn accrue(&mut self, dt: f32, max: i32, pct_per_sec: f32, which: RegenKind) -> i32 {
        let slot = match which {
            RegenKind::Mana => &mut self.mana_frac,
            RegenKind::Stamina => &mut self.stamina_frac,
        };
        *slot += max as f32 * pct_per_sec * dt;
        let whole = slot.floor();
        *slot -= whole;
        whole as i32
    }
}

/// [`ResourceRegen::accrue`] 的选择子。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegenKind {
    Mana,
    Stamina,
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
/// **分两类字段**：
/// - **派生值**（命中/闪避/护甲/三系强度/三系豁免）：由 [`crate::attributes`] 的
///   `BaseStat → Computed → Final` 链算出，这里只是 `i32` 缓存（供伤害管线用整数算）。
///   配置里**不允许**写这些字段。
/// - **旋钮**（`armor_pen` / `hardiness` / `crit_chance` / `crit_mult` / `speed`）：
///   没有公式，由 `combat_stats` 配置指令直接给。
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

/// `combat_stats` 指令的配置形态：**只含旋钮**，派生值一律由主属性算出。
///
/// 用 `Option` 而不是 `#[serde(default)]` 直接落到最终值，是为了让"没写"与
/// "显式写 0"含义不同——前者取默认值，后者就是 0（木桩常需要）。
#[derive(Debug, Clone, Copy, Deserialize, Default)]
#[serde(default)]
pub struct CombatStatsProps {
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
            armor_pen: self.armor_pen.unwrap_or(default.armor_pen),
            hardiness: self.hardiness.unwrap_or(default.hardiness),
            crit_chance: self.crit_chance.unwrap_or(default.crit_chance),
            crit_mult: self.crit_mult.unwrap_or(default.crit_mult),
            speed: self.speed.unwrap_or(default.speed),
            // 派生值先落默认，随后由 `attributes::sync_combat_stats` 覆盖。
            ..default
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
    fn regen_accumulates_fractions() {
        let mut regen = ResourceRegen::default();
        // 80 上限 × 3%/s = 2.4/s；dt=1/60 → 0.04/帧，要多帧才攒出 1 点。
        let mut gained = 0;
        for _ in 0..25 {
            gained += regen.accrue(1.0 / 60.0, 80, 0.03, RegenKind::Mana);
        }
        assert_eq!(gained, 1, "25 帧 ≈ 1 点法力");

        let mut total = 0;
        for _ in 0..600 {
            total += regen.accrue(1.0 / 60.0, 80, 0.03, RegenKind::Mana);
        }
        assert_eq!(total, 24, "80 上限 × 3%/s × 10s = 24 点");
    }

    #[test]
    fn mana_and_stamina_accumulate_independently() {
        let mut regen = ResourceRegen::default();
        let mana = regen.accrue(1.0, 100, 0.03, RegenKind::Mana);
        let stamina = regen.accrue(1.0, 200, 0.03, RegenKind::Stamina);
        assert_eq!((mana, stamina), (3, 6), "1 秒：3% × 100 / 3% × 200");
    }
}
