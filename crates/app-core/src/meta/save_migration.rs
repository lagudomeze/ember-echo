//! 单局存档迁移与兼容校验（#54 第 4 步）。
//!
//! 负责：旧档 `talent_levels` → `skill_levels` 的 best-effort 映射，以及
//! `class` / `branch` 与当前局不匹配时的拒绝载入。
//! 不负责：文件 I/O 与 ECS（在 `app-sim` 的 `scene::meta`）。
//!
//! 错误是值：不匹配返回 [`SaveReject`]，由调用方转成可读提示，不 panic。

use std::collections::BTreeMap;

use crate::{PlayerClass, RunSave};

/// 存档拒绝载入的原因（`Display` 直接给玩家看）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveReject {
    /// 存档职业与当前职业不同。
    Class { saved: String, current: String },
    /// 存档分支与当前分支不同。
    Branch { saved: String, current: String },
}

impl std::fmt::Display for SaveReject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveReject::Class { saved, current } => {
                write!(f, "class mismatch (save: {saved}, current: {current})")
            }
            SaveReject::Branch { saved, current } => {
                write!(f, "branch mismatch (save: {saved}, current: {current})")
            }
        }
    }
}

impl std::error::Error for SaveReject {}

impl RunSave {
    /// 迁移前的旧档：没有职业/分支信息。
    ///
    /// 旧档走 best-effort 映射（等级按位置对到当前技能书），不做职业校验。
    pub fn is_legacy(&self) -> bool {
        self.class.is_empty() && self.branch.is_empty()
    }

    /// 校验存档与当前局职业/分支是否一致；旧档放行（best-effort 映射）。
    ///
    /// # Errors
    ///
    /// 存档记录了职业/分支但与当前局不同，返回 [`SaveReject`]。调用方应拒绝载入
    /// 并提示玩家，而不是静默套用到另一个职业/分支上。
    pub fn check_identity(&self, class: PlayerClass, branch: usize) -> Result<(), SaveReject> {
        if self.is_legacy() {
            return Ok(());
        }
        if self.class != class.id() {
            return Err(SaveReject::Class {
                saved: self.class.clone(),
                current: class.id().to_string(),
            });
        }
        let branches = class.branches();
        // 与 `BranchChoice::resolve` 同口径：越界 clamp 到最后一个分支。
        let current = branches.get(branch).unwrap_or(&branches[0]).id;
        if self.branch != current {
            return Err(SaveReject::Branch {
                saved: self.branch.clone(),
                current: current.to_string(),
            });
        }
        Ok(())
    }

    /// 技能 id → 等级的最终值。
    ///
    /// 新档直接读 `skill_levels`；旧档没有技能 id，只能把 `talent_levels`
    /// 按"当前技能书顺序"逐位映射，保证不丢档。任一来源为空时返回空表。
    pub fn resolved_skill_levels(&self, learned_ids: &[String]) -> BTreeMap<String, u8> {
        if !self.skill_levels.is_empty() {
            return self.skill_levels.clone();
        }
        learned_ids
            .iter()
            .zip(self.talent_levels.iter())
            .map(|(id, level)| (id.clone(), (*level).max(1)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 迁移前的旧档 JSON：没有 class / branch / active_skills / skill_levels。
    const LEGACY_JSON: &str = r#"{
        "map_id": "forest_clearing",
        "act": 1,
        "wave": 3,
        "gold": 12,
        "player_hp": 40,
        "talent_levels": [2, 3, 1]
    }"#;

    fn legacy_save() -> RunSave {
        serde_json::from_str(LEGACY_JSON).expect("旧档应可解析")
    }

    fn learned_ids() -> Vec<String> {
        ["spark", "fireball", "ignite", "meteor"]
            .iter()
            .map(|id| (*id).to_string())
            .collect()
    }

    #[test]
    fn legacy_save_maps_talent_levels_by_position() {
        let save = legacy_save();
        assert!(save.is_legacy(), "缺 class/branch 应识别为旧档");
        assert!(
            save.active_skills.iter().flatten().next().is_none(),
            "旧档没有配置"
        );
        assert!(save.skill_levels.is_empty(), "旧档没有技能 id 等级");
        // 旧档不做职业校验：换职业也能读，只是按位置映射等级。
        assert_eq!(save.check_identity(PlayerClass::Warden, 2), Ok(()));

        let levels = save.resolved_skill_levels(&learned_ids());
        assert_eq!(levels.get("spark"), Some(&2));
        assert_eq!(levels.get("fireball"), Some(&3));
        assert_eq!(levels.get("ignite"), Some(&1));
        assert_eq!(
            levels.len(),
            3,
            "按位置映射：当前技能书比旧档长时，多出的技能不给等级"
        );
    }

    #[test]
    fn matching_identity_prefers_skill_levels() {
        let mut save = legacy_save();
        save.class = PlayerClass::Pyromancer.id().to_string();
        save.branch = PlayerClass::Pyromancer.branches()[0].id.to_string();
        save.skill_levels.insert("spark".to_string(), 5);
        save.skill_levels.insert("meteor".to_string(), 2);

        assert!(!save.is_legacy());
        assert_eq!(save.check_identity(PlayerClass::Pyromancer, 0), Ok(()));

        let levels = save.resolved_skill_levels(&learned_ids());
        assert_eq!(
            levels.get("spark"),
            Some(&5),
            "新档以 skill_levels 为准，不再按位置猜"
        );
        assert_eq!(levels.get("meteor"), Some(&2));
        assert_eq!(
            levels.get("fireball"),
            None,
            "旧 talent_levels 不覆盖新档缺失的技能"
        );
        assert_eq!(levels.len(), 2);
    }

    #[test]
    fn mismatched_class_or_branch_is_rejected_with_message() {
        let mut save = legacy_save();
        save.class = PlayerClass::Priest.id().to_string();
        save.branch = PlayerClass::Priest.branches()[0].id.to_string();

        let class_reject = save
            .check_identity(PlayerClass::Pyromancer, 0)
            .expect_err("职业不同应拒绝");
        assert_eq!(
            class_reject,
            SaveReject::Class {
                saved: "priest".to_string(),
                current: "pyromancer".to_string(),
            }
        );
        let message = class_reject.to_string();
        assert!(
            message.contains("priest") && message.contains("pyromancer"),
            "提示应同时给出存档与当前职业：{message}"
        );

        // 职业相同、分支不同 → 分支拒绝。
        let branch_reject = save
            .check_identity(PlayerClass::Priest, 1)
            .expect_err("分支不同应拒绝");
        assert!(matches!(branch_reject, SaveReject::Branch { .. }));
        let message = branch_reject.to_string();
        assert!(
            message.contains(save.branch.as_str()) && message.contains("current"),
            "提示应给出存档分支：{message}"
        );
    }
}
