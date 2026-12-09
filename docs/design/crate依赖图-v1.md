# crate 依赖图（按层切分）v3

> 状态：**审计快照**（2026-12-01，机制层收口 + P1 facade 退役后）。数据来源：各 crate `Cargo.toml` + 全仓库 import 统计。
> 目的：用**每层一张小图**检查依赖方向（D33：机制层 → 领域层 → 表现层）。
> 变更：① `timeline` / `contest` 并入 `combat`；② 表现层直连领域 crate，`content` 的迁移期 facade 已删除，只有 `app` 依赖 `content-bootstrap`；③ 2026-12-08：组合根 `content` 更名为 `content-bootstrap`，`CombatRulesPlugin`/`CraftingPlugin` 已抽出（§6 的 P1/P2 行为历史快照）。

## 0. 跨层总览（每层一个节点）

```mermaid
flowchart LR
  A[表现层组合根<br/>app] --> P[表现层 5]
  A --> C[内容组合根<br/>content-bootstrap]
  P --> D[领域层 7]
  P --> C
  P --> M[机制层 6]
  C --> D
  C --> M
  D --> M
```

依赖只向下，没有反向边（领域层不依赖表现层，机制层不依赖领域/表现层）。

---

## 1. 机制层（6 个，叶子）

```mermaid
flowchart LR
  adjust --> value
  recompute --> adjust
  resource --> adjust
  resource --> recompute
  rng --> value
  spatial
  value
```

- 只依赖 `bevy_ecs` / `bevy_time` / `rand` 等框架子 crate；**不定义游戏语义**。
- `spatial` / `value` 是无依赖叶子，可被任何层直接使用。
- `combat::time`（绝对时刻/到期/决策槽）与 `combat::contest`（差值 → 概率/倍率/衰减）现在是
  **领域基础**的一部分，不属于机制层。

## 2. 领域层（7 个）

机制依赖折叠成 `MECH` 节点，只画领域内部的边。

```mermaid
flowchart LR
  combat --> MECH[机制层]
  content-asset
  content-data --> content-asset
  talent --> combat
  talent --> content-asset
  talent --> content-data
  voxel --> content-asset
  crafting --> combat
  crafting --> content-asset
  crafting --> content-data
  combat-rules --> combat
  combat-rules --> content-asset
  combat-rules --> content-data
  combat-rules --> talent
  combat-rules --> voxel
  combat-rules --> MECH
```

| crate | 依赖机制层 | 说明 |
|---|---|---|
| `combat` | adjust / recompute / resource / rng / spatial / value | 含 `time`（调度/到期/决策槽）与 `contest`（对抗公式）两个内部模块 |
| `talent` | resource / value | — |
| `voxel` | spatial | — |
| `crafting` | rng | — |
| `combat-rules` | adjust / recompute / resource / rng / spatial / value | 时间/对抗走 `combat::time` / `combat::contest` |
| `content-data` / `content-asset` | 无（只有 serde/bevy） | — |

## 3. 内容组合根（1 个）

```mermaid
flowchart LR
  content-bootstrap --> combat-rules
  content-bootstrap --> content-asset
  content-bootstrap --> content-data
  content-bootstrap --> crafting
  content-bootstrap --> talent
  content-bootstrap --> voxel
```

- 职责：资产 loader 注册（含 `combat_rules::npc_loader`）+ 领域插件装配（`CombatRulesPlugin` / `CraftingPlugin` / `VoxelPlugin`）。
- 迁移期 facade 已删除（旧 `content::combat` 等路径不再存在），**只有 `app` 依赖它**；`recompute` / `rng` 只是测试 dev-dependency。

## 4. 表现层（5 个）

领域依赖折叠成 `DOMAIN`、机制依赖折叠成 `MECH`。

```mermaid
flowchart LR
  app-core --> MECH[机制层<br/>spatial]
  app-visuals
  app-sim --> app-core
  app-sim --> app-visuals
  app-sim --> DOMAIN[领域层<br/>combat（含 time/contest）/ combat-rules / talent / content-data / content-asset / voxel]
  app-sim --> MECH
  app-render --> app-core
  app-render --> app-visuals
  app-render --> DOMAIN
  app-render --> MECH
  app-hud --> app-core
  app-hud --> app-visuals
  app-hud --> DOMAIN
  app-hud --> MECH
```

