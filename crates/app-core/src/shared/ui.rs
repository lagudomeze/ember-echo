//! 表现层通用 UI 状态、标记组件与精英词缀。

use bevy::prelude::*;

/// 玩家标记（app 本地；玩法权威状态仍来自 content 组件）。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Player;

/// HUD 指针捕获标记：指针悬停在该节点（或其后代）上时，世界指针输入必须被吞掉。
///
/// 由 `app-hud` 打在可交互/模态 HUD 根节点上，`app-sim` 的 `PointerState` 据此得出
/// "指针在 UI 上"（Bevy 0.20 的 `Interaction` 已废弃，仓库统一走 picking 的 `Hovered`）。
/// 单独放一个标记是为了让 `app-sim` 不必依赖 HUD crate，也不会把世界实体的悬停误判成 UI。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct UiPointerBlocker;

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

/// 玩家手动暂停状态（Esc）——HUD 显示 `PAUSED` 覆盖层用；只读镜像。
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct UserPaused(pub bool);

/// `P`：打开/关闭跨局档案与成就面板（HUD 只读展示，不暂停战斗）。
#[derive(Message, Debug, Clone, Copy)]
pub struct ToggleProfile;

/// `B`：图鉴面板开关（只读，不暂停）。
#[derive(bevy::prelude::Message, Debug, Default, Clone, Copy)]
pub struct ToggleBestiary;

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

#[cfg(test)]
mod tests {
    #[test]
    fn elite_affix_aura_colors_are_distinct() {
        use crate::EliteAffix;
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
    fn audio_settings_volume_and_labels() {
        use crate::AudioSettings;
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
}
