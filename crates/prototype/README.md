# prototype —— 抽象机制层

只依赖 `bevy_ecs` / `bevy_time` / `rand`。

**这里没有任何游戏的具体类型**：没有 HP、没有命中/闪避、没有"状态属于单位"。
本 crate 只提供 **trait + 泛型 + 常量模板 + 通用系统**，让上层用最少的代码定义自己的内容。

## 模块

| 模块 | 提供 | 上层负责 |
|---|---|---|
| [`value`](src/value.rs) | `Value` / `Factor` 定点数、`Bounds`、`Accumulator`、四种修正、`AttributeSpec` | 具体属性上下限 |
| [`stats`](src/stats.rs) | `Stat`（base + 关系修正 + 缓存）、`Derived`（二级属性，不存 base）、`Resolved`/`Adjust` | 具体属性类型与公式 |
| [`time`](src/time.rs) | `ExpiresAt(Duration)` + `Expired` + `expire_deadlines` | 到期后的游戏语义 |
| [`spatial`](src/spatial.rs) | `TilePos` / `Shape` / `Footprint` / 视线 | 地图、地形、移动规则 |
| [`random`](src/random.rs) | `Random`（`rand::StdRng`）/ `Dice` / `Chance` | 怎么用随机数 |
| [`combat`](src/combat.rs) | `Contest` / `Potency` / `ScaledDuration` / `Falloff` | 命中/闪避/强度/豁免等语义类型 |
| [`relationship`](src/relationship.rs) | `restore_empty`：关系目标空集合自动补回 | 具体关系定义 |
| [`action`](src/action.rs) | `Deadline` / `DecisionSlot` / `Due` / `SimFlow` | 动作字段、结算逻辑 |

## 三条原则

1. **具体类型在上层**：本 crate 的参数一律是 `Value` / `Duration` / `Entity`，
   语义包装（`Accuracy`、`Power`、`Burn`）全部在 `game`。
2. **不自研轮子**：时间用 Bevy 三时钟，随机用 `rand`，数值用定点整数。
3. **不排队列**：deadline 挂在实体上，despawn 即消失，没有需要同步的全局队列。

## 例子

```rust
use prototype::combat::Contest;
use prototype::value::Value;

/// 上层定义的规则类型：只填常量
struct Hit;
impl Contest for Hit {
    type Offense = Value;
    type Defense = Value;
}

let chance = Hit::chance(Value::from_int(32), Value::from_int(18)); // 64%
assert_eq!(chance.display_percent(), 64);
```

## 命令

```bash
cargo test -p prototype --offline
cargo doc -p prototype --offline --open
```
