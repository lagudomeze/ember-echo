//! 表现层共享底座（不依赖 content、不依赖渲染后端）。
//!
//! 只放"多个表现层 crate 都要用"的东西：
//!
//! - **共享状态**：[`Player`] / [`ArenaState`] / [`CombatLog`]
//! - **调度顺序**：[`AppSet`]（输入 → 暂停 → 决策 → 移动 → 观测）
//! - **格坐标**：[`ArenaBounds`] / [`MoveRequest`] / [`direction_toward`] / [`TILE`] /
//!   [`ISO_TILE_W`] / [`ISO_TILE_H`] / [`tile_to_world`] / [`world_to_tile`]
//! - **显示名**：[`display`]（数据里是中文，表现层统一 ASCII 显示）
//!
//! 依赖只有 `bevy` + `spatial`：可以在无窗口、无 content 的环境里单测。

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use serde::{Deserialize, Serialize};
use spatial::TilePos;

pub mod display;

/// 开发期数据根目录：仓库根 `data/`。
///
/// 定义在共享底座里，表现层各 crate 的测试都用同一个数据根
/// （`CARGO_MANIFEST_DIR` 对 `crates/app-core` 与 `crates/app` 都指到仓库根下两级）。
pub fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
}

/// [`data_dir`] 的字符串形式（Bevy `AssetPlugin { file_path }` 用）。
pub fn data_dir_string() -> String {
    data_dir().to_string_lossy().into_owned()
}

/// 玩家标记（app 本地；玩法权威状态仍来自 content 组件）。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Player;

/// 游侠「捕网陷阱」：放置在地面的单次触发陷阱（伤害由 app-sim 结算，app-render 画标记）。
#[derive(Component, Debug, Clone, Copy)]
pub struct SnareTrap {
    /// 剩余存活时间（秒）。
    pub remaining: f32,
}

/// 游侠陷阱落点标记（app-render 画出来的小菱形）。
#[derive(Component, Debug, Clone, Copy)]
pub struct SnareTrapGlyph;

/// 三王终焉触发（app-sim 写、app-render 消费：全屏警示 + 扩散环）。
#[derive(Message, Debug, Clone, Copy)]
pub struct TriadApotheosis;

/// 玩家当前锁定的目标（Tab 选择；输入/施法/渲染共享）。
///
/// 只是一份"表现层的意图指针"：目标可能已经死亡/消失，使用方必须自己校验实体是否还在。
#[derive(Resource, Debug, Default, Clone, Copy)]
pub struct Selection {
    pub selected: Option<Entity>,
}

/// Boss 标记（场景数据 `boss: true` 的敌人；HUD 显示 Boss 血条、渲染层可放大）。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Boss;

/// Boss 当前阶段（1..=3）：血量 66% / 33% 各触发一次阶段事件。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct BossPhase(pub u8);

/// 一局五幕规划：每幕一个地图 id（`data/scenes/{id}.scene...` 或 `gen:seed`）。
///
/// 默认：森林 → 岛图 → 3 张递增种子的程序化地图（第 3/4/5 幕）。
#[derive(Resource, Debug, Clone)]
pub struct RunPlan {
    pub acts: Vec<String>,
}

impl Default for RunPlan {
    fn default() -> Self {
        Self::default_acts()
    }
}

impl RunPlan {
    /// 单幕（`--map` 指定地图 / 测试用）。
    pub fn single(map_id: &str) -> Self {
        Self {
            acts: vec![map_id.to_string()],
        }
    }

    /// 默认五幕。
    pub fn default_acts() -> Self {
        Self {
            acts: vec![
                "forest_clearing".to_string(),
                "island_shallow".to_string(),
                "gen:101".to_string(),
                "gen:202".to_string(),
                "gen:303".to_string(),
            ],
        }
    }
}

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
/// 每日挑战最佳成绩（按日期保留最近 7 天）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DailyBest {
    /// UTC 日期 `YYYY-MM-DD`。
    pub date: String,
    /// 当日最佳分数。
    pub score: u32,
    /// 当日是否通关。
    pub cleared: bool,
}

impl DailyBest {
    /// 记录一次每日成绩：同日期取更高分，保留最近 7 天，返回是否有更新。
    pub fn upsert(entries: &mut Vec<Self>, entry: Self) -> bool {
        if let Some(existing) = entries.iter_mut().find(|slot| slot.date == entry.date) {
            if entry.score <= existing.score {
                return false;
            }
            *existing = entry;
            return true;
        }
        entries.push(entry);
        entries.sort_by(|left, right| right.date.cmp(&left.date));
        entries.truncate(7);
        true
    }
}

/// 每日挑战连续天数：今天已算过则不变，昨天打过则 +1，断档重置为 1。
///
/// 返回 `(新连续天数, 新的最后游玩日)`；`last_days = None` 视为首次。
pub fn update_daily_streak(streak: u32, last_days: Option<i64>, today: i64) -> (u32, i64) {
    match last_days {
        Some(last) if last == today => (streak.max(1), today),
        Some(last) if last == today - 1 => (streak.saturating_add(1), today),
        _ => (1, today),
    }
}

/// 连续天数 HUD 文案：`DAILY ... STREAK 3`。
pub fn daily_streak_label(streak: u32) -> String {
    format!("STREAK {streak}")
}

// ───────────────────────────── 故事层 · 因果账本（设计稿 §2/§3） ─────────────────────────────
//
// 只做**纯数据 + 纯函数**：不接 ECS、不读日志、不改任何战斗数值。
// 接线（`StoryLedger` 资源 + 记账系统 + `chronicle()`）等 #9 定位决策后按
// `docs/design/故事层切片-v1.md` §7 的步骤 2–4 推进。

/// 因果账本条目类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoryKind {
    /// 普通击杀。
    Kill,
    /// Boss 击杀。
    BossKill,
    /// 精英击杀。
    EliteKill,
    /// 打断敌方前摇。
    Interrupt,
    /// 击碎护甲板。
    Break,
    /// 元素连锁。
    Chain,
    /// 点燃/灼烧跳伤。
    Ignite,
    /// 诅咒跳伤。
    Curse,
    /// 治疗。
    Heal,
    /// 敌人逃跑。
    Run,
    /// 玩家倒地。
    Down,
}

impl StoryKind {
    /// 稳定 id（存档与模板共用；改名不影响旧档）。
    pub fn id(self) -> &'static str {
        match self {
            StoryKind::Kill => "kill",
            StoryKind::BossKill => "boss_kill",
            StoryKind::EliteKill => "elite_kill",
            StoryKind::Interrupt => "interrupt",
            StoryKind::Break => "break",
            StoryKind::Chain => "chain",
            StoryKind::Ignite => "ignite",
            StoryKind::Curse => "curse",
            StoryKind::Heal => "heal",
            StoryKind::Run => "run",
            StoryKind::Down => "down",
        }
    }
}

/// 账本关键度：决定裁剪优先级与是否进史书。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StoryTag {
    /// 日常事件（只进账本，不进史书）。
    Routine,
    /// 值得说一句（候选进史书）。
    Notable,
    /// 关键事件（Boss/精英/玩家倒地；裁剪时永不淘汰）。
    Pivotal,
}

/// 账本条目里被引用的对象（只存 id + 显示名，可序列化、不持实体引用）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StoryRef {
    /// 稳定 id（`wolf` / `abyss_templar` / `player` / 地表 id）。
    pub id: String,
    /// 显示名（本地化后的名字，模板直接使用）。
    pub name: String,
}

impl StoryRef {
    /// 构造一个引用。
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
        }
    }
}

/// 事件成因（技能/元素反应/词缀/地表）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StoryCause {
    /// 稳定 id（技能 id / 反应 id / 词缀 id / 地表 id）。
    pub id: String,
    /// 显示名。
    pub name: String,
}

/// 一条因果账本记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryEvent {
    /// 幕序号（0 起）。
    pub act: u32,
    /// 波次（1 起）。
    pub wave: u32,
    /// 事件类型。
    pub kind: StoryKind,
    /// 施动者。
    pub actor: StoryRef,
    /// 受动者。
    pub target: StoryRef,
    /// 成因（可空）。
    pub cause: Option<StoryCause>,
    /// 数值（伤害/治疗/链长/金币；可空）。
    pub amount: Option<i32>,
    /// 关键度。
    pub tag: StoryTag,
}

impl StoryEvent {
    /// 生成一条事件，并按规则算出关键度。
    ///
    /// `first_of_kind` 表示本局该类型第一次发生（用于把"首次击杀 Boss/精英"升格）。
    pub fn new(
        act: u32,
        wave: u32,
        kind: StoryKind,
        actor: StoryRef,
        target: StoryRef,
        cause: Option<StoryCause>,
        amount: Option<i32>,
        first_of_kind: bool,
    ) -> Self {
        let tag = tag_for(kind, amount, first_of_kind);
        Self {
            act,
            wave,
            kind,
            actor,
            target,
            cause,
            amount,
            tag,
        }
    }
}

/// 关键度规则（纯函数；所有"什么算重要"的判断只在这里，避免各处硬编码）。
///
/// - Boss 击杀、玩家倒地 → `Pivotal`；
/// - 精英击杀、打断、连锁 ≥3、首次某类型 → `Notable`；
/// - 其余 → `Routine`。
pub fn tag_for(kind: StoryKind, amount: Option<i32>, first_of_kind: bool) -> StoryTag {
    match kind {
        StoryKind::BossKill | StoryKind::Down => StoryTag::Pivotal,
        StoryKind::EliteKill | StoryKind::Interrupt | StoryKind::Break => StoryTag::Notable,
        StoryKind::Chain => match amount {
            Some(chain) if chain >= 3 => StoryTag::Notable,
            _ if first_of_kind => StoryTag::Notable,
            _ => StoryTag::Routine,
        },
        _ if first_of_kind => StoryTag::Notable,
        _ => StoryTag::Routine,
    }
}

/// 账本上限：只保留最近 `STORY_MAX` 条（`Pivotal` 永不因裁剪淘汰）。
pub const STORY_MAX: usize = 200;

/// 因果账本（环形裁剪：先淘汰最旧的 `Routine`，再 `Notable`，`Pivotal` 不动）。
#[derive(bevy::prelude::Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct StoryLedger {
    /// 按时间顺序的记录。
    pub events: Vec<StoryEvent>,
}

impl StoryLedger {
    /// 追加一条记录；超过上限时按关键度裁剪。
    pub fn push(&mut self, event: StoryEvent) {
        self.events.push(event);
        while self.events.len() > STORY_MAX {
            let victim = self
                .events
                .iter()
                .position(|event| event.tag == StoryTag::Routine)
                .or_else(|| {
                    self.events
                        .iter()
                        .position(|event| event.tag == StoryTag::Notable)
                });
            match victim {
                Some(index) => {
                    self.events.remove(index);
                }
                // 满账本全是 Pivotal：允许超限增长，避免丢掉关键事件。
                None => break,
            }
        }
    }

    /// 某类型的条数（史书去重用）。
    pub fn count(&self, kind: StoryKind) -> usize {
        self.events
            .iter()
            .filter(|event| event.kind == kind)
            .count()
    }

    /// 本局是否发生过某类型。
    pub fn has(&self, kind: StoryKind) -> bool {
        self.events.iter().any(|event| event.kind == kind)
    }

    /// 按关键度取前 `n` 条（史书候选；同关键度保持时间顺序）。
    pub fn highlights(&self, n: usize) -> Vec<&StoryEvent> {
        let mut notable: Vec<&StoryEvent> = self
            .events
            .iter()
            .filter(|event| event.tag != StoryTag::Routine)
            .collect();
        // 关键的事件优先（Pivotal > Notable），同类按发生顺序。
        notable.sort_by_key(|event| std::cmp::Reverse(event.tag));
        notable.truncate(n);
        notable
    }
}

impl StoryLedger {
    /// 局末史书的**ASCII 出口**（HUD 像素字体只支持 ASCII；中文版走 [`StoryLedger::chronicle`]）。
    ///
    /// 与中文版同一套优先级与去重规则，只是模板换成英文，保证 HUD 不再出现 tofu。
    pub fn chronicle_ascii(&self) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        let push_once = |lines: &mut Vec<String>, seen: &mut Vec<String>, line: String| {
            if seen.iter().any(|existing| existing == &line) {
                return;
            }
            seen.push(line.clone());
            lines.push(line);
        };

        if let Some(boss) = self
            .events
            .iter()
            .rev()
            .find(|event| event.kind == StoryKind::BossKill)
        {
            let line = match &boss.cause {
                Some(cause) => format!("You felled {} with {}.", boss.target.name, cause.name),
                None => format!("You felled {} in act {}.", boss.target.name, boss.act + 1),
            };
            push_once(&mut lines, &mut seen, line);
        }

        let interrupts: Vec<&StoryEvent> = self
            .events
            .iter()
            .filter(|event| event.kind == StoryKind::Interrupt)
            .collect();
        for interrupt in interrupts {
            let combo = self.events.iter().rev().find(|event| {
                event.kind == StoryKind::Kill && event.target.name == interrupt.target.name
            });
            let Some(combo) = combo else {
                continue;
            };
            push_once(
                &mut lines,
                &mut seen,
                format!(
                    "{} fell after you interrupted its windup (act {}).",
                    combo.target.name,
                    combo.act + 1
                ),
            );
        }

        if let Some(chain) = self
            .events
            .iter()
            .filter(|event| event.kind == StoryKind::Chain)
            .max_by_key(|event| event.amount.unwrap_or(0))
        {
            push_once(
                &mut lines,
                &mut seen,
                format!(
                    "You landed a {} chain in act {}.",
                    chain.amount.unwrap_or(0),
                    chain.act + 1
                ),
            );
        }

        let ignites = self.count(StoryKind::Ignite);
        if ignites > 0 {
            push_once(
                &mut lines,
                &mut seen,
                format!("Fire burned {ignites} threats for you."),
            );
        }

        if let Some(down) = self
            .events
            .iter()
            .rev()
            .find(|event| event.kind == StoryKind::Down)
        {
            push_once(
                &mut lines,
                &mut seen,
                format!("You fell in act {}.", down.act + 1),
            );
        }

        if lines.len() < 3 {
            let kills = self.count(StoryKind::Kill)
                + self.count(StoryKind::EliteKill)
                + self.count(StoryKind::BossKill);
            if kills > 0 {
                push_once(
                    &mut lines,
                    &mut seen,
                    format!("You brought down {kills} enemies."),
                );
            } else {
                push_once(&mut lines, &mut seen, "No trophies this run.".to_string());
            }
        }

        lines.truncate(CHRONICLE_MAX_LINES);
        lines
    }
}

/// 局末史书最多输出的句子数（设计稿 §4：≤5 条）。
pub const CHRONICLE_MAX_LINES: usize = 5;

impl StoryLedger {
    /// 把账本翻译成局末史书（模板 + 槽位，可复现、无 LLM）。
    ///
    /// 优先级：Boss 击杀 → 打断+击杀 → 最大连锁 → 火焰 → 玩家倒地；
    /// 不足 `3` 条时补一条统计句；最多 [`CHRONICLE_MAX_LINES`] 条。
    pub fn chronicle(&self) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut seen: Vec<String> = Vec::new();

        let push_once = |lines: &mut Vec<String>, seen: &mut Vec<String>, line: String| {
            if seen.iter().any(|existing| existing == &line) {
                return;
            }
            seen.push(line.clone());
            lines.push(line);
        };

        // 1) Boss 击杀：取最近一次，附幕号。
        if let Some(boss) = self
            .events
            .iter()
            .rev()
            .find(|event| event.kind == StoryKind::BossKill)
        {
            let line = match &boss.cause {
                Some(cause) => format!(
                    "你击倒了 {}，最后一击来自 {}。",
                    boss.target.name, cause.name
                ),
                None => format!("你击倒了 {}（第 {} 幕）。", boss.target.name, boss.act + 1),
            };
            push_once(&mut lines, &mut seen, line);
        }

        // 2) 被打断过的敌人随后倒下（跨事件配对，按目标显示名匹配）。
        let interrupts: Vec<&StoryEvent> = self
            .events
            .iter()
            .filter(|event| event.kind == StoryKind::Interrupt)
            .collect();
        for interrupt in interrupts {
            let combo = self.events.iter().rev().find(|event| {
                event.kind == StoryKind::Kill && event.target.name == interrupt.target.name
            });
            let Some(combo) = combo else {
                continue;
            };
            push_once(
                &mut lines,
                &mut seen,
                format!(
                    "{} 的前摇被你打断，随后倒下（第 {} 幕）。",
                    combo.target.name,
                    combo.act + 1
                ),
            );
        }

        // 3) 本局最大连锁。
        if let Some(chain) = self
            .events
            .iter()
            .filter(|event| event.kind == StoryKind::Chain)
            .max_by_key(|event| event.amount.unwrap_or(0))
        {
            push_once(
                &mut lines,
                &mut seen,
                format!(
                    "你在第 {} 幕打出过 {} 连锁。",
                    chain.act + 1,
                    chain.amount.unwrap_or(0)
                ),
            );
        }

        // 4) 火焰（点燃跳伤次数）。
        let ignites = self.count(StoryKind::Ignite);
        if ignites > 0 {
            push_once(
                &mut lines,
                &mut seen,
                format!("火焰替你烧掉了 {ignites} 次威胁。"),
            );
        }

        // 5) 玩家倒地。
        if let Some(down) = self
            .events
            .iter()
            .rev()
            .find(|event| event.kind == StoryKind::Down)
        {
            push_once(
                &mut lines,
                &mut seen,
                format!("你在第 {} 幕倒下。", down.act + 1),
            );
        }

        // 不足 3 条时补一条统计句（只补一次，保持可读）。
        if lines.len() < 3 {
            let kills = self.count(StoryKind::Kill)
                + self.count(StoryKind::EliteKill)
                + self.count(StoryKind::BossKill);
            if kills > 0 {
                push_once(
                    &mut lines,
                    &mut seen,
                    format!("本局你击倒了 {kills} 个敌人。"),
                );
            } else {
                push_once(&mut lines, &mut seen, "本局你没有留下战果。".to_string());
            }
        }

        lines.truncate(CHRONICLE_MAX_LINES);
        lines
    }
}

/// 档案面板的每日挑战后缀：`DAILY 2026-12-06 1200 (CLEAR) STREAK 3`（无记录返回 `None`）。
pub fn daily_panel_suffix(profile: &MetaProfile) -> Option<String> {
    let best = profile.daily_best.first();
    let streak = profile.daily_streak;
    match (best, streak) {
        (None, 0) => None,
        (None, streak) => Some(format!("STREAK {streak}")),
        (Some(best), 0) => Some(format!(
            "DAILY {} {} ({})",
            best.date,
            best.score,
            if best.cleared { "CLEAR" } else { "ENDED" }
        )),
        (Some(best), streak) => Some(format!(
            "DAILY {} {} ({})  STREAK {streak}",
            best.date,
            best.score,
            if best.cleared { "CLEAR" } else { "ENDED" }
        )),
    }
}

/// 赛季挑战最佳成绩（单条：当前赛季即最新赛季）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SeasonBest {
    /// 赛季标签 `SEASON 2026-12`。
    pub label: String,
    /// 本季最佳分数。
    pub score: u32,
    /// 是否通关。
    pub cleared: bool,
}

impl SeasonBest {
    /// 记录赛季成绩：不同赛季覆盖（只留最新赛季），同赛季取更高分。
    pub fn upsert(slot: &mut Option<Self>, entry: Self) -> bool {
        match slot {
            Some(existing) if existing.label == entry.label => {
                if entry.score <= existing.score {
                    return false;
                }
                *slot = Some(entry);
                true
            }
            _ => {
                *slot = Some(entry);
                true
            }
        }
    }
}

/// 可选专属遗物（精英专属掉落）全集。
pub const RELIC_IDS: [&str; 2] = ["templar_plate", "weaver_orb"];

/// 记录一件专属遗物；返回是否是**首次**收集。
pub fn record_relic(profile: &mut MetaProfile, id: &str) -> bool {
    if !RELIC_IDS.contains(&id) || profile.relics.iter().any(|relic| relic == id) {
        return false;
    }
    profile.relics.push(id.to_string());
    true
}

/// 档案面板的遗物收集行：`RELICS 1/2 (templar_plate)`；无收集时 `RELICS 0/2`。
pub fn relic_line(profile: &MetaProfile) -> String {
    let mut ids = profile
        .relics
        .iter()
        .filter(|relic| RELIC_IDS.contains(&relic.as_str()))
        .map(String::as_str)
        .collect::<Vec<_>>();
    ids.sort_unstable();
    if ids.is_empty() {
        format!("RELICS 0/{}", RELIC_IDS.len())
    } else {
        format!(
            "RELICS {}/{} ({})",
            ids.len(),
            RELIC_IDS.len(),
            ids.join(",")
        )
    }
}

/// 档案里的每日最佳文案行（无记录返回 `None`）。
pub fn daily_best_line(profile: &MetaProfile) -> Option<String> {
    let best = profile.daily_best.first()?;
    let mark = if best.cleared { "CLEAR" } else { "ENDED" };
    Some(format!(
        "DAILY BEST {}  {}  ({mark})",
        best.date, best.score
    ))
}

/// 单局历史记录（本地前 5 局，档案面板展示）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RunRecord {
    /// 结束时所在幕（1 起）。
    pub act: u32,
    /// 结束时所在波。
    pub wave: u32,
    /// 本局击杀。
    pub kills: u32,
    /// 是否通关（整局 CLEAR）。
    pub cleared: bool,
    /// 本局分数（幕/波/击杀加权，用于排序与展示）。
    pub score: u32,
    /// 职业 id（如 `pyromancer`；旧记录为空）。
    #[serde(default)]
    pub class: String,
    /// 本局地图主题（`VERDANT` / `EMBER` / `FROST` / `RUIN`；旧记录为空）。
    #[serde(default)]
    pub theme: String,
    /// 本局挑战词条数（0 = 无）。
    #[serde(default)]
    pub trials: u32,
}

impl RunRecord {
    /// 从幕/波/击杀/通关推导分数（纯函数；无尽局随深度递增）。
    pub fn score_for(act: u32, wave: u32, kills: u32) -> u32 {
        act.saturating_mul(100)
            .saturating_add(wave.saturating_mul(10))
            .saturating_add(kills)
    }
}

/// 单局战绩卡文本（`K` 键导出；纯函数，便于测试与分享）。
pub fn result_export_text(
    arena: &ArenaState,
    stats: &BattleStats,
    difficulty: &str,
    theme: &str,
    trials: u32,
    class: &str,
    seconds: u32,
    profile: &MetaProfile,
) -> String {
    let outcome = if arena.cleared {
        "CLEAR"
    } else if arena.failed {
        "DEFEATED"
    } else {
        "IN PROGRESS"
    };
    let theme = if theme.is_empty() { "-" } else { theme };
    let depth = arena.act.saturating_sub(5);
    let mut lines = vec![
        "EMBER ECHO - RUN CARD".to_string(),
        format!(
            "{outcome}  A{}/{}  W{}  {} {}",
            arena.act,
            arena.act_count,
            arena.wave,
            theme,
            difficulty.to_uppercase()
        ),
        format!(
            "KILLS {}  DMG {}  CRITS {}  CHAIN x{}",
            stats.kills, stats.damage_to_enemies, stats.crits, stats.best_chain
        ),
        format!(
            "GOLD {}  TAKEN {}  EVENTS {}  ITEMS {}  BLOCKS {}",
            stats.gold_earned,
            stats.damage_taken,
            stats.events_resolved,
            stats.consumables_used,
            stats.shields_broken
        ),
        format!(
            "ELITES {}  SPAWNS {}  BOSSES {}  TRIALS {}",
            stats.elites_killed, stats.abyss_spawns_killed, stats.boss_kills_run, trials
        ),
    ];
    if depth > 0 {
        lines.push(format!("DEPTH {depth}"));
    }
    lines.push(format!(
        "CLASS {class}  TIME {:02}:{:02}  ACH {}/{}",
        seconds / 60,
        seconds % 60,
        profile.achievements.len(),
        Achievement::ALL.len()
    ));
    lines.push(format!(
        "RUNS {}  CLEARS {}  BOSSES {}  EMBERS {}",
        profile.runs_started, profile.runs_cleared, profile.boss_kills, profile.embers
    ));
    lines.push(format!(
        "BEST A{}-W{}  TAKEN {:.0}%",
        profile.best_act.max(1),
        profile.best_wave.max(1),
        if stats.clear_hp_percent > 0 {
            f64::from(100 - stats.clear_hp_percent.min(100))
        } else {
            0.0
        }
    ));
    lines.join("\n")
}

/// 跨局档案的 ASCII 战绩卡（`--headless --summary` 与控制台分享用）。
pub fn profile_summary_text(profile: &MetaProfile) -> String {
    let mut lines = vec![
        "EMBER ECHO - RUN SUMMARY".to_string(),
        format!(
            "RUNS {}   CLEARS {}   KILLS {}",
            profile.runs_started, profile.runs_cleared, profile.kills
        ),
        format!(
            "BEST A{}-W{}   EMBERS {}   BOSSES {}",
            profile.best_act.max(1),
            profile.best_wave.max(1),
            profile.embers,
            profile.boss_kills
        ),
        format!(
            "ACHIEVEMENTS {}/{}   GOLD EARNED {}",
            profile.achievements.len().min(Achievement::ALL.len()),
            Achievement::ALL.len(),
            profile.gold_earned
        ),
        format!(
            "THEMES {}",
            if profile.cleared_themes.is_empty() {
                "-".to_string()
            } else {
                profile.cleared_themes.join(" ")
            }
        ),
        relic_line(profile),
        format!(
            "DAILY {}",
            daily_panel_suffix(profile).unwrap_or_else(|| "none".to_string())
        ),
        "HISTORY".to_string(),
    ];
    if profile.history.is_empty() {
        lines.push("NO RUNS YET".to_string());
    } else {
        for (index, record) in profile.history.iter().enumerate() {
            let outcome = if record.cleared { "CLEAR" } else { "ENDED" };
            let class = if record.class.is_empty() {
                "?"
            } else {
                record.class.as_str()
            };
            let theme = if record.theme.is_empty() {
                "-"
            } else {
                record.theme.as_str()
            };
            let trials = if record.trials > 0 {
                format!(" T{}", record.trials)
            } else {
                String::new()
            };
            lines.push(format!(
                "{}. A{}-W{}  K{}  {class} {theme}{trials}  {outcome}  {}",
                index + 1,
                record.act,
                record.wave,
                record.kills,
                record.score
            ));
        }
    }
    lines.join("\n")
}
/// 把一局记录写入档案历史：按分数降序保留前 5，返回是否进入榜单。
pub fn record_run(profile: &mut MetaProfile, record: RunRecord) -> bool {
    const HISTORY_LIMIT: usize = 5;
    let score = record.score;
    profile.history.push(record);
    profile
        .history
        .sort_by_key(|entry| std::cmp::Reverse(entry.score));
    profile.history.truncate(HISTORY_LIMIT);
    // 同名次同分的记录按"是否进入前 5"回报：截断后最高分仍是本局分数即视为上榜。
    profile
        .history
        .first()
        .is_some_and(|entry| entry.score == score)
}

/// 旧档案缺 `sfx_volume` 时的默认音量。
fn default_sfx_volume() -> f32 {
    1.0
}

/// 敌人 / Boss 图鉴的全量 id（不含玩家职业与训练木桩）。
pub const BESTIARY_IDS: [&str; 29] = [
    "wolf",
    "wolf_elite",
    "goblin_archer",
    "goblin_archer_elite",
    "shield_guard",
    "shield_guard_elite",
    "goblin_shaman",
    "ember_acolyte",
    "ember_hound",
    "frost_wisp",
    "ember_warlord",
    "tide_warlord",
    "rift_warlord",
    "cinder_tyrant",
    "glacier_matron",
    "frost_matron",
    "ruin_colossus",
    "ruin_sentinel",
    "ruin_guard",
    "ash_priest",
    "frost_stalker",
    "venom_mother",
    "ember_sovereign",
    "abyss_herald",
    "abyss_spawn",
    "abyss_stalker",
    "void_wraith",
    "abyss_templar",
    "void_weaver",
];

/// 记录本局见过的敌人 id（附带首次出没幕次，1 起），返回本次新增数量（仅记图鉴内的 id）。
pub fn record_bestiary(profile: &mut MetaProfile, seen: &[String], act: u32) -> usize {
    let mut added = 0;
    for id in seen {
        if !BESTIARY_IDS.contains(&id.as_str()) {
            continue;
        }
        if profile.bestiary.iter().any(|existing| existing == id) {
            continue;
        }
        profile.bestiary.push(id.clone());
        profile.bestiary_acts.insert(id.clone(), act.max(1));
        added += 1;
    }
    added
}

/// 职业精通等级上限（该职业通关次数封顶）。
pub const CLASS_MASTERY_MAX: u8 = 5;

/// 职业精通等级（0..=3）：该职业的闯关记录里通关次数，封顶 [`CLASS_MASTERY_MAX`]。
///
/// 纯函数：只读档案历史，用于让职业专属被动随"用这个职业通关的次数"变强。
pub fn class_mastery(profile: &MetaProfile, class: PlayerClass) -> u8 {
    let cleared = profile
        .history
        .iter()
        .filter(|record| record.cleared && record.class == class.id())
        .count();
    u8::try_from(cleared)
        .unwrap_or(CLASS_MASTERY_MAX)
        .min(CLASS_MASTERY_MAX)
}

/// 精通加成：`base + per_rank * mastery`。
pub fn mastery_scaled(base: i32, per_rank: i32, mastery: u8) -> i32 {
    base + per_rank * i32::from(mastery.min(CLASS_MASTERY_MAX))
}

/// 是否持有某个剧情旗标。
pub fn has_event_flag(profile: &MetaProfile, flag: &str) -> bool {
    profile.event_flags.iter().any(|existing| existing == flag)
}

/// 写入剧情旗标（幂等）；返回是否为新增。
pub fn set_event_flag(profile: &mut MetaProfile, flag: &str) -> bool {
    if has_event_flag(profile, flag) {
        return false;
    }
    profile.event_flags.push(flag.to_string());
    true
}

/// 图鉴条目的威胁等级（面板上标 `[N]/[E]/[B]`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BestiaryTier {
    Normal,
    Elite,
    Boss,
}

impl BestiaryTier {
    /// 面板用短标签：`N` / `E` / `B`。
    pub const fn tag(self) -> &'static str {
        match self {
            BestiaryTier::Normal => "N",
            BestiaryTier::Elite => "E",
            BestiaryTier::Boss => "B",
        }
    }
}

