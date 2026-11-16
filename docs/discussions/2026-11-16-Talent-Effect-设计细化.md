# Talent / Effect / Status：设计细化

> 状态：**已被吸收**（2026-11-16）。Effect 子实体的结论在后续讨论中被修正为
> “容器 + scene 组合”模型，最新整理见
> [讨论整理：Talent / Scene / Trigger](2026-11-16-讨论整理-Talent-Scene-Trigger.md)。
>
> 细化你提出的"技能实体 + 多个 scene(effect)"方案，并吸收上一轮 review 的结论。
> 逐帧示例见[逐帧看懂一次技能施放](2026-11-13-逐帧看懂一次技能施放.md)。

---

## 0. 先定名词

| 名词 | 含义 | 运行时形态 |
|---|---|---|
| **Talent（天赋）** | 一个可用的动作：普攻、技能、移动、冲锋都算 | 实体（每个角色一份） |
| **Effect（效果）** | Talent 的一个组成单元：造成伤害 / 发射射弹 / 施加状态 / 位移 | 实体（Talent 的子实体） |
| **Status（状态）** | 挂在目标身上的有时限的 buff / debuff / DoT | 实体 |
| **Trigger（触发）** | "现在使用这个 Talent，目标是这些" | 消息（一帧） |
| **Projectile（射弹）** | 飞行中的实体，携带效果快照 | 实体 |
| **Scene（场景）** | 配置的复用单元 | **只在配置层**，运行时落成实体 |

建议用 **Talent（天赋）**：和 ToME4 对齐，也和仓库里 `data/talent/` 的命名一致。
"Effect" 专指 Talent 的组成单元；运行时那个带时限的 buff 叫 **Status**，两者不要混。

---

## 1. 总体结构

```text
角色（PC / NPC / 怪物）
├─ Attributes
├─ Final<Accuracy / Power / Evasion / Save>      ← recompute 维护
├─ Health
├─ Talents → [Talent 实体]                        ← 关系目标
└─ 输入 / AI 产生 UseTalent 消息

Talent（每个角色一份）
├─ Talent { id, name, cost, cooldown }
├─ TalentOf(owner)
├─ CooldownRemaining
└─ Effects → [Effect 实体]                        ← 关系目标

Effect（Talent 的子实体；一个 scene = 一个 Effect）
├─ EffectOf(talent)
├─ DamageEffect / ProjectileEffect / StatusEffect / MoveEffect
└─ Targeting（作用对象：触发目标 / 自己 / 施法者）

Status（运行时，挂在目标上）
├─ StatusOf(target)
├─ Adjust<T>（一个或多个，按属性类型）
├─ ExpiresAt
├─ Stacks
└─ 可选：DealsDamage + TickEvery（DoT）

Projectile（运行时）
├─ Projectile { caster, from, to, speed }
├─ 伤害快照 / 状态快照
└─ 命中模式（单体 / 环形）
```

### 为什么 Effect 是子实体，而不是同一个 Talent 上的组件？

你说"假设这些 scene 没有重复组件"——这个假设会限制内容：

- 一个技能同时有火焰伤害和物理伤害 → 两个 `DamageEffect`，同一实体放不下；
- 一个技能同时上两个 buff → 两个 `StatusEffect`，同一实体放不下；
- 射弹/效果有时需要自己的运行时状态，不能和 Talent 共用一份。

**Effect 做成独立子实体**之后：重复类型天然支持、每个 Effect 可以独立增删、
配置里一个小 scene 就是一个 Effect，组合关系一目了然。

---

## 2. Trigger：用消息，不挂在 Talent 上

你的方案是"给 Talent 挂 trigger 组件，触发后删除"。这里建议改成**两级消息**：

```text
输入 / AI
   │ UseTalent { caster, talent, targets }
   ▼
trigger_talent_system
   │ 校验归属 / 冷却 / 资源
   │ 给 Talent 的每个 Effect 各发一条：
   ▼
TriggerEffect { caster, effect, targets }
   │
   ├─▶ damage_effect_system
   ├─▶ projectile_effect_system
   └─▶ status_effect_system
```

为什么不用 Talent 上的 trigger 组件：

1. **谁删除**：多个 Effect 都读同一个 trigger，第一个处理完删掉，后面的就漏了；
2. **并发**：同一帧触发两次同一技能（反应、连击），一个组件装不下两份目标；
3. **残留**：没有 Effect 处理时组件会留在实体上，下一帧又触发一次。

