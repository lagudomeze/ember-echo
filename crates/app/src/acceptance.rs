//! 端到端验收脚本（`--headless --acceptance`）。
//!
//! 用真实 App（与窗口版同一套逻辑系统）按顺序驱动**与玩家输入相同的意图消息**，
//! 在每一步之后断言世界状态；全绿退出码 0，有失败项退出码 1 并打印明细。
//!
//! 覆盖链路：场景就绪 → 移动 → 施法 → 火焰瓶 → 陷阱 → 药水 →
//! 清波奖励 → 波间商店 → 幕间事件。渲染/HUD 由截图基线与 `--perf` 覆盖。

use bevy::prelude::*;
use combat::Health;
use combat_rules::combat::surface::Surface;
use resource::{Current, PoolView};
use spatial::Footprint;

use crate::gameplay::{
    EventChoice, MoveRequest, PlaceTrap, PlayerCastIntent, RewardChoiceRequest, ShopChoice,
    ThrowFireFlask, Trap, UsePotion,
};
use crate::headless::{RunSetup, build_app};
use crate::scene::SceneReady;
use app_core::{
    Consumables, EventOffer, Gold, Potions, RewardOffer, RewardOption, ShopItem, ShopOffer,
};

/// 单条验收结果。
#[derive(Debug, Clone)]
pub struct AcceptanceCheck {
    pub name: &'static str,
    pub passed: bool,
    pub detail: String,
}

/// 一次验收的完整报告。
#[derive(Debug, Default, Clone)]
pub struct AcceptanceReport {
    pub checks: Vec<AcceptanceCheck>,
}

impl AcceptanceReport {
    fn record(&mut self, name: &'static str, passed: bool, detail: String) {
        self.checks.push(AcceptanceCheck {
            name,
            passed,
            detail,
        });
    }

    /// 是否全部通过。
    pub fn passed(&self) -> bool {
        self.checks.iter().all(|check| check.passed)
    }
}

/// 推进固定帧数（每个 update 在 FixedTimesteps(1) 下恰好走一个固定步）。
fn advance(app: &mut App, frames: u32) {
    for _ in 0..frames {
        app.update();
    }
}

/// 有上限地推进直到条件成立，返回是否成立。
fn advance_until(app: &mut App, frames: u32, mut condition: impl FnMut(&mut App) -> bool) -> bool {
    for _ in 0..frames {
        app.update();
        if condition(app) {
            return true;
        }
    }
    false
}

fn player_entity(app: &mut App) -> Option<Entity> {
    let mut query = app
        .world_mut()
        .query_filtered::<Entity, With<crate::Player>>();
    query.iter(app.world()).next()
}

fn player_pos(app: &mut App, player: Entity) -> Option<spatial::TilePos> {
    app.world().get::<Footprint>(player).map(|fp| fp.origin)
}

/// 清掉场上全部敌人（资源类验收步骤前调用，保证回血/金币断言不受偶发伤害影响）。
fn clear_enemies(app: &mut App) {
    let entities: Vec<Entity> = {
        let mut query = app
            .world_mut()
            .query_filtered::<Entity, With<crate::scene::Enemy>>();
        query.iter(app.world()).collect()
    };
    for entity in entities {
        app.world_mut().entity_mut(entity).despawn();
    }
}
fn player_health(app: &mut App, player: Entity) -> Option<(i64, i64)> {
    let mut query = app
        .world_mut()
        .query_filtered::<PoolView<Health>, With<crate::Player>>();
    let view = query.iter(app.world()).next()?;
    let _ = player;
    Some((view.current().to_f32() as i64, view.max().to_f32() as i64))
}

fn set_health(app: &mut App, value: i32) {
    let mut query = app
        .world_mut()
        .query_filtered::<&mut Current<Health>, With<crate::Player>>();
    if let Some(mut current) = query.iter_mut(app.world_mut()).next() {
        *current.mut_current() = value::Milli::from_int(value);
    }
}