/// 敌人 id → 图鉴威胁等级；`BESTIARY_IDS` 之外的 id 视为普通。
pub fn bestiary_tier(id: &str) -> BestiaryTier {
    const BOSSES: [&str; 9] = [
        "ember_warlord",
        "tide_warlord",
        "rift_warlord",
        "cinder_tyrant",
        "glacier_matron",
        "frost_matron",
        "ruin_colossus",
        "ember_sovereign",
        "abyss_herald",
    ];
    const ELITES: [&str; 11] = [
        "wolf_elite",
        "goblin_archer_elite",
        "shield_guard_elite",
        "ruin_sentinel",
        "ash_priest",
        "frost_stalker",
        "abyss_stalker",
        "void_wraith",
        "venom_mother",
        "abyss_templar",
        "void_weaver",
    ];
    if BOSSES.contains(&id) {
        BestiaryTier::Boss
    } else if ELITES.contains(&id) {
        BestiaryTier::Elite
    } else {
        BestiaryTier::Normal
    }
}
/// 图鉴条目显示名：ASCII 大写（HUD 默认字体只有 ASCII），`goblin_archer` → `GOBLIN ARCHER`。
pub fn bestiary_label(id: &str) -> String {
    id.split('_')
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_uppercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// 图鉴面板行：首行进度，随后每个条目一行（未解锁 = `???`），末尾提示关闭键。
pub fn bestiary_panel_lines(profile: &MetaProfile) -> Vec<String> {
    let mut lines = Vec::with_capacity(BESTIARY_IDS.len() + 2);
    lines.push(bestiary_progress(profile));
    for id in BESTIARY_IDS {
        if profile.bestiary.iter().any(|seen| seen == id) {
            let act = profile
                .bestiary_acts
                .get(id)
                .map_or_else(|| "-".to_string(), |act| format!("A{act}"));
            lines.push(format!(
                "{} [{}] {act}",
                bestiary_label(id),
                bestiary_tier(id).tag()
            ));
        } else {
            lines.push("???".to_string());
        }
    }
    // 深层精英词缀速查（8 档，后 3 个为第 6 幕起专属的第二词缀池）。
    lines.push("AFFIXES  (DEEP ELITES ROLL 2 FROM ACT 6)".to_string());
    for (label, detail) in affix_reference() {
        lines.push(format!("{label:<14}{detail}"));
    }
    lines.push("B CLOSE".to_string());
    lines
}

/// 词缀速查表：`(标签, 效果文案)`，顺序固定（基础 5 + 深层 3）。
pub fn affix_reference() -> [(&'static str, &'static str); 8] {
    [
        ("EMPOWERED", "STR+2 ARM+2"),
        ("RALLYING", "STR+3 ARM+1"),
        ("VITAL", "CON+4 ARM+1"),
        ("SWIFT", "DEX+4 STR+1"),
        ("HARDENED", "ARM+3 WIL+2"),
        ("BLOODTHIRSTY", "STR+2 CON+2 (DEEP)"),
        ("VOLATILE", "STR+2 DEX+2 (DEEP)"),
        ("WARDED", "WIL+4 ARM+2 (DEEP)"),
    ]
}

/// `B`：图鉴面板开关（只读，不暂停）。
#[derive(bevy::prelude::Message, Debug, Default, Clone, Copy)]
pub struct ToggleBestiary;
/// 各职业精通进度的短码文案：`MASTERY P2 WA1 R0 MO0 PR3 WL0 SH0`。
///
/// 面板只有一行宽度，用短码；顺序固定为 7 职业，未通关为 0。
pub fn mastery_line(profile: &MetaProfile) -> String {
    let mut parts = Vec::new();
    for class in PlayerClass::ALL {
        parts.push(format!(
            "{} {}",
            class_mastery_short(class),
            class_mastery(profile, class)
        ));
    }
    format!("MASTERY {}", parts.join("  "))
}

/// 职业短码（精通/统计面板用）。
pub fn class_mastery_short(class: PlayerClass) -> &'static str {
    match class {
        PlayerClass::Pyromancer => "P",
        PlayerClass::Warden => "WA",
        PlayerClass::Ranger => "R",
        PlayerClass::Monk => "MO",
        PlayerClass::Priest => "PR",
        PlayerClass::Warlock => "WL",
        PlayerClass::Shade => "SH",
    }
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

/// 每日挑战：按 UTC 日期派生的地图种子（`--daily`）。
#[derive(Resource, Debug, Clone)]
pub struct DailyRun {
    /// 面板文案：`DAILY 2026-12-07`。
    pub label: String,
    /// 距 1970-01-01 的 UTC 天数（连续天数用）。
    pub days: i64,
    /// 地图/词条种子。
    pub seed: u32,
    /// 当日强制词条 id。
    pub challenge: String,
}

/// 每日挑战可选词条池（与 `data/challenges/` 一一对应）。
pub const DAILY_CHALLENGE_POOL: [&str; 7] = [
    "blood_pact",
    "elite_hunt",
    "frenzy",
    "glass_cannon",
    "iron_hide",
    "potion_ban",
    "swarm",
];

/// 赛季挑战（`--season`）：按年月派生地图种子 + 2 个固定词条组合。
#[derive(Resource, Debug, Clone)]
pub struct SeasonRun {
    /// 面板文案：`SEASON 2026-12`。
    pub label: String,
    /// 地图种子。
    pub seed: u32,
    /// 本季固定词条（2 个）。
    pub challenges: Vec<String>,
}

/// 由年月（`year * 12 + month0`）生成赛季种子。
pub fn season_seed(year_month: u32) -> u32 {
    let mut hash: u64 = 0x9e37_79b9_7f4a_7c15;
    hash ^= u64::from(year_month);
    hash = hash.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (hash >> 32) as u32
}

/// 由年月挑 2 个不同的赛季词条（7 选 2，稳定）。
pub fn season_combo(year_month: u32) -> [&'static str; 2] {
    let seed = season_seed(year_month);
    let len = DAILY_CHALLENGE_POOL.len();
    let first = seed as usize % len;
    let second = (first + 1 + (seed as usize / len) % (len - 1)) % len;
    [DAILY_CHALLENGE_POOL[first], DAILY_CHALLENGE_POOL[second]]
}

/// 赛季标签：`SEASON 2026-12`。
pub fn season_label(year_month: u32) -> String {
    format!("SEASON {:04}-{:02}", year_month / 12, year_month % 12 + 1)
}

/// 构造赛季资源。
pub fn season_run(year_month: u32) -> SeasonRun {
    SeasonRun {
        label: season_label(year_month),
        seed: season_seed(year_month),
        challenges: season_combo(year_month)
            .iter()
            .map(|challenge| (*challenge).to_string())
            .collect(),
    }
}

/// 由"距 1970-01-01 的天数"生成每日种子（稳定、可跨机复现）。
pub fn daily_seed(unix_days: i64) -> u32 {
    // FNV-1a 风格混合，保证相邻日期种子差异大（地图布局不同）。
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut value = unix_days.unsigned_abs();
    if unix_days < 0 {
        value = value.wrapping_mul(31);
    }
    for byte in value.to_le_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (hash >> 32) as u32
}

/// 由天数生成 `(年, 月, 日)`（Howard Hinnant 的 civil-from-days）。
pub fn daily_date_parts(unix_days: i64) -> (i64, u32, u32) {
    let z = unix_days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (
        y,
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
    )
}

/// 由天数生成 `YYYY-MM-DD`。
pub fn daily_date_label(unix_days: i64) -> String {
    let (y, m, d) = daily_date_parts(unix_days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// 由天数得到"年月序号"（`year * 12 + month0`），用于赛季种子。
pub fn season_year_month(unix_days: i64) -> u32 {
    let (year, month, _) = daily_date_parts(unix_days);
    let year = u32::try_from(year.max(0)).unwrap_or(0);
    year * 12 + month.saturating_sub(1)
}

/// 由种子挑当日挑战词条（7 选 1，稳定）。
pub fn daily_challenge(seed: u32) -> &'static str {
    DAILY_CHALLENGE_POOL[seed as usize % DAILY_CHALLENGE_POOL.len()]
}

/// 构造每日挑战资源；`unix_days` 为距 1970-01-01 的天数（UTC）。
pub fn daily_run(unix_days: i64) -> DailyRun {
    let seed = daily_seed(unix_days);
    DailyRun {
        label: format!("DAILY {}", daily_date_label(unix_days)),
        days: unix_days,
        seed,
        challenge: daily_challenge(seed).to_string(),
    }
}

/// 图鉴进度文案：`BESTIARY 3/29`。
pub fn bestiary_progress(profile: &MetaProfile) -> String {
    let unlocked = BESTIARY_IDS
        .iter()
        .filter(|id| profile.bestiary.iter().any(|seen| seen == *id))
        .count();
    format!("BESTIARY {unlocked}/{}", BESTIARY_IDS.len())
}
/// 跨局 meta 档案（持久化到 `target/save/profile.json`）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MetaProfile {
    /// 每日挑战最佳成绩（最近 7 天；旧档案为空）。
    #[serde(default)]
    pub daily_best: Vec<DailyBest>,
    /// 每日挑战连续天数（旧档案为空）。
    #[serde(default)]
    pub daily_streak: u32,
    /// 上次完成每日挑战的 UTC 天数（`None` 表示从未）。
    #[serde(default)]
    pub daily_last_days: Option<i64>,
    /// 赛季挑战最佳成绩（旧档案为空）。
    #[serde(default)]
    pub season_best: Option<SeasonBest>,
    /// 已收集的专属遗物 id（`templar_plate` / `weaver_orb` 等）。
    #[serde(default)]
    pub relics: Vec<String>,
    /// 开始过多少局。
    pub runs_started: u32,
    /// 通关（整局 CLEAR）次数。
    pub runs_cleared: u32,
    /// 累计击杀。
    pub kills: u32,
    /// 累计获得金币。
    pub gold_earned: u32,
    /// 到达过的最深幕。
    pub best_act: u32,
    /// 到达过的最深波。
    pub best_wave: u32,
    /// 跨局货币（余烬）：每局结束按金币收入折算。
    #[serde(default)]
    pub embers: u32,
    /// 已购买的 meta 升级 id（`ember_heart` / `war_chest` / `vigor`）。
    #[serde(default)]
    pub upgrades: Vec<String>,
    /// 已解锁成就 id（跨局永久）。
    #[serde(default)]
    pub achievements: Vec<String>,
    /// 本地历史最佳前 5 局（新→旧按分数排序；档案面板展示）。
    #[serde(default)]
    pub history: Vec<RunRecord>,
    /// 已通关过的地图主题（`VERDANT` / `EMBER` / `FROST` / `RUIN`，跨局永久）。
    #[serde(default)]
    pub cleared_themes: Vec<String>,
    /// 静音开关（记住玩家选择）。
    #[serde(default)]
    pub sfx_muted: bool,
    /// 主音量 0..=1（旧档用默认 1.0）。
    #[serde(default = "default_sfx_volume")]
    pub sfx_volume: f32,
    /// 已见过的敌人 / Boss 图鉴 id（跨局累计）。
    #[serde(default)]
    pub bestiary: Vec<String>,
    /// 图鉴条目首次出没的幕次（1 起；旧档没有则为空）。
    #[serde(default)]
    pub bestiary_acts: std::collections::BTreeMap<String, u32>,
    /// 剧情旗标（连锁事件用；跨局累计，旧档默认空）。
    #[serde(default)]
    pub event_flags: Vec<String>,
    /// 色觉模式（无障碍配色，跨局记住）。
    #[serde(default)]
    pub color_vision: ColorVision,
    /// 累计 Boss 击杀数（成就 `boss_hunter` 用）。
    #[serde(default)]
    pub boss_kills: u32,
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

/// 跨局成就（里程碑）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Achievement {
    /// 首次击败余烬领主。
    BossSlayer,
    /// 到达第 5 幕。
    DeepestAct,
    /// 单局最高连击 ≥10。
    ChainTen,
    /// 靠九命活下来一次。
    NineLives,
    /// 一局内触发 3 次完美时机。
    PerfectThree,
    /// 单局金币收入 ≥100。
    Greedy,
    /// 集齐三件掉落装备。
    FullKit,
    /// 用 Hard 难度通关。
    HardClear,
    /// 无尽模式到达第 7 幕。
    EndlessDeep,
    /// 带挑战词条通关原始 5 幕。
    ChallengeClear,
    /// 档案累计击杀 5 个 Boss（含不同主题）。
    BossHunter,
    /// 单局被打碎 2 块玩家护甲板（盾牌/背甲）。
    ShieldBreaker,
    /// 单局结算 4 个幕间事件。
    EventMaster,
    /// 单局使用 5 次主动道具（火焰瓶/陷阱）。
    Tinkerer,
    /// 单局装备 2 件诅咒装备。
    CursedCollector,
    /// 通关时生命 ≥80%（几乎没挨打）。
    Untouched,
    /// 无尽模式到达第 10 幕（深层）。
    EndlessTen,
    /// 无尽模式到达第 15 幕（深渊）。
    EndlessFifteen,
    /// 档案累计击杀 9 个 Boss（含主题 Boss）。
    BossRush,
    /// 单局结算 7 个幕间事件。
    EventLegend,
    /// 单局最高连击 ≥20（长链操作）。
    ChainTwenty,
    /// 无尽模式到达第 20 幕（深渊之下）。
    AbyssTwenty,
    /// 在火山主题（EMBER）地图通关。
    ThemeEmberClear,
    /// 在冰窟主题（FROST）地图通关。
    ThemeFrostClear,
    /// 在废墟主题（RUIN）地图通关。
    ThemeRuinClear,
    /// 带「精英狩猎」词条通关。
    EliteHunterClear,
    /// 带 ≥2 条挑战词条通关。
    DoubleTrialClear,
    /// 以 Abyss（第三难度）通关。
    AbyssClear,
    /// 无尽模式到达第 25 幕（深渊登神）。
    AbyssTwentyFive,
    /// 档案累计击杀 12 个 Boss。
    BossLegend,
    /// 无尽模式到达第 30 幕（虚空行者）。
    VoidWalker,
    /// 带 ≥3 条挑战词条通关。
    TripleTrialClear,
    /// 单局击杀 8 只精英。
    EliteSlayer,
    /// 单局击杀 10 只深渊爬行者。
    VoidHunter,
    /// 单局击杀 2 个 Boss（第 30 幕双 Boss）。
    TwinBoss,
    /// 单局装备 4 件诅咒装备。
    CurseMaster,
    /// 满血通关（100%）。
    FullHealthClear,
    /// Abyss 难度 + ≥2 条挑战词条通关。
    AbyssTrialClear,
    /// 三种主题（火山/冰窟/废墟）各通关一次。
    ThemeTrio,
    /// 单局结算 10 个幕间事件。
    EventSage,
    /// 通关且未被打碎任何护甲板。
    ShieldlessClear,
    /// 通关且未装备任何诅咒装备。
    NoCurseClear,
    /// 无尽模式到达第 40 幕（虚空长跑）。
    VoidForty,
    /// 单局击碎 4 块护甲板。
    ShieldVeteran,
    /// 单局击碎 6 块护甲板。
    ShieldLegend,
    /// Abyss 难度 + 无尽第 20 幕（深渊航行者）。
    AbyssVoyager,
    /// 无尽模式到达第 50 幕（虚空五十）。
    VoidFifty,
    /// 单局结算 15 个幕间事件。
    GrandSage,
    /// 无尽模式到达第 60 幕（虚空六十）。
    VoidSixty,
    /// 档案累计击杀 20 个 Boss。
    BossMyth,
    /// 无尽模式到达第 70 幕（虚空七十）。
    VoidSeventy,
    /// 单局结算 20 个幕间事件。
    EventTitan,
    /// 无尽模式到达第 80 幕（虚空八十）。
    VoidEighty,
    /// 单局结算 25 个幕间事件。
    EventMyth,
    /// 单局暴击 25 次。
    CritMachine,
    /// 单局获得 400 金币。
    GoldHoard,
    /// 无尽模式到达虚空主题层（第 9 幕）。
    VoidDweller,
    /// 单局结算 30 个幕间事件。
    EventLord,
    /// 无尽模式到达第 90 幕（虚空九十）。
    VoidNinety,
    /// 单局结算 35 个幕间事件。
    EventArchon,
    /// 无尽模式到达第 100 幕（虚空百层）。
    VoidHundred,
    /// 单局结算 40 个幕间事件。
    EventEternal,
    /// 无尽模式到达第 110 幕（虚空百十）。
    VoidHundredTen,
    /// 单局结算 45 个幕间事件。
    EventMythic,
    /// 无尽模式到达第 120 幕（虚空百二）。
    VoidHundredTwenty,
    /// 单局结算 50 个幕间事件。
    EventLegendary,
    /// 无尽模式到达第 130 幕（虚空百三）。
    VoidHundredThirty,
    /// 单局结算 55 个幕间事件。
    EventAscendant,
    /// 无尽模式到达第 140 幕（虚空百四）。
    VoidHundredForty,
    /// 单局结算 60 个幕间事件。
    EventSovereign,
    /// 无尽模式到达第 150 幕（虚空百五）。
    VoidHundredFifty,
    /// 单局结算 65 个幕间事件。
    EventGod,
    /// 无尽模式到达第 160 幕（虚空百六）。
    VoidHundredSixty,
    /// 单局结算 70 个幕间事件。
    EventTranscendent,
    /// 无尽模式到达第 170 幕（虚空百七）。
    VoidHundredSeventy,
    /// 单局结算 75 个幕间事件。
    EventZenith,
    /// 无尽模式到达第 180 幕（虚空百八）。
    VoidHundredEighty,
    /// 单局结算 80 个幕间事件。
    EventEternalTitan,
    /// 无尽模式到达第 200 幕（虚空两百·阶段终点）。
    VoidTwoHundred,
    /// 单局结算 85 个幕间事件。
    EventImmortal,
    /// 无尽模式到达第 250 幕（虚空二五〇）。
    VoidTwoHundredFifty,
    /// 单局结算 90 个幕间事件。
    EventBeyond,
    /// 无尽模式到达第 300 幕（虚空三百）。
    VoidThreeHundred,
    /// 单局结算 95 个幕间事件。
    EventInfinity,
    /// 无尽模式到达第 350 幕（虚空三五〇）。
    VoidThreeHundredFifty,
    /// 单局结算 100 个幕间事件。
    EventCentury,
    /// 无尽模式到达第 400 幕（虚空四百）。
    VoidFourHundred,
    /// 单局结算 105 个幕间事件。
    EventMyriad,
    /// 无尽模式到达第 450 幕（虚空四五〇）。
    VoidFourHundredFifty,
    /// 单局结算 110 个幕间事件。
    EventTranscendence,
    /// 无尽模式到达第 500 幕（虚空五〇〇）。
    VoidFiveHundred,
    /// 单局结算 115 个幕间事件。
    EventEternity,
    /// 无尽模式到达第 550 幕（虚空五五〇）。
    VoidFiveHundredFifty,
    /// 单局结算 120 个幕间事件。
    EventApex,
    /// 无尽模式到达第 600 幕（虚空六〇〇）。
    VoidSixHundred,
    /// 单局结算 125 个幕间事件。
    EventOmega,
    /// 无尽模式到达第 650 幕（虚空六五〇）。
    VoidSixHundredFifty,
    /// 单局结算 130 个幕间事件。
    EventFinale,
    /// 无尽模式到达第 700 幕（虚空七〇〇）。
    VoidSevenHundred,
    /// 单局结算 135 个幕间事件。
    EventEclipse,
    /// 无尽模式到达第 750 幕（虚空七五〇）。
    VoidSevenHundredFifty,
    /// 单局结算 140 个幕间事件。
    EventTerminus,
    /// 无尽模式到达第 800 幕（虚空八〇〇）。
    VoidEightHundred,
    /// 单局结算 145 个幕间事件。
    EventCoda,
    /// 无尽模式到达第 850 幕（虚空八五〇）。
    VoidEightHundredFifty,
    /// 单局结算 150 个幕间事件。
    EventOverture,
    /// 无尽模式到达第 900 幕（虚空九〇〇）。
    VoidNineHundred,
    /// 单局结算 155 个幕间事件。
    EventRhapsody,
    /// 无尽模式到达第 950 幕（虚空九五〇）。
    VoidNineHundredFifty,
    /// 单局结算 160 个幕间事件。
    EventEncore,
    /// 无尽模式到达第 1000 幕（虚空千幕）。
    VoidThousand,
    /// 单局结算 165 个幕间事件。
    EventSaga,
    /// 无尽模式到达第 1100 幕（虚空千一）。
    VoidThousandOneHundred,
    /// 单局结算 170 个幕间事件。
    EventLegendFinal,
    /// 无尽模式到达第 1200 幕（虚空千二）。
    VoidThousandTwoHundred,
    /// 单局结算 175 个幕间事件。
    EventAnthem,
    /// 完成誓约连锁（持有 `covenant` 旗标）。
    ChainKeeper,
    /// 完成试炼连锁（持有 `reward` 旗标）。
    ChainWarden,
    /// 无尽模式到达第 1300 幕（虚空千三）。
    VoidThousandThreeHundred,
    /// 单局结算 180 个幕间事件。
    EventRequiemFinal,
    /// 无尽模式到达第 1400 幕（虚空千四）。
    VoidThousandFourHundred,
    /// 单局结算 185 个幕间事件。
    EventSwansong,
    /// 完成裁决连锁（持有 `verdict` 旗标）。
    ChainJudge,
    /// 无尽模式到达第 1500 幕（虚空千五）。
    VoidThousandFiveHundred,
    /// 完成全部三条事件链（covenant/reward/verdict）。
    ChainTrinity,
    /// 无尽模式到达第 1600 幕（虚空千六）。
    VoidThousandSixHundred,
    /// 无尽模式到达第 1700 幕（虚空千七）。
    VoidThousandSevenHundred,
    /// 单局结算 190 个幕间事件。
    EventCantata,
    /// 无尽模式到达第 1800 幕（虚空千八）。
    VoidThousandEightHundred,
    /// 单局结算 195 个幕间事件。
    EventDithyramb,
    /// 无尽模式到达第 1900 幕（虚空千九）。
    VoidThousandNineHundred,
    /// 单局结算 200 个幕间事件。
    EventApotheosis,
    /// 无尽模式到达第 2000 幕（虚空两千）。
    VoidTwoThousand,
    /// 单局结算 205 个幕间事件。
    EventElysium,
    /// 无尽模式到达第 2100 幕（虚空千十）。
    VoidTwoThousandOneHundred,
    /// 单局结算 210 个幕间事件。
    EventApexFinal,
    /// 无尽模式到达第 2200 幕（虚空千十二）。
    VoidTwoThousandTwoHundred,
    /// 单局结算 215 个幕间事件。
    EventCrescendo,
    /// 无尽模式到达第 2300 幕（虚空千十三）。
    VoidTwoThousandThreeHundred,
    /// 单局结算 220 个幕间事件。
    EventCadence,
    /// 无尽模式到达第 2400 幕（虚空千十四）。
    VoidTwoThousandFourHundred,
    /// 单局结算 225 个幕间事件。
    EventRefrain,
    /// 无尽模式到达第 2500 幕（虚空两千五）。
    VoidTwoThousandFiveHundred,
    /// 单局结算 230 个幕间事件。
    EventPostlude,
    /// 无尽模式到达第 2600 幕（虚空两千六）。
    VoidTwoThousandSixHundred,
    /// 单局结算 235 个幕间事件。
    EventEpilogue,
    /// 无尽模式到达第 2700 幕（虚空两千七）。
    VoidTwoThousandSevenHundred,
    /// 任一职业精通等级达到 3。
    ClassMastery,
    /// 无尽模式到达第 2800 幕（虚空两千八）。
    VoidTwoThousandEightHundred,
    /// 单局结算 240 个幕间事件。
    EventAria,
    /// 无尽模式到达第 2900 幕（虚空两千九）。
    VoidTwoThousandNineHundred,
    /// 单局结算 245 个幕间事件。
    EventNocturne,
    /// 无尽模式到达第 3000 幕（虚空三千）。
    VoidThreeThousand,
    /// 任一职业精通等级达到 5。
    ClassMasteryFive,
    /// 无尽模式到达第 3100 幕（虚空三千一）。
    VoidThreeThousandOneHundred,
    /// 单局结算 250 个幕间事件。
    EventFinaleLast,
    /// 无尽模式到达第 3200 幕（虚空三千二）。
    VoidThreeThousandTwoHundred,
    /// 单局结算 255 个幕间事件。
    EventCodaFinal,
    /// 无尽模式到达第 3300 幕（虚空三千三）。
    VoidThreeThousandThreeHundred,
    /// 单局结算 260 个幕间事件。
    EventUltima,
    /// 无尽模式到达第 3400 幕（虚空三千四）。
    VoidThreeThousandFourHundred,
    /// 单局结算 265 个幕间事件。
    EventOmegaFinal,
    /// 无尽模式到达第 3500 幕（虚空三千五）。
    VoidThreeThousandFiveHundred,
    /// 单局结算 270 个幕间事件。
    EventCanto,
    /// 无尽模式到达第 3600 幕（虚空三千六）。
    VoidThreeThousandSixHundred,
    /// 单局结算 275 个幕间事件。
    EventAriaFinal,
    /// 无尽模式到达第 3700 幕（虚空三千七）。
    VoidThreeThousandSevenHundred,
    /// 单局结算 280 个幕间事件。
    EventPsalm,
    /// 无尽模式到达第 3800 幕（虚空三千八）。
    VoidThreeThousandEightHundred,
    /// 单局结算 285 个幕间事件。
    EventHymn,
    /// 无尽模式到达第 3900 幕（虚空三千九）。
    VoidThreeThousandNineHundred,
    /// 单局结算 290 个幕间事件。
    EventChorale,
    /// 无尽模式到达第 4000 幕（虚空四千）。
    VoidFourThousand,
    /// 单局结算 295 个幕间事件。
    EventBenediction,
    /// 无尽模式到达第 4100 幕（虚空四千一）。
    VoidFourThousandOneHundred,
    /// 单局结算 300 个幕间事件。
    EventMagnificat,
    /// 无尽模式到达第 4200 幕（虚空四千二）。
    VoidFourThousandTwoHundred,
    /// 单局结算 305 个幕间事件。
    EventTeDeum,
    /// 无尽模式到达第 4300 幕（虚空四千三）。
    VoidFourThousandThreeHundred,
    /// 单局结算 310 个幕间事件。
    EventGloria,
    /// 无尽模式到达第 4400 幕（虚空四千四）。
    VoidFourThousandFourHundred,
    /// 单局结算 315 个幕间事件。
    EventJubilate,
    /// 无尽模式到达第 4500 幕（虚空四千五）。
    VoidFourThousandFiveHundred,
    /// 单局结算 320 个幕间事件。
    EventDoxology,
    /// 无尽模式到达第 4600 幕（虚空四千六）。
    VoidFourThousandSixHundred,
    /// 单局结算 325 个幕间事件。
    EventPaean,
    /// 无尽模式到达第 4700 幕（虚空四千七）。
    VoidFourThousandSevenHundred,
    /// 单局结算 330 个幕间事件。
    EventRequiem,
    /// 无尽模式到达第 4800 幕（虚空四千八）。
    VoidFourThousandEightHundred,
    /// 单局结算 335 个幕间事件。
    EventCanticle,
    /// 无尽模式到达第 4900 幕（虚空四千九）。
    VoidFourThousandNineHundred,
    /// 单局结算 340 个幕间事件。
    EventSanctus,
    /// 无尽模式到达第 5000 幕（虚空五千，整数里程碑）。
    VoidFiveThousand,
    /// 单局结算 345 个幕间事件。
    EventBenedictus,
    /// 无尽模式到达第 5100 幕（虚空五千一）。
    VoidFiveThousandOneHundred,
    /// 单局结算 350 个幕间事件。
    EventLaudate,
    /// 无尽模式到达第 5200 幕（虚空五千二）。
    VoidFiveThousandTwoHundred,
    /// 单局结算 355 个幕间事件。
    EventGratias,
    /// 无尽模式到达第 5300 幕（虚空五千三）。
    VoidFiveThousandThreeHundred,
    /// 单局结算 360 个幕间事件。
    EventAeternum,
    /// 无尽模式到达第 5400 幕（虚空五千四）。
    VoidFiveThousandFourHundred,
    /// 单局结算 365 个幕间事件。
    EventExcelsis,
    /// 无尽模式到达第 5500 幕（虚空五千五）。
    VoidFiveThousandFiveHundred,
    /// 单局结算 370 个幕间事件。
    EventGlorificatio,
    /// 无尽模式到达第 5600 幕（虚空五千六）。
    VoidFiveThousandSixHundred,
    /// 单局结算 375 个幕间事件。
    EventAdoration,
    /// 单局诅咒等级达到 3（三件诅咒装同穿）。
    CurseTierThree,
    /// 无尽模式到达第 5700 幕（虚空五千七）。
    VoidFiveThousandSevenHundred,
    /// 无尽模式到达第 5800 幕（虚空五千八）。
    VoidFiveThousandEightHundred,
    /// 单局结算 380 个幕间事件。
    EventSupplicatio,
    /// 无尽模式到达第 5900 幕（虚空五千九）。
    VoidFiveThousandNineHundred,
    /// 单局结算 385 个幕间事件。
    EventContemplatio,
    /// 无尽模式到达第 6000 幕（虚空六千，整数里程碑）。
    VoidSixThousand,
    /// 单局结算 390 个幕间事件。
    EventLaudatio,
    /// 完成一次每日挑战（`--daily` 并通关）。
    DailyClear,
    /// 无尽模式到达第 6100 幕（虚空六千一）。
    VoidSixThousandOneHundred,
    /// 无尽模式到达第 6200 幕（虚空六千二）。
    VoidSixThousandTwoHundred,
    /// 单局结算 395 个幕间事件。
    EventInvocationes,
    /// 无尽模式到达第 6300 幕（虚空六千三）。
    VoidSixThousandThreeHundred,
    /// 单局结算 400 个幕间事件。
    EventPraecatio,
    /// 每日挑战连续 7 天。
    DailyStreakSeven,
    /// 无尽模式到达第 6400 幕（虚空六千四）。
    VoidSixThousandFourHundred,
    /// 无尽模式到达第 6500 幕（虚空六千五）。
    VoidSixThousandFiveHundred,
    /// 单局结算 405 个幕间事件。
    EventObsecratio,
    /// 无尽模式到达第 6600 幕（虚空六千六）。
    VoidSixThousandSixHundred,
    /// 单局结算 410 个幕间事件。
    EventDeprecatio,
    /// 无尽模式到达第 6700 幕（虚空六千七）。
    VoidSixThousandSevenHundred,
    /// 单局结算 415 个幕间事件。
    EventRogatio,
    /// 无尽模式到达第 6800 幕（虚空六千八）。
    VoidSixThousandEightHundred,
    /// 单局结算 420 个幕间事件。
    EventLitania,
    /// 无尽模式到达第 6900 幕（虚空六千九）。
    VoidSixThousandNineHundred,
    /// 单局结算 425 个幕间事件。
    EventExsultatio,
    /// 无尽模式到达第 7000 幕（虚空七千，整数里程碑）。
    VoidSevenThousand,
    /// 单局结算 430 个幕间事件。
    EventVeneratio,
    /// 无尽模式到达第 7100 幕（虚空七千一）。
    VoidSevenThousandOneHundred,
    /// 单局结算 435 个幕间事件。
    EventCongratulatio,
    /// 无尽模式到达第 7200 幕（虚空七千二）。
    VoidSevenThousandTwoHundred,
    /// 单局结算 440 个幕间事件。
    EventSalutatio,
    /// 无尽模式到达第 7300 幕（虚空七千三）。
    VoidSevenThousandThreeHundred,
    /// 单局结算 445 个幕间事件。
    EventLaetitia,
    /// 完成一次赛季挑战（`--season` 并通关）。
    SeasonClear,
    /// 无尽模式到达第 7400 幕（虚空七千四）。
    VoidSevenThousandFourHundred,
    /// 无尽模式到达第 7500 幕（虚空七千五）。
    VoidSevenThousandFiveHundred,
    /// 单局结算 450 个幕间事件。
    EventGaudium,
    /// 无尽模式到达第 7600 幕（虚空七千六）。
    VoidSevenThousandSixHundred,
    /// 单局结算 455 个幕间事件。
    EventOvatio,
    /// 无尽模式到达第 7700 幕（虚空七千七）。
    VoidSevenThousandSevenHundred,
    /// 单局结算 460 个幕间事件。
    EventAcclamatio,
    /// 无尽模式到达第 7800 幕（虚空七千八）。
    VoidSevenThousandEightHundred,
    /// 单局结算 465 个幕间事件。
    EventApplausus,
    /// 无尽模式到达第 7900 幕（虚空七千九）。
    VoidSevenThousandNineHundred,
    /// 单局结算 470 个幕间事件。
    EventTripudium,
    /// 无尽模式到达第 8000 幕（虚空八千，整数里程碑）。
    VoidEightThousand,
    /// 单局结算 475 个幕间事件。
    EventEpulae,
    /// 无尽模式到达第 8100 幕（虚空八千一）。
    VoidEightThousandOneHundred,
    /// 单局结算 480 个幕间事件。
    EventComissatio,
    /// 收集全部 2 件专属遗物。
    RelicCollector,
    /// 无尽模式到达第 8200 幕（虚空八千二）。
    VoidEightThousandTwoHundred,
    /// 无尽模式到达第 8300 幕（虚空八千三）。
    VoidEightThousandThreeHundred,
    /// 单局结算 485 个幕间事件。
    EventFerculum,
    /// 无尽模式到达第 8400 幕（虚空八千四）。
    VoidEightThousandFourHundred,
    /// 单局结算 490 个幕间事件。
    EventLautia,
    /// 无尽模式到达第 8500 幕（虚空八千五）。
    VoidEightThousandFiveHundred,
    /// 单局结算 495 个幕间事件。
    EventSaliatio,
    /// 无尽模式到达第 8600 幕（虚空八千六）。
    VoidEightThousandSixHundred,
    /// 单局结算 500 个幕间事件（整数里程碑）。
    EventQuingenti,
    /// 无尽模式到达第 8700 幕（虚空八千七）。
    VoidEightThousandSevenHundred,
    /// 单局结算 505 个幕间事件。
    EventCanticum,
    /// 无尽模式到达第 8800 幕（虚空八千八）。
    VoidEightThousandEightHundred,
    /// 单局结算 510 个幕间事件。
    EventCarmen,
    /// 无尽模式到达第 9000 幕（虚空九千，整数里程碑）。
    VoidNineThousand,
    /// 单局结算 515 个幕间事件。
    EventHymnus,
    /// 无尽模式到达第 9100 幕（虚空九千一）。
    VoidNineThousandOneHundred,
    /// 单局结算 520 个幕间事件。
    EventPsalmodia,
    /// 无尽模式到达第 9200 幕（虚空九千二）。
    VoidNineThousandTwoHundred,
    /// 单局结算 525 个幕间事件。
    EventCantilena,
    /// 无尽模式到达第 9300 幕（虚空九千三）。
    VoidNineThousandThreeHundred,
    /// 单局结算 530 个幕间事件。
    EventModulatio,
    /// 无尽模式到达第 9400 幕（虚空九千四）。
    VoidNineThousandFourHundred,
    /// 单局结算 535 个幕间事件。
    EventSymphonia,
    /// 无尽模式到达第 9500 幕（虚空九千五）。
    VoidNineThousandFiveHundred,
    /// 单局打出 120 点以上单次伤害。
    MaxHit,
    /// 无尽模式到达第 9600 幕（虚空九千六）。
    VoidNineThousandSixHundred,
    /// 单局结算 540 个幕间事件。
    EventSonata,
    /// 无尽模式到达第 9700 幕（虚空九千七）。
    VoidNineThousandSevenHundred,
    /// 单局结算 545 个幕间事件。
    EventCantus,
    /// 无尽模式到达第 9800 幕（虚空九千八）。
    VoidNineThousandEightHundred,
    /// 单局结算 550 个幕间事件。
    EventToccata,
    /// 无尽模式到达第 9900 幕（虚空九千九）。
    VoidNineThousandNineHundred,
    /// 单局结算 555 个幕间事件。
    EventFugue,
    /// 无尽模式到达第 10000 幕（虚空一万，整数里程碑）。
    VoidTenThousand,
    /// 单局结算 560 个幕间事件。
    EventRicercar,
    /// 无尽模式到达第 10100 幕（虚空一万零一百）。
    VoidTenThousandOneHundred,
    /// 单局结算 565 个幕间事件。
    EventCanzona,
    /// 无尽模式到达第 10200 幕（虚空一万零二百）。
    VoidTenThousandTwoHundred,
    /// 单局结算 570 个幕间事件。
    EventPartita,
    /// 无尽模式到达第 10300 幕（虚空一万零三百）。
    VoidTenThousandThreeHundred,
    /// 单局结算 575 个幕间事件。
    EventNotturno,
    /// 无尽模式到达第 10400 幕（虚空一万零四百）。
    VoidTenThousandFourHundred,
    /// 单局结算 580 个幕间事件。
    EventBarcarola,
    /// 无尽模式到达第 10500 幕（虚空一万零五百）。
    VoidTenThousandFiveHundred,
    /// 单局结算 585 个幕间事件。
    EventSerenata,
}

impl Achievement {
    /// 全部成就（展示与进度统计用）。
    pub const ALL: [Achievement; 302] = [
        Achievement::BossSlayer,
        Achievement::DeepestAct,
        Achievement::ChainTen,
        Achievement::NineLives,
        Achievement::PerfectThree,
        Achievement::Greedy,
        Achievement::FullKit,
        Achievement::HardClear,
        Achievement::EndlessDeep,
        Achievement::ChallengeClear,
        Achievement::BossHunter,
        Achievement::ShieldBreaker,
        Achievement::EventMaster,
        Achievement::Tinkerer,
        Achievement::CursedCollector,
        Achievement::Untouched,
        Achievement::EndlessTen,
        Achievement::EndlessFifteen,
        Achievement::BossRush,
        Achievement::EventLegend,
        Achievement::ChainTwenty,
        Achievement::AbyssTwenty,
        Achievement::ThemeEmberClear,
        Achievement::ThemeFrostClear,
        Achievement::ThemeRuinClear,
        Achievement::EliteHunterClear,
        Achievement::DoubleTrialClear,
        Achievement::AbyssClear,
        Achievement::AbyssTwentyFive,
        Achievement::BossLegend,
        Achievement::VoidWalker,
        Achievement::TripleTrialClear,
        Achievement::EliteSlayer,
        Achievement::VoidHunter,
        Achievement::TwinBoss,
        Achievement::CurseMaster,
        Achievement::FullHealthClear,
        Achievement::AbyssTrialClear,
        Achievement::ThemeTrio,
        Achievement::EventSage,
        Achievement::ShieldlessClear,
        Achievement::NoCurseClear,
        Achievement::VoidForty,
        Achievement::ShieldVeteran,
        Achievement::ShieldLegend,
        Achievement::AbyssVoyager,
        Achievement::VoidFifty,
        Achievement::GrandSage,
        Achievement::VoidSixty,
        Achievement::BossMyth,
        Achievement::VoidSeventy,
        Achievement::EventTitan,
        Achievement::VoidEighty,
        Achievement::EventMyth,
        Achievement::CritMachine,
        Achievement::GoldHoard,
        Achievement::VoidDweller,
        Achievement::EventLord,
        Achievement::VoidNinety,
        Achievement::EventArchon,
        Achievement::VoidHundred,
        Achievement::EventEternal,
        Achievement::VoidHundredTen,
        Achievement::EventMythic,
        Achievement::VoidHundredTwenty,
        Achievement::EventLegendary,
        Achievement::VoidHundredThirty,
        Achievement::EventAscendant,
        Achievement::VoidHundredForty,
        Achievement::EventSovereign,
        Achievement::VoidHundredFifty,
        Achievement::EventGod,
        Achievement::VoidHundredSixty,
        Achievement::EventTranscendent,
        Achievement::VoidHundredSeventy,
        Achievement::EventZenith,
        Achievement::VoidHundredEighty,
        Achievement::EventEternalTitan,
        Achievement::VoidTwoHundred,
        Achievement::EventImmortal,
        Achievement::VoidTwoHundredFifty,
        Achievement::EventBeyond,
        Achievement::VoidThreeHundred,
        Achievement::EventInfinity,
        Achievement::VoidThreeHundredFifty,
        Achievement::EventCentury,
        Achievement::VoidFourHundred,
        Achievement::EventMyriad,
        Achievement::VoidFourHundredFifty,
        Achievement::EventTranscendence,
        Achievement::VoidFiveHundred,
        Achievement::EventEternity,
        Achievement::VoidFiveHundredFifty,
        Achievement::EventApex,
        Achievement::VoidSixHundred,
        Achievement::EventOmega,
        Achievement::VoidSixHundredFifty,
        Achievement::EventFinale,
        Achievement::VoidSevenHundred,
        Achievement::EventEclipse,
        Achievement::VoidSevenHundredFifty,
        Achievement::EventTerminus,
        Achievement::VoidEightHundred,
        Achievement::EventCoda,
        Achievement::VoidEightHundredFifty,
        Achievement::EventOverture,
        Achievement::VoidNineHundred,
        Achievement::EventRhapsody,
        Achievement::VoidNineHundredFifty,
        Achievement::EventEncore,
        Achievement::VoidThousand,
        Achievement::EventSaga,
        Achievement::VoidThousandOneHundred,
        Achievement::EventLegendFinal,
        Achievement::VoidThousandTwoHundred,
        Achievement::EventAnthem,
        Achievement::ChainKeeper,
        Achievement::ChainWarden,
        Achievement::VoidThousandThreeHundred,
        Achievement::EventRequiemFinal,
        Achievement::VoidThousandFourHundred,
        Achievement::EventSwansong,
        Achievement::ChainJudge,
        Achievement::VoidThousandFiveHundred,
        Achievement::ChainTrinity,
        Achievement::VoidThousandSixHundred,
        Achievement::VoidThousandSevenHundred,
        Achievement::EventCantata,
        Achievement::VoidThousandEightHundred,
        Achievement::EventDithyramb,
        Achievement::VoidThousandNineHundred,
        Achievement::EventApotheosis,
        Achievement::VoidTwoThousand,
        Achievement::EventElysium,
        Achievement::VoidTwoThousandOneHundred,
        Achievement::EventApexFinal,
        Achievement::VoidTwoThousandTwoHundred,
        Achievement::EventCrescendo,
        Achievement::VoidTwoThousandThreeHundred,
        Achievement::EventCadence,
        Achievement::VoidTwoThousandFourHundred,
        Achievement::EventRefrain,
        Achievement::VoidTwoThousandFiveHundred,
        Achievement::EventPostlude,
        Achievement::VoidTwoThousandSixHundred,
        Achievement::EventEpilogue,
        Achievement::VoidTwoThousandSevenHundred,
        Achievement::ClassMastery,
        Achievement::VoidTwoThousandEightHundred,
        Achievement::EventAria,
        Achievement::VoidTwoThousandNineHundred,
        Achievement::EventNocturne,
        Achievement::VoidThreeThousand,
        Achievement::ClassMasteryFive,
        Achievement::VoidThreeThousandOneHundred,
        Achievement::EventFinaleLast,
        Achievement::VoidThreeThousandTwoHundred,
        Achievement::EventCodaFinal,
        Achievement::VoidThreeThousandThreeHundred,
        Achievement::EventUltima,
        Achievement::VoidThreeThousandFourHundred,
        Achievement::EventOmegaFinal,
        Achievement::VoidThreeThousandFiveHundred,
        Achievement::EventCanto,
        Achievement::VoidThreeThousandSixHundred,
        Achievement::EventAriaFinal,
        Achievement::VoidThreeThousandSevenHundred,
        Achievement::EventPsalm,
        Achievement::VoidThreeThousandEightHundred,
        Achievement::EventHymn,
        Achievement::VoidThreeThousandNineHundred,
        Achievement::EventChorale,
        Achievement::VoidFourThousand,
        Achievement::EventBenediction,
        Achievement::VoidFourThousandOneHundred,
        Achievement::EventMagnificat,
        Achievement::VoidFourThousandTwoHundred,
        Achievement::EventTeDeum,
        Achievement::VoidFourThousandThreeHundred,
        Achievement::EventGloria,
        Achievement::VoidFourThousandFourHundred,
        Achievement::EventJubilate,
        Achievement::VoidFourThousandFiveHundred,
        Achievement::EventDoxology,
        Achievement::VoidFourThousandSixHundred,
        Achievement::EventPaean,
        Achievement::VoidFourThousandSevenHundred,
        Achievement::EventRequiem,
        Achievement::VoidFourThousandEightHundred,
        Achievement::EventCanticle,
        Achievement::VoidFourThousandNineHundred,
        Achievement::EventSanctus,
        Achievement::VoidFiveThousand,
        Achievement::EventBenedictus,
        Achievement::VoidFiveThousandOneHundred,
        Achievement::EventLaudate,
        Achievement::VoidFiveThousandTwoHundred,
        Achievement::EventGratias,
        Achievement::VoidFiveThousandThreeHundred,
        Achievement::EventAeternum,
        Achievement::VoidFiveThousandFourHundred,
        Achievement::EventExcelsis,
        Achievement::VoidFiveThousandFiveHundred,
        Achievement::EventGlorificatio,
        Achievement::VoidFiveThousandSixHundred,
        Achievement::EventAdoration,
        Achievement::CurseTierThree,
        Achievement::VoidFiveThousandSevenHundred,
        Achievement::VoidFiveThousandEightHundred,
        Achievement::EventSupplicatio,
        Achievement::VoidFiveThousandNineHundred,
        Achievement::EventContemplatio,
        Achievement::VoidSixThousand,
        Achievement::EventLaudatio,
        Achievement::DailyClear,
        Achievement::VoidSixThousandOneHundred,
        Achievement::VoidSixThousandTwoHundred,
        Achievement::EventInvocationes,
        Achievement::VoidSixThousandThreeHundred,
        Achievement::EventPraecatio,
        Achievement::DailyStreakSeven,
        Achievement::VoidSixThousandFourHundred,
        Achievement::VoidSixThousandFiveHundred,
        Achievement::EventObsecratio,
        Achievement::VoidSixThousandSixHundred,
        Achievement::EventDeprecatio,
        Achievement::VoidSixThousandSevenHundred,
        Achievement::EventRogatio,
        Achievement::VoidSixThousandEightHundred,
        Achievement::EventLitania,
        Achievement::VoidSixThousandNineHundred,
        Achievement::EventExsultatio,
        Achievement::VoidSevenThousand,
        Achievement::EventVeneratio,
        Achievement::VoidSevenThousandOneHundred,
        Achievement::EventCongratulatio,
        Achievement::VoidSevenThousandTwoHundred,
        Achievement::EventSalutatio,
        Achievement::VoidSevenThousandThreeHundred,
        Achievement::EventLaetitia,
        Achievement::SeasonClear,
        Achievement::VoidSevenThousandFourHundred,
        Achievement::VoidSevenThousandFiveHundred,
        Achievement::EventGaudium,
        Achievement::VoidSevenThousandSixHundred,
        Achievement::EventOvatio,
        Achievement::VoidSevenThousandSevenHundred,
        Achievement::EventAcclamatio,
        Achievement::VoidSevenThousandEightHundred,
        Achievement::EventApplausus,
        Achievement::VoidSevenThousandNineHundred,
        Achievement::EventTripudium,
        Achievement::VoidEightThousand,
        Achievement::EventEpulae,
        Achievement::VoidEightThousandOneHundred,
        Achievement::EventComissatio,
        Achievement::RelicCollector,
        Achievement::VoidEightThousandTwoHundred,
        Achievement::VoidEightThousandThreeHundred,
        Achievement::EventFerculum,
        Achievement::VoidEightThousandFourHundred,
        Achievement::EventLautia,
        Achievement::VoidEightThousandFiveHundred,
        Achievement::EventSaliatio,
        Achievement::VoidEightThousandSixHundred,
        Achievement::EventQuingenti,
        Achievement::VoidEightThousandSevenHundred,
        Achievement::EventCanticum,
        Achievement::VoidEightThousandEightHundred,
        Achievement::EventCarmen,
        Achievement::VoidNineThousand,
        Achievement::EventHymnus,
        Achievement::VoidNineThousandOneHundred,
        Achievement::EventPsalmodia,
        Achievement::VoidNineThousandTwoHundred,
        Achievement::EventCantilena,
        Achievement::VoidNineThousandThreeHundred,
        Achievement::EventModulatio,
        Achievement::VoidNineThousandFourHundred,
        Achievement::EventSymphonia,
        Achievement::VoidNineThousandFiveHundred,
        Achievement::MaxHit,
        Achievement::VoidNineThousandSixHundred,
        Achievement::EventSonata,
        Achievement::VoidNineThousandSevenHundred,
        Achievement::EventCantus,
        Achievement::VoidNineThousandEightHundred,
        Achievement::EventToccata,
        Achievement::VoidNineThousandNineHundred,
        Achievement::EventFugue,
        Achievement::VoidTenThousand,
        Achievement::EventRicercar,
        Achievement::VoidTenThousandOneHundred,
        Achievement::EventCanzona,
        Achievement::VoidTenThousandTwoHundred,
        Achievement::EventPartita,
        Achievement::VoidTenThousandThreeHundred,
        Achievement::EventNotturno,
        Achievement::VoidTenThousandFourHundred,
        Achievement::EventBarcarola,
        Achievement::VoidTenThousandFiveHundred,
        Achievement::EventSerenata,
    ];

    /// 档案里的稳定 id。
    pub fn id(self) -> &'static str {
        match self {
            Achievement::BossSlayer => "boss_slayer",
            Achievement::DeepestAct => "deepest_act",
            Achievement::ChainTen => "chain_ten",
            Achievement::NineLives => "nine_lives",
            Achievement::PerfectThree => "perfect_three",
            Achievement::Greedy => "greedy",
            Achievement::FullKit => "full_kit",
            Achievement::HardClear => "hard_clear",
            Achievement::EndlessDeep => "endless_deep",
            Achievement::ChallengeClear => "challenge_clear",
            Achievement::BossHunter => "boss_hunter",
            Achievement::ShieldBreaker => "shield_breaker",
            Achievement::EventMaster => "event_master",
            Achievement::Tinkerer => "tinkerer",
            Achievement::CursedCollector => "cursed_collector",
            Achievement::Untouched => "untouched",
            Achievement::EndlessTen => "endless_ten",
            Achievement::EndlessFifteen => "endless_fifteen",
            Achievement::BossRush => "boss_rush",
            Achievement::EventLegend => "event_legend",
            Achievement::ChainTwenty => "chain_twenty",
            Achievement::AbyssTwenty => "abyss_twenty",
            Achievement::ThemeEmberClear => "theme_ember_clear",
            Achievement::ThemeFrostClear => "theme_frost_clear",
            Achievement::ThemeRuinClear => "theme_ruin_clear",
            Achievement::EliteHunterClear => "elite_hunter_clear",
            Achievement::DoubleTrialClear => "double_trial_clear",
            Achievement::AbyssClear => "abyss_clear",
            Achievement::AbyssTwentyFive => "abyss_25",
            Achievement::BossLegend => "boss_legend",
            Achievement::VoidWalker => "void_walker",
            Achievement::TripleTrialClear => "triple_trial_clear",
            Achievement::EliteSlayer => "elite_slayer",
            Achievement::VoidHunter => "void_hunter",
            Achievement::TwinBoss => "twin_boss",
            Achievement::CurseMaster => "curse_master",
            Achievement::FullHealthClear => "full_health_clear",
            Achievement::AbyssTrialClear => "abyss_trial_clear",
            Achievement::ThemeTrio => "theme_trio",
            Achievement::EventSage => "event_sage",
            Achievement::ShieldlessClear => "shieldless_clear",
            Achievement::NoCurseClear => "no_curse_clear",
            Achievement::VoidForty => "void_forty",
            Achievement::ShieldVeteran => "shield_veteran",
            Achievement::ShieldLegend => "shield_legend",
            Achievement::AbyssVoyager => "abyss_voyager",
            Achievement::VoidFifty => "void_fifty",
            Achievement::GrandSage => "grand_sage",
            Achievement::VoidSixty => "void_sixty",
            Achievement::BossMyth => "boss_myth",
            Achievement::VoidSeventy => "void_seventy",
            Achievement::EventTitan => "event_titan",
            Achievement::VoidEighty => "void_eighty",
            Achievement::EventMyth => "event_myth",
            Achievement::CritMachine => "crit_machine",
            Achievement::GoldHoard => "gold_hoard",
            Achievement::VoidDweller => "void_dweller",
            Achievement::EventLord => "event_lord",
            Achievement::VoidNinety => "void_ninety",
            Achievement::EventArchon => "event_archon",
            Achievement::VoidHundred => "void_hundred",
            Achievement::EventEternal => "event_eternal",
            Achievement::VoidHundredTen => "void_hundred_ten",
            Achievement::EventMythic => "event_mythic",
            Achievement::VoidHundredTwenty => "void_hundred_twenty",
            Achievement::EventLegendary => "event_legendary",
            Achievement::VoidHundredThirty => "void_hundred_thirty",
            Achievement::EventAscendant => "event_ascendant",
            Achievement::VoidHundredForty => "void_hundred_forty",
            Achievement::EventSovereign => "event_sovereign",
            Achievement::VoidHundredFifty => "void_hundred_fifty",
            Achievement::EventGod => "event_god",
            Achievement::VoidHundredSixty => "void_hundred_sixty",
            Achievement::EventTranscendent => "event_transcendent",
            Achievement::VoidHundredSeventy => "void_hundred_seventy",
            Achievement::EventZenith => "event_zenith",
            Achievement::VoidHundredEighty => "void_hundred_eighty",
            Achievement::EventEternalTitan => "event_eternal_titan",
            Achievement::VoidTwoHundred => "void_two_hundred",
            Achievement::EventImmortal => "event_immortal",
            Achievement::VoidTwoHundredFifty => "void_two_hundred_fifty",
            Achievement::EventBeyond => "event_beyond",
            Achievement::VoidThreeHundred => "void_three_hundred",
            Achievement::EventInfinity => "event_infinity",
            Achievement::VoidThreeHundredFifty => "void_three_hundred_fifty",
            Achievement::EventCentury => "event_century",
            Achievement::VoidFourHundred => "void_four_hundred",
            Achievement::EventMyriad => "event_myriad",
            Achievement::VoidFourHundredFifty => "void_four_hundred_fifty",
            Achievement::EventTranscendence => "event_transcendence",
            Achievement::VoidFiveHundred => "void_five_hundred",
            Achievement::EventEternity => "event_eternity",
            Achievement::VoidFiveHundredFifty => "void_five_hundred_fifty",
            Achievement::EventApex => "event_apex",
            Achievement::VoidSixHundred => "void_six_hundred",
            Achievement::EventOmega => "event_omega",
            Achievement::VoidSixHundredFifty => "void_six_hundred_fifty",
            Achievement::EventFinale => "event_finale",
            Achievement::VoidSevenHundred => "void_seven_hundred",
            Achievement::EventEclipse => "event_eclipse",
            Achievement::VoidSevenHundredFifty => "void_seven_hundred_fifty",
            Achievement::EventTerminus => "event_terminus",
            Achievement::VoidEightHundred => "void_eight_hundred",
            Achievement::EventCoda => "event_coda",
            Achievement::VoidEightHundredFifty => "void_eight_hundred_fifty",
            Achievement::EventOverture => "event_overture",
            Achievement::VoidNineHundred => "void_nine_hundred",
            Achievement::EventRhapsody => "event_rhapsody",
            Achievement::VoidNineHundredFifty => "void_nine_hundred_fifty",
            Achievement::EventEncore => "event_encore",
            Achievement::VoidThousand => "void_thousand",
            Achievement::EventSaga => "event_saga",
            Achievement::VoidThousandOneHundred => "void_thousand_one_hundred",
            Achievement::EventLegendFinal => "event_legend_final",
            Achievement::VoidThousandTwoHundred => "void_thousand_two_hundred",
            Achievement::EventAnthem => "event_anthem",
            Achievement::ChainKeeper => "chain_keeper",
            Achievement::ChainWarden => "chain_warden",
            Achievement::VoidThousandThreeHundred => "void_thousand_three_hundred",
            Achievement::EventRequiemFinal => "event_requiem_final",
            Achievement::VoidThousandFourHundred => "void_thousand_four_hundred",
            Achievement::EventSwansong => "event_swansong",
            Achievement::ChainJudge => "chain_judge",
            Achievement::VoidThousandFiveHundred => "void_thousand_five_hundred",
            Achievement::ChainTrinity => "chain_trinity",
            Achievement::VoidThousandSixHundred => "void_thousand_six_hundred",
            Achievement::VoidThousandSevenHundred => "void_thousand_seven_hundred",
            Achievement::EventCantata => "event_cantata",
            Achievement::VoidThousandEightHundred => "void_thousand_eight_hundred",
            Achievement::EventDithyramb => "event_dithyramb",
            Achievement::VoidThousandNineHundred => "void_thousand_nine_hundred",
            Achievement::EventApotheosis => "event_apotheosis",
            Achievement::VoidTwoThousand => "void_two_thousand",
            Achievement::EventElysium => "event_elysium",
            Achievement::VoidTwoThousandOneHundred => "void_two_thousand_one_hundred",
            Achievement::EventApexFinal => "event_apex_final",
            Achievement::VoidTwoThousandTwoHundred => "void_two_thousand_two_hundred",
            Achievement::EventCrescendo => "event_crescendo",
            Achievement::VoidTwoThousandThreeHundred => "void_two_thousand_three_hundred",
            Achievement::EventCadence => "event_cadence",
            Achievement::VoidTwoThousandFourHundred => "void_two_thousand_four_hundred",
            Achievement::EventRefrain => "event_refrain",
            Achievement::VoidTwoThousandFiveHundred => "void_two_thousand_five_hundred",
            Achievement::EventPostlude => "event_postlude",
            Achievement::VoidTwoThousandSixHundred => "void_two_thousand_six_hundred",
            Achievement::EventEpilogue => "event_epilogue",
            Achievement::VoidTwoThousandSevenHundred => "void_two_thousand_seven_hundred",
            Achievement::ClassMastery => "class_mastery",
            Achievement::VoidTwoThousandEightHundred => "void_two_thousand_eight_hundred",
            Achievement::EventAria => "event_aria",
            Achievement::VoidTwoThousandNineHundred => "void_two_thousand_nine_hundred",
            Achievement::EventNocturne => "event_nocturne",
            Achievement::VoidThreeThousand => "void_three_thousand",
            Achievement::ClassMasteryFive => "class_mastery_five",
            Achievement::VoidThreeThousandOneHundred => "void_three_thousand_one_hundred",
            Achievement::EventFinaleLast => "event_finale_last",
            Achievement::VoidThreeThousandTwoHundred => "void_three_thousand_two_hundred",
            Achievement::EventCodaFinal => "event_coda_final",
            Achievement::VoidThreeThousandThreeHundred => "void_three_thousand_three_hundred",
            Achievement::EventUltima => "event_ultima",
            Achievement::VoidThreeThousandFourHundred => "void_three_thousand_four_hundred",
            Achievement::EventOmegaFinal => "event_omega_final",
            Achievement::VoidThreeThousandFiveHundred => "void_three_thousand_five_hundred",
            Achievement::EventCanto => "event_canto",
            Achievement::VoidThreeThousandSixHundred => "void_three_thousand_six_hundred",
            Achievement::EventAriaFinal => "event_aria_final",
            Achievement::VoidThreeThousandSevenHundred => "void_three_thousand_seven_hundred",
            Achievement::EventPsalm => "event_psalm",
            Achievement::VoidThreeThousandEightHundred => "void_three_thousand_eight_hundred",
            Achievement::EventHymn => "event_hymn",
            Achievement::VoidThreeThousandNineHundred => "void_three_thousand_nine_hundred",
            Achievement::EventChorale => "event_chorale",
            Achievement::VoidFourThousand => "void_four_thousand",
            Achievement::EventBenediction => "event_benediction",
            Achievement::VoidFourThousandOneHundred => "void_four_thousand_one_hundred",
            Achievement::EventMagnificat => "event_magnificat",
            Achievement::VoidFourThousandTwoHundred => "void_four_thousand_two_hundred",
            Achievement::EventTeDeum => "event_te_deum",
            Achievement::VoidFourThousandThreeHundred => "void_four_thousand_three_hundred",
            Achievement::EventGloria => "event_gloria",
            Achievement::VoidFourThousandFourHundred => "void_four_thousand_four_hundred",
            Achievement::EventJubilate => "event_jubilate",
            Achievement::VoidFourThousandFiveHundred => "void_four_thousand_five_hundred",
            Achievement::EventDoxology => "event_doxology",
            Achievement::VoidFourThousandSixHundred => "void_four_thousand_six_hundred",
            Achievement::EventPaean => "event_paean",
            Achievement::VoidFourThousandSevenHundred => "void_four_thousand_seven_hundred",
            Achievement::EventRequiem => "event_requiem",
            Achievement::VoidFourThousandEightHundred => "void_four_thousand_eight_hundred",
            Achievement::EventCanticle => "event_canticle",
            Achievement::VoidFourThousandNineHundred => "void_four_thousand_nine_hundred",
            Achievement::EventSanctus => "event_sanctus",
            Achievement::VoidFiveThousand => "void_five_thousand",
            Achievement::EventBenedictus => "event_benedictus",
            Achievement::VoidFiveThousandOneHundred => "void_five_thousand_one_hundred",
            Achievement::EventLaudate => "event_laudate",
            Achievement::VoidFiveThousandTwoHundred => "void_five_thousand_two_hundred",
            Achievement::EventGratias => "event_gratias",
            Achievement::VoidFiveThousandThreeHundred => "void_five_thousand_three_hundred",
            Achievement::EventAeternum => "event_aeternum",
            Achievement::VoidFiveThousandFourHundred => "void_five_thousand_four_hundred",
            Achievement::EventExcelsis => "event_excelsis",
            Achievement::VoidFiveThousandFiveHundred => "void_five_thousand_five_hundred",
            Achievement::EventGlorificatio => "event_glorificatio",
            Achievement::VoidFiveThousandSixHundred => "void_five_thousand_six_hundred",
            Achievement::EventAdoration => "event_adoration",
            Achievement::CurseTierThree => "curse_tier_three",
            Achievement::VoidFiveThousandSevenHundred => "void_five_thousand_seven_hundred",
            Achievement::VoidFiveThousandEightHundred => "void_five_thousand_eight_hundred",
            Achievement::EventSupplicatio => "event_supplicatio",
            Achievement::VoidFiveThousandNineHundred => "void_five_thousand_nine_hundred",
            Achievement::EventContemplatio => "event_contemplatio",
            Achievement::VoidSixThousand => "void_six_thousand",
            Achievement::EventLaudatio => "event_laudatio",
            Achievement::DailyClear => "daily_clear",
            Achievement::VoidSixThousandOneHundred => "void_six_thousand_one_hundred",
            Achievement::VoidSixThousandTwoHundred => "void_six_thousand_two_hundred",
            Achievement::EventInvocationes => "event_invocationes",
            Achievement::VoidSixThousandThreeHundred => "void_six_thousand_three_hundred",
            Achievement::EventPraecatio => "event_praecatio",
            Achievement::DailyStreakSeven => "daily_streak_seven",
            Achievement::VoidSixThousandFourHundred => "void_six_thousand_four_hundred",
            Achievement::VoidSixThousandFiveHundred => "void_six_thousand_five_hundred",
            Achievement::EventObsecratio => "event_obsecratio",
            Achievement::VoidSixThousandSixHundred => "void_six_thousand_six_hundred",
            Achievement::EventDeprecatio => "event_deprecatio",
            Achievement::VoidSixThousandSevenHundred => "void_six_thousand_seven_hundred",
            Achievement::EventRogatio => "event_rogatio",
            Achievement::VoidSixThousandEightHundred => "void_six_thousand_eight_hundred",
            Achievement::EventLitania => "event_litania",
            Achievement::VoidSixThousandNineHundred => "void_six_thousand_nine_hundred",
            Achievement::EventExsultatio => "event_exsultatio",
            Achievement::VoidSevenThousand => "void_seven_thousand",
            Achievement::EventVeneratio => "event_veneratio",
            Achievement::VoidSevenThousandOneHundred => "void_seven_thousand_one_hundred",
            Achievement::EventCongratulatio => "event_congratulatio",
            Achievement::VoidSevenThousandTwoHundred => "void_seven_thousand_two_hundred",
            Achievement::EventSalutatio => "event_salutatio",
            Achievement::VoidSevenThousandThreeHundred => "void_seven_thousand_three_hundred",
            Achievement::EventLaetitia => "event_laetitia",
            Achievement::SeasonClear => "season_clear",
            Achievement::VoidSevenThousandFourHundred => "void_seven_thousand_four_hundred",
            Achievement::VoidSevenThousandFiveHundred => "void_seven_thousand_five_hundred",
            Achievement::EventGaudium => "event_gaudium",
            Achievement::VoidSevenThousandSixHundred => "void_seven_thousand_six_hundred",
            Achievement::EventOvatio => "event_ovatio",
            Achievement::VoidSevenThousandSevenHundred => "void_seven_thousand_seven_hundred",
            Achievement::EventAcclamatio => "event_acclamatio",
            Achievement::VoidSevenThousandEightHundred => "void_seven_thousand_eight_hundred",
            Achievement::EventApplausus => "event_applausus",
            Achievement::VoidSevenThousandNineHundred => "void_seven_thousand_nine_hundred",
            Achievement::EventTripudium => "event_tripudium",
            Achievement::VoidEightThousand => "void_eight_thousand",
            Achievement::EventEpulae => "event_epulae",
            Achievement::VoidEightThousandOneHundred => "void_eight_thousand_one_hundred",
            Achievement::EventComissatio => "event_comissatio",
            Achievement::RelicCollector => "relic_collector",
            Achievement::VoidEightThousandTwoHundred => "void_eight_thousand_two_hundred",
            Achievement::VoidEightThousandThreeHundred => "void_eight_thousand_three_hundred",
            Achievement::EventFerculum => "event_ferculum",
            Achievement::VoidEightThousandFourHundred => "void_eight_thousand_four_hundred",
            Achievement::EventLautia => "event_lautia",
            Achievement::VoidEightThousandFiveHundred => "void_eight_thousand_five_hundred",
            Achievement::EventSaliatio => "event_saliatio",
            Achievement::VoidEightThousandSixHundred => "void_eight_thousand_six_hundred",
            Achievement::EventQuingenti => "event_quingenti",
            Achievement::VoidEightThousandSevenHundred => "void_eight_thousand_seven_hundred",
            Achievement::EventCanticum => "event_canticum",
            Achievement::VoidEightThousandEightHundred => "void_eight_thousand_eight_hundred",
            Achievement::EventCarmen => "event_carmen",
            Achievement::VoidNineThousand => "void_nine_thousand",
            Achievement::EventHymnus => "event_hymnus",
            Achievement::VoidNineThousandOneHundred => "void_nine_thousand_one_hundred",
            Achievement::EventPsalmodia => "event_psalmodia",
            Achievement::VoidNineThousandTwoHundred => "void_nine_thousand_two_hundred",
            Achievement::EventCantilena => "event_cantilena",
            Achievement::VoidNineThousandThreeHundred => "void_nine_thousand_three_hundred",
            Achievement::EventModulatio => "event_modulatio",
            Achievement::VoidNineThousandFourHundred => "void_nine_thousand_four_hundred",
            Achievement::EventSymphonia => "event_symphonia",
            Achievement::VoidNineThousandFiveHundred => "void_nine_thousand_five_hundred",
            Achievement::MaxHit => "max_hit",
            Achievement::VoidNineThousandSixHundred => "void_nine_thousand_six_hundred",
            Achievement::EventSonata => "event_sonata",
            Achievement::VoidNineThousandSevenHundred => "void_nine_thousand_seven_hundred",
            Achievement::EventCantus => "event_cantus",
            Achievement::VoidNineThousandEightHundred => "void_nine_thousand_eight_hundred",
            Achievement::EventToccata => "event_toccata",
            Achievement::VoidNineThousandNineHundred => "void_nine_thousand_nine_hundred",
            Achievement::EventFugue => "event_fugue",
            Achievement::VoidTenThousand => "void_ten_thousand",
            Achievement::EventRicercar => "event_ricercar",
            Achievement::VoidTenThousandOneHundred => "void_ten_thousand_one_hundred",
            Achievement::EventCanzona => "event_canzona",
            Achievement::VoidTenThousandTwoHundred => "void_ten_thousand_two_hundred",
            Achievement::EventPartita => "event_partita",
            Achievement::VoidTenThousandThreeHundred => "void_ten_thousand_three_hundred",
            Achievement::EventNotturno => "event_notturno",
            Achievement::VoidTenThousandFourHundred => "void_ten_thousand_four_hundred",
            Achievement::EventBarcarola => "event_barcarola",
            Achievement::VoidTenThousandFiveHundred => "void_ten_thousand_five_hundred",
            Achievement::EventSerenata => "event_serenata",
        }
    }

    /// HUD/日志里的短名（ASCII）。
    pub fn label(self) -> &'static str {
        match self {
            Achievement::BossSlayer => "BOSS SLAYER",
            Achievement::DeepestAct => "DEEPEST ACT",
            Achievement::ChainTen => "CHAIN x10",
            Achievement::NineLives => "NINE LIVES",
            Achievement::PerfectThree => "PERFECT x3",
            Achievement::Greedy => "GREEDY",
            Achievement::FullKit => "FULL KIT",
            Achievement::HardClear => "HARD CLEAR",
            Achievement::EndlessDeep => "ENDLESS DEEP",
            Achievement::ChallengeClear => "CHALLENGED",
            Achievement::BossHunter => "BOSS HUNTER",
            Achievement::ShieldBreaker => "SHIELD BREAKER",
            Achievement::EventMaster => "EVENT MASTER",
            Achievement::Tinkerer => "TINKERER",
            Achievement::CursedCollector => "CURSED x2",
            Achievement::Untouched => "UNTOUCHED",
            Achievement::EndlessTen => "ENDLESS 10",
            Achievement::EndlessFifteen => "ENDLESS 15",
            Achievement::BossRush => "BOSS RUSH",
            Achievement::EventLegend => "EVENT LEGEND",
            Achievement::ChainTwenty => "CHAIN x20",
            Achievement::AbyssTwenty => "ABYSS 20",
            Achievement::ThemeEmberClear => "EMBER CLEAR",
            Achievement::ThemeFrostClear => "FROST CLEAR",
            Achievement::ThemeRuinClear => "RUIN CLEAR",
            Achievement::EliteHunterClear => "ELITE HUNTER",
            Achievement::DoubleTrialClear => "DOUBLE TRIAL",
            Achievement::AbyssClear => "ABYSS CLEAR",
            Achievement::AbyssTwentyFive => "ABYSS 25",
            Achievement::BossLegend => "BOSS LEGEND",
            Achievement::VoidWalker => "VOID WALKER",
            Achievement::TripleTrialClear => "TRIPLE TRIAL",
            Achievement::EliteSlayer => "ELITE SLAYER",
            Achievement::VoidHunter => "VOID HUNTER",
            Achievement::TwinBoss => "TWIN BOSS",
            Achievement::CurseMaster => "CURSE MASTER",
            Achievement::FullHealthClear => "FULL HEALTH",
            Achievement::AbyssTrialClear => "ABYSS TRIAL",
            Achievement::ThemeTrio => "THEME TRIO",
            Achievement::EventSage => "EVENT SAGE",
            Achievement::ShieldlessClear => "SHIELDLESS",
            Achievement::NoCurseClear => "NO CURSES",
            Achievement::VoidForty => "VOID 40",
            Achievement::ShieldVeteran => "SHIELD VETERAN",
            Achievement::ShieldLegend => "SHIELD LEGEND",
            Achievement::AbyssVoyager => "ABYSS VOYAGER",
            Achievement::VoidFifty => "VOID 50",
            Achievement::GrandSage => "GRAND SAGE",
            Achievement::VoidSixty => "VOID 60",
            Achievement::BossMyth => "BOSS MYTH",
            Achievement::VoidSeventy => "VOID 70",
            Achievement::EventTitan => "EVENT TITAN",
            Achievement::VoidEighty => "VOID 80",
            Achievement::EventMyth => "EVENT MYTH",
            Achievement::CritMachine => "CRIT MACHINE",
            Achievement::GoldHoard => "GOLD HOARD",
            Achievement::VoidDweller => "VOID DWELLER",
            Achievement::EventLord => "EVENT LORD",
            Achievement::VoidNinety => "VOID 90",
            Achievement::EventArchon => "EVENT ARCHON",
            Achievement::VoidHundred => "VOID 100",
            Achievement::EventEternal => "EVENT ETERNAL",
            Achievement::VoidHundredTen => "VOID 110",
            Achievement::EventMythic => "EVENT MYTHIC",
            Achievement::VoidHundredTwenty => "VOID 120",
            Achievement::EventLegendary => "EVENT LEGENDARY",
            Achievement::VoidHundredThirty => "VOID 130",
            Achievement::EventAscendant => "EVENT ASCENDANT",
            Achievement::VoidHundredForty => "VOID 140",
            Achievement::EventSovereign => "EVENT SOVEREIGN",
            Achievement::VoidHundredFifty => "VOID 150",
            Achievement::EventGod => "EVENT GOD",
            Achievement::VoidHundredSixty => "VOID 160",
            Achievement::EventTranscendent => "EVENT TRANSCENDENT",
            Achievement::VoidHundredSeventy => "VOID 170",
            Achievement::EventZenith => "EVENT ZENITH",
            Achievement::VoidHundredEighty => "VOID 180",
            Achievement::EventEternalTitan => "ETERNAL TITAN",
            Achievement::VoidTwoHundred => "VOID 200",
            Achievement::EventImmortal => "EVENT IMMORTAL",
            Achievement::VoidTwoHundredFifty => "VOID 250",
            Achievement::EventBeyond => "EVENT BEYOND",
            Achievement::VoidThreeHundred => "VOID 300",
            Achievement::EventInfinity => "EVENT INFINITY",
            Achievement::VoidThreeHundredFifty => "VOID 350",
            Achievement::EventCentury => "EVENT CENTURY",
            Achievement::VoidFourHundred => "VOID 400",
            Achievement::EventMyriad => "EVENT MYRIAD",
            Achievement::VoidFourHundredFifty => "VOID 450",
            Achievement::EventTranscendence => "EVENT TRANSCENDENCE",
            Achievement::VoidFiveHundred => "VOID 500",
            Achievement::EventEternity => "EVENT ETERNITY",
            Achievement::VoidFiveHundredFifty => "VOID 550",
            Achievement::EventApex => "EVENT APEX",
            Achievement::VoidSixHundred => "VOID 600",
            Achievement::EventOmega => "EVENT OMEGA",
            Achievement::VoidSixHundredFifty => "VOID 650",
            Achievement::EventFinale => "EVENT FINALE",
            Achievement::VoidSevenHundred => "VOID 700",
            Achievement::EventEclipse => "EVENT ECLIPSE",
            Achievement::VoidSevenHundredFifty => "VOID 750",
            Achievement::EventTerminus => "EVENT TERMINUS",
            Achievement::VoidEightHundred => "VOID 800",
            Achievement::EventCoda => "EVENT CODA",
            Achievement::VoidEightHundredFifty => "VOID 850",
            Achievement::EventOverture => "EVENT OVERTURE",
            Achievement::VoidNineHundred => "VOID 900",
            Achievement::EventRhapsody => "EVENT RHAPSODY",
            Achievement::VoidNineHundredFifty => "VOID 950",
            Achievement::EventEncore => "EVENT ENCORE",
            Achievement::VoidThousand => "VOID 1000",
            Achievement::EventSaga => "EVENT SAGA",
            Achievement::VoidThousandOneHundred => "VOID 1100",
            Achievement::EventLegendFinal => "EVENT LEGENDARY FINAL",
            Achievement::VoidThousandTwoHundred => "VOID 1200",
            Achievement::EventAnthem => "EVENT ANTHEM",
            Achievement::ChainKeeper => "CHAIN KEEPER",
            Achievement::ChainWarden => "CHAIN WARDEN",
            Achievement::VoidThousandThreeHundred => "VOID 1300",
            Achievement::EventRequiemFinal => "EVENT REQUIEM",
            Achievement::VoidThousandFourHundred => "VOID 1400",
            Achievement::EventSwansong => "EVENT SWANSONG",
            Achievement::ChainJudge => "CHAIN JUDGE",
            Achievement::VoidThousandFiveHundred => "VOID 1500",
            Achievement::ChainTrinity => "CHAIN TRINITY",
            Achievement::VoidThousandSixHundred => "VOID 1600",
            Achievement::VoidThousandSevenHundred => "VOID 1700",
            Achievement::EventCantata => "EVENT CANTATA",
            Achievement::VoidThousandEightHundred => "VOID 1800",
            Achievement::EventDithyramb => "EVENT DITHYRAMB",
            Achievement::VoidThousandNineHundred => "VOID 1900",
            Achievement::EventApotheosis => "EVENT APOTHEOSIS",
            Achievement::VoidTwoThousand => "VOID 2000",
            Achievement::EventElysium => "EVENT ELYSIUM",
            Achievement::VoidTwoThousandOneHundred => "VOID 2100",
            Achievement::EventApexFinal => "EVENT APEX FINAL",
            Achievement::VoidTwoThousandTwoHundred => "VOID 2200",
            Achievement::EventCrescendo => "EVENT CRESCENDO",
            Achievement::VoidTwoThousandThreeHundred => "VOID 2300",
            Achievement::EventCadence => "EVENT CADENCE",
            Achievement::VoidTwoThousandFourHundred => "VOID 2400",
            Achievement::EventRefrain => "EVENT REFRAIN",
            Achievement::VoidTwoThousandFiveHundred => "VOID 2500",
            Achievement::EventPostlude => "EVENT POSTLUDE",
            Achievement::VoidTwoThousandSixHundred => "VOID 2600",
            Achievement::EventEpilogue => "EVENT EPILOGUE",
            Achievement::VoidTwoThousandSevenHundred => "VOID 2700",
            Achievement::ClassMastery => "CLASS MASTERY",
            Achievement::VoidTwoThousandEightHundred => "VOID 2800",
            Achievement::EventAria => "EVENT ARIA",
            Achievement::VoidTwoThousandNineHundred => "VOID 2900",
            Achievement::EventNocturne => "EVENT NOCTURNE",
            Achievement::VoidThreeThousand => "VOID 3000",
            Achievement::ClassMasteryFive => "CLASS MASTERY V",
            Achievement::VoidThreeThousandOneHundred => "VOID 3100",
            Achievement::EventFinaleLast => "EVENT FINALE LAST",
            Achievement::VoidThreeThousandTwoHundred => "VOID 3200",
            Achievement::EventCodaFinal => "EVENT CODA FINAL",
            Achievement::VoidThreeThousandThreeHundred => "VOID 3300",
            Achievement::EventUltima => "EVENT ULTIMA",
            Achievement::VoidThreeThousandFourHundred => "VOID 3400",
            Achievement::EventOmegaFinal => "EVENT OMEGA FINAL",
            Achievement::VoidThreeThousandFiveHundred => "VOID 3500",
            Achievement::EventCanto => "EVENT CANTO",
            Achievement::VoidThreeThousandSixHundred => "VOID 3600",
            Achievement::EventAriaFinal => "EVENT ARIA FINAL",
            Achievement::VoidThreeThousandSevenHundred => "VOID 3700",
            Achievement::EventPsalm => "EVENT PSALM",
            Achievement::VoidThreeThousandEightHundred => "VOID 3800",
            Achievement::EventHymn => "EVENT HYMN",
            Achievement::VoidThreeThousandNineHundred => "VOID 3900",
            Achievement::EventChorale => "EVENT CHORALE",
            Achievement::VoidFourThousand => "VOID 4000",
            Achievement::EventBenediction => "EVENT BENEDICTION",
            Achievement::VoidFourThousandOneHundred => "VOID 4100",
            Achievement::EventMagnificat => "EVENT MAGNIFICAT",
            Achievement::VoidFourThousandTwoHundred => "VOID 4200",
            Achievement::EventTeDeum => "EVENT TE DEUM",
            Achievement::VoidFourThousandThreeHundred => "VOID 4300",
            Achievement::EventGloria => "EVENT GLORIA",
            Achievement::VoidFourThousandFourHundred => "VOID 4400",
            Achievement::EventJubilate => "EVENT JUBILATE",
            Achievement::VoidFourThousandFiveHundred => "VOID 4500",
            Achievement::EventDoxology => "EVENT DOXOLOGY",
            Achievement::VoidFourThousandSixHundred => "VOID 4600",
            Achievement::EventPaean => "EVENT PAEAN",
            Achievement::VoidFourThousandSevenHundred => "VOID 4700",
            Achievement::EventRequiem => "EVENT REQUIEM",
            Achievement::VoidFourThousandEightHundred => "VOID 4800",
            Achievement::EventCanticle => "EVENT CANTICLE",
            Achievement::VoidFourThousandNineHundred => "VOID 4900",
            Achievement::EventSanctus => "EVENT SANCTUS",
            Achievement::VoidFiveThousand => "VOID 5000",
            Achievement::EventBenedictus => "EVENT BENEDICTUS",
            Achievement::VoidFiveThousandOneHundred => "VOID 5100",
            Achievement::EventLaudate => "EVENT LAUDATE",
            Achievement::VoidFiveThousandTwoHundred => "VOID 5200",
            Achievement::EventGratias => "EVENT GRATIAS",
            Achievement::VoidFiveThousandThreeHundred => "VOID 5300",
            Achievement::EventAeternum => "EVENT AETERNUM",
            Achievement::VoidFiveThousandFourHundred => "VOID 5400",
            Achievement::EventExcelsis => "EVENT EXCELSIS",
            Achievement::VoidFiveThousandFiveHundred => "VOID 5500",
            Achievement::EventGlorificatio => "EVENT GLORIFICATIO",
            Achievement::VoidFiveThousandSixHundred => "VOID 5600",
            Achievement::EventAdoration => "EVENT ADORATION",
            Achievement::CurseTierThree => "CURSE TIER III",
            Achievement::VoidFiveThousandSevenHundred => "VOID 5700",
            Achievement::VoidFiveThousandEightHundred => "VOID 5800",
            Achievement::EventSupplicatio => "EVENT SUPPLICATIO",
            Achievement::VoidFiveThousandNineHundred => "VOID 5900",
            Achievement::EventContemplatio => "EVENT CONTEMPLATIO",
            Achievement::VoidSixThousand => "VOID 6000",
            Achievement::EventLaudatio => "EVENT LAUDATIO",
            Achievement::DailyClear => "DAILY CLEAR",
            Achievement::VoidSixThousandOneHundred => "VOID 6100",
            Achievement::VoidSixThousandTwoHundred => "VOID 6200",
            Achievement::EventInvocationes => "EVENT INVOCATIONES",
            Achievement::VoidSixThousandThreeHundred => "VOID 6300",
            Achievement::EventPraecatio => "EVENT PRAECATIO",
            Achievement::DailyStreakSeven => "DAILY STREAK 7",
            Achievement::VoidSixThousandFourHundred => "VOID 6400",
            Achievement::VoidSixThousandFiveHundred => "VOID 6500",
            Achievement::EventObsecratio => "EVENT OBSECRATIO",
            Achievement::VoidSixThousandSixHundred => "VOID 6600",
            Achievement::EventDeprecatio => "EVENT DEPRECATIO",
            Achievement::VoidSixThousandSevenHundred => "VOID 6700",
            Achievement::EventRogatio => "EVENT ROGATIO",
            Achievement::VoidSixThousandEightHundred => "VOID 6800",
            Achievement::EventLitania => "EVENT LITANIA",
            Achievement::VoidSixThousandNineHundred => "VOID 6900",
            Achievement::EventExsultatio => "EVENT EXSULTATIO",
            Achievement::VoidSevenThousand => "VOID 7000",
            Achievement::EventVeneratio => "EVENT VENERATIO",
            Achievement::VoidSevenThousandOneHundred => "VOID 7100",
            Achievement::EventCongratulatio => "EVENT CONGRATULATIO",
            Achievement::VoidSevenThousandTwoHundred => "VOID 7200",
            Achievement::EventSalutatio => "EVENT SALUTATIO",
            Achievement::VoidSevenThousandThreeHundred => "VOID 7300",
            Achievement::EventLaetitia => "EVENT LAETITIA",
            Achievement::SeasonClear => "SEASON CLEAR",
            Achievement::VoidSevenThousandFourHundred => "VOID 7400",
            Achievement::VoidSevenThousandFiveHundred => "VOID 7500",
            Achievement::EventGaudium => "EVENT GAUDIUM",
            Achievement::VoidSevenThousandSixHundred => "VOID 7600",
            Achievement::EventOvatio => "EVENT OVATIO",
            Achievement::VoidSevenThousandSevenHundred => "VOID 7700",
            Achievement::EventAcclamatio => "EVENT ACCLAMATIO",
            Achievement::VoidSevenThousandEightHundred => "VOID 7800",
            Achievement::EventApplausus => "EVENT APPLAUSUS",
            Achievement::VoidSevenThousandNineHundred => "VOID 7900",
            Achievement::EventTripudium => "EVENT TRIPUDIUM",
            Achievement::VoidEightThousand => "VOID 8000",
            Achievement::EventEpulae => "EVENT EPULAE",
            Achievement::VoidEightThousandOneHundred => "VOID 8100",
            Achievement::EventComissatio => "EVENT COMISSATIO",
            Achievement::RelicCollector => "RELIC COLLECTOR",
            Achievement::VoidEightThousandTwoHundred => "VOID 8200",
            Achievement::VoidEightThousandThreeHundred => "VOID 8300",
            Achievement::EventFerculum => "EVENT FERCULUM",
            Achievement::VoidEightThousandFourHundred => "VOID 8400",
            Achievement::EventLautia => "EVENT LAUTIA",
            Achievement::VoidEightThousandFiveHundred => "VOID 8500",
            Achievement::EventSaliatio => "EVENT SALIATIO",
            Achievement::VoidEightThousandSixHundred => "VOID 8600",
            Achievement::EventQuingenti => "EVENT QUINGENTI",
            Achievement::VoidEightThousandSevenHundred => "VOID 8700",
            Achievement::EventCanticum => "EVENT CANTICUM",
            Achievement::VoidEightThousandEightHundred => "VOID 8800",
            Achievement::EventCarmen => "EVENT CARMEN",
            Achievement::VoidNineThousand => "VOID 9000",
            Achievement::EventHymnus => "EVENT HYMNUS",
            Achievement::VoidNineThousandOneHundred => "VOID 9100",
            Achievement::EventPsalmodia => "EVENT PSALMODIA",
            Achievement::VoidNineThousandTwoHundred => "VOID 9200",
            Achievement::EventCantilena => "EVENT CANTILENA",
            Achievement::VoidNineThousandThreeHundred => "VOID 9300",
            Achievement::EventModulatio => "EVENT MODULATIO",
            Achievement::VoidNineThousandFourHundred => "VOID 9400",
            Achievement::EventSymphonia => "EVENT SYMPHONIA",
            Achievement::VoidNineThousandFiveHundred => "VOID 9500",
            Achievement::MaxHit => "MAX HIT 120",
            Achievement::VoidNineThousandSixHundred => "VOID 9600",
            Achievement::EventSonata => "EVENT SONATA",
            Achievement::VoidNineThousandSevenHundred => "VOID 9700",
            Achievement::EventCantus => "EVENT CANTUS",
            Achievement::VoidNineThousandEightHundred => "VOID 9800",
            Achievement::EventToccata => "EVENT TOCCATA",
            Achievement::VoidNineThousandNineHundred => "VOID 9900",
            Achievement::EventFugue => "EVENT FUGUE",
            Achievement::VoidTenThousand => "VOID 10000",
            Achievement::EventRicercar => "EVENT RICERCAR",
            Achievement::VoidTenThousandOneHundred => "VOID 10100",
            Achievement::EventCanzona => "EVENT CANZONA",
            Achievement::VoidTenThousandTwoHundred => "VOID 10200",
            Achievement::EventPartita => "EVENT PARTITA",
            Achievement::VoidTenThousandThreeHundred => "VOID 10300",
            Achievement::EventNotturno => "EVENT NOTTURNO",
            Achievement::VoidTenThousandFourHundred => "VOID 10400",
            Achievement::EventBarcarola => "EVENT BARCAROLA",
            Achievement::VoidTenThousandFiveHundred => "VOID 10500",
            Achievement::EventSerenata => "EVENT SERENATA",
        }
    }

    /// 从 id 反查（读档案时用）。
    pub fn from_id(id: &str) -> Option<Achievement> {
        Self::ALL.into_iter().find(|item| item.id() == id)
    }
}

