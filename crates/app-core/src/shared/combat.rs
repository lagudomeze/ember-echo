//! 战斗统计、连击、战斗日志与表现层调度 Set。

use std::collections::VecDeque;

use bevy::prelude::*;
use spatial::TilePos;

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

#[cfg(test)]
mod tests {
    use crate::{COMBO_WINDOW_SECS, ComboState};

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
}
