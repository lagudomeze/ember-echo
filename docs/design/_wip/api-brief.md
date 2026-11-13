# API 侦查简报：可复用类型 + Bevy 0.20.1 写法 + `content` 选型

> **状态**：草稿（v1，2026-11-08）
> **读者**：`crates/content` 实现者（配置资产 loader + cast/react/interrupt + voxel + crafting）
> **依据**：仓库源码实读 + Bevy 0.20.1 crate 源码实读。Bevy 源码目录：
> `C:\Users\lagudomeze\.cargo\registry\src\mirrors.ustc.edu.cn-38d0e5eb5da2abae\bevy_*-0.20.1`
> （下文简写为 `bevy_ecs-0.20.1/...`）。
> **校验**：`cargo metadata --offline` 确认 `content` 已是 workspace 成员，依赖为
> `bevy`(full) + `game` + `prototype` + `serde` + `serde_json`；
> `cargo check --offline -p content` 通过（写作时 `src/lib.rs` 仍是占位 doc 注释，4.91s）。
> Cargo.lock 里 bevy 系全部锁在 **0.20.1**，`bevy::ecs` 与 `prototype` 里的 `bevy_ecs` 是同一个 crate
> （类型可互通，不需要 `prototype::__bevy_ecs` 桥接）。
> **约束**：本简报只写文档，未改任何代码、资产或其他文档。

---

## 0. 先看这 8 条结论

1. **`content` 不能依赖 `combat-flows`**（Cargo.toml 没有该依赖，且该 crate 自述是"验证层"）。
   所以 `combat-flows` 的 `TalentAction` / `Cooldowns` / `EffectInstance` / `CombatStats` 只能**抄形状**，
   不能 `use`；能 `use` 的只有 `prototype`（机制）和 `game`（语义 NewType/规则常量）。
2. **时间选型**：资产 JSON 保留用户 spec 的 **f32 秒**（前摇/生效/后摇/冷却），
   **loader 一次性校验并转成 `Duration`（整数纳秒）**；运行时权威状态用
   **绝对 `Deadline` / `ExpiresAt(Duration)`**，不要在 ECS 里累减 f32。→ §4.2
3. **动作调度直接复用 `prototype::action`**：`Deadline` + `Due` + `collect_due`；
   不要 `Timer`、不要 `Time<Real>`、不要 `Time`（泛型）。→ §1.3 / §3.2
4. **冷却 = 绝对 `ready_at: Duration`**（抄 `combat-flows::Cooldowns` 形状，改成按 loader 分配的索引），
   不存"剩余秒数"；打断时 `ready_at = 打断时刻 + cooldown/2`，**资源/变体层数不返还**。→ §2.4
5. **消息**：0.20.1 里缓冲事件叫 **`Message`**：`#[derive(Message)]` + `app.add_message::<M>()` +
   `MessageWriter/MessageReader`。**没有 `app.add_event`**（0.20.1 已移除）；
   `#[derive(Event)]` 只剩 Observer 用法（`add_observer` / `trigger`）。
   只有 `World` + `Schedule` 时用 `MessageRegistry::register_message::<M>()` + `world.write_message(...)`
   + `message_update_system`。→ §3.1
6. **无头资产测试**：`App::new() + TaskPoolPlugin + AssetPlugin { file_path: <仓库根/data>, meta_check: Never }`；
   必须**先加 AssetPlugin，再** `init_asset::<A>()` / `register_asset_loader(...)`；
   `app.update()` 轮询 `is_loaded_with_dependencies(&handle)`。→ §3.4
7. **领域系统写成"World+Schedule 可跑、Plugin 只做接线"**：
   入口函数用 `fn(world: &mut World, ...)`（对齐 `combat-flows::start_talent`/`interrupt_action`），
   每 tick 推进用 exclusive system；这样无头测试能像 `game`/`combat-flows` 一样 `advance_by` 手推，
   资产加载单独走 App 测试。→ §4.1
8. 资产 loader 最少要盯住 4 个坑：`register_asset_loader` 前必须有 `AssetServer`；
   `Handle` 要存进 Resource 防引用计数归零；`file_path` 是**目录**且默认 `UnapprovedPathMode::Forbid`
   （`load` 参数只能是相对该目录的路径，不能 `..` 越界）；复合扩展名匹配规则见 §3.5
   （`npc.scn.json` 实际按 `npc.scn.json` → `scn.json` → `json` 依次找 loader）。

---

## 1. `prototype` 可复用面（机制层，直接 `use`）

### 1.0 导入方式

```rust
// content 依赖 prototype（Cargo.toml 已就绪）
use prototype::prelude::*;
// 或按模块精确导入：
use prototype::{action::*, combat::*, random::*, resource::*, spatial::*, time::*, value::*};
```

`prototype::prelude` 导出清单见 `crates/prototype/src/lib.rs:43-65`。它**只依赖 bevy_ecs + bevy_time + rand**，
没有资产/渲染概念，正好给 `content` 当底座。

### 1.1 值 / 修正 / 概率

| 类型 | 关键签名 | 用途与坑 |
|---|---|---|
| `Value` | `struct Value(i32)`；`SCALE=1000`；`ZERO/ONE`；`from_raw(i32)`、`raw()`、`from_int(i32)`、`to_int()`（四舍五入、.5 远离零）、`to_f32_for_display()`（仅显示）、`Display` | 所有游戏数值（伤害/HP/消耗/抗性）用定点。**没有 `Add/Sub/Mul` 运算符**（combat-flows 缺口 #10），`content` 要么写 `add/sub/mul_factor` 薄封装，要么建议 Lead 收回 `prototype` |
| `Factor` | `struct Factor(i32)`；`SCALE=100`；`BASE=×1.0`、`ZERO`；`percent(bonus)`（入参是**加成量**，`percent(50)`=×1.5）、`new(raw)`、`raw()`、`apply(i32)->i32`、`Mul/MulAssign` | 倍率/百分比（抗性、速度、词条、成功率加成）。**只有 1% 粒度**（缺口 #14），需要 0.1% 精度时改用 `Value` |
| `Bounds` | `Bounds::new(min,max)`、`UNBOUNDED`、`clamp(Value)->Value` | 最终值夹取；上下限是"属性策略"，不要造全局常量 |
| `Accumulator<T: AccumulatorSpec>` | `new()`、`set_base/add_flat/add_incr/mul_more`、`accept(Modifier)`、`is_empty()`、`apply(&Value)->Value`；`T: AttributeSpec` 时 `apply_bounded` | 装备词条 / 天赋加成 / crafting 成功率修正。顺序固定：`Set → +Flat → ×Incr → ×More` |
| `Modifier` 实现 | `Set(Value)` / `Flat(Value)` / `Increased(Factor)` / `More(Factor)` | 同上；`Set` 不参与截断 |
| `Chance` | `struct Chance(i32)`（内部 1/100000）；`from_milli(i32)` 自动夹、`from_percent(i32)`、`milli()`、`display_percent()`、`roll(&mut impl Rng)->bool`；`ZERO/FULL` | 反制触发率、crafting 成功率、暴击、掉落。**没有 serde**，资产里存整数百分比再由 loader 转 |
| `Dice` | `Dice::new(NonZeroU16 count, NonZeroU16 sides, i32 bonus)`、`single(NonZeroU16)`、`roll(&mut impl Rng)->i32`、`stats()->DiceStats{min,max,expected:f32}` | 技能伤害骰 / crafting 产量。**没有 serde 且字段是 NonZeroU16**：资产 schema 用 `{count:u16,sides:u16,bonus:i32}`，loader 负责校验 >0 并构造 |

```rust
// 例：资产里 {"base_damage": {"count": 3, "sides": 6, "bonus": 4}}
let dice = Dice::new(NonZeroU16::new(a.count).ok_or(...)?, NonZeroU16::new(a.sides).ok_or(...)?, a.bonus);
let dmg = Value::from_int(dice.roll(&mut rng)); // 或有保底时 max(1, ...)
```

适合 **cast**（命中/豁免/伤害）、**voxel**（可破坏 hp、掉落概率）、**crafting**（成功判定、词条数值）。
不适合时间（见 §4.2）。

### 1.2 资源池与刻度

| 类型 | 关键签名 | 用途 |
|---|---|---|
| `Pool`（ZST 描述符） | `Computeable`（上限公式）+ `type MaxAdjustSources`；`bundle(current)` 返回三件套 tuple；重算走 `PoolMut::recompute` | 法力/耐力/HP 一类"有上限可花可恢复"的资源。`content` 若要给施法加资源消耗，先决定池子定义放 `content` 还是后续下沉 `game` |
| `Current<P>` | `new(Value)`、`current()`、`mut_current()` | 当前值组件 |
| `Max<P>` / `Final<Max<P>>` | 上限标记（复用 `P` 的公式）+ 缓存最终值 | 上限计算链 |
| `PoolView<P>` / `PoolViewMut<P>` / `PoolMut<P>` | `current/max/ratio`；`set_current/spend(Value)->bool/restore(Value)->Value/fill/is_empty/is_full`；`PoolMut::recompute` 重算上限并截断当前值 | **施法扣费直接 `spend`**（返回 false 表示不够，别先查再扣） |
| `Gauge` / `GaugeValue<P>` / `GaugeView/ViewMut` | `new(current,target)`、`current/target/mut_current/mut_target`；视图 `diff/distance/is_at_target/set_current/add/set_target` | crafting 进度条、voxel 破碎累积、heat/paradox 类刻度 |