/// 成就评估输入（一局结束/过程中都可用）。
#[expect(
    clippy::struct_excessive_bools,
    reason = "成就判定输入是一局结束时的快照：每个布尔各自独立、不构成互斥状态机"
)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AchievementInput {
    pub best_act: u32,
    pub best_chain: u32,
    pub nine_lives: u32,
    pub perfects: u32,
    pub gold_earned: u32,
    pub boss_killed: bool,
    pub gear_slots: u32,
    pub cleared: bool,
    pub hard: bool,
    /// 是否无尽模式（用于 `endless_deep`）。
    pub endless: bool,
    /// 本局启用词条数（用于 `challenge_clear`）。
    pub challenges: u32,
    /// 档案累计 Boss 击杀数（含本局；用于 `boss_hunter`）。
    pub boss_kills: u32,
    /// 本局玩家护甲板被击碎次数（用于 `shield_breaker`）。
    pub shields_broken: u32,
    /// 本局结算过的幕间事件数（用于 `event_master`）。
    pub events_resolved: u32,
    /// 本局使用过的主动道具次数（用于 `tinkerer`）。
    pub consumables_used: u32,
    /// 本局装备过的诅咒装备件数（用于 `cursed_collector`）。
    pub curses_equipped: u32,
    /// 本局最高诅咒等级 0–3（用于 `curse_tier_three`）。
    pub curse_tier: u8,
    /// 是否每日挑战局（用于 `daily_clear`）。
    pub daily: bool,
    /// 是否赛季挑战局（用于 `season_clear`）。
    pub season: bool,
    /// 已收集专属遗物数量。
    pub relics: u32,
    /// 本局最高单次伤害（`MAX HIT` 成就用）。
    pub max_hit: u32,
    /// 每日挑战连续天数（用于 `daily_streak_seven`）。
    pub daily_streak: u32,
    /// 通关时的生命百分比 0-100（未通关为 0；用于 `untouched`）。
    pub clear_hp_percent: u32,
    /// 是否在火山主题地图通关。
    pub ember_cleared: bool,
    /// 是否在冰窟主题地图通关。
    pub frost_cleared: bool,
    /// 是否在废墟主题地图通关。
    pub ruin_cleared: bool,
    /// 是否带「精英狩猎」词条通关。
    pub elite_hunt_cleared: bool,
    /// 是否带 ≥2 条挑战词条通关。
    pub multi_trial_cleared: bool,
    /// 是否以 Abyss 难度通关。
    pub abyss_clear: bool,
    /// 是否带 ≥3 条挑战词条通关。
    pub triple_trial_cleared: bool,
    /// 单局击杀精英数。
    pub elites_killed: u32,
    /// 单局击杀深渊爬行者数。
    pub abyss_spawns_killed: u32,
    /// 单局击杀 Boss 数。
    pub bosses_killed: u32,
    /// 本局是否 Abyss 难度。
    pub abyss_difficulty: bool,
    /// 本局暴击次数（用于 `crit_machine`）。
    pub crits: u32,
    /// 是否已完成誓约连锁（`covenant` 旗标）。
    pub chain_covenant: bool,
    /// 是否已完成试炼连锁（`reward` 旗标）。
    pub chain_reward: bool,
    /// 是否已完成裁决连锁（`verdict` 旗标）。
    pub chain_verdict: bool,
    /// 是否三条链全部完成（covenant + reward + verdict）。
    pub chain_trinity: bool,
    /// 任一职业精通等级（用于 `class_mastery` 成就）。
    pub mastery_max: u8,
}

