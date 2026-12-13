//! 技能快捷栏配置（10 格 id 表 + 运行时投影）。
//!
//! 负责：10 格主动槽的 id 表、按职业/分支的默认 preset、换装校验，以及
//! [`EquippedSkills`]（配置组件）与 [`ActiveSkills`]（槽位 → 天赋实例）两个共享类型。
//! 不负责：投影系统本身（`app-sim` 的 `sync_active_skills`，issue #54 第 2 步）、
//! 技能书面板（第 3 步）与存档迁移（第 4 步）。
//!
//! 技能 id 用字符串而不是 `talent::TalentId`：`app-core` 只依赖 `bevy` + `spatial`，
//! 不依赖 `talent` 领域 crate；字符串与 `data/talents/{id}.talent.scn.json` 的
//! `meta.id` 一一对应，loader 按同一 id 解析成 `ScenePatch`。

use bevy::prelude::*;
use serde::{Deserialize, Deserializer, Serialize};

use super::{BranchInfo, PlayerClass};

/// 主动技能槽位数（键位 `1-9/0`；反应技走 `SPACE`，不占槽）。
pub const MAX_ACTIVE_SKILLS: usize = 10;

/// 技能能否放进主动槽。
///
/// `app-core` 不依赖 `talent` crate，这里只放两态镜像；调用方从
/// `talent::TalentKind` 映射：`Instant` / `Channel` → [`SkillKind::Active`]，
/// `Reaction` → [`SkillKind::Reaction`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillKind {
    /// 主动技，可施放、可进快捷栏。
    Active,
    /// 反应技，只走反应窗口。
    Reaction,
}

/// 换装被拒的原因（技能书直接展示）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquipError {
    /// 槽位下标越界。
    SlotOutOfRange,
    /// 同一技能已装在别的槽。
    Duplicate,
    /// 反应技不占主动槽。
    Reaction,
}

/// 玩家的主动技能配置：固定 10 个槽，`None` = 空槽（合法）。
///
/// 字段私有：只能通过 [`SkillLoadout::equip`] / [`SkillLoadout::clear`] 修改，
/// 保证"无重复、无反应技"的不变量（重复 id 会让等级/冷却错配到两个槽）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct SkillLoadout {
    slots: [Option<String>; MAX_ACTIVE_SKILLS],
}

/// 反序列化也走归一：手改或旧档里的重复 id / 空串 / 超长表在读入时就清掉，
/// 不能靠 `derive` 绕过 [`SkillLoadout::equip`] 的不变量。
///
/// 反应技与未知 id 需要技能目录才能判定，由读档侧用
/// [`SkillLoadout::from_slots_checked`] 过滤；这里只做与数据无关的结构归一。
impl<'de> Deserialize<'de> for SkillLoadout {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct Raw {
            #[serde(default)]
            slots: Vec<Option<String>>,
        }
        let raw = Raw::deserialize(deserializer)?;
        Ok(Self::from_slots(raw.slots))
    }
}

impl SkillLoadout {
    /// 空配置（10 个空槽）。
    pub fn new() -> Self {
        Self::default()
    }

    /// 指定槽位的技能 id（空槽或越界返回 `None`）。
    pub fn slot(&self, index: usize) -> Option<&str> {
        self.slots.get(index).and_then(Option::as_deref)
    }

    /// 全部槽位（按 HUD 顺序渲染；空槽也算合法项）。
    pub fn slots(&self) -> &[Option<String>; MAX_ACTIVE_SKILLS] {
        &self.slots
    }

    /// 从外部槽位表重建配置（存档迁移用；槽位顺序与 [`Self::slots`] 一致）。
    ///
    /// 保证不变量：最多 `MAX_ACTIVE_SKILLS` 格，跳过空串与重复 id（重复会让
    /// 等级/冷却错配到两个槽）。反应技与未知 id 的判定需要技能目录：读档侧用
    /// [`Self::from_slots_checked`] 传目录判据，不要在这里猜。
    pub fn from_slots(slots: impl IntoIterator<Item = Option<String>>) -> Self {
        Self::from_slots_checked(slots, |_| true)
    }