坑：`Pool::recompute` 把"重算上限 + 把 current 截到上限"当成一个原子操作，不要另写 sync 系统；
`Pool` 的 max 依赖 `Computed`/`BaseStat` 管线，`content` 若没有完整属性链就别为了 HP 硬套 `Pool`——
可破坏 voxel 的 hp 用普通 `Value` 组件更省事。

### 1.3 时间与动作调度（cast 的核心）

| 类型/系统 | 签名（摘要） | 说明 |
|---|---|---|
| `fixed_clock()` | `fn() -> Time<Fixed>`，`DEFAULT_SIM_HZ = 60.0` | `Time::<Fixed>::from_hz(60.0)`；**Bevy 默认是 64Hz(15625µs)，必须覆盖** |
| `ExpiresAt` | `ExpiresAt(pub Duration)`；`after(now,duration)`、`remaining(now)`、`is_expired(now)` | 绝对模拟时刻（纳秒），效果/冷却/窗口到期 |
| `Expired` + `expire_deadlines` | `fn(Commands, Res<Time<Fixed>>, Query<(Entity,&ExpiresAt)>)` | 只把到期实体改成 `Expired` 标记，**不销毁**——销毁由游戏语义决定 |
| `Deadline` | `Deadline(pub Duration)`；`after(now,duration)`、`is_due(now)` | 动作/投射物/施法的下一个处理时点（`action.rs`） |
| `Due` | `Resource { deadlines: Vec<(Duration, Entity)> }`，每步重建、按 `(时间, entity)` 排序 | `collect_due` 的产物；**consumer 必须排在其后**（combat-flows 缺口 #12） |
| `DecisionSlot` | `pub Option<Entity>`；`empty()/busy(e)/is_empty()/action()` | 玩家决策槽；空则暂停 |
| `SimFlow` | `Resource enum { Advancing, Awaiting }`；`is_advancing` | 推进状态（观测用） |
| `pause_when_slot_empty` | 槽位空 → `Time<Virtual>::pause()` + `SimFlow::Awaiting` | 原型级暂停；接三类暂停后应改成 `PauseReasons` 集合（`docs/design/调度与暂停规范-v1.md` §5） |
| `resume(&mut SimFlow, &mut Time<Virtual>)` | 直接 `unpause()` | 原型级；多暂停源时**不要**直接调用它（规范 §5.4 迁移注意） |

**cast 的最小骨架（推荐直接抄）**：

```rust
use core::time::Duration;
use bevy::prelude::*;
use prototype::action::{Deadline, Due, collect_due};
use prototype::prelude::{Fixed, Time};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CastPhase { Windup, Active, Recovery }

#[derive(Component, Debug, Clone, Copy)]
pub struct Cast {
    pub phase: CastPhase,
    pub started_at: Duration,
    pub resolve_at: Duration,   // 前摇结束 / 命中时点
    pub active_until: Duration, // resolve_at + active
    pub end_at: Duration,       // active_until + recovery
    pub hit_done: bool,
}

fn now(world: &World) -> Duration {
    world.resource::<Time<Fixed>>().elapsed()
}

// 开始动作（exclusive，可被 Update 输入直接调用，也可被测试调用）
// CastTiming 是 loader 把资产 f32 秒转好的 Duration 集，定义见 §4.2
pub fn start_cast(world: &mut World, actor: Entity, timing: CastTiming) -> Entity {
    let now = now(world);
    let timestep = world.resource::<Time<Fixed>>().timestep();
    // 级联保护：至少下一固定步（调度规范 §4.5）
    let resolve_at = (now + timing.windup).max(now + timestep);
    let active_until = resolve_at + timing.active;
    let end_at = active_until + timing.recovery;
    let action = world
        .spawn((Cast { phase: CastPhase::Windup, started_at: now,
                       resolve_at, active_until, end_at, hit_done: false },
                Deadline(resolve_at)))
        .id();
    // …扣资源 / 设 ready_at / 挂 ActionInProgress / 填 DecisionSlot（见 §2.4）
    action
}

// 每步推进（放进 FixedUpdate；Due 已是本步快照；这是 exclusive system 的简化写法）
fn step_casts(world: &mut World) {
    let now = now(world);
    let timestep = world.resource::<Time<Fixed>>().timestep();
    let due: Vec<Entity> = world.resource::<Due>().deadlines.iter().map(|(_, e)| *e).collect();
    for entity in due {
        let Some(mut cast) = world.get::<Cast>(entity).copied() else { continue };
        match cast.phase {
            CastPhase::Windup => {
                // resolve effects …（命中只结算一次）
                cast.hit_done = true;
                let (phase, next) = if cast.active_until > cast.resolve_at {
                    (CastPhase::Active, cast.active_until)
                } else if cast.end_at > cast.resolve_at {
                    (CastPhase::Recovery, cast.end_at)
                } else {
                    (CastPhase::Recovery, cast.resolve_at) // 0/0 动作：本步结束
                };
                cast.phase = phase;
                if next <= now {
                    world.despawn(entity); // + 清 ActionInProgress / DecisionSlot
                } else if let Some(mut d) = world.get_mut::<Deadline>(entity) {
                    d.0 = next.max(now + timestep);
                }
                if let Some(mut c) = world.get_mut::<Cast>(entity) { *c = cast; }
            }
            CastPhase::Active => {
                cast.phase = CastPhase::Recovery;
                if cast.end_at <= now {
                    world.despawn(entity);
                } else if let Some(mut d) = world.get_mut::<Deadline>(entity) {
                    d.0 = cast.end_at.max(now + timestep);
                }
                if let Some(mut c) = world.get_mut::<Cast>(entity) { *c = cast; }
            }
            CastPhase::Recovery => {
                world.despawn(entity); // + 清 ActionInProgress / DecisionSlot
            }
        }
    }
}

// 测试里手推（与 game/combat-flows 的 step 完全一致）
fn step(world: &mut World, schedule: &mut Schedule) {
    let step = world.resource::<Time<Fixed>>().timestep();
    world.resource_mut::<Time<Fixed>>().advance_by(step);
    schedule.run(world);
}
```

> 真实实现里 `step_casts` 通常是 `fn(&mut World)` exclusive（要即时读写多个组件、要 `world.flush()` 关系），
> 和 `combat-flows::resolve_actions` 同构；上面为了短用小函数，语义不变。

坑：`collect_due` 只做快照，不消费；同一 tick 里后续系统生成的、`resolve_at <= now` 的 action
**不会**出现在本步 `Due` 中。规范建议 `resolve_at = max(now + windup, now + timestep)` 兜底
（`docs/design/调度与暂停规范-v1.md` §4.5）。

### 1.4 空间（voxel 直接用）

| 类型/函数 | 签名 | 用途 |
|---|---|---|
| `TilePos` | `{x:i32,y:i32}`；`new/offset/neighbors8()->[TilePos;8]`（从正上方顺时针） | 2D 格坐标 |
| `manhattan/chebyshev` | `(TilePos,TilePos)->u32` | 距离（4/8 方向） |
| `Shape` | `Point / Circle(u32) / Line{len,width} / Rect{w,h}`；`contains(origin,target)->bool`；`cells(origin)->Vec<TilePos>`（顺序：先 y 后 x） | 技能范围、chunk 内查询 |
| `Footprint` | `{origin:TilePos, shape:Shape}`；`single(origin)/new(origin,shape)/contains(target)` | 单位占位 |
| `line_of_sight` | `(from,to, blocked: impl Fn(TilePos)->bool)->bool`（Bresenham；起点终点不参与阻挡，终点是墙仍"看得见"） | **voxel 遮挡查天然接口**：`line_of_sight(from,to,|p| chunk.blocks(p))` |

坑（combat-flows 缺口 #8）：没有 z 轴、没有朝向/旋转，`Shape::Line` 只能朝 +x。
voxel 若是 3D（chunk + wall volume），需要 `content` 自己定义 `VoxelPos { x,y,z }` / chunk 坐标与索引；
`TilePos`/`Shape` 只用于 2D 俯视查询（例如"这一层体素的地面 footprint"）。

### 1.5 对抗 / 时长 / 衰减