/// 评估当前应解锁的成就（纯函数，幂等：已解锁的由调用方过滤）。
pub fn evaluate_achievements(input: AchievementInput) -> Vec<Achievement> {
    let mut unlocked = Vec::new();
    if input.boss_killed {
        unlocked.push(Achievement::BossSlayer);
    }
    if input.best_act >= 5 {
        unlocked.push(Achievement::DeepestAct);
    }
    if input.best_chain >= 10 {
        unlocked.push(Achievement::ChainTen);
    }
    if input.nine_lives >= 1 {
        unlocked.push(Achievement::NineLives);
    }
    if input.perfects >= 3 {
        unlocked.push(Achievement::PerfectThree);
    }
    if input.gold_earned >= 100 {
        unlocked.push(Achievement::Greedy);
    }
    if input.gear_slots >= 3 {
        unlocked.push(Achievement::FullKit);
    }
    if input.cleared && input.hard {
        unlocked.push(Achievement::HardClear);
    }
    if input.endless && input.best_act >= 7 {
        unlocked.push(Achievement::EndlessDeep);
    }
    if input.cleared && input.challenges >= 1 {
        unlocked.push(Achievement::ChallengeClear);
    }
    if input.boss_kills >= 5 {
        unlocked.push(Achievement::BossHunter);
    }
    if input.shields_broken >= 2 {
        unlocked.push(Achievement::ShieldBreaker);
    }
    if input.events_resolved >= 4 {
        unlocked.push(Achievement::EventMaster);
    }
    if input.consumables_used >= 5 {
        unlocked.push(Achievement::Tinkerer);
    }
    if input.curses_equipped >= 2 {
        unlocked.push(Achievement::CursedCollector);
    }
    if input.cleared && input.clear_hp_percent >= 80 {
        unlocked.push(Achievement::Untouched);
    }
    if input.endless && input.best_act >= 10 {
        unlocked.push(Achievement::EndlessTen);
    }
    if input.endless && input.best_act >= 15 {
        unlocked.push(Achievement::EndlessFifteen);
    }
    if input.boss_kills >= 9 {
        unlocked.push(Achievement::BossRush);
    }
    if input.events_resolved >= 7 {
        unlocked.push(Achievement::EventLegend);
    }
    if input.best_chain >= 20 {
        unlocked.push(Achievement::ChainTwenty);
    }
    if input.endless && input.best_act >= 20 {
        unlocked.push(Achievement::AbyssTwenty);
    }
    if input.ember_cleared {
        unlocked.push(Achievement::ThemeEmberClear);
    }
    if input.frost_cleared {
        unlocked.push(Achievement::ThemeFrostClear);
    }
    if input.ruin_cleared {
        unlocked.push(Achievement::ThemeRuinClear);
    }
    if input.elite_hunt_cleared {
        unlocked.push(Achievement::EliteHunterClear);
    }
    if input.multi_trial_cleared {
        unlocked.push(Achievement::DoubleTrialClear);
    }
    if input.abyss_clear {
        unlocked.push(Achievement::AbyssClear);
    }
    if input.endless && input.best_act >= 25 {
        unlocked.push(Achievement::AbyssTwentyFive);
    }
    if input.boss_kills >= 12 {
        unlocked.push(Achievement::BossLegend);
    }
    if input.endless && input.best_act >= 30 {
        unlocked.push(Achievement::VoidWalker);
    }
    if input.triple_trial_cleared {
        unlocked.push(Achievement::TripleTrialClear);
    }
    if input.elites_killed >= 8 {
        unlocked.push(Achievement::EliteSlayer);
    }
    if input.abyss_spawns_killed >= 10 {
        unlocked.push(Achievement::VoidHunter);
    }
    if input.bosses_killed >= 2 {
        unlocked.push(Achievement::TwinBoss);
    }
    if input.curses_equipped >= 4 {
        unlocked.push(Achievement::CurseMaster);
    }
    if input.cleared && input.clear_hp_percent >= 100 {
        unlocked.push(Achievement::FullHealthClear);
    }
    if input.abyss_clear && input.challenges >= 2 {
        unlocked.push(Achievement::AbyssTrialClear);
    }
    if input.ember_cleared && input.frost_cleared && input.ruin_cleared {
        unlocked.push(Achievement::ThemeTrio);
    }
    if input.events_resolved >= 10 {
        unlocked.push(Achievement::EventSage);
    }
    if input.cleared && input.shields_broken == 0 {
        unlocked.push(Achievement::ShieldlessClear);
    }
    if input.cleared && input.curses_equipped == 0 {
        unlocked.push(Achievement::NoCurseClear);
    }
    if input.endless && input.best_act >= 40 {
        unlocked.push(Achievement::VoidForty);
    }
    if input.shields_broken >= 4 {
        unlocked.push(Achievement::ShieldVeteran);
    }
    if input.shields_broken >= 6 {
        unlocked.push(Achievement::ShieldLegend);
    }
    if input.abyss_difficulty && input.endless && input.best_act >= 20 {
        unlocked.push(Achievement::AbyssVoyager);
    }
    if input.endless && input.best_act >= 50 {
        unlocked.push(Achievement::VoidFifty);
    }
    if input.events_resolved >= 15 {
        unlocked.push(Achievement::GrandSage);
    }
    if input.endless && input.best_act >= 60 {
        unlocked.push(Achievement::VoidSixty);
    }
    if input.boss_kills >= 20 {
        unlocked.push(Achievement::BossMyth);
    }
    if input.endless && input.best_act >= 70 {
        unlocked.push(Achievement::VoidSeventy);
    }
    if input.events_resolved >= 20 {
        unlocked.push(Achievement::EventTitan);
    }
    if input.endless && input.best_act >= 80 {
        unlocked.push(Achievement::VoidEighty);
    }
    if input.events_resolved >= 25 {
        unlocked.push(Achievement::EventMyth);
    }
    if input.crits >= 25 {
        unlocked.push(Achievement::CritMachine);
    }
    if input.gold_earned >= 400 {
        unlocked.push(Achievement::GoldHoard);
    }
    // 虚空主题首现于无尽第 9 幕（0 起 index 8），这里用"到达"而非"通关"。
    if input.endless && input.best_act >= 9 {
        unlocked.push(Achievement::VoidDweller);
    }
    if input.events_resolved >= 30 {
        unlocked.push(Achievement::EventLord);
    }
    if input.endless && input.best_act >= 90 {
        unlocked.push(Achievement::VoidNinety);
    }
    if input.events_resolved >= 35 {
        unlocked.push(Achievement::EventArchon);
    }
    if input.endless && input.best_act >= 100 {
        unlocked.push(Achievement::VoidHundred);
    }
    if input.events_resolved >= 40 {
        unlocked.push(Achievement::EventEternal);
    }
    if input.endless && input.best_act >= 110 {
        unlocked.push(Achievement::VoidHundredTen);
    }
    if input.events_resolved >= 45 {
        unlocked.push(Achievement::EventMythic);
    }
    if input.endless && input.best_act >= 120 {
        unlocked.push(Achievement::VoidHundredTwenty);
    }
    if input.events_resolved >= 50 {
        unlocked.push(Achievement::EventLegendary);
    }
    if input.endless && input.best_act >= 130 {
        unlocked.push(Achievement::VoidHundredThirty);
    }
    if input.events_resolved >= 55 {
        unlocked.push(Achievement::EventAscendant);
    }
    if input.endless && input.best_act >= 140 {
        unlocked.push(Achievement::VoidHundredForty);
    }
    if input.events_resolved >= 60 {
        unlocked.push(Achievement::EventSovereign);
    }
    if input.endless && input.best_act >= 150 {
        unlocked.push(Achievement::VoidHundredFifty);
    }
    if input.events_resolved >= 65 {
        unlocked.push(Achievement::EventGod);
    }
    if input.endless && input.best_act >= 160 {
        unlocked.push(Achievement::VoidHundredSixty);
    }
    if input.events_resolved >= 70 {
        unlocked.push(Achievement::EventTranscendent);
    }
    if input.endless && input.best_act >= 170 {
        unlocked.push(Achievement::VoidHundredSeventy);
    }
    if input.events_resolved >= 75 {
        unlocked.push(Achievement::EventZenith);
    }
    if input.endless && input.best_act >= 180 {
        unlocked.push(Achievement::VoidHundredEighty);
    }
    if input.events_resolved >= 80 {
        unlocked.push(Achievement::EventEternalTitan);
    }
    if input.endless && input.best_act >= 200 {
        unlocked.push(Achievement::VoidTwoHundred);
    }
    if input.events_resolved >= 85 {
        unlocked.push(Achievement::EventImmortal);
    }
    if input.endless && input.best_act >= 250 {
        unlocked.push(Achievement::VoidTwoHundredFifty);
    }
    if input.events_resolved >= 90 {
        unlocked.push(Achievement::EventBeyond);
    }
    if input.endless && input.best_act >= 300 {
        unlocked.push(Achievement::VoidThreeHundred);
    }
    if input.events_resolved >= 95 {
        unlocked.push(Achievement::EventInfinity);
    }
    if input.endless && input.best_act >= 350 {
        unlocked.push(Achievement::VoidThreeHundredFifty);
    }
    if input.events_resolved >= 100 {
        unlocked.push(Achievement::EventCentury);
    }
    if input.endless && input.best_act >= 400 {
        unlocked.push(Achievement::VoidFourHundred);
    }
    if input.events_resolved >= 105 {
        unlocked.push(Achievement::EventMyriad);
    }
    if input.endless && input.best_act >= 450 {
        unlocked.push(Achievement::VoidFourHundredFifty);
    }
    if input.events_resolved >= 110 {
        unlocked.push(Achievement::EventTranscendence);
    }
    if input.endless && input.best_act >= 500 {
        unlocked.push(Achievement::VoidFiveHundred);
    }
    if input.events_resolved >= 115 {
        unlocked.push(Achievement::EventEternity);
    }
    if input.endless && input.best_act >= 550 {
        unlocked.push(Achievement::VoidFiveHundredFifty);
    }
    if input.events_resolved >= 120 {
        unlocked.push(Achievement::EventApex);
    }
    if input.endless && input.best_act >= 600 {
        unlocked.push(Achievement::VoidSixHundred);
    }
    if input.events_resolved >= 125 {
        unlocked.push(Achievement::EventOmega);
    }
    if input.endless && input.best_act >= 650 {
        unlocked.push(Achievement::VoidSixHundredFifty);
    }
    if input.events_resolved >= 130 {
        unlocked.push(Achievement::EventFinale);
    }
    if input.endless && input.best_act >= 700 {
        unlocked.push(Achievement::VoidSevenHundred);
    }
    if input.events_resolved >= 135 {
        unlocked.push(Achievement::EventEclipse);
    }
    if input.endless && input.best_act >= 750 {
        unlocked.push(Achievement::VoidSevenHundredFifty);
    }
    if input.events_resolved >= 140 {
        unlocked.push(Achievement::EventTerminus);
    }
    if input.endless && input.best_act >= 800 {
        unlocked.push(Achievement::VoidEightHundred);
    }
    if input.events_resolved >= 145 {
        unlocked.push(Achievement::EventCoda);
    }
    if input.endless && input.best_act >= 850 {
        unlocked.push(Achievement::VoidEightHundredFifty);
    }
    if input.events_resolved >= 150 {
        unlocked.push(Achievement::EventOverture);
    }
    if input.endless && input.best_act >= 900 {
        unlocked.push(Achievement::VoidNineHundred);
    }
    if input.events_resolved >= 155 {
        unlocked.push(Achievement::EventRhapsody);
    }
    if input.endless && input.best_act >= 950 {
        unlocked.push(Achievement::VoidNineHundredFifty);
    }
    if input.events_resolved >= 160 {
        unlocked.push(Achievement::EventEncore);
    }
    if input.endless && input.best_act >= 1000 {
        unlocked.push(Achievement::VoidThousand);
    }
    if input.events_resolved >= 165 {
        unlocked.push(Achievement::EventSaga);
    }
    if input.endless && input.best_act >= 1100 {
        unlocked.push(Achievement::VoidThousandOneHundred);
    }
    if input.events_resolved >= 170 {
        unlocked.push(Achievement::EventLegendFinal);
    }
    if input.endless && input.best_act >= 1200 {
        unlocked.push(Achievement::VoidThousandTwoHundred);
    }
    if input.events_resolved >= 175 {
        unlocked.push(Achievement::EventAnthem);
    }
    // 连锁成就：完成对应事件链（旗标由事件选项写入，跨局持久）。
    if input.chain_covenant {
        unlocked.push(Achievement::ChainKeeper);
    }
    if input.chain_reward {
        unlocked.push(Achievement::ChainWarden);
    }
    if input.chain_verdict {
        unlocked.push(Achievement::ChainJudge);
    }
    if input.chain_trinity {
        unlocked.push(Achievement::ChainTrinity);
    }
    if input.endless && input.best_act >= 1500 {
        unlocked.push(Achievement::VoidThousandFiveHundred);
    }
    if input.endless && input.best_act >= 1600 {
        unlocked.push(Achievement::VoidThousandSixHundred);
    }
    if input.endless && input.best_act >= 1700 {
        unlocked.push(Achievement::VoidThousandSevenHundred);
    }
    if input.events_resolved >= 190 {
        unlocked.push(Achievement::EventCantata);
    }
    if input.endless && input.best_act >= 1800 {
        unlocked.push(Achievement::VoidThousandEightHundred);
    }
    if input.events_resolved >= 195 {
        unlocked.push(Achievement::EventDithyramb);
    }
    if input.endless && input.best_act >= 1900 {
        unlocked.push(Achievement::VoidThousandNineHundred);
    }
    if input.events_resolved >= 200 {
        unlocked.push(Achievement::EventApotheosis);
    }
    if input.endless && input.best_act >= 2000 {
        unlocked.push(Achievement::VoidTwoThousand);
    }
    if input.events_resolved >= 205 {
        unlocked.push(Achievement::EventElysium);
    }
    if input.endless && input.best_act >= 2100 {
        unlocked.push(Achievement::VoidTwoThousandOneHundred);
    }
    if input.events_resolved >= 210 {
        unlocked.push(Achievement::EventApexFinal);
    }
    if input.endless && input.best_act >= 2200 {
        unlocked.push(Achievement::VoidTwoThousandTwoHundred);
    }
    if input.events_resolved >= 215 {
        unlocked.push(Achievement::EventCrescendo);
    }
    if input.endless && input.best_act >= 2300 {
        unlocked.push(Achievement::VoidTwoThousandThreeHundred);
    }
    if input.events_resolved >= 220 {
        unlocked.push(Achievement::EventCadence);
    }
    if input.endless && input.best_act >= 2400 {
        unlocked.push(Achievement::VoidTwoThousandFourHundred);
    }
    if input.events_resolved >= 225 {
        unlocked.push(Achievement::EventRefrain);
    }
    if input.endless && input.best_act >= 2500 {
        unlocked.push(Achievement::VoidTwoThousandFiveHundred);
    }
    if input.events_resolved >= 230 {
        unlocked.push(Achievement::EventPostlude);
    }
    if input.endless && input.best_act >= 2600 {
        unlocked.push(Achievement::VoidTwoThousandSixHundred);
    }
    if input.events_resolved >= 235 {
        unlocked.push(Achievement::EventEpilogue);
    }
    if input.endless && input.best_act >= 2700 {
        unlocked.push(Achievement::VoidTwoThousandSevenHundred);
    }
    if input.mastery_max >= 3 {
        unlocked.push(Achievement::ClassMastery);
    }
    if input.endless && input.best_act >= 2800 {
        unlocked.push(Achievement::VoidTwoThousandEightHundred);
    }
    if input.events_resolved >= 240 {
        unlocked.push(Achievement::EventAria);
    }
    if input.endless && input.best_act >= 2900 {
        unlocked.push(Achievement::VoidTwoThousandNineHundred);
    }
    if input.events_resolved >= 245 {
        unlocked.push(Achievement::EventNocturne);
    }
    if input.endless && input.best_act >= 3000 {
        unlocked.push(Achievement::VoidThreeThousand);
    }
    if input.mastery_max >= 5 {
        unlocked.push(Achievement::ClassMasteryFive);
    }
    if input.endless && input.best_act >= 3100 {
        unlocked.push(Achievement::VoidThreeThousandOneHundred);
    }
    if input.events_resolved >= 250 {
        unlocked.push(Achievement::EventFinaleLast);
    }
    if input.endless && input.best_act >= 3200 {
        unlocked.push(Achievement::VoidThreeThousandTwoHundred);
    }
    if input.events_resolved >= 255 {
        unlocked.push(Achievement::EventCodaFinal);
    }
    if input.endless && input.best_act >= 3300 {
        unlocked.push(Achievement::VoidThreeThousandThreeHundred);
    }
    if input.events_resolved >= 260 {
        unlocked.push(Achievement::EventUltima);
    }
    if input.endless && input.best_act >= 3400 {
        unlocked.push(Achievement::VoidThreeThousandFourHundred);
    }
    if input.events_resolved >= 265 {
        unlocked.push(Achievement::EventOmegaFinal);
    }
    if input.endless && input.best_act >= 3500 {
        unlocked.push(Achievement::VoidThreeThousandFiveHundred);
    }
    if input.events_resolved >= 270 {
        unlocked.push(Achievement::EventCanto);
    }
    if input.endless && input.best_act >= 3600 {
        unlocked.push(Achievement::VoidThreeThousandSixHundred);
    }
    if input.events_resolved >= 275 {
        unlocked.push(Achievement::EventAriaFinal);
    }
    if input.endless && input.best_act >= 3700 {
        unlocked.push(Achievement::VoidThreeThousandSevenHundred);
    }
    if input.events_resolved >= 280 {
        unlocked.push(Achievement::EventPsalm);
    }
    if input.endless && input.best_act >= 3800 {
        unlocked.push(Achievement::VoidThreeThousandEightHundred);
    }
    if input.events_resolved >= 285 {
        unlocked.push(Achievement::EventHymn);
    }
    if input.endless && input.best_act >= 3900 {
        unlocked.push(Achievement::VoidThreeThousandNineHundred);
    }
    if input.events_resolved >= 290 {
        unlocked.push(Achievement::EventChorale);
    }
    if input.endless && input.best_act >= 4000 {
        unlocked.push(Achievement::VoidFourThousand);
    }
    if input.events_resolved >= 295 {
        unlocked.push(Achievement::EventBenediction);
    }
    if input.endless && input.best_act >= 4100 {
        unlocked.push(Achievement::VoidFourThousandOneHundred);
    }
    if input.events_resolved >= 300 {
        unlocked.push(Achievement::EventMagnificat);
    }
    if input.endless && input.best_act >= 4200 {
        unlocked.push(Achievement::VoidFourThousandTwoHundred);
    }
    if input.events_resolved >= 305 {
        unlocked.push(Achievement::EventTeDeum);
    }
    if input.endless && input.best_act >= 4300 {
        unlocked.push(Achievement::VoidFourThousandThreeHundred);
    }
    if input.events_resolved >= 310 {
        unlocked.push(Achievement::EventGloria);
    }
    if input.endless && input.best_act >= 4400 {
        unlocked.push(Achievement::VoidFourThousandFourHundred);
    }
    if input.events_resolved >= 315 {
        unlocked.push(Achievement::EventJubilate);
    }
    if input.endless && input.best_act >= 4500 {
        unlocked.push(Achievement::VoidFourThousandFiveHundred);
    }
    if input.events_resolved >= 320 {
        unlocked.push(Achievement::EventDoxology);
    }
    if input.endless && input.best_act >= 4600 {
        unlocked.push(Achievement::VoidFourThousandSixHundred);
    }
    if input.events_resolved >= 325 {
        unlocked.push(Achievement::EventPaean);
    }
    if input.endless && input.best_act >= 4700 {
        unlocked.push(Achievement::VoidFourThousandSevenHundred);
    }
    if input.events_resolved >= 330 {
        unlocked.push(Achievement::EventRequiem);
    }
    if input.endless && input.best_act >= 4800 {
        unlocked.push(Achievement::VoidFourThousandEightHundred);
    }
    if input.events_resolved >= 335 {
        unlocked.push(Achievement::EventCanticle);
    }
    if input.endless && input.best_act >= 4900 {
        unlocked.push(Achievement::VoidFourThousandNineHundred);
    }
    if input.events_resolved >= 340 {
        unlocked.push(Achievement::EventSanctus);
    }
    if input.endless && input.best_act >= 5000 {
        unlocked.push(Achievement::VoidFiveThousand);
    }
    if input.events_resolved >= 345 {
        unlocked.push(Achievement::EventBenedictus);
    }
    if input.endless && input.best_act >= 5100 {
        unlocked.push(Achievement::VoidFiveThousandOneHundred);
    }
    if input.events_resolved >= 350 {
        unlocked.push(Achievement::EventLaudate);
    }
    if input.endless && input.best_act >= 5200 {
        unlocked.push(Achievement::VoidFiveThousandTwoHundred);
    }
    if input.events_resolved >= 355 {
        unlocked.push(Achievement::EventGratias);
    }
    if input.endless && input.best_act >= 5300 {
        unlocked.push(Achievement::VoidFiveThousandThreeHundred);
    }
    if input.events_resolved >= 360 {
        unlocked.push(Achievement::EventAeternum);
    }
    if input.endless && input.best_act >= 5400 {
        unlocked.push(Achievement::VoidFiveThousandFourHundred);
    }
    if input.events_resolved >= 365 {
        unlocked.push(Achievement::EventExcelsis);
    }
    if input.endless && input.best_act >= 5500 {
        unlocked.push(Achievement::VoidFiveThousandFiveHundred);
    }
    if input.events_resolved >= 370 {
        unlocked.push(Achievement::EventGlorificatio);
    }
    if input.endless && input.best_act >= 5600 {
        unlocked.push(Achievement::VoidFiveThousandSixHundred);
    }
    if input.events_resolved >= 375 {
        unlocked.push(Achievement::EventAdoration);
    }
    if input.curse_tier >= CURSE_TIER_MAX {
        unlocked.push(Achievement::CurseTierThree);
    }
    if input.endless && input.best_act >= 5700 {
        unlocked.push(Achievement::VoidFiveThousandSevenHundred);
    }
    if input.endless && input.best_act >= 5800 {
        unlocked.push(Achievement::VoidFiveThousandEightHundred);
    }
    if input.events_resolved >= 380 {
        unlocked.push(Achievement::EventSupplicatio);
    }
    if input.endless && input.best_act >= 5900 {
        unlocked.push(Achievement::VoidFiveThousandNineHundred);
    }
    if input.events_resolved >= 385 {
        unlocked.push(Achievement::EventContemplatio);
    }
    if input.endless && input.best_act >= 6000 {
        unlocked.push(Achievement::VoidSixThousand);
    }
    if input.cleared && input.daily {
        unlocked.push(Achievement::DailyClear);
    }
    if input.cleared && input.season {
        unlocked.push(Achievement::SeasonClear);
    }
    if input.daily_streak >= 7 {
        unlocked.push(Achievement::DailyStreakSeven);
    }
    if input.endless && input.best_act >= 6400 {
        unlocked.push(Achievement::VoidSixThousandFourHundred);
    }
    if input.endless && input.best_act >= 6500 {
        unlocked.push(Achievement::VoidSixThousandFiveHundred);
    }
    if input.endless && input.best_act >= 6600 {
        unlocked.push(Achievement::VoidSixThousandSixHundred);
    }
    if input.endless && input.best_act >= 6700 {
        unlocked.push(Achievement::VoidSixThousandSevenHundred);
    }
    if input.endless && input.best_act >= 6800 {
        unlocked.push(Achievement::VoidSixThousandEightHundred);
    }
    if input.endless && input.best_act >= 6900 {
        unlocked.push(Achievement::VoidSixThousandNineHundred);
    }
    if input.endless && input.best_act >= 7000 {
        unlocked.push(Achievement::VoidSevenThousand);
    }
    if input.endless && input.best_act >= 7100 {
        unlocked.push(Achievement::VoidSevenThousandOneHundred);
    }
    if input.endless && input.best_act >= 7200 {
        unlocked.push(Achievement::VoidSevenThousandTwoHundred);
    }
    if input.endless && input.best_act >= 7300 {
        unlocked.push(Achievement::VoidSevenThousandThreeHundred);
    }
    if input.endless && input.best_act >= 7400 {
        unlocked.push(Achievement::VoidSevenThousandFourHundred);
    }
    if input.endless && input.best_act >= 7500 {
        unlocked.push(Achievement::VoidSevenThousandFiveHundred);
    }
    if input.endless && input.best_act >= 7600 {
        unlocked.push(Achievement::VoidSevenThousandSixHundred);
    }
    if input.endless && input.best_act >= 7700 {
        unlocked.push(Achievement::VoidSevenThousandSevenHundred);
    }
    if input.events_resolved >= 460 {
        unlocked.push(Achievement::EventAcclamatio);
    }
    if input.endless && input.best_act >= 7800 {
        unlocked.push(Achievement::VoidSevenThousandEightHundred);
    }
    if input.endless && input.best_act >= 7900 {
        unlocked.push(Achievement::VoidSevenThousandNineHundred);
    }
    if input.endless && input.best_act >= 8000 {
        unlocked.push(Achievement::VoidEightThousand);
    }
    if input.endless && input.best_act >= 8100 {
        unlocked.push(Achievement::VoidEightThousandOneHundred);
    }
    if input.relics >= 2 {
        unlocked.push(Achievement::RelicCollector);
    }
    if input.endless && input.best_act >= 8200 {
        unlocked.push(Achievement::VoidEightThousandTwoHundred);
    }
    if input.endless && input.best_act >= 8300 {
        unlocked.push(Achievement::VoidEightThousandThreeHundred);
    }
    if input.endless && input.best_act >= 8400 {
        unlocked.push(Achievement::VoidEightThousandFourHundred);
    }
    if input.endless && input.best_act >= 8500 {
        unlocked.push(Achievement::VoidEightThousandFiveHundred);
    }
    if input.endless && input.best_act >= 8600 {
        unlocked.push(Achievement::VoidEightThousandSixHundred);
    }
    if input.endless && input.best_act >= 8700 {
        unlocked.push(Achievement::VoidEightThousandSevenHundred);
    }
    if input.endless && input.best_act >= 8800 {
        unlocked.push(Achievement::VoidEightThousandEightHundred);
    }
    if input.endless && input.best_act >= 9000 {
        unlocked.push(Achievement::VoidNineThousand);
    }
    if input.endless && input.best_act >= 9100 {
        unlocked.push(Achievement::VoidNineThousandOneHundred);
    }
    if input.endless && input.best_act >= 9200 {
        unlocked.push(Achievement::VoidNineThousandTwoHundred);
    }
    if input.endless && input.best_act >= 9300 {
        unlocked.push(Achievement::VoidNineThousandThreeHundred);
    }
    if input.endless && input.best_act >= 9400 {
        unlocked.push(Achievement::VoidNineThousandFourHundred);
    }
    if input.endless && input.best_act >= 9500 {
        unlocked.push(Achievement::VoidNineThousandFiveHundred);
    }
    if input.endless && input.best_act >= 9600 {
        unlocked.push(Achievement::VoidNineThousandSixHundred);
    }
    if input.endless && input.best_act >= 9700 {
        unlocked.push(Achievement::VoidNineThousandSevenHundred);
    }
    if input.endless && input.best_act >= 9800 {
        unlocked.push(Achievement::VoidNineThousandEightHundred);
    }
    if input.endless && input.best_act >= 9900 {
        unlocked.push(Achievement::VoidNineThousandNineHundred);
    }
    if input.endless && input.best_act >= 10_000 {
        unlocked.push(Achievement::VoidTenThousand);
    }
    if input.endless && input.best_act >= 10_100 {
        unlocked.push(Achievement::VoidTenThousandOneHundred);
    }
    if input.endless && input.best_act >= 10_200 {
        unlocked.push(Achievement::VoidTenThousandTwoHundred);
    }
    if input.endless && input.best_act >= 10_300 {
        unlocked.push(Achievement::VoidTenThousandThreeHundred);
    }
    if input.endless && input.best_act >= 10_400 {
        unlocked.push(Achievement::VoidTenThousandFourHundred);
    }
    if input.endless && input.best_act >= 10_500 {
        unlocked.push(Achievement::VoidTenThousandFiveHundred);
    }
    if input.events_resolved >= 585 {
        unlocked.push(Achievement::EventSerenata);
    }
    if input.events_resolved >= 580 {
        unlocked.push(Achievement::EventBarcarola);
    }
    if input.events_resolved >= 575 {
        unlocked.push(Achievement::EventNotturno);
    }
    if input.events_resolved >= 570 {
        unlocked.push(Achievement::EventPartita);
    }
    if input.events_resolved >= 565 {
        unlocked.push(Achievement::EventCanzona);
    }
    if input.events_resolved >= 560 {
        unlocked.push(Achievement::EventRicercar);
    }
    if input.events_resolved >= 555 {
        unlocked.push(Achievement::EventFugue);
    }
    if input.events_resolved >= 550 {
        unlocked.push(Achievement::EventToccata);
    }
    if input.events_resolved >= 545 {
        unlocked.push(Achievement::EventCantus);
    }
    if input.events_resolved >= 540 {
        unlocked.push(Achievement::EventSonata);
    }
    if input.max_hit >= 120 {
        unlocked.push(Achievement::MaxHit);
    }
    if input.events_resolved >= 535 {
        unlocked.push(Achievement::EventSymphonia);
    }
    if input.events_resolved >= 530 {
        unlocked.push(Achievement::EventModulatio);
    }
    if input.events_resolved >= 525 {
        unlocked.push(Achievement::EventCantilena);
    }
    if input.events_resolved >= 520 {
        unlocked.push(Achievement::EventPsalmodia);
    }
    if input.events_resolved >= 515 {
        unlocked.push(Achievement::EventHymnus);
    }
    if input.events_resolved >= 510 {
        unlocked.push(Achievement::EventCarmen);
    }
    if input.events_resolved >= 505 {
        unlocked.push(Achievement::EventCanticum);
    }
    if input.events_resolved >= 500 {
        unlocked.push(Achievement::EventQuingenti);
    }
    if input.events_resolved >= 495 {
        unlocked.push(Achievement::EventSaliatio);
    }
    if input.events_resolved >= 490 {
        unlocked.push(Achievement::EventLautia);
    }
    if input.events_resolved >= 485 {
        unlocked.push(Achievement::EventFerculum);
    }
    if input.events_resolved >= 480 {
        unlocked.push(Achievement::EventComissatio);
    }
    if input.events_resolved >= 475 {
        unlocked.push(Achievement::EventEpulae);
    }
    if input.events_resolved >= 470 {
        unlocked.push(Achievement::EventTripudium);
    }
    if input.events_resolved >= 465 {
        unlocked.push(Achievement::EventApplausus);
    }
    if input.events_resolved >= 455 {
        unlocked.push(Achievement::EventOvatio);
    }
    if input.events_resolved >= 450 {
        unlocked.push(Achievement::EventGaudium);
    }
    if input.events_resolved >= 445 {
        unlocked.push(Achievement::EventLaetitia);
    }
    if input.events_resolved >= 440 {
        unlocked.push(Achievement::EventSalutatio);
    }
    if input.events_resolved >= 435 {
        unlocked.push(Achievement::EventCongratulatio);
    }
    if input.events_resolved >= 430 {
        unlocked.push(Achievement::EventVeneratio);
    }
    if input.events_resolved >= 425 {
        unlocked.push(Achievement::EventExsultatio);
    }
    if input.events_resolved >= 420 {
        unlocked.push(Achievement::EventLitania);
    }
    if input.events_resolved >= 415 {
        unlocked.push(Achievement::EventRogatio);
    }
    if input.events_resolved >= 410 {
        unlocked.push(Achievement::EventDeprecatio);
    }
    if input.events_resolved >= 405 {
        unlocked.push(Achievement::EventObsecratio);
    }
    if input.endless && input.best_act >= 6100 {
        unlocked.push(Achievement::VoidSixThousandOneHundred);
    }
    if input.endless && input.best_act >= 6200 {
        unlocked.push(Achievement::VoidSixThousandTwoHundred);
    }
    if input.events_resolved >= 395 {
        unlocked.push(Achievement::EventInvocationes);
    }
    if input.endless && input.best_act >= 6300 {
        unlocked.push(Achievement::VoidSixThousandThreeHundred);
    }
    if input.events_resolved >= 400 {
        unlocked.push(Achievement::EventPraecatio);
    }
    if input.events_resolved >= 390 {
        unlocked.push(Achievement::EventLaudatio);
    }
    if input.endless && input.best_act >= 1300 {
        unlocked.push(Achievement::VoidThousandThreeHundred);
    }
    if input.events_resolved >= 180 {
        unlocked.push(Achievement::EventRequiemFinal);
    }
    if input.endless && input.best_act >= 1400 {
        unlocked.push(Achievement::VoidThousandFourHundred);
    }
    if input.events_resolved >= 185 {
        unlocked.push(Achievement::EventSwansong);
    }
    unlocked
}

