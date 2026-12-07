//! 故事层 · 因果账本接线（设计稿 `docs/design/故事层切片-v1.md` 步骤 2）。
//!
//! 只做**观测**：读已有 `UnitDefeated` 消息，把击杀/阵亡翻译成 `app_core::StoryEvent`
//! 写入 `StoryLedger` 资源。**不改任何战斗数值、不写日志、不影响 HUD**；
//! `chronicle()`（步骤 3）与结算页接线仍等 #9 定位决策。

pub use app_core::{
    ArenaState, ComboState, StoryCause, StoryEvent, StoryKind, StoryLedger, StoryRef, UnitDefeated,
};
use bevy::prelude::*;
use combat_rules::combat::cast::CastInterrupted;

/// 玩家在账本里的引用（稳定 id `player`）。
fn player_ref() -> StoryRef {
    StoryRef::new("player", "你")
}

/// 把 `UnitDefeated` 翻译成账本条目：
/// - `hostile == false` → 玩家倒地（`Down`，Pivotal）；
/// - `hostile == true` → 击杀，按 `boss` / `elite` 升级 `BossKill` / `EliteKill`。
///
/// `first_of_kind` 由账本自身判断（本局首次该类事件 → Notable 候选）。
fn record_story_events(
    mut defeated: MessageReader<UnitDefeated>,
    mut interrupts: MessageReader<CastInterrupted>,
    combo: Option<Res<ComboState>>,
    mut last_chain: Local<u32>,
    arena: Res<ArenaState>,
    mut ledger: ResMut<StoryLedger>,
    names: Query<(Option<&Name>, Has<app_core::Player>)>,
) {
    // 玩家打断敌方前摇：`CastInterrupted.actor` 是被打断者；玩家打断才记。
    for event in interrupts.read() {
        let Ok((name, is_player)) = names.get(event.actor) else {
            continue;
        };
        if is_player {
            // 玩家自己被打断不入账（`Down` 已覆盖失败叙事）。
            continue;
        }
        let name = name.map_or_else(|| "Enemy".to_string(), |name| name.as_str().to_string());
        let first = !ledger.has(StoryKind::Interrupt);
        ledger.push(StoryEvent::new(
            arena.act.saturating_sub(1),
            arena.wave,
            StoryKind::Interrupt,
            player_ref(),
            StoryRef::new("enemy", name),
            None,
            None,
            first,
        ));
    }
    // 连锁：ComboState 只在连击数**上升**时入账一次（避免每帧写账本）。
    if let Some(combo) = combo.as_deref() {
        let count = combo.count;
        if count > *last_chain && count >= 3 {
            let first = !ledger.has(StoryKind::Chain);
            ledger.push(StoryEvent::new(
                arena.act.saturating_sub(1),
                arena.wave,
                StoryKind::Chain,
                player_ref(),
                StoryRef::new("enemies", "敌群"),
                None,
                Some(i32::try_from(count).unwrap_or(i32::MAX)),
                first,
            ));
        }
        *last_chain = count;
    }
    for event in defeated.read() {
        let (kind, actor, target) = if event.hostile {
            let kind = if event.boss {
                StoryKind::BossKill
            } else if event.elite {
                StoryKind::EliteKill
            } else {
                StoryKind::Kill
            };
            (
                kind,
                player_ref(),
                StoryRef::new(event.npc.clone(), event.name.clone()),
            )
        } else {
            (
                StoryKind::Down,
                StoryRef::new("unknown", "未知"),
                StoryRef::new("player", event.name.clone()),
            )
        };
        let first = !ledger.has(kind);
        // 击杀成因暂时留空：步骤 4 再接"最后一击来自哪个技能/元素"。
        let cause: Option<StoryCause> = None;
        ledger.push(StoryEvent::new(
            arena.act.saturating_sub(1),
            arena.wave,
            kind,
            actor,
            target,
            cause,
            None,
            first,
        ));
    }
}

/// 故事层插件：初始化账本资源并注册观测系统。
///
/// 只被 `ArenaPlugin` 组合；headless / 窗口版行为一致（都是空操作级别的记账）。
pub struct StoryPlugin;

