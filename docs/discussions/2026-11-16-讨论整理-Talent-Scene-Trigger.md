# 讨论整理：Talent / Scene / Trigger

> 状态：**讨论整理**（2026-11-16）。目标是把过去几轮讨论收敛成一个可决策的框架，
> 不是最终设计。吸收：
> [小设计 v0](2026-11-13-动作与伤害-小设计.md)、
> [逐帧示例](2026-11-13-逐帧看懂一次技能施放.md)、
> [Action 实体化 review](2026-11-13-Action实体化-批判性review.md)、
> [Talent / Effect 细化](2026-11-16-Talent-Effect-设计细化.md)。

---

## 1. 一句话现状

讨论从“Action 实体化”开始，经过几轮修正，收敛到：

> **Talent（每角色实体）+ 可复用的 scene（组件包）+ 统一的触发事件 + 分阶段的容器实体。**

还没定的只有三件事：scene 的组合语义、同类型多实例的处理、伤害类型是代码固定还是配置新增。

---

## 2. 名词表

| 名词 | 含义 | 运行时形态 |
|---|---|---|
| **Talent（天赋）** | 一个可用动作：普攻、技能、移动、冲锋 | 实体（每角色一份） |
| **Scene（场景）** | 可复用的组件包 / 配置模板 | 不是实体；组件集 |
| **Container（容器）** | 挂载效果的实体：Talent / Projectile / Status | 实体 |
| **Effect（效果）** | 一组行为组件，例如 `DealsDamage<Fire>` | 挂在容器上的组件 |
| **Status（状态）** | 挂在目标身上的有时限 buff/debuff/DoT | 实体 |
| **Trigger（触发）** | “现在发生一次”的事件 | 消息（一帧） |
| **Projectile（射弹）** | 飞行中的容器 | 实体 |
| **Damage（伤害）** | 一次伤害请求/结果 | 消息 |

关键澄清（讨论中纠正过的）：

- **scene 不是实体**：一个实体可以叠多个 scene（组件包），不是“一个 scene 一个实体”；
- **effect 不是实体**：effect 是组件/组件组，挂在容器上；
- **Triggered 是事件，不是状态**：跨帧进度不能塞进消息。

---

## 3. 已经形成的共识

1. **所有动作都是 Talent 实体**：攻击、施法、移动、冲锋统一建模，挂在角色上。
2. **Talent 可挂多个 scene**：每个 scene 提供一组组件；scene 可复用。
3. **Effect 是数据，不是行为**：系统按组件查询，不为每个技能写系统。
4. **触发统一成事件**：输入、射弹到达、状态 tick 都产生同一种触发消息。
5. **伤害统一结算**：不同伤害类型用不同组件/泛型，但最终都汇到一条 `Damage` 结果。
6. **状态是独立实体**：`StatusOf` + `Adjust<T>` + `ExpiresAt`，由 `recompute` 自动收集修正。
7. **每角色差异优先作为输入计算**：技能等级、属性、装备修正都在触发时读取，
   不把算好的结果复制到每个 effect 里。
8. **同类型多实例是唯一的结构性分歧**：其余问题都有较明确的倾向。

---

## 4. 三种结构方案对比

### 方案 A：组件堆叠（一个容器实体）

```text
Talent 实体
├─ DealsDamage<Fire>
├─ DealsDamage<Physical>
└─ StatusApply
```

- 简单、实体少；同类型只能有一份；
- 适合“每个技能每种效果最多一条”。

### 方案 B：Effect 子实体（每个效果一个实体）

```text
Talent 实体
└─ Effects → [Effect(火伤), Effect(火伤), Effect(物伤)]
```

- 同类型多份、单独挂 modifier 都支持；
- 实体更多；每角色的值也在各自的子实体上（不共享）。

### 方案 C：容器 + scene 组合（当前倾向）

```text
Talent 实体     → 瞬发效果、生成器（上状态 / 发射射弹）
Projectile 实体 → 飞行 + 到达后的效果
Status 实体     → 持续效果 / DoT
```

- 同一个 `DealsDamage<Fire>` scene 可以贴到 Talent、Projectile、Status 上；
- 不需要万能 effect 实体；
- 同类型多份仍然受限（同一容器上同类型组件只有一份），用 `hits`/`count`
  或拆到不同容器解决；确实需要独立多实例时再退回方案 B 的某一类效果。

| | A 组件堆叠 | B Effect 子实体 | C 容器 + scene |
|---|---|---|---|
| 同类型多份 | ❌ | ✅ | ⚠️ 用 hits/count 或拆容器 |
| 每角色值 | ✅ 存在容器 | ✅ 存在子实体 | ✅ 触发时计算 |
| scene 复用 | ✅ | ✅ | ✅ 最自然 |
| 实体数量 | 少 | 多 | 中 |
| 复杂度 | 低 | 中 | 中 |

---

## 5. 推荐的 v0 结构（方案 C）