/// 成就进度文案（纯函数）：`ACH 3/8`。
pub fn achievement_progress(profile: &MetaProfile) -> String {
    format!(
        "ACH {}/{}",
        profile.achievements.len().min(Achievement::ALL.len()),
        Achievement::ALL.len()
    )
}

/// 由 meta 档案换算出的"本局起始加成"（纯函数，见 [`meta_bonuses`]）。/// 由 meta 档案换算出的"本局起始加成"（纯函数，见 [`meta_bonuses`]）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MetaBonuses {
    /// 起始金币。
    pub start_gold: u32,
    /// 起始"余烬传承"（力量/护甲各 +N，N=传承层数）。
    pub inheritance: u32,
}

/// 解锁规则（纯函数）：随跨局进度给起始加成。
///
/// - 通关过 1 局 → 起始金币 +5；
/// - 通关过 3 局 → 起始金币再 +5（共 10）；
/// - 累计击杀 ≥ 50 → 余烬传承 +1（起始力量/护甲 +1）；
/// - 累计击杀 ≥ 150 → 传承 +2。
pub fn meta_bonuses(profile: &MetaProfile) -> MetaBonuses {
    let mut start_gold = 0;
    let mut inheritance = 0;
    if profile.upgrades.iter().any(|id| id == "ember_heart") {
        inheritance += 1;
    }
    if profile.upgrades.iter().any(|id| id == "war_chest") {
        start_gold += 5;
    }
    if profile.runs_cleared >= 1 {
        start_gold += 5;
    }
    if profile.runs_cleared >= 3 {
        start_gold += 5;
    }
    inheritance += if profile.kills >= 150 {
        2
    } else if profile.kills >= 50 {
        1
    } else {
        0
    };
    MetaBonuses {
        start_gold,
        inheritance,
    }
}