消息没有生命周期问题，一帧结束自动清空；`targets` 只属于这一次使用，
不会被写进 Talent 的持久状态。

> 如果你确实想在 Inspector 里看到"正在触发"，可以额外挂一个只读的
> `CastVisual` 组件给表现层用，但它不参与逻辑。

---

## 3. 三类 Effect 的细化

### 3.1 DamageEffect（第一类）

```text
组件：DamageEffect { base: Milli, kind: DamageKind }

收到 TriggerEffect { caster, effect, targets }：
  damage_effect_system:
    对 targets 里每个目标：
      Damage { source: caster, target, base, kind }
    （Trigger 是消息，不用删除）
```

伤害结算统一走一个系统：

```text
resolve_damage_system:
  读 Damage 消息
  chance = Contest(caster.Final<Accuracy>, target.Final<Evasion>)
  factor = Potency(caster.Final<Power>,    target.Final<Save>)
  amount = base × factor
  target.Health -= amount
  发 DamageResolved
```

"读取 parent 的计算属性"在这里自动成立：`caster.Final<Power>` 已经包含了
装备、buff、天赋的全部修正；Effect 上只放 `base` 和 `kind`，不需要自己再查 parent。

如果某个技能需要"基础伤害随力量成长"，给 `DamageEffect` 加一个
`scaling: Factor` 字段，在发 `Damage` 前乘一次即可——是数据，不是新系统。

**所有元素共用一条 `Damage` 消息**，元素差异放在 `kind` 和配置表里；
不要按物理/火焰/冰霜分消息类型，否则抗性、护盾、DoT 都要各写一份。

### 3.2 ProjectileEffect（第二类）

```text
组件：ProjectileEffect {
        speed,
        mode:   锁定目标 / 抛射到落点,
        impact: 单体 / 环形 { radius },
      }

收到 TriggerEffect：
  projectile_effect_system:
    spawn Projectile {
      caster,
      from, to / target,
      speed,
      payload: 伤害与状态的快照,
    }

projectile_move_system:
  每 tick 推进
  命中 / 抵达：
    发 Damage（走同一个 resolve_damage_system）
    对命中目标 spawn Status
    despawn 投射物
```

要点：

- **复用伤害系统**，不是复用触发：射弹落地只产生 `Damage` 消息，命中/倍率/扣血
  仍然由 `resolve_damage_system` 负责；
- **快照**：伤害和状态数据在发射时复制进 Projectile。飞行途中施法者属性变化、
  技能配置热重载都不影响这一发；
- 环形爆炸只是 `impact: Ring { radius }`，用一次范围查询取目标，仍然是发 `Damage`。

### 3.3 StatusEffect（第三类）

```text
组件：StatusEffect { status: StatusSpec, targeting: 触发目标 / 自己 }

收到 TriggerEffect：
  status_effect_system:
    对目标 spawn Status {
      StatusOf(target),
      Adjust<T>...,          ← 按 StatusSpec 里的属性映射成对应类型
      ExpiresAt,
      Stacks,
    }

recompute：通过 Statuses 关系自动收集 Adjust<T>
expire_status_system：到期 despawn
```

- 修复/增减益都是这一条路，不需要"每种 buff 一个系统"；
- 同一状态叠加：先在 `Status` 上做 `Stacks` 合并；更复杂的刷新/驱散规则以后再加；
- DoT 是 Status 的扩展：给 `Status` 再挂 `DealsDamage` + `TickEvery { interval }`，
  由 `status_tick_system` 定期发 `Damage`，复用同一条结算。

### 3.4 MoveEffect（补充：移动/冲锋）

```text
组件：MoveEffect { distance }

收到 TriggerEffect：
  move_effect_system:
    直接把角色移动到目标格（v0.1）
```

如果移动需要跨帧寻路、冲锋需要"经过的敌人各吃一次伤害"，这时才引入
`Execution` 实体保存进度和已命中列表；v0.1 先做瞬移/单步。

---

## 4. 系统清单与顺序