impl Plugin for StoryPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<StoryLedger>()
            .add_systems(Update, record_story_events);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 空 App：只装消息、账本与观测系统（不装相机/资产）。
    fn story_app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.add_message::<UnitDefeated>();
        app.add_message::<CastInterrupted>();
        app.init_resource::<ArenaState>();
        app.init_resource::<StoryLedger>();
        app.add_systems(Update, record_story_events);
        app
    }

    fn defeat(npc: &str, name: &str, boss: bool, elite: bool, hostile: bool) -> UnitDefeated {
        UnitDefeated {
            unit: Entity::PLACEHOLDER,
            pos: spatial::TilePos::new(1, 1),
            hostile,
            boss,
            elite,
            name: name.to_string(),
            npc: npc.to_string(),
        }
    }

    #[test]
    fn records_kill_boss_elite_and_down() {
        let mut app = story_app();
        app.world_mut().resource_mut::<ArenaState>().act = 3;
        app.world_mut().resource_mut::<ArenaState>().wave = 2;
        app.world_mut()
            .write_message(defeat("wolf", "Wolf", false, false, true));
        app.update();
        app.world_mut()
            .write_message(defeat("wolf_elite", "Elite Wolf", false, true, true));
        app.update();
        app.world_mut()
            .write_message(defeat("triad", "TRIAD", true, false, true));
        app.update();
        app.world_mut().write_message(defeat(
            "player_pyromancer",
            "PYROMANCER",
            false,
            false,
            false,
        ));
        app.update();

        let ledger = app.world().resource::<StoryLedger>();
        assert_eq!(ledger.count(StoryKind::Kill), 1);
        assert_eq!(ledger.count(StoryKind::EliteKill), 1);
        assert_eq!(ledger.count(StoryKind::BossKill), 1);
        assert_eq!(ledger.count(StoryKind::Down), 1);
        assert_eq!(ledger.events.len(), 4);
        // 幕号是 0 起、波次 1 起。
        let first = ledger.events.first().expect("至少一条账本记录");
        assert_eq!((first.act, first.wave), (2, 2), "act 3 → 0 起是 2");
        // 击杀目标名可读。
        assert!(
            ledger
                .events
                .iter()
                .any(|event| event.target.name == "Wolf")
        );
        // 玩家倒地是 Pivotal。
        assert!(ledger.events.iter().any(|event| {
            event.kind == StoryKind::Down && event.tag == app_core::StoryTag::Pivotal
        }));
    }

    #[test]
    fn records_enemy_interrupt_and_chain_spikes() {
        use talent::InterruptClass;

        let mut app = story_app();
        app.insert_resource(ComboState::default());
        // 一个敌人实体 + 一个玩家实体：打断敌人要入账，打断玩家不入账。
        let enemy = app.world_mut().spawn(Name::new("ASH PRIEST")).id();
        let player = app.world_mut().spawn(Name::new("PYROMANCER")).id();
        app.world_mut().entity_mut(player).insert(app_core::Player);
        app.update();
        app.world_mut().write_message(CastInterrupted {
            actor: enemy,
            talent: Entity::PLACEHOLDER,
            class: InterruptClass::Physical,
        });
        app.world_mut().write_message(CastInterrupted {
            actor: player,
            talent: Entity::PLACEHOLDER,
            class: InterruptClass::Physical,
        });
        app.update();
        {
            let ledger = app.world().resource::<StoryLedger>();
            assert_eq!(ledger.count(StoryKind::Interrupt), 1, "只记玩家打断敌人");
            assert!(
                ledger
                    .events
                    .iter()
                    .any(|event| event.target.name == "ASH PRIEST")
            );
        }
        // 连锁≥3 只在上升时记一次；回落到 1 再升到 5 会再记一次（不同数值）。
        {
            let mut combo = app.world_mut().resource_mut::<ComboState>();
            combo.count = 2;
        }
        app.update();
        assert_eq!(
            app.world()
                .resource::<StoryLedger>()
                .count(StoryKind::Chain),
            0,
            "2 连锁不记"
        );
        {
            let mut combo = app.world_mut().resource_mut::<ComboState>();
            combo.count = 4;
        }
        app.update();
        assert_eq!(
            app.world()
                .resource::<StoryLedger>()
                .count(StoryKind::Chain),
            1
        );
        // 同一连击不重复记账。
        app.update();
        assert_eq!(
            app.world()
                .resource::<StoryLedger>()
                .count(StoryKind::Chain),
            1,
            "未上升不重复记账"
        );
    }

    #[test]
    fn empty_ledger_when_no_events() {
        let app = story_app();
        assert_eq!(app.world().resource::<StoryLedger>().events.len(), 0);
    }
}