```text
Talent 实体（每角色一份）
├─ Talent { id, level, cooldown }
├─ DealsDamage<Fire> { formula }        ← 瞬发伤害
├─ StatusApply { burn }                 ← 上状态
└─ ProjectileSpawn { speed }            ← 发射

Projectile 实体（施放时 spawn）
├─ Motion { from, to, speed }
├─ AreaTargeting { radius }
└─ DealsDamage<Fire> { formula }        ← 到达/爆炸时结算

Status 实体（挂到目标）
├─ StatusOf(target)
├─ Adjust<T>...
├─ ExpiresAt
└─ （可选）DealsDamage<Fire> + TickEvery
```

统一的触发消息：

```text
输入         → Triggered { container: talent,     caster, targets }
射弹到达     → Triggered { container: projectile, caster, 范围内目标 }
状态 tick    → Triggered { container: status,     caster, [持有者] }
```

系统消费：

| 系统 | 查询 | 产出 |
|---|---|---|
| `damage_effect_system<K>` | `Triggered` + 容器上的 `DealsDamage<K>` | `Damage` 消息 |
| `status_apply_system` | `Triggered` + `StatusApply` | Status 实体 |
| `projectile_spawn_system` | `Triggered` + `ProjectileSpawn` | Projectile 实体 |
| `area_targeting_system` | `AreaTargeting` | 目标列表（消息） |
| `resolve_damage_system` | `Damage` | 扣 `Health`、`DamageResolved` |

公式在触发时算，不缓存：

```text
DamageFormula { parts: Vec<Part> }
Part = Const | Flat{stat, coef} | Incr{stat, coef} | More{stat, coef}
StatView = 六项主属性 + 九项二级属性（Option）
```

`DamageKind` 用泛型区分：`DealsDamage<Fire>` / `DealsDamage<Physical>`；
攻防数值类型由 `K` 的关联类型给出，系统只写一份。

---

## 6. 设计决策清单

| 问题 | 选项 | 当前倾向 | 状态 |
|---|---|---|---|
| 名词 | Talent / Skill / Action | **Talent** | 待确认 |
| scene 语义 | 组件包合并 / spawn 新实体 | 取决于 loader，需确认 | **待定** |
| effect 位置 | 容器 / 万能 effect 实体 | **容器** | 倾向 |
| 触发 | 组件 / 消息 | **消息**（组件需单一消费者） | 倾向 |
| 同类型多实例 | hits/count / 列表组件 / 子实体 | 先 hits/count，内容需要再拆 | **待定** |
| 伤害类型 | 代码固定泛型 / 配置新增注册表 | 固定 kind 用泛型 | **待定** |
| 公式 | `Vec<Part>` + StatView | 采纳 | 倾向 |
| 每角色值 | 存结果 / 触发时算 | **触发时算** | 倾向 |
| 伤害消息 | 每种类型一条 / 一条带 kind | **一条带 kind** | 倾向 |
| 确定性 | 消息顺序 + RNG | 需要时再定 | 待定 |

---

## 7. 还没解决的问题（按影响排序）

1. **scene 的组合语义**：你们的 loader 是“把多个 scene 的组件合并到一个实体”，
   还是“每个 scene spawn 成实体”？这决定方案 C 能不能成立。
2. **同类型多实例是否真的出现**：同一效果在同一容器上需要两份独立数据的机会有多大？
   如果只是“同一份数据打两下”，`hits` 就够；如果数据/时机/目标不同，才需要列表或子实体。
3. **伤害类型能不能配置新增**：固定集合 → 泛型 `DealsDamage<K>`；配置可新增 → 一个组件 + kind 注册表。
4. **跨帧序列**：多段/延迟/引导的状态放执行实体还是延迟队列（用现有 `Deadline`/`Due`）。
5. **确定性/回放**：消息顺序和 RNG 消耗顺序是否要固定。
6. **Talent 实例策略**：每角色完整实例，还是共享定义 + 每角色状态。

---

## 8. 建议的下一步

先做一个最小垂直切片，验证方案 C 的三个关键点：

```text
火球：Talent(ProjectileSpawn) → Projectile(Motion + AreaTargeting + DealsDamage<Fire>)
战吼：Talent(StatusApply) → Status(Adjust<T> + ExpiresAt)
```

验证顺序：

1. scene 能不能把 `Motion + AreaTargeting + DealsDamage<Fire>` 组合到同一个投射物实体上；
2. `Triggered` 消息能不能同时驱动伤害、状态、投射物三类系统；
3. `DealsDamage<K>` 泛型 + `StatView` 公式能不能算出每角色不同的伤害。

切片里**不做**：同类型多实例框架、DoT、跨帧引导、配置新增伤害类型、确定性回放。

---

## 9. 讨论中踩过的坑（留作检查表）

- ❌ 把“组件存在”当成“现在要触发”；
- ❌ 把跨帧状态塞进 `Triggered` 消息；
- ❌ 按元素分伤害消息（应按机制分）；
- ❌ 为每个技能写一套组件类型/系统；
- ❌ 缓存只在触发时用一次的值；
- ❌ 假设多个 scene 一定没有重复组件；
- ❌ 用 query 遍历顺序 + RNG 做可复现结算（除非显式排序）。
