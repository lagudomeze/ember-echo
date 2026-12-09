//! `evaluate_achievements` 的后半段里程碑（事件/成就阶梯）。
//!
//! 拆出只为控制单文件行数；调用点与原实现一致，输出顺序不变。

use super::defs::Achievement;
use super::input::AchievementInput;

pub(super) fn evaluate_tail(input: AchievementInput, unlocked: &mut Vec<Achievement>) {
    if input.events_resolved >= 585 {
        unlocked.push(Achievement::EventSerenata);
    }
    if input.events_resolved >= 580 {
        unlocked.push(Achievement::EventBarcarola);
    }
    if input.events_resolved >= 575 {
        unlocked.push(Achievement::EventNotturno);
    }
    if input.events_resolved >= 570 {
        unlocked.push(Achievement::EventPartita);
    }
    if input.events_resolved >= 565 {
        unlocked.push(Achievement::EventCanzona);
    }
    if input.events_resolved >= 560 {
        unlocked.push(Achievement::EventRicercar);
    }
    if input.events_resolved >= 555 {
        unlocked.push(Achievement::EventFugue);
    }
    if input.events_resolved >= 550 {
        unlocked.push(Achievement::EventToccata);
    }
    if input.events_resolved >= 545 {
        unlocked.push(Achievement::EventCantus);
    }
    if input.events_resolved >= 540 {
        unlocked.push(Achievement::EventSonata);
    }
    if input.max_hit >= 120 {
        unlocked.push(Achievement::MaxHit);
    }
    if input.events_resolved >= 535 {
        unlocked.push(Achievement::EventSymphonia);
    }
    if input.events_resolved >= 530 {
        unlocked.push(Achievement::EventModulatio);
    }
    if input.events_resolved >= 525 {
        unlocked.push(Achievement::EventCantilena);
    }
    if input.events_resolved >= 520 {
        unlocked.push(Achievement::EventPsalmodia);
    }
    if input.events_resolved >= 515 {
        unlocked.push(Achievement::EventHymnus);
    }
    if input.events_resolved >= 510 {
        unlocked.push(Achievement::EventCarmen);
    }
    if input.events_resolved >= 505 {
        unlocked.push(Achievement::EventCanticum);
    }
    if input.events_resolved >= 500 {
        unlocked.push(Achievement::EventQuingenti);
    }
    if input.events_resolved >= 495 {
        unlocked.push(Achievement::EventSaliatio);
    }
    if input.events_resolved >= 490 {
        unlocked.push(Achievement::EventLautia);
    }
    if input.events_resolved >= 485 {
        unlocked.push(Achievement::EventFerculum);
    }
    if input.events_resolved >= 480 {
        unlocked.push(Achievement::EventComissatio);
    }
    if input.events_resolved >= 475 {
        unlocked.push(Achievement::EventEpulae);
    }
    if input.events_resolved >= 470 {
        unlocked.push(Achievement::EventTripudium);
    }
    if input.events_resolved >= 465 {
        unlocked.push(Achievement::EventApplausus);
    }
    if input.events_resolved >= 455 {
        unlocked.push(Achievement::EventOvatio);
    }
    if input.events_resolved >= 450 {
        unlocked.push(Achievement::EventGaudium);
    }
    if input.events_resolved >= 445 {
        unlocked.push(Achievement::EventLaetitia);
    }
    if input.events_resolved >= 440 {
        unlocked.push(Achievement::EventSalutatio);
    }
    if input.events_resolved >= 435 {
        unlocked.push(Achievement::EventCongratulatio);
    }
    if input.events_resolved >= 430 {
        unlocked.push(Achievement::EventVeneratio);
    }
    if input.events_resolved >= 425 {
        unlocked.push(Achievement::EventExsultatio);
    }
    if input.events_resolved >= 420 {
        unlocked.push(Achievement::EventLitania);
    }
    if input.events_resolved >= 415 {
        unlocked.push(Achievement::EventRogatio);
    }
    if input.events_resolved >= 410 {
        unlocked.push(Achievement::EventDeprecatio);
    }
    if input.events_resolved >= 405 {
        unlocked.push(Achievement::EventObsecratio);
    }
    if input.endless && input.best_act >= 6100 {
        unlocked.push(Achievement::VoidSixThousandOneHundred);
    }
    if input.endless && input.best_act >= 6200 {
        unlocked.push(Achievement::VoidSixThousandTwoHundred);
    }
    if input.events_resolved >= 395 {
        unlocked.push(Achievement::EventInvocationes);
    }
    if input.endless && input.best_act >= 6300 {
        unlocked.push(Achievement::VoidSixThousandThreeHundred);
    }
    if input.events_resolved >= 400 {
        unlocked.push(Achievement::EventPraecatio);
    }
    if input.events_resolved >= 390 {
        unlocked.push(Achievement::EventLaudatio);
    }
    if input.endless && input.best_act >= 1300 {
        unlocked.push(Achievement::VoidThousandThreeHundred);
    }
    if input.events_resolved >= 180 {
        unlocked.push(Achievement::EventRequiemFinal);
    }
    if input.endless && input.best_act >= 1400 {
        unlocked.push(Achievement::VoidThousandFourHundred);
    }
    if input.events_resolved >= 185 {
        unlocked.push(Achievement::EventSwansong);
    }
}
