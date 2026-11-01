# game —— 规则层

把 `prototype` 的机制落成本游戏的具体内容，并排好系统顺序。

## 模块

| 模块 | 内容 |
|---|---|
| [`rules`](src/rules.rs) | `Accuracy` / `Evasion` / `Power` / `Save` 语义 NewType；`Hit` / `Physical` / `Magical` / `Mental` 规则；`Burn`/`Bleed`/`Stun`/`Freeze`/`Weakness` 基准时长；`Rings` 环表衰减 |
| [`lib`](src/lib.rs) | `SimSet` 十一阶段 + `build_world` / `build_schedule` |

## 系统顺序（FixedUpdate 每步跑一遍）

```text
Recompute → Input → Actions → Resolve → Lifetime
→ Environment → Projectile → Ai → Reaction → Death → Freeze
```

当前挂载的通用系统：

| 系统 | 阶段 | 作用 |
|---|---|---|
| `collect_due` | Actions | 扫描到期 `Deadline`（排序后写入 `Due`） |
| `expire_deadlines` | Lifetime | `ExpiresAt` 到期 → 写入 `Expired` |
| `pause_when_slot_empty` | Freeze | 玩家 `DecisionSlot` 为空 → `Time<Virtual>::pause()` |

## 用法

```rust
use game::{build_world, build_schedule};

let mut world = build_world(42);   // 插入 Time<Fixed>(60Hz) / Time<Virtual> / Random / Due / SimFlow
let mut schedule = build_schedule();
// 在 FixedUpdate 里每步 schedule.run(&mut world)
```

## 规则示例

```rust
use game::rules::{Accuracy, Evasion};

let chance = Accuracy::new(points(32)).chance(Evasion::new(points(18)));  // 64%
```

## 待实现

- 具体动作：攻击 / 移动 / 施法（前摇 + 结算 + 打断）
- 反应技能：合法性依赖当前威胁（如反射要求有正在进行的敌人动作）
- 状态效果：燃烧/流血/震慑的施加与结算