| 类型 | 签名（摘要） | 用途 |
|---|---|---|
| `Contest` | `type Offense/Defense: AsRef<Value>`；`BASE=Value::from_int(50)`、`MIN=5`、`MAX=95`、`WEIGHT=Value::ONE`；`fn chance(off,def)->Chance` | 命中/闪避；公式 `clamp(50 + (攻-守)×WEIGHT, 5, 95)`（百分点） |
| `Potency` | `type Offense/Defense: AsRef<Value>`；`NEUTRAL=Factor::BASE`、`PER_POINT=Factor::new(1)`、`MIN=Factor::new(0)`、`MAX=Factor::new(250)`；`fn factor(power,save)->Factor`、`resisted(...)->bool` | 强度对豁免 → 效果倍率（时长/层数缩放）；返回 `MIN` 视为完全抵抗 |
| `ScaledDuration` | `const BASE: Duration`、`const MIN = 1ms`；`fn duration(factor)->Duration` | 状态时长缩放。**注意是静态 trait**（缺口 #13）：数据驱动的 effect 表不能直接调 `<D>::duration`，需要自己的 `match` 或 `DurationTable` |
| `DurationFactor(pub Factor)` + `apply_scaled_durations::<D>` | 组件 → 系统换算成 `ExpiresAt` 并移除因子（`Added<DurationFactor>`） | 施加带倍率时长的标准做法 |
| `Falloff` | `fn factor(&self, ring:u32)->Factor`、`fn apply(&self, ring, damage:Value)->Value`；`Option<&F>` 也实现（None = 全额） | AoE 环衰减；`game::rules::Rings(&'static [Factor])` 是现成实现 |

`content` 的 react 判定建议直接 NewType 包装 `Value` 后调这些 trait，别把公式再写一遍。

### 1.6 关系辅助

`prototype::relationship::restore_empty::<T>`（`crates/prototype/src/relationship.rs:41`）：
给 `RelationshipTarget` 加 `#[component(on_remove = restore_empty::<Targets>)]`，
让"最后一个子实体被删"时目标组件仍保留为空集合，`Changed<T>` 才会触发。
`content` 的 `Effects` / `CraftingJobs` / `Inventory` 一类关系目标直接照抄这个钩子。

### 1.7 领域 → prototype 映射建议

| 领域 | 直接复用 | 自己写 | 备注 |
|---|---|---|---|
| **cast** | `Deadline`/`Due`/`collect_due`、`Time<Fixed>`、`ExpiresAt`、`Contest`/`Potency`/`ScaledDuration`/`Falloff`、`Chance`/`Dice` | `Cast` 组件、相位机、`Cooldowns`、打断语义、`cooldown_from` | 见 §2.4 / §4.3 |
| **react/interrupt** | `Deadline`、`DecisionSlot`、`Time<Virtual>` pause、`Chance`、`Footprint`/`Facing` 形状参考 | `ReactionWindow`/`PauseReasons`、反应点/冷却（形状抄 combat-flows）、window 时长表 | 暂停必须走 `Time<Virtual>::pause()`；`pause_at = impact_at - window`（规范 §5.4） |
| **voxel** | `TilePos`/`Shape`/`Footprint`/`line_of_sight`/`manhattan`、`Value`/`Factor`/`Chance` | 3D chunk 坐标、体素材质表、solid/occluder 位、破坏 hp 与掉落 | 空间只有 2D；z 自己定义 |
| **crafting** | `Deadline`（工时完成）、`Chance`（成功/暴击）、`Value`/`Factor`（产出/词条）、`Accumulator`（词条）、关系钩子（工作台-任务） | 配方表、材料库存（建议纯整数数量）、工作站 tier 校验、副产物 | 数量别用 `Value`——材料个数是整数 |

### 1.8 `prototype` 没有、`content` 要自己补的

- **`Value` 没有算术运算符**（缺口 #10）：`add/sub/mul_factor/percent_of` 这类薄封装要么在 `content` 写一份，
  要么建议 Lead 收回 `prototype`（combat-flows 的 `math.rs` 就是候选，但它属于验证 crate，不要直接复制成依赖）。
- **周期 tick 没有原语**（缺口 #1）：`ExpiresAt` 只到期一次；DoT/持续施法要自己在 `Deadline` 上改写下一拍
  （参考 `combat-flows::effects::tick_effects` 的写法，但形状自己实现）。
- **没有数学曲线**（缺口 #6）：`sqrt`/等级曲线目前只有 combat-flows 的整数牛顿法；天赋 `levels` 成长需要
  `content` 自己的整数曲线（或 loader 预计算成倍率表，运行时只查表 —— 更符合"内容数据化"）。
- **没有事件/触发钩子**（缺口 #9）：跨系统联动用系统顺序 + 直接调用；消息只做观测（§3.1）。

---

## 2. `game` 与 `combat-flows` 的复用边界

### 2.1 `game`：可以 `use`（而且应该用）

`crates/game/src/rules.rs` 是生产层的语义层，`content` 已依赖它：

| 项 | 形状 | 用法 |
|---|---|---|
| `Accuracy`/`Evasion`/`Power`/`Save` | NewType 包 `Value`；`new(Value)`、`value()->Value`、`From<Value>`、`AsRef<Value>` | 防止命中和闪避传反；`Accuracy::new(v).chance(Evasion::new(e))` |
| `Hit` | `impl Contest<Offense=Accuracy, Defense=Evasion>` | 命中判定 |
| `Physical`/`Magical`/`Mental` | `impl Potency<Offense=Power, Defense=Save>` | 三系强度/豁免（目前常量相同，故意如此） |
| `Burn/Bleed/Stun/Freeze/Weakness` | 各 `impl ScaledDuration`（4/6/3/2/6 秒） | 状态时长缩放的**编译期默认值**；数据驱动时只能拿它当默认，不能当表 |
| `Rings(&'static [Factor])`、`FIREBALL_FALLOFF`、`FIRE_STORM_FALLOFF` | `impl Falloff` | AoE 环表；`content` 的运行时衰减表要自己从 JSON 构造 `Vec<Factor>` 再实现 `Falloff` |
| `SimSet`（11 阶段）+ `build_world(seed)` + `build_schedule()` | `crates/game/src/lib.rs:22-93` | **测试底座直接复用 `game::build_world(seed)`**（已放 `fixed_clock`/`Time<Virtual>`/`Random`/`Due`/`SimFlow`），别自己重复插；`NoParams` 之类 `content` 自己补 |

注意：`game` 目前**没有** actor/pool/talent 等运行时语义组件，只有规则与调度骨架；
`content` 若需要这些，要么自己定义在 `content`，要么建议 Lead 后续下沉到 `game`（见 §2.6）。

### 2.2 `combat-flows`：只抄形状，禁止依赖

`crates/combat-flows/src/lib.rs` 开篇明确："这不是最终规则层，而是一次'只用 prototype 能搭到什么程度'的验证"。
`content/Cargo.toml` 也没有它。所以：

- ✅ 抄：组件/字段/函数签名/错误枚举/语义顺序（尤其 cast 与 interrupt）。
- ❌ 不要：`use combat_flows::...`（会把验证层带进生产依赖）。
- ❌ 不要整文件复制 `actor.rs`（1133 行硬编码属性/生成器）：生产层 = 模板 + loader，不是代码常量。

### 2.3 关键形状速查（给 `content` 运行时组件命名/字段做参考）

**talent / cast**（`crates/combat-flows/src/talent.rs`）：

```rust
#[derive(Component, Default, Clone, Copy)]
pub struct Cooldowns { ready_at: [Duration; TalentId::COUNT] }
impl Cooldowns {
    pub const fn get(&self, id: TalentId) -> Duration;   // 绝对就绪时刻
    pub fn set(&mut self, id: TalentId, ready_at: Duration);
    pub fn is_ready(&self, id: TalentId, now: Duration) -> bool { now >= self.get(id) }
}

#[derive(Component, Clone, Copy)]
pub struct ActionInProgress { pub action: Entity }

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ActionPhase { Windup, Recovery }

#[derive(Component, Clone, Copy)]
pub struct TalentAction {
    pub actor: Entity,
    pub target: Option<Entity>,
    pub spec: TalentSpec,
    pub phase: ActionPhase,
    pub variant: bool,
    pub started_at: Duration,
    pub hit_after: Duration, // 相对 started_at
    pub end_after: Duration,
}

#[derive(Clone, Copy)]
pub struct TalentSpec {
    pub id: TalentId, pub kind: TalentKind /* Instant|Channel */,
    pub delivery: TalentDelivery /* Melee|Projectile */,
    pub duration: Duration, pub cooldown: Duration, pub cost: Value,
    pub damage: Dice, pub damage_type: DamageType,
    pub effect: Option<EffectKind>, pub effect_stacks: u8,
    pub radius: u32, pub falloff: Rings,
    pub projectile_kind: ProjectileKind,
    pub variant: Option<Variant>, pub auto_hit: bool,
}

#[derive(PartialEq, Eq)]
pub enum StartError { Dead, AlreadyActing, Controlled, OnCooldown, NotEnoughResource, VariantUnavailable }
```

`start_talent` 的完整校验顺序（`talent.rs:253-351`）：Dead → AlreadyActing → 控制（Stun/Frozen）→
冷却（`now >= ready_at`）→ 资源（`current >= cost`，不够就报错，不扣）→ 变体预扣除（要求目标有状态，
扣层数）→ 扣资源 + `ready_at = now + cooldown` → 按 `speed` 缩放时长（`scale_duration`）→
spawn `(TalentAction, Deadline::after(now, hit_after))` → 挂 `ActionInProgress` → 填 `DecisionSlot` + `resume()`。