/// 跑完整验收脚本。
#[expect(
    clippy::too_many_lines,
    reason = "验收脚本按玩家操作顺序线性展开，拆函数反而看不出链路顺序"
)]
pub fn run_acceptance() -> AcceptanceReport {
    let mut report = AcceptanceReport::default();
    let mut app = build_app(&RunSetup::default());

    // ① 场景就绪 + 玩家/敌人生成。
    let ready = advance_until(&mut app, 600, |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = player_entity(&mut app);
    report.record(
        "scene_ready",
        ready && player.is_some(),
        format!("ready={ready} player={player:?}"),
    );
    let Some(player) = player else {
        return report;
    };
    advance(&mut app, 10);
    let start_pos = player_pos(&mut app, player).unwrap_or_default();

    // ② 移动：发与键盘相同的 MoveRequest。
    app.world_mut().write_message(MoveRequest {
        actor: player,
        dir: spatial::TilePos::new(1, 0),
    });
    advance(&mut app, 20);
    let moved_pos = player_pos(&mut app, player).unwrap_or_default();
    report.record(
        "move_request_moves_player",
        moved_pos != start_pos,
        format!("{start_pos:?} -> {moved_pos:?}"),
    );

    // ③ 施法：槽 0（法师火花）应进入冷却/累计施法次数。
    let casts_before = app.world().resource::<app_core::BattleStats>().casts;
    // 半即时行动槽：意图可能被"还没轮到"拒绝，脚本像玩家一样重试到出手。
    for _ in 0..24 {
        app.world_mut()
            .write_message(PlayerCastIntent { slot: 0, at: None });
        advance(&mut app, 5);
        if app.world().resource::<app_core::BattleStats>().casts > casts_before {
            break;
        }
    }
    let casts_after = app.world().resource::<app_core::BattleStats>().casts;
    report.record(
        "cast_slot_0_starts",
        casts_after > casts_before,
        format!("casts {casts_before} -> {casts_after}"),
    );

    // ④ 火焰瓶：库存 -1 且生成火地表。
    let surfaces_before = {
        let mut query = app.world_mut().query::<&Surface>();
        query.iter(app.world()).count()
    };
    app.world_mut().resource_mut::<Consumables>().fire_flasks = 1;
    app.world_mut().write_message(ThrowFireFlask {
        at: Some(moved_pos),
    });
    advance(&mut app, 5);
    let surfaces_after = {
        let mut query = app.world_mut().query::<&Surface>();
        query.iter(app.world()).count()
    };
    let flasks_left = app.world().resource::<Consumables>().fire_flasks;
    report.record(
        "fire_flask_consumes_and_spawns_surface",
        flasks_left == 0 && surfaces_after > surfaces_before,
        format!("flasks_left={flasks_left} surfaces {surfaces_before} -> {surfaces_after}"),
    );

    // ⑤ 陷阱：库存 -1 且生成陷阱实体。
    app.world_mut().resource_mut::<Consumables>().traps = 1;
    // 等待消费系统读取消息：写一次消息后最多重试 10 帧（实体/系统调度偶发延迟）。
    for _ in 0..10 {
        app.world_mut().write_message(PlaceTrap {
            at: Some(spatial::TilePos::new(moved_pos.x + 1, moved_pos.y)),
        });
        advance(&mut app, 3);
        if app.world().resource::<Consumables>().traps == 0 {
            break;
        }
    }
    let traps = {
        let mut query = app.world_mut().query::<&Trap>();
        query.iter(app.world()).count()
    };
    let traps_left = app.world().resource::<Consumables>().traps;
    report.record(
        "trap_consumes_and_places",
        traps_left == 0 && traps >= 1,
        format!("traps_left={traps_left} placed={traps}"),
    );

    // ⑥-⑨ 资源类检查：先清场，避免残余敌人伤害干扰"回血/金币"断言（帧数少、非战斗验收）。
    clear_enemies(&mut app);
    advance(&mut app, 2);

    // ⑥ 药水：先压血再喝，生命回升且库存 -1。
    set_health(&mut app, 20);
    let hp_before = player_health(&mut app, player).map(|(h, _)| h).unwrap_or(0);
    app.world_mut().resource_mut::<Potions>().0 = 1;
    app.world_mut().write_message(UsePotion);
    advance(&mut app, 5);
    let hp_after = player_health(&mut app, player).map(|(h, _)| h).unwrap_or(0);
    let potions_left = app.world().resource::<Potions>().0;
    report.record(
        "potion_heals_and_consumes",
        potions_left == 0 && hp_after >= hp_before,
        format!("potions_left={potions_left} hp {hp_before} -> {hp_after}"),
    );

    // ⑦ 清波奖励：注入奖励并选择第 0 项（回血），应清空面板并回血。
    set_health(&mut app, 20);
    let hp_before_reward = player_health(&mut app, player).map(|(h, _)| h).unwrap_or(0);
    app.world_mut().insert_resource(RewardOffer {
        options: vec![RewardOption::Heal { amount: 20 }],
        cleared_wave: 1,
    });
    app.world_mut()
        .write_message(RewardChoiceRequest { option: 0 });
    advance(&mut app, 5);
    let reward_active = app.world().resource::<RewardOffer>().is_active();
    let hp_after_reward = player_health(&mut app, player).map(|(h, _)| h).unwrap_or(0);
    report.record(
        "reward_choice_heals",
        !reward_active && hp_after_reward > hp_before_reward + 15,
        format!("active={reward_active} hp {hp_before_reward} -> {hp_after_reward}"),
    );

    // ⑧ 波间商店：给 20 金币买 5G 治疗，金币 -5 且回血。
    set_health(&mut app, 20);
    app.world_mut().resource_mut::<Gold>().0 = 20;
    app.world_mut().insert_resource(ShopOffer {
        items: vec![ShopItem::Heal {
            amount: 20,
            cost: 5,
        }],
        cleared_wave: 1,
    });
    app.world_mut().write_message(ShopChoice { buy: Some(0) });
    advance(&mut app, 5);
    let gold_after = app.world().resource::<Gold>().0;
    let hp_after_shop = player_health(&mut app, player).map(|(h, _)| h).unwrap_or(0);
    report.record(
        "shop_purchase_spends_gold_and_heals",
        gold_after == 15 && hp_after_shop > 20 + 15,
        format!("gold_after={gold_after} hp_after={hp_after_shop}"),
    );

    // ⑨ 幕间事件：注入神龛（+20 金币），选择第 0 项后事件关闭、金币 +20。
    app.world_mut().insert_resource(EventOffer {
        event_id: Some("shrine".to_string()),
        title: "SHRINE".to_string(),
        body: "PRAY FOR COIN".to_string(),
        options: vec![
            ("TRIBUTE".to_string(), "+20 GOLD".to_string()),
            ("LEAVE".to_string(), "nothing".to_string()),
        ],
        tones: vec![app_core::EventTone::Good, app_core::EventTone::Neutral],
        icons: vec!["[G+]", "[?]"],
        previews: vec!["GOLD +20".to_string(), "-".to_string()],
        locked: vec![String::new(), String::new()],
        active: true,
    });
    let gold_before_event = app.world().resource::<Gold>().0;
    app.world_mut()
        .write_message(EventChoice { choose: Some(1) });
    advance(&mut app, 8);
    let event_active = app.world().resource::<EventOffer>().is_active();
    let gold_after_event = app.world().resource::<Gold>().0;
    let events_resolved = app
        .world()
        .resource::<app_core::BattleStats>()
        .events_resolved;
    report.record(
        "event_choice_resolves",
        !event_active
            && gold_after_event >= gold_before_event + 20
            && events_resolved >= 1,
        format!(
            "active={event_active} gold {gold_before_event} -> {gold_after_event} events={events_resolved}"
        ),
    );

    report
}

/// 打印验收结果（`--acceptance` 的产品输出）。
#[expect(
    clippy::print_stdout,
    reason = "`--acceptance` 的产品输出就是这份验收报告"
)]
pub fn print_acceptance(report: &AcceptanceReport) {
    for check in &report.checks {
        let mark = if check.passed { "PASS" } else { "FAIL" };
        println!("ACCEPT | {mark} | {} | {}", check.name, check.detail);
    }
    let passed = report.checks.iter().filter(|check| check.passed).count();
    println!("ACCEPT | {}/{} checks passed", passed, report.checks.len());
}
