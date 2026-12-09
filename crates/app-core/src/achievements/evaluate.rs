//! 成就判定：把一局快照映射成应解锁的成就列表。

use crate::CURSE_TIER_MAX;

use super::defs::Achievement;
use super::input::AchievementInput;
use super::tail::evaluate_tail;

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

    evaluate_tail(input, &mut unlocked);
    unlocked
}