**effects**（`crates/combat-flows/src/effects.rs`）：

```rust
#[derive(Component, Clone, Copy)]
pub struct EffectInstance { pub kind: EffectKind, pub stacks: u8, pub source: Entity }

#[derive(Component, Clone, Copy)]
pub struct TickSpec {
    pub interval: Duration,
    pub percent_of_max: i32, // 每层每 tick 最大生命百分比
    pub flat: Value,
    pub kind: DamageType,
    pub healing: bool,
}

#[derive(Component, Clone, Copy)]
#[relationship(relationship_target = Effects)]
pub struct EffectOf(pub Entity);

#[derive(Component, Default)]
#[relationship_target(relationship = EffectOf)]
#[component(on_remove = restore_empty::<Effects>)]
pub struct Effects(Vec<Entity>);

pub enum Stacking { Refresh, Stack(u8), Independent }

pub struct EffectRequest {
    pub target: Entity, pub source: Entity, pub kind: EffectKind,
    pub power: Value, pub stacks: u8, pub duration_factor: Factor,
}
```

`apply_effect` 语义（`effects.rs:262-347`）：目标 Dead → None；`EffectImmunity` 位图挡 → None；
buff 掷豁免（`SaveCheck: Potency<Value, Value>`），`factor == MIN` → None；叠层规则
`Refresh`（取 max 层 + 刷新时长）/`Stack(n)`（加层并封顶）/`Independent`（新实体）；
刷新时同时改 `ExpiresAt` 和周期 `Deadline`；spawn 后**立刻 `world.flush()`**，
保证同帧第二次施加能看到关系组件（关系目标延迟写回的坑）。

**damage**（`crates/combat-flows/src/damage.rs`）：

```rust
pub struct Attack { pub damage: Value, pub kind: DamageType, pub crit_chance: Chance,
                    pub crit_mult: Factor, pub armor_pen: Value, pub hit_override: Option<Chance> }
pub struct AttackOutcome { pub hit: bool, pub crit: bool, pub raw: Value,
                           pub after_armor: Value, pub after_resist: Value,
                           pub dealt: Value, pub converted: Value }
pub struct DamageApplied { pub dealt: Value, pub healed: Value, pub killed: bool, pub max_hp: Value }
```

纯函数层（**不碰 World，随机数由调用方给**，可复用公式）：
`apply_armor(damage, armor, penetration, hardiness)`、
`effective_resist_multiplier(resist: Factor, penetration: Factor) -> Factor`
（抗性上限 70%、易伤上限 50%）、`apply_flat_reduction`、`resolve_attack(7 个参数 + rng) -> AttackOutcome`。
落地层：`apply_outcome(&mut World, target, &outcome) -> Option<DamageApplied>`（扣/加血、`Dead` 标记）；
`meets_interrupt_threshold(applied)` = `dealt >= max_hp/10`。

**actor**（`crates/combat-flows/src/actor.rs`，只列形状，不建议整体复制）：

```rust
#[derive(Component, Clone, Copy)]
pub struct CombatStats {
    pub accuracy: Value, pub evasion: Value,
    pub physical_power: Value, pub spell_power: Value, pub mind_power: Value,
    pub physical_save: Value, pub spell_save: Value, pub mind_save: Value,
    pub armor: Value, pub armor_pen: Value,
    pub hardiness: Factor,       // 护甲最多吸收这一击的百分比
    pub crit_chance: Chance, pub crit_mult: Factor,
    pub speed: Factor,           // ×1.0 正常；200 = 动作时间减半
}

#[derive(Component, Clone, Copy, Default)]
pub struct Resistances { values: [Factor; DamageType::COUNT] } // 存承伤倍率，不是"抗性%"
#[derive(Component, Clone, Copy, Default)]
pub struct Penetrations { values: [Factor; DamageType::COUNT] } // 抗性穿透（百分点）
#[derive(Component, Clone, Copy, Default)]
pub struct DamageReduction { values: [Value; DamageType::COUNT] }
#[derive(Component, Clone, Copy, Default)]
pub struct Affinity { values: [Factor; DamageType::COUNT] } // 伤害转治疗比例
```

`DamageType`（8 种：Physical/Fire/Cold/Lightning/Acid/Arcane/Mind/Blight）、`PowerKind`
（Physical/Spell/Mind）、`Faction`、`Dead`、`Facing{dx,dy}`、六主属性、9 个派生属性、
`sync_combat_stats`（把 9 个 `Final<Computed>` 同步进 `CombatStats`，因为 `Computed` 一次只产出一个值）、
`ActorConfig`+`spawn_actor`、`attach_equipment/adjust`。**content 的 NPC 资产字段可以按这套命名对齐**，
但数值来源必须是 JSON，不是 `spawn_actor` 里的常量。

**reaction**（`crates/combat-flows/src/reaction.rs`，react 系统直接抄语义）：

```rust
pub enum ReactionKind { Block, Reflect, Intercept }   // 硬编码 3 种；content 应改成数据驱动 kind
pub const fn cooldown(self) -> Duration                // Block 2s / Reflect 8s / Intercept 4s（硬编码）
pub struct ReactionPoints { pub current: u8, pub max: u8 }   // 默认 3/3，不自动恢复
pub struct ReactionCooldowns { ready_at: [Duration; ReactionKind::COUNT] }
pub fn can_react(world, defender, kind, attacker_position, now) -> bool
// 检查顺序：Dead / Surprised / 反应点 > 0 / 冷却 / 朝向正面 180°
```

### 2.4 必须照抄的语义规则（不是代码，是行为）

| 规则 | 出处 | content 的处理 |
|---|---|---|
| 前摇结束前打断：**不结算效果、半冷却、资源与变体层数不返还**、清槽位 | `调度规范` §4.3、`talent.rs:584-616` | `interrupt_cast(world, actor, now)`：despawn action → remove `ActionInProgress` → 清 `DecisionSlot` → `ready_at = now + cooldown/2`；**不 refund** |
| 半冷却从**打断时刻**起算 | `调度规范` §4.3 | 不是从原 `started_at` 或 `ready_at` 起算 |
| 结算后（`resolve_at` 已过）只能提前结束后摇，不能撤销效果 | `调度规范` §4.3 | 相位机区分 `hit_done`，打断分支只在 `!hit_done` 时走"取消" |
| 同名动作禁止叠加 | `ActionInProgress` | 开始前检查 `ActionInProgress` |
| 单次伤害 ≥10% 最大生命触发打断 | `talent.rs:474-478`、`damage.rs:240` | 在伤害落地后调 `interrupt_cast`（content 里可直接调用 + 明确规则） |
| 玩家动作占 `DecisionSlot`，槽空才暂停；怪物无槽 | `action.rs`、`talent.rs:343-348` | content 的 cast 系统别自己发明暂停开关，统一 `Time<Virtual>` |
| 暂停原因用集合，全部清空才 `unpause` | `调度规范` §5.2 | 若 content 引入反应窗口暂停，用 `PauseReasons { user, pc_slot_empty, threat }`，放 `AfterFixedMainLoop` |

### 2.5 `combat-flows` 里硬编码、`content` 必须变成数据的常量

| 常量 | 位置 | content 数据字段 |
|---|---|---|
| 技能 spec 全部（时长/冷却/消耗/伤害/效果/半径/衰减/变体） | `talent.rs:61-138` | `talents` 资产 |
| `EffectKind` 9 种 + 时长/叠层/周期/强度系 | `effects.rs:35-166` | `effects` 资产（kind 改私有 enum 或 `EffectId(u16)`） |
| `INSTANT_HIT_DELAY = 200ms` | `talent.rs:36` | 技能 asset 的 `windup`（或 `instant_hit_delay` 全局配置） |
| 抗性上限 70% / 易伤上限 50% | `damage.rs:34-36` | 是否全局常量：建议留在代码（规则），不进内容 |
| 反应种类/冷却/反应点默认 3 | `reaction.rs:20-69` | `react` 资产 |
| AoE 环表 | `game/rules.rs:183-187`、`talent.rs:38` | 技能 asset 的 `falloff` 数组 |
| 天赋等级曲线 `talent_level_factor` | `combat-flows/math.rs:86` | `levels` 表；**建议 loader 预计算每级倍率**，运行时只查表 |
| 六主属性/派生公式 | `actor.rs:509-657` | 角色模板 asset 直接给最终数值，公式留规则层 |

### 2.6 `combat-flows` 已知缺口（lib.rs 1-14）对本 crate 的直接后果

