//! 天赋书：角色学会的技能 + 等级 + 冷却。
//!
//! **关键划线**：技能等级是运行时状态（存档数据），资产只提供曲线。
//! 升级只改这里，不触发任何资产加载。

use bevy::asset::Handle;
use bevy::prelude::*;
use bevy::scene::ScenePatch;

use crate::combat::talent_defs::Talents;

/// 一条已学会的技能。
#[derive(Debug, Clone)]
pub struct TalentEntry {
    pub handle: Handle<ScenePatch>,
    /// 运行时等级（1..=max_level）。
    pub level: u8,
    /// 剩余冷却（秒）。
    pub cooldown_remaining: f32,
    /// `level >= react.unlock_level` 的缓存，由 `sync_react_ready_system` / 升级系统重算。
    pub react_ready: bool,
}

/// 角色学会的技能列表。
#[derive(Component, Debug, Clone, Default)]
pub struct TalentBook {
    pub entries: Vec<TalentEntry>,
}

impl TalentBook {
    pub fn new(entries: Vec<TalentEntry>) -> Self {
        Self { entries }
    }

    /// 从天赋句柄列表创建（全部 1 级、无冷却）。
    pub fn from_handles(handles: impl IntoIterator<Item = Handle<ScenePatch>>) -> Self {
        Self {
            entries: handles
                .into_iter()
                .map(|handle| TalentEntry {
                    handle,
                    level: 1,
                    cooldown_remaining: 0.0,
                    react_ready: false,
                })
                .collect(),
        }
    }

    pub fn entry(&self, handle: &Handle<ScenePatch>) -> Option<&TalentEntry> {
        self.entries
            .iter()
            .find(|entry| entry.handle.id() == handle.id())
    }

    pub fn entry_mut(&mut self, handle: &Handle<ScenePatch>) -> Option<&mut TalentEntry> {
        self.entries
            .iter_mut()
            .find(|entry| entry.handle.id() == handle.id())
    }

    /// 学会一条技能（已会则不变），返回其索引。
    pub fn learn(&mut self, handle: Handle<ScenePatch>) -> usize {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.handle.id() == handle.id())
        {
            return index;
        }
        self.entries.push(TalentEntry {
            handle,
            level: 1,
            cooldown_remaining: 0.0,
            react_ready: false,
        });
        self.entries.len() - 1
    }

    /// 所有 `react_ready` 的条目（反应窗口只扫描这些）。
    pub fn reaction_entries(&self) -> impl Iterator<Item = &TalentEntry> {
        self.entries
            .iter()
            .filter(|entry| entry.react_ready && entry.cooldown_remaining <= 0.0)
    }
}

/// 升级一条技能。只写 `TalentBook`，**不重载资产**。
#[derive(Message, Debug, Clone)]
pub struct TalentLevelUp {
    pub actor: Entity,
    pub talent: Handle<ScenePatch>,
    /// 升几级（默认界面一次 1 级）。
    pub levels: u8,
}

/// 升级系统：等级夹到定义实体的 max_level，并重算 `react_ready` 缓存。
pub fn talent_level_up_system(
    mut upgrades: MessageReader<TalentLevelUp>,
    talents: Talents,
    mut books: Query<&mut TalentBook>,
) {
    for upgrade in upgrades.read() {
        let Some(parts) = talents.get(&upgrade.talent) else {
            continue;
        };
        let Ok(mut book) = books.get_mut(upgrade.actor) else {
            continue;
        };
        let Some(entry) = book.entry_mut(&upgrade.talent) else {
            continue;
        };
        entry.level = (entry.level + upgrade.levels).min(parts.max_level());
        entry.react_ready = parts.react_at(entry.level).is_some();
    }
}

/// 同步反应解锁缓存（新学会/新生成的技能书、数据后加载）。
///
/// 不在每次施法时判断等级：这里把 `react_ready` 缓存好，`react_system` 只读布尔。
pub fn sync_react_ready_system(
    talents: Talents,
    mut books: Query<&mut TalentBook, Changed<TalentBook>>,
) {
    for mut book in &mut books {
        for entry in &mut book.entries {
            // `react_at` 返回的引用挂在临时的 `parts` 视图上，这里只取布尔值。
            let ready = talents
                .get(&entry.handle)
                .is_some_and(|parts| parts.react_at(entry.level).is_some());
            if entry.react_ready != ready {
                entry.react_ready = ready;
            }
        }
    }
}
