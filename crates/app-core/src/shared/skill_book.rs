//! 技能书面板（#54 第 3 步）的共享状态与点击意图。
//!
//! 负责：面板开关、当前选中槽、最后一条提示，以及 HUD → `app-sim` 的点击消息。
//! 不负责：换装规则（见 [`crate::SkillLoadout`]）与面板渲染（`app-hud`）。
//!
//! 分工：HUD 只把点击翻译成 [`SkillBookAction`]；真正改配置、写档案的是 `app-sim`。
//! 这样 HUD 保持"只读玩法状态"的约束，规则也只有一处。

use bevy::prelude::*;

/// 技能书面板运行时状态（`app-sim` 维护，HUD 只读渲染）。
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct SkillBookState {
    /// 面板是否打开。
    pub open: bool,
    /// 左侧当前选中的槽（点击技能池时放入这一格）。
    pub selected: Option<usize>,
    /// 最后一条操作提示（"选了哪格 / 为什么被拒"），HUD 原样显示。
    pub message: String,
}

impl SkillBookState {
    /// 面板是否打开。
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// 最后一条提示。
    pub fn hint(&self) -> &str {
        &self.message
    }
}

/// `B`：开关技能书（`app-sim` 判定当前是否允许打开）。
#[derive(Message, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ToggleSkillBook;

/// 面板点击意图（HUD 只翻译点击，不直接改配置）。
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub enum SkillBookAction {
    /// 选中左侧某个槽；再次点击同一个槽 = 清空它。
    SelectSlot(usize),
    /// 点击右侧技能池条目：放入选中槽；已装备则从快捷栏移除。
    PickSkill(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_state_is_closed_and_empty() {
        let state = SkillBookState::default();
        assert!(!state.is_open());
        assert_eq!(state.selected, None);
        assert!(state.hint().is_empty());
    }

    #[test]
    fn actions_are_distinguishable() {
        assert_ne!(
            SkillBookAction::SelectSlot(1),
            SkillBookAction::PickSkill("spark".to_string())
        );
        assert_eq!(
            SkillBookAction::PickSkill("spark".to_string()),
            SkillBookAction::PickSkill("spark".to_string())
        );
    }
}