| # | 缺口 | content 的应对 |
|---|---|---|
| 1 | 周期 tick 无原语 | 持续伤害/引导段：`Deadline` 链式改写（每次到点重排下一拍） |
| 2 | 动作中途没有"反应窗口"暂停触发条件 | 新增 `threat` 暂停原因 + `pause_at` deadline（规范 §5.4） |
| 3 | `Adjust` 没有 `Set` | 若 content 需要"覆盖属性"修正，自己定义或只在内容层用 `Value` 直接写 |
| 4 | `AttributeSpec::BOUNDS` 没接进 `recompute` | 抗性 70% 之类上限写在伤害管线/loader 校验，不要指望属性规格自动生效 |
| 5 | `Computed` 一次只产一个 `Value` | 多字段快照（如 `CombatStats`）必须额外同步系统（参考 `sync_combat_stats`） |
| 6 | 没有数学曲线 | 成长曲线在 loader 预计算/查表 |
| 8 | 没有方向/旋转 | voxel 若需要朝向范围，自己算；`Shape::Line` 只有 +x |
| 9 | 没有事件/触发钩子 | 用系统顺序/直接调用；消息仅观测 |
| 10 | `Value` 无运算符 | content 内写薄封装或建议下沉 `prototype` |
| 13 | `ScaledDuration` 是静态 trait | 数据驱动时长 → `DurationTable`（`EffectId -> Duration`） |
| 14 | `Factor` 1% 粒度 | 0.1% 级数值（如"每层 +1.2 系数"）改用 `Value` |

**建议**（给 Lead 的取舍）：若后续 app 层要直接用这些语义组件，`CombatStats`/`Resistances`/`DamageType` 这类
**生产语义**应下沉到 `game`（或 `game::actor`），`content` 只负责"资产 → 模板 payload"；
否则 `content` 定义一份、app 再定义一份，同一语义两处漂移。§2.3 已给出可对齐的字段形状。

---

## 3. Bevy 0.20.1 API（以 0.20.1 源码为准）

### 3.1 消息（Message）与事件（Event）

**事实（0.20.1 源码）**：

- 缓冲事件叫 `Message`：`bevy_ecs-0.20.1/src/message/mod.rs:89` `pub trait Message: Send + Sync + 'static`，
  `#[derive(Message)]` 来自 `bevy_ecs_macros::Message`，在 `bevy::prelude` 里（`Message`, `MessageWriter`,
  `MessageReader`, `MessageMutator`, `Messages`, `PopulatedMessageReader`）。
- 注册：`bevy_app-0.20.1/src/app.rs:427` `pub fn add_message<M: Message>(&mut self) -> &mut Self`。
  **0.20.1 没有 `add_event`**（bevy_app/bevy_ecs 全量 grep 无 `fn add_event`）。
- 写入：`MessageWriter<M>::write(&mut self, M) -> MessageId<M>`（`message_writer.rs`），
  内部是 `ResMut<Messages<M>>`，所以**同一系统不能同时声明同类型的 Writer 和 Reader**。
- 读取：`MessageReader<M>::read() -> MessageIterator<'_, M>`（逐系统独立游标，读一次后不再重复读）、
  `read_with_id()`、`par_read()`、`len()`、`is_empty()`、`clear()`。
- 缓冲：`Messages<M>` 是双缓冲 Resource，必须**每帧/每固定步调用一次 `Messages::update()`**；
  App 里由 `SubApp` 默认在 `First` 调度 `message_update_system`（`sub_app.rs:88-100`），
  所以 `add_message` 之后无需手动清。
- `Event` 只剩 Observer 语义：`#[derive(Event)]` + `app.add_observer(...)` / `commands.trigger(...)` /
  `world.trigger(...)`（`bevy_ecs/src/event/mod.rs:89`）。`AssetEvent<A>` 本身也是 `Message`
  （`bevy_asset-0.20.1/src/event.rs`），不是 Event。

**App 路线（推荐给 content 的观测消息）**：

```rust
use bevy::prelude::*; // Message / MessageWriter / MessageReader 都在这里

#[derive(Message, Debug, Clone, Copy)]
pub struct CastStarted { pub actor: Entity, pub talent: TalentId }

#[derive(Message, Debug, Clone, Copy)]
pub struct CastResolved { pub actor: Entity, pub talent: TalentId, pub target: Option<Entity> }

// 注册（必须在系统之前；AssetPlugin/TimePlugin 之后即可）
app.add_message::<CastStarted>()
   .add_message::<CastResolved>();

// 写
fn announce_start(mut writer: MessageWriter<CastStarted>, /* … */) {
    writer.write(CastStarted { actor, talent });
}

// 读（日志/UI/回放；同一个系统里不要同时要同类型 Reader+Writer）
fn log_cast(mut reader: MessageReader<CastStarted>) {
    for msg in reader.read() {
        info!("cast started: {:?} by {:?}", msg.talent, msg.actor);
    }
}
```

**只有 `World` + `Schedule`（content 的无头测试/确定性回放）**：

```rust
use bevy::ecs::message::{MessageRegistry, message_update_system};

let mut world = World::new();
// 建 Messages<M> 资源 + 登记到 MessageRegistry（等价于 App::add_message 的核心动作）
MessageRegistry::register_message::<CastStarted>(&mut world);

// 发：返回 Option<MessageId<M>>；未注册时 log::error 并返回 None（不会 panic）
world.write_message(CastStarted { actor, talent });

let mut schedule = Schedule::default();
// 每 tick 先 update 双缓冲；否则缓冲无限增长（读游标不回退，但内存不回）
schedule.add_systems(message_update_system);
schedule.add_systems(/* 写消息的系统 */);
schedule.add_systems(/* 读消息的系统 */);
```

> 如果连 `MessageRegistry` 都不想要，最小做法是 `world.init_resource::<Messages<M>>()`，
> 然后自己每 tick `world.resource_mut::<Messages<M>>().update()`。
> `world.write_message` 的源码：`bevy_ecs-0.20.1/src/world/mod.rs:3041`（资源缺失时只 log error）。
> 官方 standalone 例子：`bevy_ecs-0.20.1/examples/events.rs`（World+Schedule 全套写法，可直接抄）。

**给 content 的消息清单（只观测，不承载因果；因果仍用直接调用/系统顺序）**：
`CastStarted` / `CastResolved` / `CastInterrupted` / `ReactionWindowOpened` / `ReactionChosen` /
`VoxelDestroyed` / `CraftCompleted` / `CraftFailed`。伤害类消息建议 `DamageObserved`（`技术规格` §7 的命名）。

### 3.2 `Time<Fixed>` 步进

**事实**：

- `Time<Fixed>` 默认 **64Hz = 15625µs**（`bevy_time-0.20.1/src/fixed.rs:76`），仓库惯例 60Hz：
  `Time::<Fixed>::from_hz(60.0)` → 每步 16_666_667ns（`fixed_clock()`，`prototype/src/time.rs:39-41`）。
- `advance_by(delta)`（`time.rs:223`）、`timestep()`（`fixed.rs:114`）、`set_timestep()`（`fixed.rs:128`）、
  `elapsed()` / `delta()` / `elapsed_secs()`。
- `Time<Virtual>`：`pause()`/`unpause()`/`is_paused()`（`virt.rs:219-231`）。暂停 → Virtual delta = 0 →
  Fixed 不推进（`fixed.rs` 文档：固定步跟随 Virtual）。
- 在 **App 里禁止**手动 `advance_by`（`调度规范` §8.7）；只有测试/裸 `World` 才手推。

**测试脚手架（仓库惯例，直接抄）**：

```rust
fn step(world: &mut World, schedule: &mut Schedule) {
    let step = world.resource::<Time<Fixed>>().timestep();
    world.resource_mut::<Time<Fixed>>().advance_by(step);
    schedule.run(world);
}
// `game`/`combat-flows` 的测试都用这个；`Time<Fixed>` 由 game::build_world / fixed_clock() 插入
```

**App 集成测试（0.20.1 提供确定性策略，不用手推）**：

```rust
use bevy::time::{TimePlugin, TimeUpdateStrategy};

app.add_plugins(TimePlugin)                                  // 插入 Time/Real/Virtual/Fixed
   .insert_resource(Time::<Fixed>::from_hz(60.0))            // 覆盖默认 64Hz
   .insert_resource(TimeUpdateStrategy::FixedTimesteps(1));  // 每次 app.update() 恰好 1 个固定步
```

`TimeUpdateStrategy::FixedTimesteps(n)` 的文档原文："a call to `App::update` will always run the fixed
loop exactly n times."（`bevy_time-0.20.1/src/lib.rs:125-128`）。虚拟时间暂停时固定循环仍不跑。

坑（`调度规范` §2.2）：`while expend()` 不会在循环中重新检查 `Time<Virtual>` 是否暂停——
在 `FixedUpdate` 里暂停，本帧剩余固定步仍可能跑完；暂停应用必须放 `RunFixedMainLoop::AfterFixedMainLoop`。

### 3.3 `Commands` / `Query` / `SystemSet`

**Commands（0.20.1 签名已核对）**：

```rust
fn spawn_and_mark(mut commands: Commands, actor: Entity) {
    let action = commands.spawn((Cast::default(), Deadline::after(Duration::ZERO, Duration::from_secs(1)))).id();
    commands.entity(actor).insert(ActionInProgress { action });
    commands.entity(action).remove::<Deadline>();
    commands.entity(action).despawn();
    commands.spawn_empty();                       // 只要 Entity 占位时
    commands.queue(|world: &mut World| { /* 需要 &mut World 的延迟操作 */ });
}
```