/// 跨局进度运行时状态（app-sim 加载/更新，HUD 只读展示）。
#[expect(
    clippy::struct_excessive_bools,
    reason = "loaded/applied/clear_counted/dirty 是彼此独立的正交状态位，拆 enum 反而丢信息"
)]
#[derive(Resource, Debug, Default, Clone)]
pub struct MetaState {
    pub profile: MetaProfile,
    /// 档案是否已从磁盘加载。
    pub loaded: bool,
    /// 本局起始加成是否已应用。
    pub applied: bool,
    /// 本局通关是否已计入档案。
    pub clear_counted: bool,
    /// 是否有未落盘的变化。
    pub dirty: bool,
    /// 待应用的余烬传承层数（等 inheritance 资产加载完成后再写 ApplyEffect，避免丢消息）。
    pub inheritance_pending: u32,
    /// 本局是否已经结算过（通关/失败只结算一次余烬收入）。
    pub run_finished: bool,
    /// 无尽模式：首次打穿原始幕数时已计通关（只计一次）。
    pub endless_cleared: bool,
    /// 本局开始时的历史最佳 `(act, wave)`（结算对比用）。
    pub best_before: (u32, u32),
    /// 本局是否已写入历史记录（防重）。
    pub history_recorded: bool,
    /// 本局是否击杀过 Boss（成就判定用）。
    pub boss_killed: bool,
    /// 档案累计 Boss 击杀数（成就 `boss_hunter` 用）。
    pub boss_kills: u32,
}

/// meta 商店可购买项。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetaShopItem {
    /// 余烬之心：永久传承 +1 层。
    EmberHeart { cost: u32 },
    /// 战争钱箱：起始金币 +5。
    WarChest { cost: u32 },
    /// 活力刻印：每幕回血额外 +10。
    Vigor { cost: u32 },
}

impl MetaShopItem {
    /// 价格。
    pub fn cost(self) -> u32 {
        match self {
            MetaShopItem::EmberHeart { cost }
            | MetaShopItem::WarChest { cost }
            | MetaShopItem::Vigor { cost } => cost,
        }
    }

    /// 档案里的升级 id。
    pub fn upgrade_id(self) -> &'static str {
        match self {
            MetaShopItem::EmberHeart { .. } => "ember_heart",
            MetaShopItem::WarChest { .. } => "war_chest",
            MetaShopItem::Vigor { .. } => "vigor",
        }
    }
}

/// 幕间 meta 商店（`app-sim` 生成与结算，HUD 只读展示）。
#[derive(Resource, Debug, Default, Clone)]
pub struct MetaShopOffer {
    pub items: Vec<MetaShopItem>,
    /// 当前幕（买完/跳过之后进入下一幕）。
    pub next_act: usize,
    /// 是否正在展示。
    pub active: bool,
}

impl MetaShopOffer {
    /// 是否待处理。
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// 关闭面板。
    pub fn clear(&mut self) {
        self.active = false;
        self.items.clear();
    }
}

/// 单局存档（随时可存；读档后**从当前波重新开始**）。/// 单局存档（随时可存；读档后**从当前波重新开始**）。
///
/// 保留金币、玩家血量、技能等级；保留到"波开始"这个粒度：
/// 当前波进行中的敌人位置/冷却/地表/buff 不保存，读档后重打该波。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunSave {
    /// 地图 id（`MapChoice`；读档时校验一致）。
    pub map_id: String,
    /// 幕（1 起；当前存档只支持同幕读档，跨幕会提示）。
    #[serde(default = "default_act")]
    pub act: u32,
    /// 当前波（1 起；读档后重打这一波）。
    pub wave: u32,
    /// 金币。
    pub gold: u32,
    /// 玩家当前生命。
    pub player_hp: i32,
    /// 天赋等级（按技能书顺序；可能短于 16）。
    pub talent_levels: Vec<u8>,
}

fn default_act() -> u32 {
    1
}

/// 难度：Normal / Hard（Hard 需先通关一次解锁）。
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Difficulty {
    #[default]
    Normal,
    Hard,
    /// 第三难度：深渊（通关 Hard 解锁；敌人 +2 层强化、Boss 二阶段多召唤 2）。
    Abyss,
}

impl Difficulty {
    /// 从命令行参数解析（`--hard` / `--abyss`）。
    pub fn from_args(args: &[String]) -> Self {
        if args.iter().any(|arg| arg == "--abyss") {
            Difficulty::Abyss
        } else if args.iter().any(|arg| arg == "--hard") {
            Difficulty::Hard
        } else {
            Difficulty::Normal
        }
    }

    /// 稳定 id（存档/CLI/日志用，小写）。
    pub fn id(self) -> &'static str {
        match self {
            Difficulty::Normal => "normal",
            Difficulty::Hard => "hard",
            Difficulty::Abyss => "abyss",
        }
    }

    /// 敌人额外 empower 层数。
    pub fn enemy_stacks_bonus(self) -> u8 {
        match self {
            Difficulty::Normal => 0,
            Difficulty::Hard => 1,
            Difficulty::Abyss => 2,
        }
    }

    /// Boss 二阶段额外召唤数。
    pub fn boss_summon_extra(self) -> usize {
        match self {
            Difficulty::Normal => 0,
            Difficulty::Hard => 1,
            Difficulty::Abyss => 2,
        }
    }

    /// 是否已解锁（Hard 需要通关 1 局；Abyss 需要通关 3 局）。
    pub fn unlocked(self, profile: &MetaProfile) -> bool {
        match self {
            Difficulty::Normal => true,
            Difficulty::Hard => profile.runs_cleared >= 1,
            Difficulty::Abyss => profile.runs_cleared >= 3,
        }
    }
}

/// 精英敌人标记（NPC id 以 `_elite` 结尾时由场景生成插入）。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Elite;

/// 精英随机词缀（生成时按实体 id 确定，保证回放一致）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EliteAffix {
    /// 强化：攻防 +。
    Empowered,
    /// 怒吼：力量/护甲 +。
    Rallying,
    /// 强健：体质 +，更耐打。
    Vital,
    /// 迅捷：敏捷 +，行动槽更快。
    Swift,
    /// 硬化：护甲 +，正面更硬。
    Hardened,
    /// 嗜血：力量/体质 +，越打越猛（仅深层第二词缀）。
    Bloodthirsty,
    /// 爆裂：力量/敏捷 +，行动更快（仅深层第二词缀）。
    Volatile,
    /// 守护：意志/护甲 +，控场更硬（仅深层第二词缀）。
    Warded,
}

impl EliteAffix {
    /// 词缀显示名（ASCII）。
    pub fn label(self) -> &'static str {
        match self {
            EliteAffix::Empowered => "EMPOWERED",
            EliteAffix::Rallying => "RALLYING",
            EliteAffix::Vital => "VITAL",
            EliteAffix::Swift => "SWIFT",
            EliteAffix::Hardened => "HARDENED",
            EliteAffix::Bloodthirsty => "BLOODTHIRSTY",
            EliteAffix::Volatile => "VOLATILE",
            EliteAffix::Warded => "WARDED",
        }
    }
}

/// 精英词缀的视觉标记（渲染层据此给精英加一圈词缀色光环）。
#[derive(bevy::prelude::Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct EliteAffixVisual(pub EliteAffix);

/// 深层精英的第二词缀（第 6 幕起；无则为 `None`），渲染层叠第二圈光环。
#[derive(bevy::prelude::Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct EliteAffixVisualSecond(pub EliteAffix);

impl EliteAffix {
    /// 词缀光环颜色（RGBA，0–1）；基础 5 档与深层 3 档各一色。
    pub fn aura_rgb(self) -> (f32, f32, f32) {
        match self {
            EliteAffix::Empowered => (0.98, 0.65, 0.22),
            EliteAffix::Rallying => (0.95, 0.42, 0.24),
            EliteAffix::Vital => (0.36, 0.86, 0.45),
            EliteAffix::Swift => (0.35, 0.78, 0.98),
            EliteAffix::Hardened => (0.62, 0.66, 0.78),
            EliteAffix::Bloodthirsty => (0.85, 0.18, 0.30),
            EliteAffix::Volatile => (0.98, 0.86, 0.20),
            EliteAffix::Warded => (0.66, 0.44, 0.98),
        }
    }
}

/// 由实体种子挑词缀（纯函数，确定性）。
pub fn elite_affix_for(seed: u32) -> EliteAffix {
    match seed % 5 {
        0 => EliteAffix::Empowered,
        1 => EliteAffix::Rallying,
        2 => EliteAffix::Vital,
        3 => EliteAffix::Swift,
        _ => EliteAffix::Hardened,
    }
}

/// 深层精英的**第二词缀**：在 5 个基础词缀之外再开 3 个深层专属（8 档循环）。
///
/// 只用于第 6 幕起的第二词缀，基础词缀池保持 5 档（回放/日志口径不变）。
pub fn elite_affix_for_deep(seed: u32) -> EliteAffix {
    match seed % 8 {
        0 => EliteAffix::Empowered,
        1 => EliteAffix::Rallying,
        2 => EliteAffix::Vital,
        3 => EliteAffix::Swift,
        4 => EliteAffix::Hardened,
        5 => EliteAffix::Bloodthirsty,
        6 => EliteAffix::Volatile,
        _ => EliteAffix::Warded,
    }
}
pub const EVENT_IDS: [&str; 157] = [
    "shrine",
    "treasure",
    "gambler",
    "wanderer",
    "armory",
    "blood_altar",
    "cursed_bargain",
    "forgemaster",
    "ambush",
    "magma_forge",
    "frost_cache",
    "ruin_offering",
    "abyss_trial",
    "abyss_crown",
    "abyss_ascension",
    "echo_chamber",
    "ember_rites",
    "frost_rites",
    "ruin_rites",
    "abyss_throne",
    "abyss_core",
    "void_feast",
    "void_rites",
    "abyss_zenith",
    "abyss_eternity",
    "void_communion",
    "abyss_tempest",
    "abyss_apex",
    "abyss_origin",
    "abyss_singularity",
    "void_apotheosis",
    "abyss_horizon",
    "void_requiem",
    "abyss_zenith_gate",
    "void_eternity_gate",
    "abyss_crown_final",
    "void_last_word",
    "abyss_last_light",
    "void_end",
    "abyss_dawn",
    "void_epilogue",
    "abyss_eclipse",
    "void_absolution",
    "abyss_requiem",
    "void_finale",
    "abyss_heart",
    "void_farewell",
    "abyss_core_final",
    "void_last_song",
    "abyss_soul",
    "void_lullaby",
    "abyss_vow",
    "void_covenant",
    "void_trial",
    "abyss_reward",
    "abyss_memory",
    "void_silence_final",
    "abyss_choice",
    "void_verdict",
    "abyss_crown_silence",
    "void_crown_silence",
    "abyss_final_whisper",
    "void_last_echo",
    "abyss_quiet",
    "void_quiet_final",
    "abyss_twilight",
    "void_twilight",
    "abyss_night",
    "void_night_final",
    "abyss_void_dawn",
    "void_dawn_final",
    "abyss_last_light_final",
    "void_last_light_final",
    "abyss_star",
    "void_star",
    "abyss_throne_star",
    "void_throne_star",
    "abyss_zenith_crown",
    "void_zenith_crown",
    "abyss_silent_throne",
    "void_silent_throne",
    "abyss_last_crown",
    "void_last_crown",
    "abyss_empyrean",
    "void_empyrean",
    "abyss_boundless",
    "void_boundless",
    "abyss_sublime",
    "void_sublime",
    "abyss_ascendant",
    "void_ascendant",
    "abyss_transcendent",
    "void_transcendent",
    "abyss_beatific",
    "void_beatific",
    "abyss_seraphic",
    "void_seraphic",
    "abyss_cherubic",
    "void_cherubic",
    "abyss_archangelic",
    "void_archangelic",
    "abyss_throne_everlasting",
    "void_throne_everlasting",
    "abyss_serene_throne",
    "void_serene_throne",
    "abyss_star_throne",
    "void_star_throne",
    "abyss_crown_star",
    "void_crown_star",
    "abyss_radiant_throne",
    "void_radiant_throne",
    "abyss_celestial_throne",
    "void_celestial_throne",
    "abyss_astral_throne",
    "void_astral_throne",
    "abyss_ethereal_throne",
    "void_ethereal_throne",
    "abyss_shimmer_throne",
    "void_shimmer_throne",
    "abyss_glimmer_throne",
    "void_glimmer_throne",
    "abyss_luminous_throne",
    "void_luminous_throne",
    "abyss_aurora_throne",
    "void_aurora_throne",
    "abyss_solar_throne",
    "void_solar_throne",
    "abyss_millennium_throne",
    "void_millennium_throne",
    "abyss_lunar_throne",
    "void_lunar_throne",
    "abyss_sidereal_throne",
    "void_sidereal_throne",
    "abyss_nebular_throne",
    "void_nebular_throne",
    "abyss_cometary_throne",
    "void_cometary_throne",
    "abyss_titan_throne",
    "void_titan_throne",
    "abyss_leviathan_throne",
    "void_leviathan_throne",
    "abyss_kraken_throne",
    "void_kraken_throne",
    "abyss_charybdis_throne",
    "void_charybdis_throne",
    "abyss_scylla_throne",
    "void_scylla_throne",
    "abyss_hydra_throne",
    "void_hydra_throne",
    "abyss_cerberus_throne",
    "void_cerberus_throne",
    "abyss_minotaur_throne",
    "void_minotaur_throne",
    "abyss_chimera_throne",
    "void_chimera_throne",
    "abyss_basilisk_throne",
    "void_basilisk_throne",
];

/// 下一幕索引（0 起）→ 幕间事件 id（确定性轮转；第 1 幕前没有事件，无尽里持续轮转）。
///
/// 不写死死表：按"进入的幕序号"在 [`EVENT_IDS`] 上轮转，新增内容只要加数据 + 改数组。
pub fn event_id_for(next_act: usize) -> Option<&'static str> {
    if next_act == 0 {
        return None;
    }
    Some(EVENT_IDS[(next_act - 1) % EVENT_IDS.len()])
}
/// 事件选项的"收益方向"（HUD 上色用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EventTone {
    /// 中性（纯说明/无收益）。
    #[default]
    Neutral,
    /// 有益（金币/药水/回血/装备/增益）。
    Good,
    /// 有代价（扣血/扣金币/扣属性/伏击/赌装备）。
    Bad,
    /// 混合（有得有失，如血祭坛）。
    Mixed,
}

impl EventTone {
    /// 由选项的收益/代价字段判定色调（纯函数）。
    pub fn classify(gold: i32, potions: i32, heal: i32, hp_cost: i32, gimmick: bool) -> EventTone {
        let benefit = gold > 0 || potions > 0 || heal > 0 || gimmick;
        let cost = gold < 0 || hp_cost > 0;
        match (benefit, cost) {
            (true, true) => EventTone::Mixed,
            (true, false) => EventTone::Good,
            (false, true) => EventTone::Bad,
            (false, false) => EventTone::Neutral,
        }
    }
}

/// 事件选项的 ASCII 图标（纯函数；HUD 字体只支持 ASCII）。
///
/// 优先级：装备 > 血代价 > 扣金币 > 得金币 > 药水 > 回血 > 伏击/其它。
pub fn event_option_icon(
    gold: i32,
    potions: i32,
    heal: i32,
    hp_cost: i32,
    equipment: bool,
    ambush: bool,
) -> &'static str {
    if equipment {
        "[EQ]"
    } else if hp_cost > 0 {
        "[HP-]"
    } else if gold < 0 {
        "[G-]"
    } else if gold > 0 {
        "[G+]"
    } else if potions > 0 {
        "[P+]"
    } else if heal > 0 {
        "[HP+]"
    } else if ambush {
        "[!]"
    } else {
        "[?]"
    }
}

/// 事件选项的机械代价预览（纯函数）：`HP -10  GOLD +20  POT +2  EQUIP  AMBUSH`。
pub fn event_option_preview(
    gold: i32,
    potions: i32,
    heal: i32,
    hp_cost: i32,
    equipment: bool,
    ambush: bool,
    modifiers: usize,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if hp_cost > 0 {
        parts.push(format!("HP -{hp_cost}"));
    }
    if heal > 0 {
        parts.push(format!("HP +{heal}"));
    }
    if gold != 0 {
        parts.push(format!("GOLD {:+}", gold));
    }
    if potions != 0 {
        parts.push(format!("POT {:+}", potions));
    }
    if modifiers > 0 {
        parts.push(format!("STAT x{modifiers}"));
    }
    if equipment {
        parts.push("EQUIP".to_string());
    }
    if ambush {
        parts.push("AMBUSH".to_string());
    }
    if parts.is_empty() {
        "-".to_string()
    } else {
        parts.join("  ")
    }
}

/// 幕间事件面板（`app-sim` 从事件资产填好后，HUD 只读展示）。
#[derive(Resource, Debug, Default, Clone)]
pub struct EventOffer {
    /// 事件 id（`data/events/{id}.event.scn.json`）。
    pub event_id: Option<String>,
    /// 面板标题（资产里的 ASCII 标题）。
    pub title: String,
    /// 正文说明（ASCII）。
    pub body: String,
    /// 选项文案 `(label, detail)`，与 `resolve_event` 的下标一一对应。
    pub options: Vec<(String, String)>,
    /// 每个选项的色调（与 `options` 同下标；HUD 上色）。
    pub tones: Vec<EventTone>,
    /// 每个选项的 ASCII 图标（与 `options` 同下标；HUD 行首展示）。
    pub icons: Vec<&'static str>,
    /// 每个选项的机械代价预览（与 `options` 同下标；如 `HP -10  GOLD +20`）。
    pub previews: Vec<String>,
    /// 每个选项的锁定原因（空串 = 可选；如 `NEED 20G`）。
    pub locked: Vec<String>,
    pub active: bool,
}

impl EventOffer {
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// 该选项是否被资源条件锁住（金币/药水不足）。
    pub fn option_locked(&self, index: usize) -> bool {
        self.locked
            .get(index)
            .is_some_and(|reason| !reason.is_empty())
    }

    /// 一行选项文案：`1  PRAY - gain 30s empower`。
    pub fn option_line(&self, index: usize) -> String {
        self.options
            .get(index)
            .map_or_else(String::new, |(label, detail)| {
                let base = match self.icons.get(index) {
                    Some(icon) => format!("{} {icon} {label} - {detail}", index + 1),
                    None => format!("{}  {label} - {detail}", index + 1),
                };
                let base = match self.previews.get(index) {
                    Some(preview) if !preview.is_empty() => format!("{base}  |  {preview}"),
                    _ => base,
                };
                match self.locked.get(index) {
                    Some(reason) if !reason.is_empty() => format!("{base}   [LOCKED: {reason}]"),
                    _ => base,
                }
            })
    }

    pub fn clear(&mut self) {
        self.active = false;
        self.event_id = None;
        self.title.clear();
        self.body.clear();
        self.options.clear();
        self.tones.clear();
        self.icons.clear();
        self.previews.clear();
        self.locked.clear();
    }
}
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

/// 玩家选择的职业（资源；默认法师，`--class` 可覆盖）。/// 玩家选择的职业（资源；默认法师，`--class` 可覆盖）。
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

/// 本局启用的挑战词条 id（资源；`--challenge glass_cannon,swarm`）。
///
/// 只存 id：词条数值由 app-sim 从 `data/challenges/*.challenge.scn.json` 加载装配。
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct ChallengeChoice(pub Vec<String>);

impl ChallengeChoice {
    /// 解析逗号分隔的 id 列表（去空白、去重、忽略空项）。
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        let mut ids: Vec<String> = raw
            .split(',')
            .map(|id| id.trim().to_ascii_lowercase())
            .filter(|id| !id.is_empty())
            .collect();
        ids.dedup();
        ids.sort();
        ids.dedup();
        Self(ids)
    }

    /// 是否启用某词条。
    pub fn contains(&self, id: &str) -> bool {
        self.0.iter().any(|challenge| challenge == id)
    }

    /// 词条数量（HUD 显示用）。
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// 无尽模式开关（`--endless`）：打穿 5 幕后继续生成递增幕，死亡才结算。
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EndlessMode(pub bool);

impl EndlessMode {
    /// 是否为无尽模式额外生成的幕（下标 >= 原始幕数）。
    pub fn is_extra_act(self, act_index: usize, base_acts: usize) -> bool {
        self.0 && act_index >= base_acts
    }

    /// 无尽第 N 个额外幕的地图 id（`gen:<seed>`，种子随幕号递增）。
    pub fn extra_act_map(self, act_index: usize) -> String {
        format!("gen:{}", 1000 + act_index * 97)
    }
}

/// 本局挑战词条的展示名（app-sim 加载词条后写入，HUD 只读）。
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct ChallengeLabels(pub Vec<String>);

impl ChallengeLabels {
    /// HUD 文案：`TRIALS 2: 玻璃大炮, 虫群`。
    pub fn hud_label(&self) -> String {
        if self.0.is_empty() {
            return "TRIALS -".to_string();
        }
        format!("TRIALS {}: {}", self.0.len(), self.0.join(", "))
    }
}

/// 色觉设置（资源；`C` 键循环，持久化在 meta 档案里）。
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ColorMode(pub ColorVision);

/// 命令行覆盖（`--colorblind`）：存在时优先于档案里的记忆值。
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColorModeOverride(pub ColorVision);

/// 音频设置（窗口版用；M 键切换静音）。持久化在 meta 档案里。
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct AudioSettings {
    pub muted: bool,
    /// 主音量（0..=1，音效统一乘以此值）。
    pub volume: f32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            muted: false,
            volume: 1.0,
        }
    }
}

impl AudioSettings {
    /// 切换静音并返回新状态（纯函数，便于测试）。
    pub fn toggled(self) -> Self {
        Self {
            muted: !self.muted,
            volume: self.volume,
        }
    }

    /// 调高音量（+10%，封顶 1.0）。
    pub fn volume_up(self) -> Self {
        Self {
            muted: self.muted,
            volume: (self.volume + 0.1).min(1.0),
        }
    }

    /// 调低音量（-10%，封底 0.0）。
    pub fn volume_down(self) -> Self {
        Self {
            muted: self.muted,
            volume: (self.volume - 0.1).max(0.0),
        }
    }

    /// HUD 文案（纯函数）：`SFX ON` / `SFX MUTED`。
    pub fn label(&self) -> String {
        if self.muted {
            "SFX MUTED".to_string()
        } else {
            format!("SFX {}%", (self.volume * 100.0).round() as u32)
        }
    }
}
/// 治疗药水库存（酒馆购买；F 键饮用）。
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Potions(pub u32);

/// 药水库存上限。
pub const POTION_CAP: u32 = 3;

/// 本局金币（击杀获得；波间商店消费）。
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Gold(pub u32);

/// 商店可购买项。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShopItem {
    /// 回复生命。
    Heal { amount: i32, cost: u32 },
    /// 永久成长（本局）。
    Might {
        strength: i32,
        armor: i32,
        cost: u32,
    },
    /// 购买治疗药水（库存，最多 [`POTION_CAP`] 瓶）。
    Potion { count: u32, cost: u32 },
    /// 购买火焰瓶（`G` 投掷：范围灼烧 + 火地表）。
    FireFlask { cost: u32 },
    /// 购买束缚陷阱（`V` 放置：敌人踩中冻结）。
    Trap { cost: u32 },
}

impl ShopItem {
    /// 价格。
    pub fn cost(&self) -> u32 {
        match self {
            ShopItem::Heal { cost, .. }
            | ShopItem::Might { cost, .. }
            | ShopItem::Potion { cost, .. }
            | ShopItem::FireFlask { cost }
            | ShopItem::Trap { cost } => *cost,
        }
    }
}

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
/// 波间商店（`app-sim` 生成与结算，HUD 只读展示）。
#[derive(Resource, Debug, Default, Clone)]
pub struct ShopOffer {
    pub items: Vec<ShopItem>,
    pub cleared_wave: u32,
}

impl ShopOffer {
    pub fn is_active(&self) -> bool {
        !self.items.is_empty()
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}

/// 玩家手动暂停状态（Esc）——HUD 显示 `PAUSED` 覆盖层用；只读镜像。
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct UserPaused(pub bool);

/// `P`：打开/关闭跨局档案与成就面板（HUD 只读展示，不暂停战斗）。
#[derive(Message, Debug, Clone, Copy)]
pub struct ToggleProfile;

/// 成就解锁（HUD 弹 toast + 音效插件消费）。
#[derive(Message, Debug, Clone)]
pub struct AchievementUnlocked {
    pub label: String,
}

/// 清波奖励选项（`app-sim` 生成与结算，HUD 只读展示）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RewardOption {
    /// 立刻回复生命。
    Heal { amount: i32 },
    /// 指定技能 +1 级。
    UpgradeTalent { talent: Entity },
    /// 获得限时战斗增益（力量/护甲提升，持续 `seconds` 秒）。
    Empower { seconds: u32 },
    /// 永久成长（本局有效）：力量/护甲各 +N。
    Growth { strength: i32, armor: i32 },
    /// 永久祝福（本局有效，可叠加）。
    Boon { boon: BoonKind },
}