    /// 从外部槽位表重建配置，并只保留 `is_active` 认可的 id。
    ///
    /// 读档校验用：`is_active` 由调用方按技能目录给出（存在且不是反应技），
    /// 因此 reaction 与未知 id 都会被丢弃，重复 id 只保留先出现的那一格。
    pub fn from_slots_checked(
        slots: impl IntoIterator<Item = Option<String>>,
        is_active: impl Fn(&str) -> bool,
    ) -> Self {
        let mut loadout = Self::new();
        for (index, slot) in slots.into_iter().take(MAX_ACTIVE_SKILLS).enumerate() {
            let Some(id) = slot else { continue };
            if id.is_empty() || !is_active(&id) || loadout.contains(&id) {
                continue;
            }
            loadout.slots[index] = Some(id);
        }
        loadout
    }

    /// 已装备的技能 id（跳过空槽）。
    pub fn equipped(&self) -> impl Iterator<Item = &str> {
        self.slots.iter().filter_map(Option::as_deref)
    }

    /// 是否已装备某技能。
    pub fn contains(&self, skill: &str) -> bool {
        self.equipped().any(|equipped| equipped == skill)
    }

    /// 把技能放进指定槽（覆盖槽内原内容）。
    ///
    /// # Errors
    ///
    /// 槽位越界（[`EquipError::SlotOutOfRange`]）、技能已装在别的槽
    /// （[`EquipError::Duplicate`]）、或技能是反应技（[`EquipError::Reaction`]）时拒绝。
    pub fn equip(&mut self, slot: usize, skill: &str, kind: SkillKind) -> Result<(), EquipError> {
        if slot >= MAX_ACTIVE_SKILLS {
            return Err(EquipError::SlotOutOfRange);
        }
        if kind == SkillKind::Reaction {
            return Err(EquipError::Reaction);
        }
        // 同一槽原位重放是幂等的；装在别的槽才算重复。
        let duplicated = self
            .slots
            .iter()
            .enumerate()
            .any(|(index, equipped)| index != slot && equipped.as_deref() == Some(skill));
        if duplicated {
            return Err(EquipError::Duplicate);
        }
        self.slots[slot] = Some(skill.to_string());
        Ok(())
    }

    /// 清空槽位，返回原内容（移除已装备技能）。
    pub fn clear(&mut self, slot: usize) -> Option<String> {
        self.slots.get_mut(slot)?.take()
    }
}

/// 玩家当前装备的 10 格主动技能配置（组件）。
///
/// 运行时由默认 preset（`app-sim` 的 `init_skill_loadout`）与技能书（#54 第 3 步）写入；
/// `app-sim` 的 `sync_active_skills` 把它投影成 [`ActiveSkills`]，输入与 HUD 都读投影结果，
/// 保证"按 1 号键放的就是 HUD 1 号格"。
#[derive(Component, Debug, Clone, Default, PartialEq, Eq)]
pub struct EquippedSkills(pub SkillLoadout);

impl EquippedSkills {
    /// 包一份配置。
    pub fn new(loadout: SkillLoadout) -> Self {
        Self(loadout)
    }

    /// 只读配置。
    pub fn loadout(&self) -> &SkillLoadout {
        &self.0
    }
}

/// 主动技能投影：槽位下标 → 天赋实例实体（`None` = 空槽 / 实例尚未解析）。
///
/// 由 `app-sim` 的 `sync_active_skills` 维护：按 [`SkillLoadout`] 的技能 id 在
/// `TalentList` 里找实例。反应技不占主动槽，因此永远不会出现在这里。
#[derive(Component, Debug, Clone, Copy)]
pub struct ActiveSkills([Option<Entity>; MAX_ACTIVE_SKILLS]);

impl ActiveSkills {
    /// 用整张槽位表构造。
    pub fn new(slots: [Option<Entity>; MAX_ACTIVE_SKILLS]) -> Self {
        Self(slots)
    }

    /// 指定槽位的天赋实例（空槽或越界返回 `None`）。
    pub fn slot(&self, index: usize) -> Option<Entity> {
        self.0.get(index).copied().flatten()
    }

    /// 整张槽位表（HUD 按顺序渲染；空槽也算合法项）。
    pub fn slots(&self) -> &[Option<Entity>; MAX_ACTIVE_SKILLS] {
        &self.0
    }

    /// 整体替换槽位表（投影系统用）。
    pub fn set_slots(&mut self, slots: [Option<Entity>; MAX_ACTIVE_SKILLS]) {
        self.0 = slots;
    }