- `Commands::spawn(impl Bundle)`、`spawn_empty()`、`entity(Entity)`、`queue(impl Command)`；
  `EntityCommands::{insert, remove::<B>, despawn}`（`bevy_ecs/src/system/commands/mod.rs`）。
- **多组件读写 + 同帧可见**：用 exclusive `fn(world: &mut World)`，别用 Commands（命令在
  `apply_deferred` 才生效，同一函数内看不到刚 spawn 的组件；combat-flows 的
  `start_talent/resolve_actions/apply_effect` 全是 exclusive，需要时 `world.flush()`）。

**Query 过滤**（仓库已有例子）：

```rust
fn systems(
    actors: Query<(Entity, &mut Cast), (With<ActionInProgress>, Without<Dead>)>,
    changed: Query<&Cast, Changed<Cast>>,
    added: Query<&Voxel, Added<Voxel>>,
    either: Query<&EffectInstance, Or<(With<Burning>, With<Frozen>)>>,
) { /* … */ }
```

`With/Without/Added/Changed/Or/Has` 都在 `bevy::prelude`。

**SystemSet + chain（App 与裸 Schedule 都支持）**：

```rust
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContentSet { Recompute, Cast, React, Voxel, Crafting }

// App
app.configure_sets(FixedUpdate, (
    ContentSet::Recompute, ContentSet::Cast, ContentSet::React,
    ContentSet::Voxel, ContentSet::Crafting,
).chain());
app.add_systems(FixedUpdate, (
    collect_due.in_set(ContentSet::Cast),
    step_casts.in_set(ContentSet::Cast),
).chain());

// 裸 Schedule（content 的 build_schedule）
let mut schedule = Schedule::default();
schedule.configure_sets((ContentSet::Cast, ContentSet::React).chain());
schedule.add_systems(collect_due.in_set(ContentSet::Cast));
```

仓库现成参照：`crates/game/src/lib.rs:68-93`（11 段 SimSet chain）、
`crates/combat-flows/src/schedule.rs:64-118`（9 段 CombatSet + 系统注册）。
`IntoScheduleConfigs` 在 `bevy::prelude` 里，`(.chain())` 直接可用。

### 3.4 `AssetServer` / `AssetPlugin` 无头初始化

**canonical 最小组合（Bevy 自己的 headless 资产测试就是这三件套，
`bevy_asset-0.20.1/src/processor/tests.rs:364`）**：

```rust
use std::path::Path;
use bevy::prelude::*;
use bevy::app::TaskPoolPlugin;
use bevy::asset::{AssetApp, AssetMetaCheck, AssetPlugin, AssetServer, Assets, Handle};
use bevy::asset::{AssetLoader, LoadContext, io::Reader, AsyncReadExt};

// 1) 资产目录：仓库根的 data/（file_path 是目录，不是文件）
fn data_root() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../data")
        .to_string_lossy()
        .into_owned()
}

// 2) App：TaskPoolPlugin 必须在 AssetPlugin 之前（AssetServer 用 IoTaskPool 做异步 IO）
let mut app = App::new();                       // 只有 MainSchedulePlugin + AppExit message，不是 DefaultPlugins
app.add_plugins((
    TaskPoolPlugin::default(),
    AssetPlugin {
        file_path: data_root(),
        meta_check: AssetMetaCheck::Never,      // 不找 .meta；默认 Always（没有 .meta 会回退默认 meta）
        ..Default::default()
    },
));

// 3) 先插件，后注册（register_asset_loader 内部会 resource::<AssetServer>()，顺序反了会 panic）
app.init_asset::<TalentAsset>()
   .register_asset_loader(TalentLoader);

// 4) 发起加载（路径相对 file_path；Handle 必须存进 Resource 保持强引用）
let handle: Handle<TalentAsset> = app.world().resource::<AssetServer>()
    .load("talents/fireball.talent.json");
app.insert_resource(TalentHandles(handle.clone()));

// 5) 轮询：无头测试必须有界循环，失败要 assert 出来
let mut ok = false;
for _ in 0..1_000 {
    app.update();
    if app.world().resource::<AssetServer>().is_loaded_with_dependencies(&handle) {
        ok = true;
        break;
    }
}
assert!(ok, "asset failed to load in 1000 frames");
let asset = app.world().resource::<Assets<TalentAsset>>()
    .get(&handle).expect("loaded asset must exist");
```

**Loader 骨架**（仓库已有可运行样例：`crates/test_config/src/main.rs:124-150`）：

```rust
#[derive(Default, TypePath)]
pub struct TalentLoader;

impl AssetLoader for TalentLoader {
    type Asset = TalentAsset;          // TalentAsset: Asset + TypePath，见 bevy_asset/src/lib.rs:454
    type Settings = ();
    type Error = std::io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        _load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut content = String::new();
        reader.read_to_string(&mut content).await?;
        serde_json::from_str(&content).map_err(std::io::Error::other)
    }

    fn extensions(&self) -> &[&str] { &["talent.json"] }
}
```

**坑与事实**：

- `App::new()` **不包含** `TaskPoolPlugin` / `AssetPlugin` / `TimePlugin`，只装 `MainSchedulePlugin` +
  `AppExit` message（`bevy_app-0.20.1/src/app.rs:108-134`）。
- `register_asset_loader` 实现：`self.world().resource::<AssetServer>().register_loader(loader)`
  （`bevy_asset/src/lib.rs:609-615`）→ 没有 `AssetServer` 会 panic，必须先加 `AssetPlugin`。
- `init_asset::<A>()` 会自动做：`insert_resource(Assets<A>)`、`add_message::<AssetEvent<A>>()`、
  `add_message::<AssetLoadFailedEvent<A>>()`、`register_type::<Handle<A>>()`、PreUpdate/PostUpdate 系统
  （`bevy_asset/src/lib.rs:656-688`）→ 不要再手动 `add_message::<AssetEvent<A>>()`。
- `Handle` 有 `#[must_use]`；加载中/加载后都要有强句柄，否则资产被释放（`asset_server.load` 文档）。
- 查状态：`AssetServer::is_loaded(&handle)`（只根）、`is_loaded_with_dependencies(&handle)`（含递归依赖）、
  `get_load_state(&handle) -> Option<LoadState>`（`NotLoaded/Loading/Loaded/Failed(Arc<AssetLoadError>)`）、
  `get_load_states` 一次拿三个（`server/mod.rs:1053-1172`，`LoadState` 定义在 `:2114`）。
- 也可读 `AssetEvent<A>` 消息（`Added/LoadedWithDependencies/Modified/Removed/Unused`）做观测。
- 无头测试**别用 `DefaultPlugins`**（窗口/渲染/音频都来）；只用上面三件套。
- 资产路径安全：`AssetPlugin::unapproved_path_mode` 默认 `Forbid`，`load()` 传的路径不能含 `..`
  逃出 `file_path`；用 `data_root()` + 相对路径即可。
- 无头资产 App 不装 `TimePlugin` 就没有 `Time<Fixed>`；若同一 App 还要跑 content 系统，补
  `TimePlugin` + `insert_resource(Time::<Fixed>::from_hz(60.0))`。

### 3.5 复合扩展名匹配规则（源码事实，供 bsn 探针交叉验证）

`bevy_asset-0.20.1/src/server/loaders.rs:155-238`（`find`）+ `path.rs:502-541`：

1. 加载 `Handle<A>` 时带 `TypeId`：若 `A` **只注册了 1 个 loader** → 直接按类型命中，扩展名不参与；
   若 `A` 注册了多个 loader → 用扩展名消歧；**若 `A` 一个 loader 都没注册 → 直接加载失败**
   （源码里 `type_id_to_loaders.get(&type_id)?` 提前返回 None，不会回退到扩展名）。
2. 扩展名解析顺序：`get_full_extension()`（**第一个 `.` 之后全部**）→ `iter_secondary_extensions()`
   （后续每个 `.` 之后的部分）。
   - `wolf.npc.scn.json` 的 full = `npc.scn.json`，secondary = `scn.json`、`json`；
   - 注册 `&["npc.scn.json"]` 可精确命中；注册 `&["scn.json"]` 也能兜底命中（secondary 匹配）。
3. 同一扩展名注册多个 loader 会 `warn!("Duplicate AssetLoader registered ...")`，且除非 `.meta` 指定 loader，
   否则**后注册者生效**（`indices.last()`）。
4. 结论：**每个领域一个私有 Asset 类型 + 一个 loader（`&["<domain>.json"]`）最稳**；
   若两个 loader 都想吃 `"json"`，用不同 Asset 类型 + 复合扩展名区分。

---

## 4. 选型建议（给 `content` 实现者）

### 4.1 运行时系统：裸 `World`+`Schedule`，还是 App 插件？

**建议：双形态，领域逻辑不依赖 App。**

