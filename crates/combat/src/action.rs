//! 动作槽与动作完成。
//!
//! ## 没有瞬发路径
//!
//! 所有动作都有前摇（windup），包括“很短”的技能：开始动作永远只做
//! 校验 → 扣费 → 写冷却 → 给行动者挂 [`Action`]，
//! **不存在“直接出效果”的分支**。前摇至少 [`MIN_WINDUP`]，而固定步内
//! `Time<Fixed>::elapsed()` 不变，所以最短前摇也至少跨一个 tick 才结算。
//!
//! 前摇越短越难打断，但“能不能打断”仍由后续打断系统按动作数据（打断类别 / 伤害阈值）
//! 与当前前摇进度判定；[`Action`] 不重复存这些字段。
//!
//! ## 什么是 Action
//!
//! 行动者（PC / NPC / 怪物 / 召唤物）当前正在做的事。挂在**行动者**身上，
//! 存在即占用——行动者实体本身就是槽位，所以没有 `slot` 字段，一人同一时刻只有一个动作。
//!
//! `payload` 指向“做什么”的数据实体：天赋实例、消耗品、移动指令、采集/制造任务……
//! 动作层不认识这些领域数据，具体解释由对应系统按 payload 上的组件负责。
//! 移动、普攻、喝药、穿脱装备、挖矿制造都是“行动者花时间做一件事”，共用这一套；
//! 瞬时的库存/UI 操作不占动作槽。
//!
//! ## 意图 vs 结果
//!
//! [`Targeting`] 是**意图**（对单位 / 对格子 / 对自己），不是“最终会命中谁”。
//! [`ActionTriggered`] 表示“前摇结束、动作被触发”：真正解析成目标实体列表
//! （或生成投射物）在 `ProduceTriggers` 阶段；解析后的 `Triggered` 才带 `targets`。
//! 例如会爆炸的火球飞向指定格子：飞行途中不知道会波及谁，落地时才按
//! “落点 + 半径”做空间查询。
//!
//! ## 谁能收到 [`ActionTriggered`]
//!
//! 它是全局 buffered `Message`，没有“收件人”概念；消费端按 **payload 上的组件**
//! 认领自己的部分：伤害系统认 `DealsDamage<S>`、投射物系统认 `ProjectileSpawn`、
//! 状态系统认 `StatusApply`……一个天赋的多个 scene 部分（伤害 / 发射投射物 / 施加状态）
//! 是**同一 payload 实体上的不同组件**，各自被对应系统消费，互不干扰，也不需要
//! 给每个天赋单独挂接收者。

use core::time::Duration;

use bevy_ecs::prelude::*;
use bevy_time::{Fixed, Time};

/// 前摇下限：没有瞬发路径，最短前摇也至少 1ms。
///
/// 固定步内 `elapsed` 不推进，因此 `now + MIN_WINDUP > now`，最短前摇也至少跨一个 tick。
pub const MIN_WINDUP: Duration = Duration::from_millis(1);

/// 网格坐标（v0 占位：空间层落地后迁到 spatial crate）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct TilePos {
    pub x: i32,
    pub y: i32,
}

/// 一次激活的目标意图。
///
/// 互斥三态由动作自身的 `TargetMode`（数据层）约束；这里让非法组合不可表示。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Targeting {
    /// 对自己 / 无目标（战吼这类）。
    #[default]
    SelfOnly,
    /// 指定单位；位置等结算时再从目标的空间组件读。
    Unit(Entity),
    /// 指定格子（地面 AoE / 投射物落点）。
    Point(TilePos),
}

/// 动作槽：行动者当前正在做的事。
///
/// 挂在行动者身上，存在即占用（行动者实体就是槽位）；不同动作的区别全部由
/// `payload` 指向的数据实体表达，动作层不做领域分支。
///
/// 状态**自包含**：完成时刻就在 `ready_at` 里，不再额外挂 [`Deadline`](crate::Deadline)——
/// 开始 / 完成 / 打断都只读写这一个组件，不会出现“状态组件和到期组件不同步”。
#[derive(Component, Debug, Clone)]
pub struct Action {
    /// 动作完成（前摇结束）的绝对时刻。
    pub ready_at: Duration,
    /// “做什么”的数据实体：天赋实例 / 物品 / 移动指令 / 任务……
    pub payload: Entity,
    /// 这次动作的目标意图（不是解析后的目标列表）。
    pub targeting: Targeting,
}

/// 动作触发：前摇结束、动作“打出去”的那一刻；交给 `ProduceTriggers` 阶段
/// 解析成效果事件。
///
/// 触发的是**动作**，不是效果已生效：`targeting` 仍是意图，解析成目标实体列表
/// （或生成投射物）是下一步的事。命名沿用“动作在此时被触发”的语义。
///
/// 这是观测消息：因果仍由系统顺序承担，消费者不要反向驱动调度。
/// 消费端按 `payload` 上的组件认领自己的部分（见模块文档）。
#[derive(Message, Debug, Clone, Copy)]
pub struct ActionTriggered {
    pub actor: Entity,
    pub payload: Entity,
    pub targeting: Targeting,
}

/// 到点的行动者发 [`ActionTriggered`] 并清空动作槽。
///
/// 单次扫描：只遍历“正在动作”的实体；同一固定步里的多个触发事件
/// 按 `(ready_at, entity)` 排序后再发，保证结算顺序不依赖 ECS 迭代顺序。
pub fn finish_action_system(
    time: Res<Time<Fixed>>,
    actions: Query<(Entity, &Action)>,
    mut triggered: MessageWriter<ActionTriggered>,
    mut commands: Commands,
) {
    let now = time.elapsed();
    let mut due: Vec<(Duration, Entity, &Action)> = actions
        .iter()
        .filter(|(_, action)| action.ready_at <= now)
        .map(|(actor, action)| (action.ready_at, actor, action))
        .collect();
    due.sort_unstable_by_key(|(ready_at, actor, _)| (*ready_at, *actor));

    for (_, actor, action) in due {
        triggered.write(ActionTriggered {
            actor,
            payload: action.payload,
            targeting: action.targeting,
        });
        commands.entity(actor).remove::<Action>();
    }
}