    /// 已装备的实例（跳过空槽）。
    pub fn equipped(&self) -> impl Iterator<Item = Entity> + '_ {
        self.0.iter().filter_map(|slot| *slot)
    }

    /// 是否一个槽都没填。
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }
}

impl Default for ActiveSkills {
    fn default() -> Self {
        Self([None; MAX_ACTIVE_SKILLS])
    }
}

/// 技能书右侧技能池的分区（顺序即 UI 从左到右）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillPoolGroup {
    /// 职业核心主动技。
    Core,
    /// 跨职业通用主动技（战吼/猛踹/熔岩步）。
    Common,
    /// 当前分支的签名天赋。
    Branch,
    /// 反应技（只能走 `SPACE`，不进主动槽）。
    Reaction,
}

/// 全部技能池分区（UI 渲染顺序）。
pub const SKILL_POOL_GROUPS: [SkillPoolGroup; 4] = [
    SkillPoolGroup::Core,
    SkillPoolGroup::Common,
    SkillPoolGroup::Branch,
    SkillPoolGroup::Reaction,
];

impl SkillPoolGroup {
    /// 分区标题（HUD 文案，英文）。
    pub fn label(self) -> &'static str {
        match self {
            SkillPoolGroup::Core => "CORE",
            SkillPoolGroup::Common => "COMMON",
            SkillPoolGroup::Branch => "BRANCH",
            SkillPoolGroup::Reaction => "REACTION",
        }
    }

    /// 分区下标（`SKILL_POOL_GROUPS` 里的位置）。
    pub fn index(self) -> usize {
        match self {
            SkillPoolGroup::Core => 0,
            SkillPoolGroup::Common => 1,
            SkillPoolGroup::Branch => 2,
            SkillPoolGroup::Reaction => 3,
        }
    }
}

/// 跨职业通用主动技（各职业默认 preset 都带，归入 [`SkillPoolGroup::Common`]）。
pub const COMMON_SKILL_IDS: [&str; 3] = ["warcry", "trample", "magma_step"];

/// 技能池分区：反应技 > 当前分支签名 > 通用 > 核心。
///
/// 分支签名用 [`BranchInfo::talents`] 判定（EMBER 有 `ember_burst` + `oil_flask`），
/// 比 `meta.branch` 更精确——核心技能的数据分支字段也写着默认分支。
pub fn skill_pool_group(id: &str, kind: SkillKind, branch: &BranchInfo) -> SkillPoolGroup {
    if kind == SkillKind::Reaction {
        SkillPoolGroup::Reaction
    } else if branch.talents.contains(&id) {
        SkillPoolGroup::Branch
    } else if COMMON_SKILL_IDS.contains(&id) {
        SkillPoolGroup::Common
    } else {
        SkillPoolGroup::Core
    }
}

/// 档案里技能配置的键：`{class}:{branch}`（`branch` 用 0 起的稳定序号）。
pub fn loadout_key(class: PlayerClass, branch: usize) -> String {
    format!("{}:{branch}", class.id())
}

/// 槽位 → 按键标签：`0..=8` → `1`..`9`，`9` → `0`，越界 `-`。
pub fn skill_slot_key(index: usize) -> String {
    match index {
        0..=8 => (index + 1).to_string(),
        9 => "0".to_string(),
        _ => "-".to_string(),
    }
}

/// 该职业的默认基础主动技（不含分支签名；顺序即默认槽位顺序）。
fn class_actives(class: PlayerClass) -> &'static [&'static str] {
    match class {
        PlayerClass::Pyromancer => &[
            "spark",
            "fireball",
            "ignite",
            "detonate",
            "scorch",
            "meteor",
            "conflagration",
            "warcry",
            "magma_step",
        ],
        PlayerClass::Warden => &[
            "cleave",
            "shield_slam",
            "charge",
            "trample",
            "warcry",
            "magma_step",
        ],
        PlayerClass::Ranger => &[
            "quick_shot",
            "aimed_shot",
            "hunter_mark",
            "trample",
            "warcry",
            "magma_step",
        ],
        PlayerClass::Monk => &[
            "jab",
            "roundhouse",
            "flurry",
            "warcry",
            "trample",
            "magma_step",
        ],
        PlayerClass::Priest => &[
            "smite",
            "mend",
            "judgement",
            "curse",
            "warcry",
            "magma_step",
        ],
        PlayerClass::Warlock => &[
            "hex_bolt",
            "drain_life",
            "plague",
            "curse",
            "smite",
            "magma_step",
        ],
        PlayerClass::Shade => &[
            "shadow_slash",
            "throwing_fan",
            "smoke_veil",
            "venom_strike",
            "assassinate",
            "magma_step",
        ],
    }
}