| 层 | 写法 | 理由 |
|---|---|---|
| 领域逻辑（cast/react/interrupt/voxel/crafting） | 普通 system + **exclusive 入口** `fn(world: &mut World, ...)`；提供 `build_world()/build_schedule()/tick()` 测试脚手架 | 对齐 `game`/`combat-flows`：无头、确定性、可 `advance_by` 手推；入口函数能在 `Update` 输入里直接调用，也能在测试里直接调 |
| 资产加载 | `AssetPlugin` + loader，只在 App/集成测试里 | bevy_asset 依赖 App 的 schedule 与 async IO；资产是"启动期数据"，不要塞进固定步循环 |
| App 集成 | 薄 `Plugin`：加 `configure_sets`、把系统挂到 `FixedUpdate`、`add_message`、启动期加载资产 | 只有这里需要 `App` |

```rust
// crates/content/src/lib.rs 对外骨架（建议）
pub fn build_world(seed: u64) -> World {
    let mut world = game::build_world(seed); // 复用 prototype 基础资源，不重复插
    world.insert_resource(ContentDb::default());     // 资产 payload（load 完成后填）
    world.insert_resource(VoxelIndex::default());
    world.insert_resource(ReactionTable::default());
    world
}

pub fn build_schedule() -> Schedule {
    let mut schedule = Schedule::default();
    schedule.configure_sets((ContentSet::Cast, ContentSet::React, ContentSet::Voxel, ContentSet::Crafting).chain());
    schedule.add_systems((collect_due.in_set(ContentSet::Cast), step_casts.in_set(ContentSet::Cast)).chain());
    // …react / voxel / crafting
    schedule
}

pub struct ContentPlugin { pub data_root: String }
impl Plugin for ContentPlugin {
    fn build(&self, app: &mut App) {
        // 资产 + App 系统接线；领域逻辑函数本身不依赖 App
    }
}
```

> 资产数据进入 World 的方式：加载完成后把 `Assets<T>` 里的内容转成 `ContentDb` Resource
> （或直接 hold `Handle<T>` 让系统读 `Assets<T>`）。**推荐前者**：无头测试里
> `build_world` 可以直接塞 hand-written `ContentDb`，不需要跑 App/资产。

### 4.2 f32 秒 vs `Duration`/整数 tick（本文最关键的选型）

**推荐折中 = 用户 spec 的 f32 只停在"资产 schema + UI 派生视图"两层，运行时权威状态一律 `Duration`。**

| 层 | 表示 | 说明 |
|---|---|---|
| 资产 JSON / serde struct | **f32 秒**（用户 spec 的 `windup/active/recovery/cooldown`） | 作者友好，与 `设计B-战斗系统规格-v4` 的 `SkillSpec { duration: f32, cooldown: f32 }` 一致 |
| loader 边界 | **一次性校验 + 转 `Duration`（整数纳秒）** | `Duration::try_from_secs_f64`（负/NaN/溢出报错）；可再加"最大 60s"之类内容校验 |
| 运行时 ECS | **绝对时刻 `Duration`**：`resolve_at` / `end_at` / `ready_at`；用 `Deadline`/`ExpiresAt` 调度 | 确定性、可回放、暂停安全（暂停时 `Time<Fixed>` 不走，绝对时刻天然冻结）、与 `Due`/`collect_due` 完全兼容 |
| UI/表现（可选） | 需要 f32 时从 `Duration` **派生**（`remaining.as_secs_f32()`） | 只读视图，绝不反向写回权威状态 |

**方案 A（推荐）：资产 f32 → loader 转 Duration → 运行时绝对时间**

```rust
use core::time::Duration;
use serde::Deserialize;
use bevy::prelude::*;

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct CastTimingAsset {
    pub windup: f32,    // 秒
    pub active: f32,    // 秒（0 = 单点生效）
    pub recovery: f32,  // 秒
    pub cooldown: f32,  // 秒
}

#[derive(Debug, Clone, Copy)] // 已转好的运行时表，放 ContentDb，不是 ECS 组件
pub struct CastTiming {
    pub windup: Duration,
    pub active: Duration,
    pub recovery: Duration,
    pub cooldown: Duration,
}

fn secs(v: f32) -> Result<Duration, std::io::Error> {
    // NaN / 负数 / 溢出都会 Err；也可在这里加内容校验（如 <= 60s）
    Duration::try_from_secs_f64(v as f64).map_err(std::io::Error::other)
}

impl CastTimingAsset {
    pub fn validate(self) -> Result<CastTiming, std::io::Error> {
        Ok(CastTiming {
            windup: secs(self.windup)?,
            active: secs(self.active)?,
            recovery: secs(self.recovery)?,
            cooldown: secs(self.cooldown)?,
        })
    }
}

// 运行时
#[derive(Component, Debug, Clone, Copy)]
pub struct Cast {
    pub talent: TalentId,
    pub actor: Entity,
    pub target: Option<Entity>,
    pub phase: CastPhase,
    pub started_at: Duration,
    pub resolve_at: Duration,   // now + windup（命中时点）
    pub active_until: Duration, // resolve_at + active
    pub end_at: Duration,       // active_until + recovery
    pub hit_done: bool,
}

pub fn start_cast(world: &mut World, actor: Entity, target: Option<Entity>, id: TalentId) -> Entity {
    let now = world.resource::<Time<Fixed>>().elapsed();
    let timing = /* 从 ContentDb 查 CastTiming */;
    // 级联保护：至少下一固定步（调度规范 §4.5）
    let timestep = world.resource::<Time<Fixed>>().timestep();
    let resolve_at = (now + timing.windup).max(now + timestep);
    let active_until = resolve_at + timing.active;
    let end_at = active_until + timing.recovery;
    world.spawn((
        Cast { talent: id, actor, target, phase: CastPhase::Windup,
               started_at: now, resolve_at, active_until, end_at, hit_done: false },
        Deadline(resolve_at),
    )).id()
}
```

**方案 B（按 spec 字面在运行时存 f32 倒计时；不推荐，仅列写法与问题）**

```rust
#[derive(Component)]
pub struct CastF32 {
    pub windup: f32, pub active: f32, pub recovery: f32, pub cooldown: f32,
    pub remaining: f32, // 每步 -= delta_secs()
}

fn tick_casts_f32(time: Res<Time<Fixed>>, mut q: Query<&mut CastF32>) {
    let dt = time.delta_secs(); // f32：16_666_667ns -> 0.016666667
    for mut c in &mut q {
        c.remaining -= dt;
        if c.remaining <= 0.0 { /* 相位切换 / 结算 */ }
    }
}
```

问题（都能在测试里量化出来）：

1. **累积误差**：f32 无法精确表示 16.666667ms 的一步；60 步后 `elapsed`（整数 ns）与 f32 累减结果必然不相等，
   长战斗/回放会漂移；`0.1 + 0.2 != 0.3` 这类比较在边界上抖动。
2. **不可回放**：`技术规格` §10 要求逻辑只用整数、每步存 `state_hash`；f32 比较/存档不可复现。
3. **与现有调度脱节**：`Due`/`Deadline`/`ExpiresAt` 全是 `Duration`；混用两套时间会多出同步代码。
4. **暂停/倍速语义要自己维护**：虽然 `Time<Virtual>` 暂停时 `delta=0` 能"碰巧正确"，
   但任何 `run_if` 兜底或 `Time<Real>` 误用都会破坏它。
5. 只有在**表现层**（`Time<Real>` 驱动的前摇条插值、飘字动画）用 f32 才是合理的。

**方案 C（整数 tick，只在需要"按固定步对齐/回放"时用）**

```rust
fn duration_to_ticks(d: Duration, timestep: Duration) -> u32 {
    let ts = timestep.as_nanos().max(1);
    d.as_nanos().div_ceil(ts) as u32 // ceil：保证不早于标称时长
}

fn start_cast_ticks(now: Duration, windup: Duration, timestep: Duration) -> Duration {
    now + timestep * duration_to_ticks(windup, timestep)
}
```

适用：内容要求"前摇必须是 N 个 tick"、需要逐 tick 回放/网络同步。代价：非 60Hz 整除的秒数会被量化
（`调度规范` §4.4 已记录）；默认不需要。

**结论一句话**：
- **资产 schema 用 f32 秒（满足用户 spec 与设计文档）**；
- **运行时用 `Duration` 绝对时刻（满足仓库确定性/暂停/回放铁律）**；
- 如果外部契约强制运行时组件出现 f32 字段，就把 f32 当**只读镜像**（每次相位切换从 `Duration` 重算），
  永远不要用 f32 做权威倒计时。

### 4.3 cast/react/interrupt 的字段设计建议

```rust
// 资产（talents 域）：f32 秒，符合 spec
#[derive(serde::Deserialize)]
pub struct TalentTimingAsset {
    pub windup: f32, pub active: f32, pub recovery: f32, pub cooldown: f32,
    pub cooldown_from: CooldownFrom, // Start | Resolve | End（见下）
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CooldownFrom { Start, Resolve, End }

// 运行时：绝对 Duration
pub enum CastPhase { Windup, Active, Recovery }

pub struct Cast {
    pub phase: CastPhase,
    pub started_at: Duration,   // start 时刻
    pub resolve_at: Duration,   // 前摇结束 / 命中时点
    pub active_until: Duration, // resolve_at + active（active == 0 时 == resolve_at）
    pub end_at: Duration,       // active_until + recovery（= 后摇结束）
    pub hit_done: bool,
    pub cooldown_from: CooldownFrom,
}
```