/// 清波奖励里的"永久祝福"（本局有效，可叠加）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoonKind {
    /// 生机：生命上限 +15%。
    Vigor,
    /// 专注：法术强度 +10%、命中 +2。
    Focus,
}

impl BoonKind {
    /// 全部祝福（奖励池用）。
    pub const ALL: [BoonKind; 2] = [BoonKind::Vigor, BoonKind::Focus];

    /// 数据里的效果 id（`data/effects/{id}.effect.scn.json`）。
    pub fn effect_id(self) -> &'static str {
        match self {
            BoonKind::Vigor => "boon_vigor",
            BoonKind::Focus => "boon_focus",
        }
    }

    /// 奖励行文案（ASCII）。
    pub fn label(self) -> &'static str {
        match self {
            BoonKind::Vigor => "VIGOR  +3 CON (+10 HP)",
            BoonKind::Focus => "FOCUS  +10% SPELL, +2 ACCURACY",
        }
    }
}

/// 当前待选奖励（空 = 没有奖励在进行中）。/// 当前待选奖励（空 = 没有奖励在进行中）。
///
/// `app-sim` 在清波后写入，玩家用数字键 1/2 选择；`app-hud` 只读渲染。
#[derive(Resource, Debug, Default, Clone)]
pub struct RewardOffer {
    /// 两个候选（最多 2 个；空 = 无奖励）。
    pub options: Vec<RewardOption>,
    /// 奖励对应的是第几波清空（日志/调试用）。
    pub cleared_wave: u32,
}

impl RewardOffer {
    /// 是否有待选奖励。
    pub fn is_active(&self) -> bool {
        !self.options.is_empty()
    }

    /// 清空（结算后调用）。
    pub fn clear(&mut self) {
        self.options.clear();
    }
}
/// 单位阵亡（表现层播死亡特效/提示；权威死亡状态仍由 `Health`/`Dead` 表达）。
///
/// 由 `app-sim` 在 despawn 前发出：渲染层拿它播爆散/震动，HUD 拿它播"击倒"提示。
#[derive(Message, Debug, Clone)]
pub struct UnitDefeated {
    pub unit: Entity,
    /// 阵亡位置（表现层据此播特效）。
    pub pos: TilePos,
    /// 是否敌对单位（敌人才播爆散/击倒提示）。
    pub hostile: bool,
    /// 是否 Boss（金币奖励 / 掉落 / 成就都按这个判定，不靠名字）。
    pub boss: bool,
    /// 是否精英（带词缀的强化敌人）。
    pub elite: bool,
    /// 显示名（已做 ASCII 兜底）。
    pub name: String,
    /// NPC 原始 id（数据驱动掉落/统计用，不受显示名本地化影响）。
    pub npc: String,
}

/// 竞技场波次/胜负状态（HUD 与玩法共享）。
#[derive(Resource, Debug, Clone)]
pub struct ArenaState {
    pub wave: u32,
    pub total_waves: u32,
    /// 当前幕（1 起）。
    pub act: u32,
    /// 总幕数。
    pub act_count: u32,
    pub cleared: bool,
    pub failed: bool,
    /// 当前地图主题 label（`VERDANT`/`EMBER`/`FROST`/`RUIN`；由场景安装时写入）。
    pub theme: String,
}

impl Default for ArenaState {
    fn default() -> Self {
        Self {
            wave: 0,
            total_waves: 2,
            act: 1,
            act_count: 1,
            cleared: false,
            failed: false,
            theme: String::new(),
        }
    }
}

/// 连击窗口（秒）：两次命中间隔超过它就断连。
pub const COMBO_WINDOW_SECS: f32 = 2.0;

/// 完美时机窗口（秒）：行动槽刚蓄满的这段时间内出手 = PERFECT。
pub const PERFECT_WINDOW_SECS: f32 = 0.30;

/// 完美时机（蓄满后立刻出手）→ HUD 弹 "PERFECT"（纯表现层激励）。
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct PerfectTiming;

/// 本局战斗统计（结算面板用；输出与承伤分开记）。
#[derive(Resource, Debug, Default, Clone)]
pub struct BattleStats {
    /// 对敌人造成的总伤害。
    pub damage_to_enemies: u32,
    /// 暴击次数。
    pub crits: u32,
    /// 玩家施法次数。
    pub casts: u32,
    /// 本局最高连击（由连击系统同步）。
    pub best_chain: u32,
    /// 九命触发次数（致命伤害被豁免）。
    pub nine_lives: u32,
    /// 完美时机次数。
    pub perfects: u32,
    /// 本局击杀数。
    pub kills: u32,
    /// 本局金币总收入（含起始与幕间奖励）。
    pub gold_earned: u32,
    /// 本局承受的总伤害。
    pub damage_taken: u32,
    /// 最后一击来源的显示名（死亡回顾用；`None` = 环境伤害或未记录）。
    pub death_blow: Option<String>,
    /// 本局玩家护甲板被击碎次数（盾牌/背甲）。
    pub shields_broken: u32,
    /// 本局结算过的幕间事件数。
    pub events_resolved: u32,
    /// 本局使用过的主动道具次数。
    pub consumables_used: u32,
    /// 本局装备过的诅咒装备件数。
    pub curses_equipped: u32,
    /// 通关时的生命百分比（0-100；未通关保持 0）。
    pub clear_hp_percent: u32,
    /// 本局击杀的精英数（带词缀敌人）。
    pub elites_killed: u32,
    /// 本局击杀的深渊爬行者数。
    pub abyss_spawns_killed: u32,
    /// 本局击杀的 Boss 数。
    pub boss_kills_run: u32,
    /// 对敌人造成的**最高单次伤害**（结算面板展示）。
    pub max_hit: u32,
}

/// 本局计时（固定步长累计；结算界面显示用）。
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq)]
pub struct RunTimer(pub f32);

impl RunTimer {
    /// 追加一段固定步长。
    pub fn advance(&mut self, seconds: f32) {
        self.0 = (self.0 + seconds).max(0.0);
    }
}

/// 连击状态（表现层激励；**不改变任何战斗数值**）。
///
/// 由 `app-sim` 在敌人受击时维护，HUD 只读它画 `CHAIN xN`。
#[derive(Resource, Debug, Default, Clone, Copy)]
pub struct ComboState {
    /// 当前连击数（0 = 无连击）。
    pub count: u32,
    /// 本局最高连击。
    pub best: u32,
    /// 距离断连还剩多少秒（真实时间）。
    pub remaining: f32,
}

impl ComboState {
    /// 记一次命中：刷新连击窗口；断连后从 1 重新开始。
    pub fn hit(&mut self) {
        self.count = if self.remaining > 0.0 {
            self.count.saturating_add(1)
        } else {
            1
        };
        self.remaining = COMBO_WINDOW_SECS;
        self.best = self.best.max(self.count);
    }

    /// 按真实时间推进：窗口耗尽则断连。
    pub fn tick(&mut self, dt: f32) {
        if self.remaining <= 0.0 {
            return;
        }
        self.remaining = (self.remaining - dt).max(0.0);
        if self.remaining == 0.0 {
            self.count = 0;
        }
    }

    /// 是否在连击中（HUD 只在 ≥2 时显示）。
    pub fn active(self) -> bool {
        self.count >= 2 && self.remaining > 0.0
    }
}

/// 连击推进（纯函数版本，便于单测）：返回新的 `(count, best, remaining)`。
pub fn advance_combo(count: u32, best: u32, remaining: f32, hit: bool, dt: f32) -> (u32, u32, f32) {
    let mut state = ComboState {
        count,
        best,
        remaining,
    };
    state.tick(dt);
    if hit {
        state.hit();
    }
    (state.count, state.best, state.remaining)
}

/// 要加载的场景 id（`data/scenes/{id}.scene.scn.json`）。
///
/// `app` 启动时按 `--map <id>` 写入；默认森林空地。`app-sim` 用它装场景，
/// `app-render` 用它决定渲染哪张体素地图（场景资产里有 `voxel` 字段）。
#[derive(Resource, Debug, Clone, PartialEq, Eq)]
pub struct MapChoice(pub String);

impl Default for MapChoice {
    fn default() -> Self {
        Self("forest_clearing".to_string())
    }
}

impl MapChoice {
    /// 从命令行 `--map <id>` 构造；缺省 = 默认地图。
    pub fn from_args(args: &[String]) -> Self {
        args.iter()
            .position(|arg| arg == "--map")
            .and_then(|index| args.get(index + 1))
            .filter(|id| !id.trim().is_empty())
            .map_or_else(Self::default, |id| Self(id.clone()))
    }

    /// 场景 id。
    pub fn id(&self) -> &str {
        &self.0
    }
}
/// 战斗日志行的分类（HUD 用它上色/加标记；不影响玩法）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogKind {
    /// 普通信息（闪避、敌人起手、无目标等）。
    #[default]
    Info,
    /// 普通受击伤害。
    Damage,
    /// 暴击。
    Crit,
    /// 击杀敌人。
    Kill,
    /// 打断 / 反制。
    Interrupt,
    /// 状态效果（预留：施加/到期/跳伤）。
    Status,
    /// 系统/流程提示（场景就绪、波次、加载完成）。
    System,
}

/// 一条战斗日志。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine {
    pub kind: LogKind,
    pub text: String,
}

/// 战斗日志（HUD 显示最近 N 条）。
#[derive(Resource, Debug, Default)]
pub struct CombatLog {
    pub lines: VecDeque<LogLine>,
}

impl CombatLog {
    pub const CAPACITY: usize = 8;

    /// 追加一行（带分类），超出容量丢最旧的。
    pub fn push(&mut self, kind: LogKind, text: impl Into<String>) {
        self.lines.push_back(LogLine {
            kind,
            text: text.into(),
        });
        while self.lines.len() > Self::CAPACITY {
            self.lines.pop_front();
        }
    }
}

// ---------------------------------------------------------------------------
// 调度顺序
// ---------------------------------------------------------------------------

/// 表现层本地调度 Set。
///
/// - `Update`：(Input → Pause) 链；
/// - `FixedUpdate`：(Decide → Move) 在 `ContentSet::CastStart` 之前，`Observe` 在 `ContentSet::Cooldown` 之后。
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AppSet {
    /// 输入/脚本意图（写入 app 消息）。
    Input,
    /// 反应窗口暂停控制（必须在 Input 之后，才能同帧解除暂停）。
    Pause,
    /// AI 决策（写 `MoveRequest` / `CastRequest`）。
    Decide,
    /// 移动与玩家施法桥接。
    Move,
    /// content 结算后的观测：日志/死亡。
    Observe,
}

// ---------------------------------------------------------------------------
// 格坐标
// ---------------------------------------------------------------------------

/// 一格美术单元的尺寸（像素完美 1:1：1 world unit = 1 逻辑像素）。
///
/// 等距投影的世界菱形是 [`ISO_TILE_W`] × [`ISO_TILE_H`]；`TILE` 仍用于
/// sprite 尺寸、文字抬升等"美术单元"偏移，不要把它当成等距格宽。
pub const TILE: f32 = 32.0;

/// 等距格子的世界宽度（2:1 菱形）。
pub const ISO_TILE_W: f32 = 64.0;
/// 等距格子的世界高度（2:1 菱形）。
pub const ISO_TILE_H: f32 = 32.0;

/// 格坐标 → 等距世界坐标（`y` 轴向上为正）。
///
/// 2:1 菱形：`world = ((x-y)*32, -(x+y)*16)`。这是主游戏唯一的格→世界投影；
/// 地图、单位、特效、HUD 世界文字都必须走这里，避免两套坐标系漂移。
pub fn tile_to_world(tile: TilePos) -> Vec2 {
    let x = tile.x as f32;
    let y = tile.y as f32;
    Vec2::new((x - y) * ISO_TILE_W * 0.5, -(x + y) * ISO_TILE_H * 0.5)
}

/// 等距世界坐标 → 最近的格坐标（[`tile_to_world`] 的逆投影）。
///
/// 用于鼠标/指针拾取。边界处按最近的菱形中心取整；调用方仍需用
/// `ArenaBounds` / `VoxelWorld` 校验结果是否合法。
pub fn world_to_tile(world: Vec2) -> TilePos {
    let half_w = ISO_TILE_W * 0.5;
    let half_h = ISO_TILE_H * 0.5;
    let u = world.x / half_w; // x - y
    let v = -world.y / half_h; // x + y
    TilePos::new(
        ((u + v) * 0.5).round() as i32,
        ((v - u) * 0.5).round() as i32,
    )
}

/// 竞技场可用格范围（闭区间）。
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArenaBounds {
    pub min: TilePos,
    pub max: TilePos,
}

impl ArenaBounds {
    /// 某个格是否在范围内。
    pub fn contains(&self, pos: TilePos) -> bool {
        (self.min.x..=self.max.x).contains(&pos.x) && (self.min.y..=self.max.y).contains(&pos.y)
    }
}

/// 请求把一个单位移动一格（8 方向；对角线会被收敛成主轴）。
#[derive(Message, Debug, Clone, Copy)]
pub struct MoveRequest {
    pub actor: Entity,
    pub dir: TilePos,
}

/// 玩家已死亡（避免重复写 failed / AI 继续追尸）。
#[derive(Component, Debug, Clone, Copy)]
pub struct Dead;

/// 朝目标方向走一步；对角线收敛成主轴（先 x 后 y 的平局规则）。
pub fn direction_toward(from: TilePos, to: TilePos) -> TilePos {
    let dx = (to.x - from.x).signum();
    let dy = (to.y - from.y).signum();
    if dx == 0 && dy == 0 {
        return TilePos::new(0, 0);
    }
    if dx.abs() >= dy.abs() {
        TilePos::new(dx, 0)
    } else {
        TilePos::new(0, dy)
    }
}

#[cfg(test)]
mod tests {
    // 统一基线（各字段零值 + 少量既有进度），供本模块多个测试复用。
    use super::AchievementInput;
    fn base_input() -> AchievementInput {
        AchievementInput {
            best_act: 1,
            best_chain: 0,
            nine_lives: 0,
            perfects: 0,
            gold_earned: 0,
            boss_killed: false,
            gear_slots: 0,
            cleared: false,
            chain_covenant: false,
            chain_reward: false,
            chain_verdict: false,
            chain_trinity: false,
            mastery_max: 0,
            curse_tier: 0,
            daily: false,
            season: false,
            relics: 0,
            max_hit: 0,
            daily_streak: 0,
            hard: false,
            endless: false,
            challenges: 0,
            boss_kills: 0,
            shields_broken: 0,
            events_resolved: 0,
            consumables_used: 0,
            curses_equipped: 0,
            clear_hp_percent: 0,
            ember_cleared: false,
            frost_cleared: false,
            ruin_cleared: false,
            elite_hunt_cleared: false,
            multi_trial_cleared: false,
            abyss_clear: false,
            triple_trial_cleared: false,
            elites_killed: 0,
            abyss_spawns_killed: 0,
            bosses_killed: 0,
            abyss_difficulty: false,
            crits: 0,
        }
    }

    use super::{COMBO_WINDOW_SECS, ComboState};

    #[test]
    fn hits_within_window_chain() {
        let mut combo = ComboState::default();
        combo.hit();
        assert_eq!(combo.count, 1, "首次命中也算 1 连");
        combo.hit();
        combo.hit();
        assert_eq!(combo.count, 3);
        assert_eq!(combo.best, 3);
        assert!(combo.active(), "≥2 且未断连才显示");
    }

    #[test]
    fn window_expiry_breaks_chain() {
        let mut combo = ComboState::default();
        combo.hit();
        combo.hit();
        combo.tick(COMBO_WINDOW_SECS + 0.01);
        assert_eq!(combo.count, 0, "窗口耗尽断连");
        assert!(!combo.active());
        // 断连后再命中从 1 开始，best 保留。
        combo.hit();
        assert_eq!(combo.count, 1);
        assert_eq!(combo.best, 2);
    }

    #[test]
    fn meta_bonuses_unlock_with_progress() {
        let fresh = super::MetaProfile::default();
        assert_eq!(
            super::meta_bonuses(&fresh),
            super::MetaBonuses::default(),
            "新档案没有加成"
        );
        let once = super::MetaProfile {
            runs_cleared: 1,
            ..Default::default()
        };
        assert_eq!(super::meta_bonuses(&once).start_gold, 5);
        let veteran = super::MetaProfile {
            runs_cleared: 3,
            kills: 60,
            ..Default::default()
        };
        let bonuses = super::meta_bonuses(&veteran);
        assert_eq!(bonuses.start_gold, 10);
        assert_eq!(bonuses.inheritance, 1);
        let legend = super::MetaProfile {
            runs_cleared: 9,
            kills: 200,
            ..Default::default()
        };
        assert_eq!(super::meta_bonuses(&legend).inheritance, 2);
        assert_eq!(super::embers_earned(0), 0);
        assert_eq!(super::embers_earned(39), 9);
        assert_eq!(super::embers_earned(108), 27);
        assert_eq!(super::act_enemy_power_stacks(1), 0);
        assert_eq!(super::act_enemy_power_stacks(2), 0);
        assert_eq!(super::act_enemy_power_stacks(3), 1);
        assert_eq!(super::act_enemy_power_stacks(4), 2);
        assert_eq!(super::act_enemy_power_stacks(5), 3);
        assert_eq!(super::act_enemy_power_stacks(6), 4, "无尽每 2 幕 +1 层");
        assert_eq!(super::act_enemy_power_stacks(8), 5);
        assert_eq!(super::act_enemy_power_stacks(10), 7, "第 10 幕深渊压迫 +1");
        assert_eq!(
            super::act_enemy_power_stacks(15),
            10,
            "第 15 幕再 +1（封顶）"
        );
        assert_eq!(super::act_enemy_power_stacks(30), 10, "强度封顶 10 层");
        assert_eq!(super::Difficulty::Normal.enemy_stacks_bonus(), 0);
        assert_eq!(super::Difficulty::Hard.enemy_stacks_bonus(), 1);
        assert_eq!(super::Difficulty::Abyss.enemy_stacks_bonus(), 2);
        assert_eq!(super::Difficulty::Abyss.boss_summon_extra(), 2);
        assert_eq!(super::Difficulty::Abyss.id(), "abyss");
        assert_eq!(
            super::Difficulty::from_args(&["--abyss".to_string()]),
            super::Difficulty::Abyss
        );
        assert!(!super::Difficulty::Abyss.unlocked(&super::MetaProfile::default()));
        assert!(super::Difficulty::Abyss.unlocked(&super::MetaProfile {
            runs_cleared: 3,
            ..Default::default()
        }));
        assert!(!super::Difficulty::Abyss.unlocked(&super::MetaProfile {
            runs_cleared: 2,
            ..Default::default()
        }));
        assert_eq!(super::Difficulty::Hard.boss_summon_extra(), 1);
        assert!(!super::Difficulty::Hard.unlocked(&super::MetaProfile::default()));
        let cleared = super::MetaProfile {
            runs_cleared: 1,
            ..Default::default()
        };
        assert!(super::Difficulty::Hard.unlocked(&cleared));
        assert_eq!(super::elite_affix_for(0), super::EliteAffix::Empowered);
        assert_eq!(super::elite_affix_for(1), super::EliteAffix::Rallying);
        assert_eq!(super::elite_affix_for(2), super::EliteAffix::Vital);
        assert_eq!(super::elite_affix_for(3), super::EliteAffix::Swift);
        assert_eq!(super::elite_affix_for(4), super::EliteAffix::Hardened);
        // 深层第二词缀 8 档循环：5 基础 + 3 深层专属。
        assert_eq!(super::elite_affix_for_deep(4), super::EliteAffix::Hardened);
        assert_eq!(
            super::elite_affix_for_deep(5),
            super::EliteAffix::Bloodthirsty
        );
        assert_eq!(super::elite_affix_for_deep(6), super::EliteAffix::Volatile);
        assert_eq!(super::elite_affix_for_deep(7), super::EliteAffix::Warded);
        assert_eq!(super::elite_affix_for_deep(8), super::EliteAffix::Empowered);
        for affix in [
            super::EliteAffix::Bloodthirsty,
            super::EliteAffix::Volatile,
            super::EliteAffix::Warded,
        ] {
            assert!(!affix.label().is_empty());
        }
        assert_eq!(
            super::elite_affix_for(5),
            super::EliteAffix::Empowered,
            "五档循环"
        );
        assert_eq!(super::EliteAffix::Empowered.label(), "EMPOWERED");
        // 事件 id 按幕序号在 EVENT_IDS 上轮转：第 1 幕前没有事件。
        assert_eq!(super::event_id_for(0), None);
        assert_eq!(super::event_id_for(1), Some("shrine"));
        assert_eq!(super::event_id_for(2), Some("treasure"));
        assert_eq!(
            super::event_id_for(158),
            Some(super::EVENT_IDS[0]),
            "无尽模式越过原始幕数后继续轮转"
        );
        // 事件面板文案由资产填充：`option_line` 按下标拼 label/detail。
        let mut offer = super::EventOffer {
            title: "SHRINE".into(),
            options: vec![("PRAY".into(), "gain 30s empower".into())],
            active: true,
            ..Default::default()
        };
        // 无 icons 的旧数据保持两空格格式；有 icons 时行首带 ASCII 图标。
        assert_eq!(offer.option_line(0), "1  PRAY - gain 30s empower");
        offer.icons = vec!["[HP+]"];
        assert_eq!(offer.option_line(0), "1 [HP+] PRAY - gain 30s empower");
        offer.previews = vec!["HP +10".to_string()];
        assert_eq!(
            offer.option_line(0),
            "1 [HP+] PRAY - gain 30s empower  |  HP +10"
        );
        assert!(!offer.option_locked(0));
        offer.locked = vec!["NEED 20G".to_string()];
        assert!(offer.option_locked(0));
        assert_eq!(
            offer.option_line(0),
            "1 [HP+] PRAY - gain 30s empower  |  HP +10   [LOCKED: NEED 20G]"
        );
        assert!(offer.option_line(3).is_empty());
    }

    #[test]
    fn achievements_unlock_from_milestones() {
        use super::{Achievement, AchievementInput, evaluate_achievements};

        let fresh = AchievementInput {
            best_act: 1,
            best_chain: 2,
            nine_lives: 0,
            perfects: 0,
            gold_earned: 10,
            boss_killed: false,
            gear_slots: 0,
            cleared: false,
            chain_covenant: false,
            chain_reward: false,
            chain_verdict: false,
            chain_trinity: false,
            mastery_max: 0,
            curse_tier: 0,
            daily: false,
            season: false,
            relics: 0,
            max_hit: 20,
            daily_streak: 0,
            hard: false,
            endless: false,
            challenges: 0,
            boss_kills: 0,
            shields_broken: 0,
            events_resolved: 0,
            consumables_used: 0,
            curses_equipped: 0,
            clear_hp_percent: 0,
            ember_cleared: false,
            frost_cleared: false,
            ruin_cleared: false,
            elite_hunt_cleared: false,
            multi_trial_cleared: false,
            abyss_clear: false,
            triple_trial_cleared: false,
            elites_killed: 0,
            abyss_spawns_killed: 0,
            bosses_killed: 0,
            abyss_difficulty: false,
            crits: 0,
        };
        assert!(
            evaluate_achievements(fresh).is_empty(),
            "新手局不该解锁成就"
        );

        let veteran = AchievementInput {
            best_act: 10_500,
            best_chain: 24,
            nine_lives: 1,
            perfects: 3,
            gold_earned: 400,
            boss_killed: true,
            gear_slots: 3,
            cleared: true,
            chain_covenant: true,
            chain_reward: true,
            chain_verdict: true,
            chain_trinity: true,
            mastery_max: 5,
            curse_tier: 4,
            daily: true,
            season: true,
            relics: 2,
            max_hit: 130,
            daily_streak: 7,
            hard: true,
            endless: true,
            challenges: 2,
            boss_kills: 20,
            shields_broken: 6,
            events_resolved: 585,
            consumables_used: 5,
            curses_equipped: 4,
            clear_hp_percent: 100,
            ember_cleared: true,
            frost_cleared: true,
            ruin_cleared: true,
            elite_hunt_cleared: true,
            multi_trial_cleared: true,
            abyss_clear: true,
            triple_trial_cleared: true,
            elites_killed: 8,
            abyss_spawns_killed: 10,
            bosses_killed: 2,
            abyss_difficulty: true,
            crits: 25,
        };
        let unlocked = evaluate_achievements(veteran);
        // 两条"零条件"成就在同一份输入里和 CURSE MASTER/SHIELD BREAKER 互斥，单独验证。
        assert_eq!(
            unlocked.len(),
            Achievement::ALL.len() - 2,
            "除零条件成就外全部解锁"
        );
        for achievement in Achievement::ALL {
            if matches!(
                achievement,
                Achievement::ShieldlessClear | Achievement::NoCurseClear
            ) {
                continue;
            }
            assert!(unlocked.contains(&achievement), "{achievement:?} 未解锁");
            assert_eq!(Achievement::from_id(achievement.id()), Some(achievement));
        }
        assert!(
            evaluate_achievements(AchievementInput {
                cleared: true,
                shields_broken: 0,
                curses_equipped: 0,
                ..fresh
            })
            .contains(&Achievement::ShieldlessClear)
        );
        assert!(
            evaluate_achievements(AchievementInput {
                cleared: true,
                curses_equipped: 0,
                ..fresh
            })
            .contains(&Achievement::NoCurseClear)
        );
        // 已解锁计数。
        let profile = super::MetaProfile {
            achievements: vec!["boss_slayer".into(), "chain_ten".into()],
            ..Default::default()
        };
        assert_eq!(super::achievement_progress(&profile), "ACH 2/302");
        // 只有通关 + Hard 才给 HARD CLEAR。
        let normal_clear = AchievementInput {
            cleared: true,
            ..fresh
        };
        assert!(!evaluate_achievements(normal_clear).contains(&Achievement::HardClear));
        // 新成就各自有独立门槛（不互相误触发）。
        assert_eq!(
            evaluate_achievements(AchievementInput {
                endless: true,
                best_act: 6,
                ..fresh
            })
            .iter()
            .filter(|achievement| **achievement == Achievement::EndlessDeep)
            .count(),
            0,
            "第 6 幕还不够 ENDLESS DEEP（要第 7 幕）"
        );
        assert!(
            evaluate_achievements(AchievementInput {
                cleared: true,
                challenges: 2,
                ..fresh
            })
            .contains(&Achievement::ChallengeClear)
        );
        assert!(
            evaluate_achievements(AchievementInput {
                boss_kills: 5,
                ..fresh
            })
            .contains(&Achievement::BossHunter)
        );
        assert!(
            evaluate_achievements(AchievementInput {
                shields_broken: 6,
                ..fresh
            })
            .contains(&Achievement::ShieldBreaker)
        );
        // 新成就：事件/道具/诅咒/满血通关各有独立门槛。
        assert!(
            evaluate_achievements(AchievementInput {
                events_resolved: 4,
                ..fresh
            })
            .contains(&Achievement::EventMaster)
        );
        assert!(
            evaluate_achievements(AchievementInput {
                consumables_used: 5,
                ..fresh
            })
            .contains(&Achievement::Tinkerer)
        );
        assert!(
            evaluate_achievements(AchievementInput {
                curses_equipped: 2,
                ..fresh
            })
            .contains(&Achievement::CursedCollector)
        );
        assert!(
            evaluate_achievements(AchievementInput {
                cleared: true,
                clear_hp_percent: 80,
                ..fresh
            })
            .contains(&Achievement::Untouched)
        );
        assert!(
            !evaluate_achievements(AchievementInput {
                cleared: true,
                clear_hp_percent: 79,
                ..fresh
            })
            .contains(&Achievement::Untouched),
            "没到 80% 血线不给 UNTOUCHED"
        );
    }

