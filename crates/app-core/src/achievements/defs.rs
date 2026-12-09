//! 成就枚举定义。

/// 跨局成就（里程碑）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Achievement {
    /// 首次击败余烬领主。
    BossSlayer,
    /// 到达第 5 幕。
    DeepestAct,
    /// 单局最高连击 ≥10。
    ChainTen,
    /// 靠九命活下来一次。
    NineLives,
    /// 一局内触发 3 次完美时机。
    PerfectThree,
    /// 单局金币收入 ≥100。
    Greedy,
    /// 集齐三件掉落装备。
    FullKit,
    /// 用 Hard 难度通关。
    HardClear,
    /// 无尽模式到达第 7 幕。
    EndlessDeep,
    /// 带挑战词条通关原始 5 幕。
    ChallengeClear,
    /// 档案累计击杀 5 个 Boss（含不同主题）。
    BossHunter,
    /// 单局被打碎 2 块玩家护甲板（盾牌/背甲）。
    ShieldBreaker,
    /// 单局结算 4 个幕间事件。
    EventMaster,
    /// 单局使用 5 次主动道具（火焰瓶/陷阱）。
    Tinkerer,
    /// 单局装备 2 件诅咒装备。
    CursedCollector,
    /// 通关时生命 ≥80%（几乎没挨打）。
    Untouched,
    /// 无尽模式到达第 10 幕（深层）。
    EndlessTen,
    /// 无尽模式到达第 15 幕（深渊）。
    EndlessFifteen,
    /// 档案累计击杀 9 个 Boss（含主题 Boss）。
    BossRush,
    /// 单局结算 7 个幕间事件。
    EventLegend,
    /// 单局最高连击 ≥20（长链操作）。
    ChainTwenty,
    /// 无尽模式到达第 20 幕（深渊之下）。
    AbyssTwenty,
    /// 在火山主题（EMBER）地图通关。
    ThemeEmberClear,
    /// 在冰窟主题（FROST）地图通关。
    ThemeFrostClear,
    /// 在废墟主题（RUIN）地图通关。
    ThemeRuinClear,
    /// 带「精英狩猎」词条通关。
    EliteHunterClear,
    /// 带 ≥2 条挑战词条通关。
    DoubleTrialClear,
    /// 以 Abyss（第三难度）通关。
    AbyssClear,
    /// 无尽模式到达第 25 幕（深渊登神）。
    AbyssTwentyFive,
    /// 档案累计击杀 12 个 Boss。
    BossLegend,
    /// 无尽模式到达第 30 幕（虚空行者）。
    VoidWalker,
    /// 带 ≥3 条挑战词条通关。
    TripleTrialClear,
    /// 单局击杀 8 只精英。
    EliteSlayer,
    /// 单局击杀 10 只深渊爬行者。
    VoidHunter,
    /// 单局击杀 2 个 Boss（第 30 幕双 Boss）。
    TwinBoss,
    /// 单局装备 4 件诅咒装备。
    CurseMaster,
    /// 满血通关（100%）。
    FullHealthClear,
    /// Abyss 难度 + ≥2 条挑战词条通关。
    AbyssTrialClear,
    /// 三种主题（火山/冰窟/废墟）各通关一次。
    ThemeTrio,
    /// 单局结算 10 个幕间事件。
    EventSage,
    /// 通关且未被打碎任何护甲板。
    ShieldlessClear,
    /// 通关且未装备任何诅咒装备。
    NoCurseClear,
    /// 无尽模式到达第 40 幕（虚空长跑）。
    VoidForty,
    /// 单局击碎 4 块护甲板。
    ShieldVeteran,
    /// 单局击碎 6 块护甲板。
    ShieldLegend,
    /// Abyss 难度 + 无尽第 20 幕（深渊航行者）。
    AbyssVoyager,
    /// 无尽模式到达第 50 幕（虚空五十）。
    VoidFifty,
    /// 单局结算 15 个幕间事件。
    GrandSage,
    /// 无尽模式到达第 60 幕（虚空六十）。
    VoidSixty,
    /// 档案累计击杀 20 个 Boss。
    BossMyth,
    /// 无尽模式到达第 70 幕（虚空七十）。
    VoidSeventy,
    /// 单局结算 20 个幕间事件。
    EventTitan,
    /// 无尽模式到达第 80 幕（虚空八十）。
    VoidEighty,
    /// 单局结算 25 个幕间事件。
    EventMyth,
    /// 单局暴击 25 次。
    CritMachine,
    /// 单局获得 400 金币。
    GoldHoard,
    /// 无尽模式到达虚空主题层（第 9 幕）。
    VoidDweller,
    /// 单局结算 30 个幕间事件。
    EventLord,
    /// 无尽模式到达第 90 幕（虚空九十）。
    VoidNinety,
    /// 单局结算 35 个幕间事件。
    EventArchon,
    /// 无尽模式到达第 100 幕（虚空百层）。
    VoidHundred,
    /// 单局结算 40 个幕间事件。
    EventEternal,
    /// 无尽模式到达第 110 幕（虚空百十）。
    VoidHundredTen,
    /// 单局结算 45 个幕间事件。
    EventMythic,
    /// 无尽模式到达第 120 幕（虚空百二）。
    VoidHundredTwenty,
    /// 单局结算 50 个幕间事件。
    EventLegendary,
    /// 无尽模式到达第 130 幕（虚空百三）。
    VoidHundredThirty,
    /// 单局结算 55 个幕间事件。
    EventAscendant,
    /// 无尽模式到达第 140 幕（虚空百四）。
    VoidHundredForty,
    /// 单局结算 60 个幕间事件。
    EventSovereign,
    /// 无尽模式到达第 150 幕（虚空百五）。
    VoidHundredFifty,
    /// 单局结算 65 个幕间事件。
    EventGod,
    /// 无尽模式到达第 160 幕（虚空百六）。
    VoidHundredSixty,
    /// 单局结算 70 个幕间事件。
    EventTranscendent,
    /// 无尽模式到达第 170 幕（虚空百七）。
    VoidHundredSeventy,
    /// 单局结算 75 个幕间事件。
    EventZenith,
    /// 无尽模式到达第 180 幕（虚空百八）。
    VoidHundredEighty,
    /// 单局结算 80 个幕间事件。
    EventEternalTitan,
    /// 无尽模式到达第 200 幕（虚空两百·阶段终点）。
    VoidTwoHundred,
    /// 单局结算 85 个幕间事件。
    EventImmortal,
    /// 无尽模式到达第 250 幕（虚空二五〇）。
    VoidTwoHundredFifty,
    /// 单局结算 90 个幕间事件。
    EventBeyond,
    /// 无尽模式到达第 300 幕（虚空三百）。
    VoidThreeHundred,
    /// 单局结算 95 个幕间事件。
    EventInfinity,
    /// 无尽模式到达第 350 幕（虚空三五〇）。
    VoidThreeHundredFifty,
    /// 单局结算 100 个幕间事件。
    EventCentury,
    /// 无尽模式到达第 400 幕（虚空四百）。
    VoidFourHundred,
    /// 单局结算 105 个幕间事件。
    EventMyriad,
    /// 无尽模式到达第 450 幕（虚空四五〇）。
    VoidFourHundredFifty,
    /// 单局结算 110 个幕间事件。
    EventTranscendence,
    /// 无尽模式到达第 500 幕（虚空五〇〇）。
    VoidFiveHundred,
    /// 单局结算 115 个幕间事件。
    EventEternity,
    /// 无尽模式到达第 550 幕（虚空五五〇）。
    VoidFiveHundredFifty,
    /// 单局结算 120 个幕间事件。
    EventApex,
    /// 无尽模式到达第 600 幕（虚空六〇〇）。
    VoidSixHundred,
    /// 单局结算 125 个幕间事件。
    EventOmega,
    /// 无尽模式到达第 650 幕（虚空六五〇）。
    VoidSixHundredFifty,
    /// 单局结算 130 个幕间事件。
    EventFinale,
    /// 无尽模式到达第 700 幕（虚空七〇〇）。
    VoidSevenHundred,
    /// 单局结算 135 个幕间事件。
    EventEclipse,
    /// 无尽模式到达第 750 幕（虚空七五〇）。
    VoidSevenHundredFifty,
    /// 单局结算 140 个幕间事件。
    EventTerminus,
    /// 无尽模式到达第 800 幕（虚空八〇〇）。
    VoidEightHundred,
    /// 单局结算 145 个幕间事件。
    EventCoda,
    /// 无尽模式到达第 850 幕（虚空八五〇）。
    VoidEightHundredFifty,
    /// 单局结算 150 个幕间事件。
    EventOverture,
    /// 无尽模式到达第 900 幕（虚空九〇〇）。
    VoidNineHundred,
    /// 单局结算 155 个幕间事件。
    EventRhapsody,
    /// 无尽模式到达第 950 幕（虚空九五〇）。
    VoidNineHundredFifty,
    /// 单局结算 160 个幕间事件。
    EventEncore,
    /// 无尽模式到达第 1000 幕（虚空千幕）。
    VoidThousand,
    /// 单局结算 165 个幕间事件。
    EventSaga,
    /// 无尽模式到达第 1100 幕（虚空千一）。
    VoidThousandOneHundred,
    /// 单局结算 170 个幕间事件。
    EventLegendFinal,
    /// 无尽模式到达第 1200 幕（虚空千二）。
    VoidThousandTwoHundred,
    /// 单局结算 175 个幕间事件。
    EventAnthem,
    /// 完成誓约连锁（持有 `covenant` 旗标）。
    ChainKeeper,
    /// 完成试炼连锁（持有 `reward` 旗标）。
    ChainWarden,
    /// 无尽模式到达第 1300 幕（虚空千三）。
    VoidThousandThreeHundred,
    /// 单局结算 180 个幕间事件。
    EventRequiemFinal,
    /// 无尽模式到达第 1400 幕（虚空千四）。
    VoidThousandFourHundred,
    /// 单局结算 185 个幕间事件。
    EventSwansong,
    /// 完成裁决连锁（持有 `verdict` 旗标）。
    ChainJudge,
    /// 无尽模式到达第 1500 幕（虚空千五）。
    VoidThousandFiveHundred,
    /// 完成全部三条事件链（covenant/reward/verdict）。
    ChainTrinity,
    /// 无尽模式到达第 1600 幕（虚空千六）。
    VoidThousandSixHundred,
    /// 无尽模式到达第 1700 幕（虚空千七）。
    VoidThousandSevenHundred,
    /// 单局结算 190 个幕间事件。
    EventCantata,
    /// 无尽模式到达第 1800 幕（虚空千八）。
    VoidThousandEightHundred,
    /// 单局结算 195 个幕间事件。
    EventDithyramb,
    /// 无尽模式到达第 1900 幕（虚空千九）。
    VoidThousandNineHundred,
    /// 单局结算 200 个幕间事件。
    EventApotheosis,
    /// 无尽模式到达第 2000 幕（虚空两千）。
    VoidTwoThousand,
    /// 单局结算 205 个幕间事件。
    EventElysium,
    /// 无尽模式到达第 2100 幕（虚空千十）。
    VoidTwoThousandOneHundred,
    /// 单局结算 210 个幕间事件。
    EventApexFinal,
    /// 无尽模式到达第 2200 幕（虚空千十二）。
    VoidTwoThousandTwoHundred,
    /// 单局结算 215 个幕间事件。
    EventCrescendo,
    /// 无尽模式到达第 2300 幕（虚空千十三）。
    VoidTwoThousandThreeHundred,
    /// 单局结算 220 个幕间事件。
    EventCadence,
    /// 无尽模式到达第 2400 幕（虚空千十四）。
    VoidTwoThousandFourHundred,
    /// 单局结算 225 个幕间事件。
    EventRefrain,
    /// 无尽模式到达第 2500 幕（虚空两千五）。
    VoidTwoThousandFiveHundred,
    /// 单局结算 230 个幕间事件。
    EventPostlude,
    /// 无尽模式到达第 2600 幕（虚空两千六）。
    VoidTwoThousandSixHundred,
    /// 单局结算 235 个幕间事件。
    EventEpilogue,
    /// 无尽模式到达第 2700 幕（虚空两千七）。
    VoidTwoThousandSevenHundred,
    /// 任一职业精通等级达到 3。
    ClassMastery,
    /// 无尽模式到达第 2800 幕（虚空两千八）。
    VoidTwoThousandEightHundred,
    /// 单局结算 240 个幕间事件。
    EventAria,
    /// 无尽模式到达第 2900 幕（虚空两千九）。
    VoidTwoThousandNineHundred,
    /// 单局结算 245 个幕间事件。
    EventNocturne,
    /// 无尽模式到达第 3000 幕（虚空三千）。
    VoidThreeThousand,
    /// 任一职业精通等级达到 5。
    ClassMasteryFive,
    /// 无尽模式到达第 3100 幕（虚空三千一）。
    VoidThreeThousandOneHundred,
    /// 单局结算 250 个幕间事件。
    EventFinaleLast,
    /// 无尽模式到达第 3200 幕（虚空三千二）。
    VoidThreeThousandTwoHundred,
    /// 单局结算 255 个幕间事件。
    EventCodaFinal,
    /// 无尽模式到达第 3300 幕（虚空三千三）。
    VoidThreeThousandThreeHundred,
    /// 单局结算 260 个幕间事件。
    EventUltima,
    /// 无尽模式到达第 3400 幕（虚空三千四）。
    VoidThreeThousandFourHundred,
    /// 单局结算 265 个幕间事件。
    EventOmegaFinal,
    /// 无尽模式到达第 3500 幕（虚空三千五）。
    VoidThreeThousandFiveHundred,
    /// 单局结算 270 个幕间事件。
    EventCanto,
    /// 无尽模式到达第 3600 幕（虚空三千六）。
    VoidThreeThousandSixHundred,
    /// 单局结算 275 个幕间事件。
    EventAriaFinal,
    /// 无尽模式到达第 3700 幕（虚空三千七）。
    VoidThreeThousandSevenHundred,
    /// 单局结算 280 个幕间事件。
    EventPsalm,
    /// 无尽模式到达第 3800 幕（虚空三千八）。
    VoidThreeThousandEightHundred,
    /// 单局结算 285 个幕间事件。
    EventHymn,
    /// 无尽模式到达第 3900 幕（虚空三千九）。
    VoidThreeThousandNineHundred,
    /// 单局结算 290 个幕间事件。
    EventChorale,
    /// 无尽模式到达第 4000 幕（虚空四千）。
    VoidFourThousand,
    /// 单局结算 295 个幕间事件。
    EventBenediction,
    /// 无尽模式到达第 4100 幕（虚空四千一）。
    VoidFourThousandOneHundred,
    /// 单局结算 300 个幕间事件。
    EventMagnificat,
    /// 无尽模式到达第 4200 幕（虚空四千二）。
    VoidFourThousandTwoHundred,
    /// 单局结算 305 个幕间事件。
    EventTeDeum,
    /// 无尽模式到达第 4300 幕（虚空四千三）。
    VoidFourThousandThreeHundred,
    /// 单局结算 310 个幕间事件。
    EventGloria,
    /// 无尽模式到达第 4400 幕（虚空四千四）。
    VoidFourThousandFourHundred,
    /// 单局结算 315 个幕间事件。
    EventJubilate,
    /// 无尽模式到达第 4500 幕（虚空四千五）。
    VoidFourThousandFiveHundred,
    /// 单局结算 320 个幕间事件。
    EventDoxology,
    /// 无尽模式到达第 4600 幕（虚空四千六）。
    VoidFourThousandSixHundred,
    /// 单局结算 325 个幕间事件。
    EventPaean,
    /// 无尽模式到达第 4700 幕（虚空四千七）。
    VoidFourThousandSevenHundred,
    /// 单局结算 330 个幕间事件。
    EventRequiem,
    /// 无尽模式到达第 4800 幕（虚空四千八）。
    VoidFourThousandEightHundred,
    /// 单局结算 335 个幕间事件。
    EventCanticle,
    /// 无尽模式到达第 4900 幕（虚空四千九）。
    VoidFourThousandNineHundred,
    /// 单局结算 340 个幕间事件。
    EventSanctus,
    /// 无尽模式到达第 5000 幕（虚空五千，整数里程碑）。
    VoidFiveThousand,
    /// 单局结算 345 个幕间事件。
    EventBenedictus,
    /// 无尽模式到达第 5100 幕（虚空五千一）。
    VoidFiveThousandOneHundred,
    /// 单局结算 350 个幕间事件。
    EventLaudate,
    /// 无尽模式到达第 5200 幕（虚空五千二）。
    VoidFiveThousandTwoHundred,
    /// 单局结算 355 个幕间事件。
    EventGratias,
    /// 无尽模式到达第 5300 幕（虚空五千三）。
    VoidFiveThousandThreeHundred,
    /// 单局结算 360 个幕间事件。
    EventAeternum,
    /// 无尽模式到达第 5400 幕（虚空五千四）。
    VoidFiveThousandFourHundred,
    /// 单局结算 365 个幕间事件。
    EventExcelsis,
    /// 无尽模式到达第 5500 幕（虚空五千五）。
    VoidFiveThousandFiveHundred,
    /// 单局结算 370 个幕间事件。
    EventGlorificatio,
    /// 无尽模式到达第 5600 幕（虚空五千六）。
    VoidFiveThousandSixHundred,
    /// 单局结算 375 个幕间事件。
    EventAdoration,
    /// 单局诅咒等级达到 3（三件诅咒装同穿）。
    CurseTierThree,
    /// 无尽模式到达第 5700 幕（虚空五千七）。
    VoidFiveThousandSevenHundred,
    /// 无尽模式到达第 5800 幕（虚空五千八）。
    VoidFiveThousandEightHundred,
    /// 单局结算 380 个幕间事件。
    EventSupplicatio,
    /// 无尽模式到达第 5900 幕（虚空五千九）。
    VoidFiveThousandNineHundred,
    /// 单局结算 385 个幕间事件。
    EventContemplatio,
    /// 无尽模式到达第 6000 幕（虚空六千，整数里程碑）。
    VoidSixThousand,
    /// 单局结算 390 个幕间事件。
    EventLaudatio,
    /// 完成一次每日挑战（`--daily` 并通关）。
    DailyClear,
    /// 无尽模式到达第 6100 幕（虚空六千一）。
    VoidSixThousandOneHundred,
    /// 无尽模式到达第 6200 幕（虚空六千二）。
    VoidSixThousandTwoHundred,
    /// 单局结算 395 个幕间事件。
    EventInvocationes,
    /// 无尽模式到达第 6300 幕（虚空六千三）。
    VoidSixThousandThreeHundred,
    /// 单局结算 400 个幕间事件。
    EventPraecatio,
    /// 每日挑战连续 7 天。
    DailyStreakSeven,
    /// 无尽模式到达第 6400 幕（虚空六千四）。
    VoidSixThousandFourHundred,
    /// 无尽模式到达第 6500 幕（虚空六千五）。
    VoidSixThousandFiveHundred,
    /// 单局结算 405 个幕间事件。
    EventObsecratio,
    /// 无尽模式到达第 6600 幕（虚空六千六）。
    VoidSixThousandSixHundred,
    /// 单局结算 410 个幕间事件。
    EventDeprecatio,
    /// 无尽模式到达第 6700 幕（虚空六千七）。
    VoidSixThousandSevenHundred,
    /// 单局结算 415 个幕间事件。
    EventRogatio,
    /// 无尽模式到达第 6800 幕（虚空六千八）。
    VoidSixThousandEightHundred,
    /// 单局结算 420 个幕间事件。
    EventLitania,
    /// 无尽模式到达第 6900 幕（虚空六千九）。
    VoidSixThousandNineHundred,
    /// 单局结算 425 个幕间事件。
    EventExsultatio,
    /// 无尽模式到达第 7000 幕（虚空七千，整数里程碑）。
    VoidSevenThousand,
    /// 单局结算 430 个幕间事件。
    EventVeneratio,
    /// 无尽模式到达第 7100 幕（虚空七千一）。
    VoidSevenThousandOneHundred,
    /// 单局结算 435 个幕间事件。
    EventCongratulatio,
    /// 无尽模式到达第 7200 幕（虚空七千二）。
    VoidSevenThousandTwoHundred,
    /// 单局结算 440 个幕间事件。
    EventSalutatio,
    /// 无尽模式到达第 7300 幕（虚空七千三）。
    VoidSevenThousandThreeHundred,
    /// 单局结算 445 个幕间事件。
    EventLaetitia,
    /// 完成一次赛季挑战（`--season` 并通关）。
    SeasonClear,
    /// 无尽模式到达第 7400 幕（虚空七千四）。
    VoidSevenThousandFourHundred,
    /// 无尽模式到达第 7500 幕（虚空七千五）。
    VoidSevenThousandFiveHundred,
    /// 单局结算 450 个幕间事件。
    EventGaudium,
    /// 无尽模式到达第 7600 幕（虚空七千六）。
    VoidSevenThousandSixHundred,
    /// 单局结算 455 个幕间事件。
    EventOvatio,
    /// 无尽模式到达第 7700 幕（虚空七千七）。
    VoidSevenThousandSevenHundred,
    /// 单局结算 460 个幕间事件。
    EventAcclamatio,
    /// 无尽模式到达第 7800 幕（虚空七千八）。
    VoidSevenThousandEightHundred,
    /// 单局结算 465 个幕间事件。
    EventApplausus,
    /// 无尽模式到达第 7900 幕（虚空七千九）。
    VoidSevenThousandNineHundred,
    /// 单局结算 470 个幕间事件。
    EventTripudium,
    /// 无尽模式到达第 8000 幕（虚空八千，整数里程碑）。
    VoidEightThousand,
    /// 单局结算 475 个幕间事件。
    EventEpulae,
    /// 无尽模式到达第 8100 幕（虚空八千一）。
    VoidEightThousandOneHundred,
    /// 单局结算 480 个幕间事件。
    EventComissatio,
    /// 收集全部 2 件专属遗物。
    RelicCollector,
    /// 无尽模式到达第 8200 幕（虚空八千二）。
    VoidEightThousandTwoHundred,
    /// 无尽模式到达第 8300 幕（虚空八千三）。
    VoidEightThousandThreeHundred,
    /// 单局结算 485 个幕间事件。
    EventFerculum,
    /// 无尽模式到达第 8400 幕（虚空八千四）。
    VoidEightThousandFourHundred,
    /// 单局结算 490 个幕间事件。
    EventLautia,
    /// 无尽模式到达第 8500 幕（虚空八千五）。
    VoidEightThousandFiveHundred,
    /// 单局结算 495 个幕间事件。
    EventSaliatio,
    /// 无尽模式到达第 8600 幕（虚空八千六）。
    VoidEightThousandSixHundred,
    /// 单局结算 500 个幕间事件（整数里程碑）。
    EventQuingenti,
    /// 无尽模式到达第 8700 幕（虚空八千七）。
    VoidEightThousandSevenHundred,
    /// 单局结算 505 个幕间事件。
    EventCanticum,
    /// 无尽模式到达第 8800 幕（虚空八千八）。
    VoidEightThousandEightHundred,
    /// 单局结算 510 个幕间事件。
    EventCarmen,
    /// 无尽模式到达第 9000 幕（虚空九千，整数里程碑）。
    VoidNineThousand,
    /// 单局结算 515 个幕间事件。
    EventHymnus,
    /// 无尽模式到达第 9100 幕（虚空九千一）。
    VoidNineThousandOneHundred,
    /// 单局结算 520 个幕间事件。
    EventPsalmodia,
    /// 无尽模式到达第 9200 幕（虚空九千二）。
    VoidNineThousandTwoHundred,
    /// 单局结算 525 个幕间事件。
    EventCantilena,
    /// 无尽模式到达第 9300 幕（虚空九千三）。
    VoidNineThousandThreeHundred,
    /// 单局结算 530 个幕间事件。
    EventModulatio,
    /// 无尽模式到达第 9400 幕（虚空九千四）。
    VoidNineThousandFourHundred,
    /// 单局结算 535 个幕间事件。
    EventSymphonia,
    /// 无尽模式到达第 9500 幕（虚空九千五）。
    VoidNineThousandFiveHundred,
    /// 单局打出 120 点以上单次伤害。
    MaxHit,
    /// 无尽模式到达第 9600 幕（虚空九千六）。
    VoidNineThousandSixHundred,
    /// 单局结算 540 个幕间事件。
    EventSonata,
    /// 无尽模式到达第 9700 幕（虚空九千七）。
    VoidNineThousandSevenHundred,
    /// 单局结算 545 个幕间事件。
    EventCantus,
    /// 无尽模式到达第 9800 幕（虚空九千八）。
    VoidNineThousandEightHundred,
    /// 单局结算 550 个幕间事件。
    EventToccata,
    /// 无尽模式到达第 9900 幕（虚空九千九）。
    VoidNineThousandNineHundred,
    /// 单局结算 555 个幕间事件。
    EventFugue,
    /// 无尽模式到达第 10000 幕（虚空一万，整数里程碑）。
    VoidTenThousand,
    /// 单局结算 560 个幕间事件。
    EventRicercar,
    /// 无尽模式到达第 10100 幕（虚空一万零一百）。
    VoidTenThousandOneHundred,
    /// 单局结算 565 个幕间事件。
    EventCanzona,
    /// 无尽模式到达第 10200 幕（虚空一万零二百）。
    VoidTenThousandTwoHundred,
    /// 单局结算 570 个幕间事件。
    EventPartita,
    /// 无尽模式到达第 10300 幕（虚空一万零三百）。
    VoidTenThousandThreeHundred,
    /// 单局结算 575 个幕间事件。
    EventNotturno,
    /// 无尽模式到达第 10400 幕（虚空一万零四百）。
    VoidTenThousandFourHundred,
    /// 单局结算 580 个幕间事件。
    EventBarcarola,
    /// 无尽模式到达第 10500 幕（虚空一万零五百）。
    VoidTenThousandFiveHundred,
    /// 单局结算 585 个幕间事件。
    EventSerenata,
}