| crate | 对领域/机制层的依赖明细 |
|---|---|
| `app-core` | spatial |
| `app-visuals` | 无（只有 bevy） |
| `app-sim` | combat / combat-rules / talent / content-data / content-asset / voxel；adjust / recompute / resource / rng / spatial / value（`content-bootstrap` 仅 dev-dependency） |
| `app-render` | combat / combat-rules / talent / content-data / content-asset / voxel；spatial（`content-bootstrap` 仅 dev-dependency） |
| `app-hud` | combat / combat-rules / talent / content-data；resource / spatial / value |

`app-sim` / `app-render` / `app-hud` 已直连领域 crate（P1 完成）；`content-bootstrap` 只出现在 `app-sim` / `app-render` 的测试 dev-dependency 里。

## 5. 表现层组合根（1 个）

```mermaid
flowchart LR
  app --> app-core
  app --> app-hud
  app --> app-render
  app --> app-sim
  app --> content-bootstrap
  app --> DOMAIN[领域层<br/>combat / voxel]
  app --> MECH[机制层<br/>resource / spatial]
```

- `app` 是唯一该依赖 `content-bootstrap` 的 crate（窗口/headless 都要装 `ContentPlugin`）。

---

## 6. 需要调整的地方（历史待办快照，非当前状态）

> 下表是 2026-12-01 审计时的待办，仅用于追溯。**P1/P2 均已完成**：表现层已直连领域 crate、
> facade 已删除、`CombatRulesPlugin` / `CraftingPlugin` 已抽出，`content-bootstrap` 现为
> 127 行。当前依赖以 §1–§5 与各 crate `Cargo.toml` 为准。

| 优先级 | 问题 | 建议 |
|---|---|---|
| **P1** | 表现层 → `content-bootstrap`（组合根）反向使用 | import 迁到 `combat_rules::*` / `talent::*` / `content_data::*`；迁移后 `app-hud` 去掉 content-bootstrap，`app-sim`/`app-render` 降为 dev-dependency |
| **P1** | `content-bootstrap` 的 facade re-export | P1 完成后删除，只留组合根职责 |
| **P2** | `content-bootstrap/plugin.rs` 承担领域装配（182 行） | `combat-rules` 出 `CombatRulesPlugin`、`crafting` 出 `CraftingPlugin`；content-bootstrap 缩到 ≈100 行 |
| **P2** | `combat` 的零消费 re-export | 删 `Deadline/ReadyAt/Chance/Random/TilePos/Action/Targeting/Dead/HealthMut/ActionTriggered/MIN_WINDUP` 等（crate 外 0 引用） |
| **P3** | `content-data` 用整包 bevy | 换 `bevy_asset` + `bevy_reflect` + `bevy_scene` |
| **P3** | `app-sim → app-visuals` | `RenderUnit`/`UnitLook` 由表现层推导或上移 `app-core` |
| **P3** | `test_config` 占编 | 移出 workspace（`tools/` 或 `exclude`） |

## 7. 完整边表（核对用，替代大图）

| from | to（生产依赖） |
|---|---|
| adjust | value |
| recompute | adjust, value |
| resource | adjust, recompute, value |
| rng | value |
| combat | adjust, recompute, resource, rng, spatial, value |
| content-data | content-asset |
| talent | combat, content-asset, content-data |
| voxel | content-asset, spatial |
| crafting | combat, content-asset, content-data, rng |
| combat-rules | adjust, combat, content-asset, content-data, recompute, resource, rng, spatial, talent, value, voxel |
| content-bootstrap | combat-rules, content-asset, content-data, crafting, talent, voxel |
| app-core | spatial |
| app-visuals | — |
| app-sim | app-core, app-visuals, adjust, combat, combat-rules, content-asset, content-data, recompute, resource, rng, spatial, talent, value, voxel（`content-bootstrap` 仅 dev-dependency） |
| app-render | app-core, app-visuals, combat, combat-rules, content-asset, content-data, spatial, talent, voxel（`content-bootstrap` 仅 dev-dependency） |
| app-hud | app-core, app-visuals, combat, combat-rules, content-data, resource, spatial, talent, value |
| app | app-core, app-hud, app-render, app-sim, combat, combat-rules, content-asset, content-data, content-bootstrap, resource, spatial, talent, value, voxel |