| 系统 | 输入 | 产出 |
|---|---|---|
| `trigger_talent_system` | `UseTalent` | 每个 Effect 一条 `TriggerEffect`；扣冷却 |
| `damage_effect_system` | `TriggerEffect` + `DamageEffect` | `Damage` |
| `projectile_effect_system` | `TriggerEffect` + `ProjectileEffect` | Projectile 实体 |
| `status_effect_system` | `TriggerEffect` + `StatusEffect` | Status 实体 |
| `resolve_damage_system` | `Damage` | `DamageResolved`、扣 `Health` |
| `projectile_move_system` | `Projectile` | `Damage` / Status、删除投射物 |
| `expire_status_system` | `ExpiresAt` | 删除 Status |
| `status_tick_system`（后加） | `DealsDamage` + `TickEvery` | `Damage` |

顺序：

```text
UseTalent ─▶ trigger_talent ─▶ 三类 effect 系统 ─▶ resolve_damage
projectile_move ─────────────────────────────────▶ resolve_damage
status_tick   ─────────────────────────────────▶ resolve_damage
expire_status：独立
```

---

## 5. 配置怎么组合

```text
data/talent/flame_slash.scn.json
{
  "talent": { "id": "flame_slash", "name": "烈焰斩", "cost": 10, "cooldown": 2 },
  "effects": [
    "damage/flame_12.scn.json",
    "status/burn_3s.scn.json"
  ]
}

data/effect/damage/flame_12.scn.json
{ "DamageEffect": { "base": 12, "kind": "Fire" } }

data/effect/status/burn_3s.scn.json
{ "StatusEffect": { "status": "burn", "targeting": "trigger" } }
```

- 每个 effect scene 是一个可复用的小单元，不同 Talent 可以引用同一个；
- 运行时：spawn Talent 实体 → 按 effects 列表逐个 spawn 子实体 → 建立关系；
- 因为是独立实体，**不会出现"重复组件被覆盖"的问题**；
- 配置里的属性名 → `Adjust<T>` 的具体类型，是 loader 里一处固定的 match 边界。

---

## 6. 一次「烈焰斩」的完整流

```text
输入：UseTalent { caster: A, talent: 30, targets: [B] }
  ▼
trigger_talent_system：
  30 有两个子 Effect：31（伤害）、32（燃烧）
  发 TriggerEffect { caster: A, effect: 31, targets: [B] }
  发 TriggerEffect { caster: A, effect: 32, targets: [B] }
  ▼
damage_effect_system：
  Damage { source: A, target: B, base: 12, kind: Fire }
  ▼
status_effect_system：
  spawn Status { StatusOf(B), Adjust<...>, ExpiresAt }
  ▼
resolve_damage_system：
  Contest(A.Final<Accuracy>, B.Final<Evasion>) → 命中
  Potency(A.Final<Power>, B.Final<Save>) → ×1.22
  B.Health -= 12 × 1.22
  ▼
下一帧 recompute：Status 上的 Adjust 生效
```

---

## 7. 这个方案解决了上一轮 review 的哪些问题

| 上一轮问题 | 本方案的解法 |
|---|---|
| 定义/实例/执行压成一层 | Talent/Effect 是定义，Trigger 是消息，Projectile/Status 是运行时实体 |
| 组件+目标自动出伤害缺触发器 | 显式 `UseTalent` → `TriggerEffect`，每次使用一条消息 |
| 每技能一套组件/系统爆炸 | `DamageEffect` / `ProjectileEffect` / `StatusEffect` 共享类型 |
| `Computable` 父值传播、`Params` 配置 | v0.1 的 Effect 不做 Computable；数值在触发时读 `Final<T>` 或结算时读 |
| buff 作为组件难叠层 | Status 是独立实体，`Stacks` 自己管 |
| 伤害按元素分消息 | 一条 `Damage { kind }` |
| 并发/跨 tick | 状态在 Projectile/Status/Execution 上，不写回 Talent |

---

## 8. 待你拍板的点

1. **名词**：Talent 还是 Skill？（我建议 Talent，和 ToME 及现有配置一致）
2. **Trigger**：接受两级消息（`UseTalent` → `TriggerEffect`）吗？
3. **Effect 子实体**：接受"一个 scene = 一个子实体"吗？（这是本方案的核心）
4. **Talent 实例**：每角色一份，还是共享定义 + 每角色状态？
5. **Status 叠层**：同源刷新时长，还是叠层数？多层上限多少？
6. **DoT**：v0.1 就支持（Status + DealsDamage + TickEvery），还是下一版？
7. **移动**：v0.1 瞬移，还是直接做跨帧 `Execution`？
8. **确定性**：触发按消息顺序处理，RNG 按每次伤害消耗——这个规则现在就定吗？