    #[test]
    fn player_class_ids_labels_and_parse() {
        use super::PlayerClass;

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
        use super::{BRANCHES, BranchChoice, PlayerClass, class_branch_label, parse_branch};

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
        use super::ColorVision;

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

    #[test]
    fn challenge_choice_parses_and_dedups() {
        use super::ChallengeChoice;

        let choice = ChallengeChoice::parse(" glass_cannon , swarm ,glass_cannon,");
        assert_eq!(choice.0, vec!["glass_cannon", "swarm"]);
        assert!(choice.contains("swarm"));
        assert!(!choice.contains("frenzy"));
        assert_eq!(choice.len(), 2);
        assert!(ChallengeChoice::parse("").is_empty());
    }

    #[test]
    fn endless_depth_rewards_scale_linearly() {
        use super::{depth_loot_bonus, depth_reward_multiplier, endless_depth};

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
    fn profile_summary_lists_history_and_counts() {
        use super::{MetaProfile, RunRecord, profile_summary_text};
        let profile = MetaProfile {
            runs_started: 8,
            runs_cleared: 2,
            kills: 91,
            best_act: 12,
            best_wave: 4,
            embers: 166,
            boss_kills: 2,
            achievements: vec!["boss_slayer".into()],
            cleared_themes: vec!["EMBER".into(), "FROST".into()],
            history: vec![RunRecord {
                act: 12,
                wave: 4,
                kills: 96,
                cleared: false,
                score: 1564,
                class: "shade".into(),
                theme: "EMBER".into(),
                trials: 1,
            }],
            ..Default::default()
        };
        let text = profile_summary_text(&profile);
        assert!(text.starts_with("EMBER ECHO - RUN SUMMARY"));
        assert!(text.contains("RUNS 8   CLEARS 2   KILLS 91"));
        assert!(text.contains("BEST A12-W4   EMBERS 166   BOSSES 2"));
        assert!(text.contains("ACHIEVEMENTS 1/302"));
        assert!(text.contains("THEMES EMBER FROST"));
        assert!(text.contains("1. A12-W4  K96  shade EMBER T1  ENDED  1564"));
        assert!(text.is_ascii(), "分享文案必须 ASCII 可直接粘贴");
        // 空档案也有稳定输出。
        let empty = profile_summary_text(&MetaProfile::default());
        assert!(empty.contains("NO RUNS YET"));
    }

    #[test]
    fn event_option_preview_lists_mechanical_deltas() {
        use super::event_option_preview;
        assert_eq!(event_option_preview(0, 0, 0, 0, false, false, 0), "-");
        assert_eq!(
            event_option_preview(20, 2, 0, 10, false, false, 0),
            "HP -10  GOLD +20  POT +2"
        );
        assert_eq!(
            event_option_preview(0, 0, 10, 0, true, false, 0),
            "HP +10  EQUIP"
        );
        assert_eq!(
            event_option_preview(-15, 0, 0, 0, false, true, 1),
            "GOLD -15  STAT x1  AMBUSH"
        );
    }

    #[test]
    fn event_option_icons_prioritize_equipment_and_costs() {
        use super::event_option_icon;
        assert_eq!(event_option_icon(0, 0, 0, 0, true, false), "[EQ]");
        assert_eq!(event_option_icon(0, 0, 10, 5, false, false), "[HP-]");
        assert_eq!(event_option_icon(-10, 2, 0, 0, false, false), "[G-]");
        assert_eq!(event_option_icon(20, 0, 0, 0, false, false), "[G+]");
        assert_eq!(event_option_icon(0, 2, 0, 0, false, false), "[P+]");
        assert_eq!(event_option_icon(0, 0, 10, 0, false, false), "[HP+]");
        assert_eq!(event_option_icon(0, 0, 0, 0, false, true), "[!]");
        assert_eq!(event_option_icon(0, 0, 0, 0, false, false), "[?]");
    }

    #[test]
    fn elite_affix_aura_colors_are_distinct() {
        use super::EliteAffix;
        let all = [
            EliteAffix::Empowered,
            EliteAffix::Rallying,
            EliteAffix::Vital,
            EliteAffix::Swift,
            EliteAffix::Hardened,
            EliteAffix::Bloodthirsty,
            EliteAffix::Volatile,
            EliteAffix::Warded,
        ];
        let mut colors: Vec<(u32, u32, u32)> = all
            .iter()
            .map(|affix| {
                let (r, g, b) = affix.aura_rgb();
                (
                    (r * 1000.0) as u32,
                    (g * 1000.0) as u32,
                    (b * 1000.0) as u32,
                )
            })
            .collect();
        colors.sort_unstable();
        colors.dedup();
        assert_eq!(colors.len(), 8, "8 个词缀光环颜色应互不相同");
    }

    #[test]
    fn max_hit_achievement_uses_run_peak() {
        use super::{Achievement, AchievementInput, evaluate_achievements};
        let base = AchievementInput {
            best_act: 1,
            best_chain: 2,
            gold_earned: 10,
            max_hit: 20,
            ..base_input()
        };
        assert!(!evaluate_achievements(base).contains(&Achievement::MaxHit));
        assert!(
            evaluate_achievements(AchievementInput {
                max_hit: 130,
                ..base
            })
            .contains(&Achievement::MaxHit)
        );
        assert!(
            !evaluate_achievements(AchievementInput {
                max_hit: 119,
                ..base
            })
            .contains(&Achievement::MaxHit),
            "119 不达门槛"
        );
    }

    #[test]
    fn story_tags_follow_the_design_rules() {
        use super::{StoryKind, StoryTag, tag_for};
        assert_eq!(tag_for(StoryKind::BossKill, None, false), StoryTag::Pivotal);
        assert_eq!(tag_for(StoryKind::Down, None, false), StoryTag::Pivotal);
        assert_eq!(
            tag_for(StoryKind::EliteKill, None, false),
            StoryTag::Notable
        );
        assert_eq!(
            tag_for(StoryKind::Interrupt, None, false),
            StoryTag::Notable
        );
        assert_eq!(tag_for(StoryKind::Chain, Some(3), false), StoryTag::Notable);
        assert_eq!(tag_for(StoryKind::Chain, Some(2), false), StoryTag::Routine);
        assert_eq!(
            tag_for(StoryKind::Chain, Some(2), true),
            StoryTag::Notable,
            "首次连锁即使只有 2 也值得记"
        );
        assert_eq!(tag_for(StoryKind::Kill, None, false), StoryTag::Routine);
        assert_eq!(tag_for(StoryKind::Heal, Some(30), false), StoryTag::Routine);
    }

    #[test]
    fn story_ledger_trims_routine_before_pivotal() {
        use super::{
            STORY_MAX, StoryCause, StoryEvent, StoryKind, StoryLedger, StoryRef, StoryTag,
        };
        let mut ledger = StoryLedger::default();
        let actor = StoryRef::new("player", "你");
        let target = StoryRef::new("wolf", "狼");
        // 先塞满 Routine。
        for index in 0..STORY_MAX {
            ledger.push(StoryEvent::new(
                0,
                1,
                StoryKind::Kill,
                actor.clone(),
                target.clone(),
                None,
                Some(index as i32),
                false,
            ));
        }
        assert_eq!(ledger.events.len(), STORY_MAX);
        // 关键事件不应被裁剪。
        ledger.push(StoryEvent::new(
            0,
            1,
            StoryKind::Down,
            actor.clone(),
            target.clone(),
            None,
            None,
            false,
        ));
        assert_eq!(
            ledger.events.len(),
            STORY_MAX,
            "插入 Pivotal 时裁掉一条 Routine"
        );
        assert!(
            ledger
                .events
                .iter()
                .any(|event| event.tag == StoryTag::Pivotal),
            "Pivotal 必须保留"
        );
        // 关键度排序：Pivotal 优先。
        let highlights = ledger.highlights(3);
        assert_eq!(
            highlights.first().map(|event| event.tag),
            Some(StoryTag::Pivotal)
        );
        // 计数/存在性。
        assert!(ledger.has(StoryKind::Down));
        assert_eq!(ledger.count(StoryKind::Down), 1);
        // 带成因的事件可构造。
        let event = StoryEvent::new(
            3,
            2,
            StoryKind::Chain,
            actor,
            target,
            Some(StoryCause {
                id: "fire".to_string(),
                name: "火焰".to_string(),
            }),
            Some(4),
            false,
        );
        assert_eq!(event.tag, StoryTag::Notable);
        assert_eq!(
            event.cause.as_ref().map(|cause| cause.id.as_str()),
            Some("fire")
        );
    }

    #[test]
    fn chronicle_renders_boss_chain_and_death() {
        use super::{StoryCause, StoryEvent, StoryKind, StoryLedger, StoryRef};
        let mut ledger = StoryLedger::default();
        ledger.push(StoryEvent::new(
            4,
            1,
            StoryKind::Chain,
            StoryRef::new("player", "你"),
            StoryRef::new("wolves", "狼群"),
            None,
            Some(4),
            false,
        ));
        ledger.push(StoryEvent::new(
            4,
            2,
            StoryKind::BossKill,
            StoryRef::new("player", "你"),
            StoryRef::new("triad", "三王"),
            Some(StoryCause {
                id: "ember_burst".to_string(),
                name: "余烬爆裂".to_string(),
            }),
            None,
            false,
        ));
        ledger.push(StoryEvent::new(
            4,
            2,
            StoryKind::Down,
            StoryRef::new("triad", "三王"),
            StoryRef::new("player", "你"),
            None,
            None,
            false,
        ));
        let lines = ledger.chronicle();
        assert_eq!(lines.len(), 3, "三条关键事件各一句：{lines:?}");
        assert!(lines[0].contains("三王") && lines[0].contains("余烬爆裂"));
        assert!(lines.iter().any(|line| line.contains("4 连锁")));
        assert!(lines.iter().any(|line| line.contains("倒下")));
        // 不超过上限。
        assert!(lines.len() <= super::CHRONICLE_MAX_LINES);
    }

    #[test]
    fn chronicle_fills_stats_line_and_caps_lines() {
        use super::{StoryEvent, StoryKind, StoryLedger, StoryRef};
        let mut ledger = StoryLedger::default();
        for _ in 0..7 {
            ledger.push(StoryEvent::new(
                1,
                1,
                StoryKind::Kill,
                StoryRef::new("player", "你"),
                StoryRef::new("wolf", "狼"),
                None,
                None,
                false,
            ));
        }
        let lines = ledger.chronicle();
        assert!(
            lines.iter().any(|line| line.contains("击倒了 7 个敌人")),
            "{lines:?}"
        );
        assert!(lines.len() <= super::CHRONICLE_MAX_LINES);
        // 空账本：给一句保底。
        let empty = StoryLedger::default().chronicle();
        assert!(!empty.is_empty());
    }

    #[test]
    fn story_kind_ids_are_stable() {
        use super::StoryKind;
        assert_eq!(StoryKind::Kill.id(), "kill");
        assert_eq!(StoryKind::BossKill.id(), "boss_kill");
        assert_eq!(StoryKind::EliteKill.id(), "elite_kill");
        assert_eq!(StoryKind::Interrupt.id(), "interrupt");
        assert_eq!(StoryKind::Break.id(), "break");
        assert_eq!(StoryKind::Chain.id(), "chain");
        assert_eq!(StoryKind::Ignite.id(), "ignite");
        assert_eq!(StoryKind::Curse.id(), "curse");
        assert_eq!(StoryKind::Heal.id(), "heal");
        assert_eq!(StoryKind::Run.id(), "run");
        assert_eq!(StoryKind::Down.id(), "down");
    }

    #[test]
    fn profile_summary_includes_relics_and_daily() {
        use super::{DailyBest, MetaProfile, SeasonBest, profile_summary_text};
        let mut profile = MetaProfile::default();
        assert!(profile_summary_text(&profile).contains("RELICS 0/2"));
        assert!(profile_summary_text(&profile).contains("DAILY none"));
        profile.relics.push("templar_plate".to_string());
        profile.daily_best.push(DailyBest {
            date: "2026-12-06".to_string(),
            score: 1204,
            cleared: true,
        });
        profile.daily_streak = 3;
        let text = profile_summary_text(&profile);
        assert!(text.contains("RELICS 1/2 (templar_plate)"), "{text}");
        assert!(
            text.contains("DAILY 2026-12-06 1204 (CLEAR)  STREAK 3"),
            "{text}"
        );
        // 赛季记录不影响战绩卡本文（保持 ASCII 简洁）。
        profile.season_best = Some(SeasonBest {
            label: "SEASON 2026-12".to_string(),
            score: 1564,
            cleared: true,
        });
        let _ = profile_summary_text(&profile);
    }

    #[test]
    fn relic_collection_tracks_unique_drops() {
        use super::{MetaProfile, RELIC_IDS, record_relic, relic_line};
        let mut profile = MetaProfile::default();
        assert_eq!(relic_line(&profile), "RELICS 0/2");
        assert!(record_relic(&mut profile, RELIC_IDS[0]));
        assert!(!record_relic(&mut profile, RELIC_IDS[0]), "重复不重复计");
        assert!(
            !record_relic(&mut profile, "not_a_relic"),
            "非专用遗物不记录"
        );
        assert_eq!(relic_line(&profile), "RELICS 1/2 (templar_plate)");
        assert!(record_relic(&mut profile, RELIC_IDS[1]));
        assert_eq!(
            relic_line(&profile),
            "RELICS 2/2 (templar_plate,weaver_orb)"
        );
    }

    #[test]
    fn season_best_upsert_keeps_top_score_per_season() {
        use super::{MetaProfile, SeasonBest};
        let mut slot = None;
        assert!(SeasonBest::upsert(
            &mut slot,
            SeasonBest {
                label: "SEASON 2026-12".to_string(),
                score: 800,
                cleared: false,
            }
        ));
        assert!(!SeasonBest::upsert(
            &mut slot,
            SeasonBest {
                label: "SEASON 2026-12".to_string(),
                score: 500,
                cleared: true,
            }
        ));
        assert!(SeasonBest::upsert(
            &mut slot,
            SeasonBest {
                label: "SEASON 2026-12".to_string(),
                score: 1200,
                cleared: true,
            }
        ));
        assert_eq!(slot.as_ref().map(|best| best.score), Some(1200));
        // 新赛季覆盖旧赛季记录。
        assert!(SeasonBest::upsert(
            &mut slot,
            SeasonBest {
                label: "SEASON 2027-01".to_string(),
                score: 200,
                cleared: false,
            }
        ));
        assert_eq!(
            slot.as_ref().map(|best| best.label.as_str()),
            Some("SEASON 2027-01")
        );
        let profile = MetaProfile {
            season_best: slot,
            ..Default::default()
        };
        let best = profile.season_best.expect("有赛季记录");
        assert_eq!(best.score, 200);
    }

    #[test]
    fn season_combo_picks_two_distinct_challenges() {
        use super::{DAILY_CHALLENGE_POOL, season_combo, season_label, season_run, season_seed};
        // 同月稳定、相邻月不同种子。
        assert_eq!(season_seed(2026 * 12 + 11), season_seed(2026 * 12 + 11));
        assert_ne!(season_seed(2026 * 12 + 11), season_seed(2026 * 12));
        for month in 0..24 {
            let combo = season_combo(2026 * 12 + month);
            assert_ne!(combo[0], combo[1], "赛季两词条必须不同：{combo:?}");
            assert!(DAILY_CHALLENGE_POOL.contains(&combo[0]));
            assert!(DAILY_CHALLENGE_POOL.contains(&combo[1]));
        }
        assert_eq!(season_label(2026 * 12 + 11), "SEASON 2026-12");
        assert_eq!(season_label(2026 * 12), "SEASON 2026-01");
        let run = season_run(2026 * 12 + 11);
        assert_eq!(run.challenges.len(), 2);
        assert_eq!(run.seed, season_seed(2026 * 12 + 11));
    }

    #[test]
    fn daily_panel_suffix_shows_best_and_streak() {
        use super::{DailyBest, MetaProfile, daily_panel_suffix};
        assert!(!daily_panel_suffix(&MetaProfile::default()).is_some());
        let mut profile = MetaProfile {
            daily_streak: 3,
            ..Default::default()
        };
        assert_eq!(
            daily_panel_suffix(&profile).as_deref(),
            Some("STREAK 3"),
            "只有 streak 时只显示 streak"
        );
        profile.daily_best.push(DailyBest {
            date: "2026-12-06".to_string(),
            score: 1200,
            cleared: true,
        });
        assert_eq!(
            daily_panel_suffix(&profile).as_deref(),
            Some("DAILY 2026-12-06 1200 (CLEAR)  STREAK 3")
        );
        profile.daily_streak = 0;
        assert_eq!(
            daily_panel_suffix(&profile).as_deref(),
            Some("DAILY 2026-12-06 1200 (CLEAR)")
        );
    }

    #[test]
    fn daily_streak_counts_consecutive_days() {
        use super::{daily_streak_label, update_daily_streak};
        assert_eq!(update_daily_streak(0, None, 100), (1, 100), "首次");
        assert_eq!(
            update_daily_streak(1, Some(100), 100),
            (1, 100),
            "同日不重复"
        );
        assert_eq!(
            update_daily_streak(1, Some(100), 101),
            (2, 101),
            "连续第二天"
        );
        assert_eq!(update_daily_streak(5, Some(100), 102), (1, 102), "断档重置");
        assert_eq!(update_daily_streak(9, Some(1), 900), (1, 900), "断很久重置");
        assert_eq!(daily_streak_label(7), "STREAK 7");
    }

    #[test]
    fn daily_best_upsert_keeps_top_score_per_day() {
        use super::{DailyBest, daily_best_line};
        let mut entries: Vec<DailyBest> = Vec::new();
        assert!(DailyBest::upsert(
            &mut entries,
            DailyBest {
                date: "2026-12-06".to_string(),
                score: 900,
                cleared: true,
            }
        ));
        // 同日更低分不覆盖。
        assert!(!DailyBest::upsert(
            &mut entries,
            DailyBest {
                date: "2026-12-06".to_string(),
                score: 500,
                cleared: false,
            }
        ));
        // 同日更高分覆盖。
        assert!(DailyBest::upsert(
            &mut entries,
            DailyBest {
                date: "2026-12-06".to_string(),
                score: 1200,
                cleared: true,
            }
        ));
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].score, 1200);
        // 最多保留 7 天。
        for day in 1..=9 {
            DailyBest::upsert(
                &mut entries,
                DailyBest {
                    date: format!("2026-11-{day:02}"),
                    score: day as u32 * 100,
                    cleared: false,
                },
            );
        }
        assert_eq!(entries.len(), 7, "只保留最近 7 天");
        let profile = super::MetaProfile {
            daily_best: entries,
            ..Default::default()
        };
        let line = daily_best_line(&profile).expect("有记录");
        assert!(line.starts_with("DAILY BEST 2026-12-06  1200"), "{line}");
        assert!(!daily_best_line(&super::MetaProfile::default()).is_some());
    }

    #[test]
    fn daily_run_is_stable_and_date_labelled() {
        use super::{
            DAILY_CHALLENGE_POOL, daily_challenge, daily_date_label, daily_run, daily_seed,
        };
        assert_eq!(daily_date_label(0), "1970-01-01");
        assert_eq!(daily_date_label(20_454), "2026-01-01");
        assert_eq!(daily_date_label(20_651), "2026-07-17");
        assert_eq!(super::season_year_month(20_454), 2026 * 12, "2026-01");
        assert_eq!(super::season_year_month(20_651), 2026 * 12 + 6, "2026-07");
        // 同日同种子、相邻日不同种子。
        assert_eq!(daily_seed(20_454), daily_seed(20_454));
        assert_ne!(daily_seed(20_454), daily_seed(20_455));
        let run = daily_run(20_454);
        assert_eq!(run.label, "DAILY 2026-01-01");
        assert!(DAILY_CHALLENGE_POOL.contains(&run.challenge.as_str()));
        assert_eq!(daily_challenge(run.seed).len(), run.challenge.len());
        // 7 个种子覆盖整个池（不重复抽样）。
        let mut seen: Vec<&str> = (0..7)
            .map(|offset| daily_challenge(run.seed.wrapping_add(offset)))
            .collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), 7, "池里 7 个词条都应可被选中");
    }

    #[test]
    fn curse_tier_clamps_and_scales_rewards() {
        use super::{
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
        assert_eq!(super::curse_tier_loot_bonus(0), 0);
        assert_eq!(super::curse_tier_loot_bonus(2), 4);
        assert_eq!(super::curse_tier_loot_bonus(9), 6, "封顶 3 级");
    }

    #[test]
    fn affix_reference_lists_eight_with_effects() {
        use super::affix_reference;
        let rows = affix_reference();
        assert_eq!(rows.len(), 8, "基础 5 + 深层 3");
        assert_eq!(rows[0].0, "EMPOWERED");
        assert_eq!(rows[5].0, "BLOODTHIRSTY");
        assert!(rows[5].1.contains("STR+2"), "嗜血效果：{}", rows[5].1);
        // 深层 3 个都标注 (DEEP)，基础 5 个不标注。
        for (label, detail) in rows.iter().take(5) {
            assert!(!detail.contains("DEEP"), "{label} 不应标注 DEEP：{detail}");
        }
        for (label, detail) in rows.iter().skip(5) {
            assert!(detail.contains("DEEP"), "{label} 应标注 DEEP：{detail}");
        }
    }

    #[test]
    fn bestiary_tier_covers_bosses_elites_and_normals() {
        use super::{BESTIARY_IDS, BestiaryTier, bestiary_tier};
        assert_eq!(bestiary_tier("wolf"), BestiaryTier::Normal);
        assert_eq!(bestiary_tier("wolf_elite"), BestiaryTier::Elite);
        assert_eq!(bestiary_tier("ember_warlord"), BestiaryTier::Boss);
        assert_eq!(bestiary_tier("ember_sovereign"), BestiaryTier::Boss);
        let bosses = BESTIARY_IDS
            .iter()
            .filter(|id| bestiary_tier(id) == BestiaryTier::Boss)
            .count();
        let elites = BESTIARY_IDS
            .iter()
            .filter(|id| bestiary_tier(id) == BestiaryTier::Elite)
            .count();
        assert_eq!(bosses, 9, "9 个 Boss");
        assert_eq!(elites, 11, "11 个精英");
        assert_eq!(BestiaryTier::Normal.tag(), "N");
        assert_eq!(BestiaryTier::Elite.tag(), "E");
        assert_eq!(BestiaryTier::Boss.tag(), "B");
    }

    #[test]
    fn bestiary_panel_lists_locked_and_unlocked_entries() {
        use super::{BESTIARY_IDS, MetaProfile, bestiary_label, bestiary_panel_lines};
        assert_eq!(bestiary_label("goblin_archer"), "GOBLIN ARCHER");
        assert_eq!(bestiary_label("wolf"), "WOLF");
        let mut profile = MetaProfile::default();
        let locked = bestiary_panel_lines(&profile);
        // 进度 1 + 条目 28 + AFFIXES 表头 1 + 8 条词缀 + 关闭提示 1。
        assert_eq!(
            locked.len(),
            BESTIARY_IDS.len() + 11,
            "进度 + 条目 + 词缀速查 + 关闭提示"
        );
        assert_eq!(locked[0], "BESTIARY 0/29");
        assert!(
            locked[1..=BESTIARY_IDS.len()]
                .iter()
                .all(|line| line == "???")
        );
        assert_eq!(locked.last().map(String::as_str), Some("B CLOSE"));
        profile.bestiary.push("wolf".to_string());
        let partial = bestiary_panel_lines(&profile);
        assert_eq!(partial[1], "WOLF [N] -", "没有幕次记录时显示 -");
        assert_eq!(partial[0], "BESTIARY 1/29");
        assert_eq!(partial[2], "???");
    }

    #[test]
    fn mastery_line_lists_all_classes_in_fixed_order() {
        use super::{MetaProfile, RunRecord, mastery_line};
        let record = |class: &str, cleared: bool| RunRecord {
            act: 5,
            wave: 6,
            kills: 20,
            cleared,
            score: 500,
            class: class.to_string(),
            theme: String::new(),
            trials: 0,
        };
        let profile = MetaProfile {
            history: vec![
                record("pyromancer", true),
                record("pyromancer", true),
                record("monk", true),
            ],
            ..Default::default()
        };
        let line = mastery_line(&profile);
        assert!(line.starts_with("MASTERY "), "前缀固定：{line}");
        assert!(line.contains("P 2"), "法师 2 级：{line}");
        assert!(line.contains("MO 1"), "武僧 1 级：{line}");
        assert!(line.contains("WA 0"), "守卫 0 级：{line}");
        assert!(line.contains("WL 0"), "术士 0 级：{line}");
    }

    #[test]
    fn class_mastery_counts_cleared_runs_per_class() {
        use super::{
            CLASS_MASTERY_MAX, MetaProfile, PlayerClass, RunRecord, class_mastery, mastery_scaled,
        };
        let record = |class: &str, cleared: bool| RunRecord {
            act: 3,
            wave: 6,
            kills: 10,
            cleared,
            score: 100,
            class: class.to_string(),
            theme: String::new(),
            trials: 0,
        };
        let profile = MetaProfile {
            history: vec![
                record("pyromancer", true),
                record("pyromancer", false),
                record("pyromancer", true),
                record("warden", true),
            ],
            ..Default::default()
        };
        assert_eq!(class_mastery(&profile, PlayerClass::Pyromancer), 2);
        assert_eq!(class_mastery(&profile, PlayerClass::Warden), 1);
        assert_eq!(class_mastery(&profile, PlayerClass::Monk), 0);
        assert_eq!(mastery_scaled(16, 4, 0), 16);
        assert_eq!(mastery_scaled(16, 4, 2), 24);
        // 精通等级封顶。
        let many = MetaProfile {
            history: (0..9).map(|_| record("shade", true)).collect(),
            ..Default::default()
        };
        assert_eq!(class_mastery(&many, PlayerClass::Shade), CLASS_MASTERY_MAX);
        assert_eq!(CLASS_MASTERY_MAX, 5, "精通上限为 5 级");
    }

    #[test]
    fn event_flags_are_idempotent() {
        use super::{MetaProfile, has_event_flag, set_event_flag};
        let mut profile = MetaProfile::default();
        assert!(!has_event_flag(&profile, "vow"));
        assert!(set_event_flag(&mut profile, "vow"), "首次写入返回 true");
        assert!(!set_event_flag(&mut profile, "vow"), "重复写入返回 false");
        assert!(has_event_flag(&profile, "vow"));
        assert_eq!(profile.event_flags.len(), 1);
    }

    #[test]
    fn bestiary_records_only_known_enemies_once() {
        use super::{BESTIARY_IDS, MetaProfile, bestiary_progress, record_bestiary};
        let mut profile = MetaProfile::default();
        assert_eq!(bestiary_progress(&profile), "BESTIARY 0/29");
        let added = record_bestiary(
            &mut profile,
            &[
                "wolf".to_string(),
                "wolf".to_string(),
                "training_dummy".to_string(),
                "player_pyromancer".to_string(),
            ],
            3,
        );
        assert_eq!(added, 1, "同一敌人只记一次，且忽略非图鉴 id");
        assert_eq!(
            profile.bestiary_acts.get("wolf"),
            Some(&3),
            "记录首次出没幕次"
        );
        assert_eq!(bestiary_progress(&profile), "BESTIARY 1/29");
        let all: Vec<String> = BESTIARY_IDS.iter().map(ToString::to_string).collect();
        let added = record_bestiary(&mut profile, &all, 7);
        assert_eq!(added, BESTIARY_IDS.len() - 1);
        assert_eq!(
            bestiary_progress(&profile),
            format!("BESTIARY {}/{}", BESTIARY_IDS.len(), BESTIARY_IDS.len())
        );
    }

    #[test]
    fn audio_settings_volume_and_labels() {
        use super::AudioSettings;
        let base = AudioSettings::default();
        assert_eq!(base.label(), "SFX 100%");
        let louder = base.volume_up();
        assert!((louder.volume - 1.0).abs() < 1e-6, "音量封顶 1.0");
        let down = base.volume_down().volume_down();
        assert!((down.volume - 0.8).abs() < 1e-6);
        assert_eq!(down.label(), "SFX 80%");
        assert!(down.toggled().muted);
        assert!((down.toggled().volume - 0.8).abs() < 1e-6, "静音保留音量");
    }

    #[test]
    fn result_export_contains_run_facts() {
        use super::{ArenaState, BattleStats, MetaProfile, result_export_text};
        let arena = ArenaState {
            act: 12,
            act_count: 12,
            wave: 5,
            cleared: false,
            failed: true,
            theme: "RUIN".to_string(),
            ..ArenaState::default()
        };
        let stats = BattleStats {
            kills: 42,
            damage_to_enemies: 900,
            crits: 3,
            best_chain: 9,
            gold_earned: 120,
            damage_taken: 340,
            events_resolved: 2,
            consumables_used: 1,
            shields_broken: 1,
            elites_killed: 4,
            abyss_spawns_killed: 6,
            boss_kills_run: 1,
            ..BattleStats::default()
        };
        let text = result_export_text(
            &arena,
            &stats,
            "abyss",
            "RUIN",
            2,
            "shade/umbra",
            754,
            &MetaProfile {
                best_act: 20,
                best_wave: 6,
                ..Default::default()
            },
        );
        assert!(text.starts_with("EMBER ECHO - RUN CARD"));
        assert!(text.contains("DEFEATED  A12/12  W5  RUIN ABYSS"));
        assert!(text.contains("KILLS 42"));
        assert!(text.contains("ELITES 4  SPAWNS 6  BOSSES 1  TRIALS 2"));
        assert!(text.contains("DEPTH 7"));
        assert!(text.contains("CLASS shade/umbra  TIME 12:34  ACH 0/302"));
        assert!(text.contains("RUNS 0  CLEARS 0  BOSSES 0  EMBERS 0"));
        assert!(text.contains("BEST A20-W6"));
        assert!(text.is_ascii(), "导出卡应为 ASCII");
    }

    #[test]
    fn event_tones_classify_benefit_and_cost() {
        use super::EventTone;
        assert_eq!(EventTone::classify(20, 0, 0, 0, false), EventTone::Good);
        assert_eq!(EventTone::classify(0, 0, 0, 10, false), EventTone::Bad);
        assert_eq!(EventTone::classify(-12, 0, 0, 0, false), EventTone::Bad);
        assert_eq!(
            EventTone::classify(20, 2, 0, 10, false),
            EventTone::Mixed,
            "有得有失"
        );
        assert_eq!(EventTone::classify(0, 0, 0, 0, false), EventTone::Neutral);
    }

    #[test]
    fn run_history_keeps_top_five_by_score() {
        use super::{MetaProfile, RunRecord, record_run};
        let mut profile = MetaProfile::default();
        for (act, wave, kills) in [
            (3, 6, 20),
            (1, 2, 5),
            (5, 6, 40),
            (4, 3, 15),
            (2, 6, 9),
            (6, 1, 3),
        ] {
            let record = RunRecord {
                act,
                wave,
                kills,
                cleared: false,
                score: RunRecord::score_for(act, wave, kills),
                ..Default::default()
            };
            record_run(&mut profile, record);
        }
        assert_eq!(profile.history.len(), 5, "最多保留 5 局");
        assert_eq!(profile.history[0].score, RunRecord::score_for(6, 1, 3));
        assert!(
            profile
                .history
                .windows(2)
                .all(|pair| pair[0].score >= pair[1].score),
            "历史应按分数降序：{:?}",
            profile.history
        );
        assert_eq!(RunRecord::score_for(4, 3, 15), 445);
        // 旧档案（没有 history 字段）反序列化不报错（`#[serde(default)]` 用默认值补齐）。
        let mut legacy_json = serde_json::to_value(MetaProfile {
            runs_started: 2,
            ..Default::default()
        })
        .expect("serialize");
        if let Some(object) = legacy_json.as_object_mut() {
            object.remove("history");
        }
        let legacy: MetaProfile = serde_json::from_value(legacy_json).expect("legacy");
        assert!(legacy.history.is_empty());
        assert_eq!(legacy.runs_started, 2);
    }

    #[test]
    fn iso_projection_round_trips_and_orders_depth() {
        use super::{ISO_TILE_H, ISO_TILE_W, TilePos, tile_to_world, world_to_tile};
        use bevy::prelude::Vec2;

        for tile in [
            TilePos::new(0, 0),
            TilePos::new(1, 0),
            TilePos::new(0, 1),
            TilePos::new(5, 3),
            TilePos::new(-2, 4),
        ] {
            let world = tile_to_world(tile);
            assert_eq!(world_to_tile(world), tile, "tile {tile:?} world {world:?}");
        }

        assert_eq!(tile_to_world(TilePos::new(0, 0)), Vec2::ZERO);
        assert_eq!(
            tile_to_world(TilePos::new(1, 0)),
            Vec2::new(ISO_TILE_W * 0.5, -ISO_TILE_H * 0.5)
        );
        assert_eq!(
            tile_to_world(TilePos::new(0, 1)),
            Vec2::new(-ISO_TILE_W * 0.5, -ISO_TILE_H * 0.5)
        );
        // x+y 越大越靠前（世界 y 越小）。
        assert!(
            tile_to_world(TilePos::new(2, 2)).y < tile_to_world(TilePos::new(1, 1)).y,
            "等距深度应随 x+y 增加"
        );
    }
}