- **相位机**：`Windup`（`now < resolve_at`）→ 到点结算一次（`hit_done = true`，`Deadline` 改写为
  `active_until` 或 `end_at`）→ `Active`（可选；引导/持续段按 `Deadline` 链式 tick）→ `Recovery`
  （`now >= end_at` 时 despawn + 清槽）。**权威时间只需两个绝对时刻**（`resolve_at`、`end_at`），
  `active_until` 可恒存（`active == 0` 时等于 `resolve_at`）也可存成 `Option<Duration>`——
  只有需要表现/子步骤时才单独用它。
- **`cooldown_from` 语义**：
  `Start` → `ready_at = started_at + cooldown`；`Resolve` → `resolve_at + cooldown`；
  `End` → `end_at + cooldown`。loader 直接算成 `Duration` 存表，运行时按 enum 取 anchor。
- **打断**（对齐 §2.4）：`interrupt_cast(world, actor, now)`：
  - `!hit_done`：despawn action、remove `ActionInProgress`、清 `DecisionSlot`、`ready_at = now + cooldown/2`、
    **不返还**资源/变体层数（`调度规范` §4.3 / T6）；
  - `hit_done`：效果已发生，只允许"按规则提前结束后摇"（不撤销效果）。
- **react**：`ReactionWindow { pause_at, impact_at, kind, source, target }` + `Deadline(pause_at)`；
  `pause_at = impact_at - reaction_window`，窗口 ≥ 2 个 timestep，不足则 clamp 到 now
  （`调度规范` §5.4）；暂停走 `PauseReasons.threat = true` + `Time<Virtual>::pause()`，
  玩家在 `Update` 决定，清 `threat` 后 `AfterFixedMainLoop` 统一 `unpause`。
- **冷却存储**：`Cooldowns { ready_at: Vec<Duration> }`，索引 = loader 分配的 `TalentId(u16)`；
  `ready_at` 初值 `Duration::ZERO`（`Time<Fixed>::elapsed` 从 0 开始 → 开局面板全就绪）。
- **资源**：若加 Mana/Stamina，`PoolViewMut::spend` 返回 `bool`，失败即 `StartError::NotEnoughResource`；
  池子定义建议等 Lead 决定放 `content` 还是下沉 `game`（§2.6 末尾）。

### 4.4 其他选型清单

1. **ID 与索引**：`TalentId(u16)` / `EffectId(u16)` / `RecipeId(u16)` 由 loader 按排序后的 JSON id 列表分配；
   `ContentDb` 里保存 `Vec<Spec>`（索引即 id）+ `name -> id` 的查找表。逻辑里只遍历 `Vec`，
   **不要用 HashMap 迭代顺序影响结果**（`技术规格` §10.4）。
2. **effect 数据化**：`EffectKind` 不要抄 combat-flows 的 9 种硬编码 enum，定义 `EffectId` +
   `EffectSpec` 表（时长/叠层/周期/强度系/是否 buff/免疫位）；`EffectInstance { id, stacks, source, expires_at }`；
   周期 tick 用 `Deadline` 链式改写（每拍 `deadline = now + interval`）。
3. **voxel**：`VoxelChunk` 资源（材质位图/solid/occluder/可破坏 hp/palette）由 loader 产出；
   查询层用 `TilePos`/`Shape` + `line_of_sight`（§1.4）；3D 坐标自己定义，别改 `prototype::spatial`。
4. **crafting**：`CraftJob { recipe, station, started_at, end_at }` + `Deadline(end_at)`；
   配方/材料/工作台表放 `ContentDb`；成功判定 `Chance`，产出用 `commands.spawn` 或消息（观测）。
   材料数量用整数（`u32`），不要 `Value`。
5. **消息只观测**：cast/react/crafting 的"因果"继续用直接调用 + 系统顺序（`技术规格` §0 铁律 5、§7）；
   消息供日志/UI/回放，名称见 §3.1。
6. **测试**：content 单测用 `game::build_world` + `build_schedule` + `step()`；
   资产 loader 测试用 §3.4 的 headless App；两者分开，不要为了测 cast 去启动完整 App 资产加载。

---

## 5. 附录

### A. 最小可抄测试骨架（content 版）

```rust
use bevy::prelude::*;
use prototype::action::{Due, collect_due};

fn content_world(seed: u64) -> World {
    let mut world = game::build_world(seed);      // fixed_clock / Time<Virtual> / Random / Due / SimFlow
    world.insert_resource(content::ContentDb::for_test());
    world
}

fn content_schedule() -> Schedule {
    let mut schedule = Schedule::default();
    schedule.add_systems((collect_due, content::step_casts, content::step_reactions).chain());
    schedule
}

fn step(world: &mut World, schedule: &mut Schedule) {
    let step = world.resource::<Time<Fixed>>().timestep();
    world.resource_mut::<Time<Fixed>>().advance_by(step);
    schedule.run(world);
}

#[test]
fn cast_resolves_at_first_tick_after_windup() {
    let mut world = content_world(7);
    let mut schedule = content_schedule();
    // spawn actor + target + start_cast(1.2s windup) …
    // 71 步（1.183s）不结算；72 步（1.2s）结算
    for _ in 0..71 { step(&mut world, &mut schedule); }
    // assert 未结算
    step(&mut world, &mut schedule);
    // assert 已结算
}
```

### B. 文件/行号索引

| 内容 | 位置 |
|---|---|
| 值/修正/累加器 | `crates/prototype/src/value.rs:58,122,236,390` |
| 基础/派属性 | `crates/prototype/src/base.rs:14,65,95,176`；`crates/prototype/src/computed.rs:82` |
| 资源池/刻度 | `crates/prototype/src/resource.rs:42,103,148,190,212,301,312` |
| 时间/动作调度 | `crates/prototype/src/time.rs:36,47,74`；`crates/prototype/src/action.rs:47,67,93,110,127,144,160` |
| 空间 | `crates/prototype/src/spatial.rs:18,49,54,60,114,140` |
| 随机/概率 | `crates/prototype/src/random.rs:36,73,151` |
| 对抗/时长/衰减 | `crates/prototype/src/combat.rs:65,112,155,161,183,226` |
| 关系钩子 | `crates/prototype/src/relationship.rs:41` |
| game 规则 | `crates/game/src/rules.rs:22,79,132,171`；`crates/game/src/lib.rs:22,55,68` |
| combat-flows talent | `crates/combat-flows/src/talent.rs:172,195,225,237,253,365,587` |
| combat-flows effects | `crates/combat-flows/src/effects.rs:169,183,190,236,262,350,441,486` |
| combat-flows damage | `crates/combat-flows/src/damage.rs:40,81,92,103,124,181,192,240` |
| combat-flows actor | `crates/combat-flows/src/actor.rs:180,254,288,317,338,707,746` |
| combat-flows reaction | `crates/combat-flows/src/reaction.rs:22,46,72,101` |
| Bevy Message | `bevy_ecs-0.20.1/src/message/{mod,message_writer,message_reader,message_registry,update}.rs`；`bevy_app-0.20.1/src/app.rs:427` |
| Bevy World write_message | `bevy_ecs-0.20.1/src/world/mod.rs:3041`；standalone 例：`bevy_ecs-0.20.1/examples/events.rs` |
| Bevy Fixed/Time | `bevy_time-0.20.1/src/fixed.rs:76,105,114`；`bevy_time-0.20.1/src/lib.rs:59,113,128` |
| Bevy Asset | `bevy_asset-0.20.1/src/lib.rs:235,352,571,656`；`loader.rs:32`；`server/mod.rs:364,1075,1163`；`server/loaders.rs:155`；`path.rs:506` |
| Bevy TaskPool | `bevy_app-0.20.1/src/task_pool_plugin.rs:27` |
| 仓库现有资产样例 | `crates/test_config/src/main.rs:124-150` |
| 调度/暂停规范 | `docs/design/调度与暂停规范-v1.md`（§2.2、§4、§5、§8-9） |
| 消息只观测 | `docs/design/技术规格-实现层-v1.md` §0 铁律 5、§7、§10 |

### C. 本次未验证 / 交给后续

- 复合扩展名在**真实 loader 注册 + 无头 App 加载**下的行为：本简报只核对 `bevy_asset` 源码逻辑；
  实际 probe 由 `bsn_probe` 任务（task-1）验证，以其结论为准。
- `bsn!` / `ScenePatch` / `SceneComponent` 在 `content` 的可用写法：task-1 负责。
- 具体内容数值：task-2 的《配置内容清单-v1》负责；本简报只关心 schema 的**类型选择**。
- 三类暂停（user/pc_slot_empty/threat）接入后 `start_cast` 不应直接 `unpause()`：等 Lead 落地
  `PauseReasons` 时统一改（`调度规范` §5.4 迁移注意）。
