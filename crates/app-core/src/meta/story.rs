//! 故事层 · 因果账本（设计稿 §2/§3）。
//!
//! 只做**纯数据 + 纯函数**：不接 ECS、不读日志、不改任何战斗数值。
//! 接线（`StoryLedger` 资源 + 记账系统 + `chronicle()`）等 #9 定位决策后按
//! `docs/design/故事层切片-v1.md` §7 的步骤 2–4 推进。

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

#[cfg(test)]
mod tests {
    #[test]
    fn story_tags_follow_the_design_rules() {
        use crate::{StoryKind, StoryTag, tag_for};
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
        use crate::{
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
        use crate::{StoryCause, StoryEvent, StoryKind, StoryLedger, StoryRef};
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
        assert!(lines.len() <= crate::CHRONICLE_MAX_LINES);
    }

    #[test]
    fn chronicle_fills_stats_line_and_caps_lines() {
        use crate::{StoryEvent, StoryKind, StoryLedger, StoryRef};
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
        assert!(lines.len() <= crate::CHRONICLE_MAX_LINES);
        // 空账本：给一句保底。
        let empty = StoryLedger::default().chronicle();
        assert!(!empty.is_empty());
    }

    #[test]
    fn story_kind_ids_are_stable() {
        use crate::StoryKind;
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
}