/// 默认 preset：职业基础主动 + 当前分支签名（`BranchInfo::talents[0]`）。
///
/// 不塞满：不足 10 条时空槽合法。`oil_flask`（EMBER 第二条签名）、`intercept`
/// 等留在技能池里，由技能书换装（issue #54 第 3 步）。
/// `branch` 越界时 clamp 到最后一个分支，与 [`super::BranchChoice::resolve`] 同口径。
pub fn default_loadout(class: PlayerClass, branch: usize) -> SkillLoadout {
    let branches = class.branches();
    let branch = &branches[branch.min(branches.len() - 1)];
    let mut loadout = SkillLoadout::new();
    let ids = class_actives(class)
        .iter()
        .copied()
        .chain(branch.talents.first().copied())
        .collect::<Vec<_>>();
    // 数据表若超过 10 条，`.take()` 会静默截断分支签名；debug 构建直接暴露。
    debug_assert!(
        ids.len() <= MAX_ACTIVE_SKILLS,
        "{} 的默认 preset {} 条，超过 {MAX_ACTIVE_SKILLS} 格",
        class.label(),
        ids.len()
    );
    for (slot, id) in ids.iter().take(MAX_ACTIVE_SKILLS).enumerate() {
        loadout.slots[slot] = Some((*id).to_string());
    }
    loadout
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 读 `data/talents/`：全部技能 id + 其中 `kind: reaction` 的 id。
    fn talent_data() -> (Vec<String>, Vec<String>) {
        let dir = crate::data_dir().join("talents");
        let mut all = Vec::new();
        let mut reactions = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("data/talents 应可读") {
            let path = entry.expect("目录项应可读").path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let raw = std::fs::read_to_string(&path).expect("天赋文件应可读");
            let json: serde_json::Value = serde_json::from_str(&raw).expect("天赋 JSON 应合法");
            let id = json["meta"]["id"]
                .as_str()
                .expect("天赋 meta.id 应为字符串")
                .to_string();
            let reaction = json["scenes"].as_array().is_some_and(|scenes| {
                scenes
                    .iter()
                    .any(|scene| scene["kind"].as_str() == Some("reaction"))
            });
            if reaction {
                reactions.push(id.clone());
            }
            all.push(id);
        }
        (all, reactions)
    }

    /// 读 `data/npcs/player_*.npc.scn.json` 的技能书（技能池）。
    fn talent_book(class: PlayerClass) -> Vec<String> {
        let path = crate::data_dir()
            .join("npcs")
            .join(format!("{}.npc.scn.json", class.npc_id()));
        let raw = std::fs::read_to_string(&path).expect("NPC 文件应可读");
        let json: serde_json::Value = serde_json::from_str(&raw).expect("NPC JSON 应合法");
        json["scenes"]
            .as_array()
            .expect("scenes 应为数组")
            .iter()
            .filter_map(|scene| scene.get("talent_book"))
            .flat_map(|book| {
                book["talents"]
                    .as_array()
                    .expect("talent_book.talents 应为数组")
                    .iter()
                    .map(|id| id.as_str().expect("技能 id 应为字符串").to_string())
            })
            .collect()
    }

    #[test]
    fn default_loadouts_are_valid_for_every_class_branch() {
        let (all_ids, reactions) = talent_data();
        assert!(
            reactions.contains(&"intercept".to_string()),
            "数据里应能识别出反应技"
        );
        for class in PlayerClass::ALL {
            let book = talent_book(class);
            for branch in 0..3 {
                let info = class.branches()[branch];
                let loadout = default_loadout(class, branch);
                let ids: Vec<&str> = loadout.equipped().collect();
                let expected = class_actives(class).len() + 1;
                assert!(
                    expected <= MAX_ACTIVE_SKILLS,
                    "{} 的默认 preset {} 条，超过上限 {MAX_ACTIVE_SKILLS}",
                    class.label(),
                    expected
                );
                assert_eq!(
                    ids.len(),
                    expected,
                    "{} / {} 默认 {} 条，期望 {}（基础 {} + 分支签名）",
                    class.label(),
                    info.id,
                    ids.len(),
                    expected,
                    class_actives(class).len()
                );
                for (index, &id) in ids.iter().enumerate() {
                    assert!(
                        !ids[..index].contains(&id),
                        "{} / {} 默认重复装备 {id}",
                        class.label(),
                        info.id
                    );
                    assert!(
                        !reactions.iter().any(|reaction| reaction.as_str() == id),
                        "{} / {} 默认装了反应技 {id}",
                        class.label(),
                        info.id
                    );
                    assert!(
                        all_ids.iter().any(|known| known.as_str() == id),
                        "{} / {} 默认技能 {id} 没有 data/talents 资产",
                        class.label(),
                        info.id
                    );
                    assert!(
                        book.iter().any(|pool| pool.as_str() == id) || info.talents.contains(&id),
                        "{} / {} 默认技能 {id} 不在该职业技能表",
                        class.label(),
                        info.id
                    );
                }
                assert!(
                    loadout.contains(info.talents[0]),
                    "{} / {} 默认缺分支签名 {}",
                    class.label(),
                    info.id,
                    info.talents[0]
                );
            }
        }
    }

    #[test]
    fn pyromancer_ember_default_is_full_and_pool_skills_stay_out() {
        let loadout = default_loadout(PlayerClass::Pyromancer, 0);
        let ids: Vec<&str> = loadout.equipped().collect();
        assert_eq!(
            ids,
            [
                "spark",
                "fireball",
                "ignite",
                "detonate",
                "scorch",
                "meteor",
                "conflagration",
                "warcry",
                "magma_step",
                "ember_burst",
            ],
            "法师 EMBER 默认应恰好 10 格且签名在最后一格"
        );
        assert!(!loadout.contains("oil_flask"), "oil_flask 进池不进槽");
        assert!(!loadout.contains("intercept"), "反应技不占主动槽");
        // 越界分支 clamp 到最后一个（与 BranchChoice::resolve 一致）。
        assert_eq!(
            default_loadout(PlayerClass::Pyromancer, 99),
            default_loadout(PlayerClass::Pyromancer, 2)
        );
    }

    #[test]
    fn equip_rejects_duplicate_reaction_and_bad_slot() {
        let mut loadout = SkillLoadout::new();
        assert_eq!(loadout.equip(0, "spark", SkillKind::Active), Ok(()));
        assert_eq!(
            loadout.equip(1, "spark", SkillKind::Active),
            Err(EquipError::Duplicate),
            "同一技能不能占两个槽"
        );
        assert_eq!(
            loadout.equip(0, "spark", SkillKind::Active),
            Ok(()),
            "同槽原位重放是幂等的"
        );
        assert_eq!(
            loadout.equip(2, "intercept", SkillKind::Reaction),
            Err(EquipError::Reaction),
            "反应技不能进主动槽"
        );
        assert_eq!(
            loadout.equip(MAX_ACTIVE_SKILLS, "spark", SkillKind::Active),
            Err(EquipError::SlotOutOfRange)
        );
        // 空槽合法；清除后可再装。
        assert_eq!(loadout.slot(3), None);
        assert_eq!(loadout.clear(0), Some("spark".to_string()));
        assert_eq!(loadout.slot(0), None);
        assert_eq!(loadout.equip(1, "spark", SkillKind::Active), Ok(()));
    }

    #[test]
    fn from_slots_rebuilds_invariants() {
        let slots = [
            Some("spark".to_string()),
            None,
            Some("spark".to_string()),
            Some(String::new()),
            Some("intercept".to_string()),
        ];
        let loadout = SkillLoadout::from_slots(slots);
        assert_eq!(loadout.slot(0), Some("spark"));
        assert_eq!(loadout.slot(1), None, "空槽保持为空");
        assert_eq!(loadout.slot(2), None, "重复 id 不应占第二个槽");
        assert_eq!(loadout.slot(3), None, "空串不写入");
        assert_eq!(loadout.slot(4), Some("intercept"), "id 原样保留");

        // 超过 10 格直接截断，不 panic。
        let many = (0..12).map(|index| Some(format!("skill_{index}")));
        assert_eq!(
            SkillLoadout::from_slots(many).equipped().count(),
            MAX_ACTIVE_SKILLS
        );
    }

    /// 反序列化不再绕过不变量：手改存档里的重复 id / 空串在读入时就清掉。
    #[test]
    fn deserialized_loadout_drops_duplicates_and_empty() {
        let json = r#"{"slots":["spark","spark","",null,"fireball"]}"#;
        let loadout: SkillLoadout = serde_json::from_str(json).expect("槽位表应可解析");
        assert_eq!(loadout.slot(0), Some("spark"));
        assert_eq!(loadout.slot(1), None, "重复 id 只保留先出现的一格");
        assert_eq!(loadout.slot(2), None, "空串视为空槽");
        assert_eq!(loadout.slot(3), None, "null 是合法空槽");
        assert_eq!(loadout.slot(4), Some("fireball"), "清洗不移动槽位顺序");
    }

    /// 读档侧按技能目录判据过滤：反应技不能进主动槽。
    #[test]
    fn checked_from_slots_drops_reaction_ids() {
        let (all, reactions) = talent_data();
        let is_active = |id: &str| {
            all.iter().any(|known| known.as_str() == id)
                && !reactions.iter().any(|reaction| reaction.as_str() == id)
        };
        assert!(
            reactions.iter().any(|reaction| reaction == "intercept"),
            "数据里应能识别出反应技"
        );
        let loadout = SkillLoadout::from_slots_checked(
            [Some("spark".to_string()), Some("intercept".to_string())],
            is_active,
        );
        assert_eq!(loadout.slot(0), Some("spark"));
        assert_eq!(loadout.slot(1), None, "反应技不能占主动槽");
    }

    /// 读档侧按技能目录判据过滤：目录里没有的 id 直接丢弃。
    #[test]
    fn checked_from_slots_drops_unknown_ids() {
        let (all, _) = talent_data();
        let is_active = |id: &str| all.iter().any(|known| known.as_str() == id);
        let loadout = SkillLoadout::from_slots_checked(
            [Some("no_such_skill".to_string()), Some("spark".to_string())],
            is_active,
        );
        assert_eq!(loadout.slot(0), None, "未知 id 不写入");
        assert_eq!(loadout.slot(1), Some("spark"));
    }

    #[test]
    fn active_skills_projection_accessors() {
        let mut world = World::new();
        let fire = world.spawn_empty().id();
        let ice = world.spawn_empty().id();

        let empty = ActiveSkills::default();
        assert!(empty.is_empty(), "默认投影应为 10 个空槽");
        assert_eq!(empty.slot(0), None);
        assert_eq!(empty.slot(MAX_ACTIVE_SKILLS), None, "越界不 panic");
        assert_eq!(empty.equipped().count(), 0);

        let mut slots = [None; MAX_ACTIVE_SKILLS];
        slots[0] = Some(fire);
        slots[MAX_ACTIVE_SKILLS - 1] = Some(ice);
        let mut active = ActiveSkills::new(slots);
        assert!(!active.is_empty());
        assert_eq!(active.slot(0), Some(fire));
        assert_eq!(active.slot(9), Some(ice));
        assert_eq!(active.slot(5), None, "中间空槽是合法项");
        assert_eq!(active.equipped().collect::<Vec<_>>(), vec![fire, ice]);

        // 投影系统整体替换槽位表。
        let mut replacement = [None; MAX_ACTIVE_SKILLS];
        replacement[3] = Some(fire);
        active.set_slots(replacement);
        assert_eq!(active.slot(0), None);
        assert_eq!(active.slot(3), Some(fire));
        assert_eq!(active.equipped().collect::<Vec<_>>(), vec![fire]);
    }

    #[test]
    fn equipped_skills_wraps_loadout() {
        let mut loadout = SkillLoadout::new();
        assert_eq!(loadout.equip(0, "spark", SkillKind::Active), Ok(()));
        let equipped = EquippedSkills::new(loadout);
        assert_eq!(equipped.loadout().slot(0), Some("spark"));
        assert_eq!(EquippedSkills::default(), EquippedSkills::default());
    }
}
