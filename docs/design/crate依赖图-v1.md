# crate 依赖图与依赖治理（v1）

> 状态：**审计快照**（2026-12-01）。数据来源：各 crate `Cargo.toml` + 全仓库 `content::` 路径统计。
> 目标：按 D33「机制层 → 领域层 → 表现层」检查依赖方向，标注"该直连/该收口"的边。

## 1. 现状依赖图（生产依赖，省略 bevy/serde 等外部 crate）

```mermaid
flowchart LR
  subgraph M[机制层 · 8]
    value
    adjust --> value
    recompute --> adjust
    resource --> recompute
    rng --> value
    spatial
    timeline
    contest --> rng
    contest --> timeline
    contest --> value
  end

  subgraph D[领域层 · 7]
    combat --> adjust
    combat --> recompute
    combat --> resource
    combat --> rng
    combat --> spatial
    combat --> timeline
    content-asset
    content-data --> content-asset
    talent --> combat
    talent --> content-asset
    talent --> content-data
    talent --> resource
    voxel --> content-asset
    voxel --> spatial
    crafting --> combat
    crafting --> content-asset
    crafting --> content-data
    crafting --> rng
    combat-rules --> adjust
    combat-rules --> combat
    combat-rules --> content-asset
    combat-rules --> content-data
    combat-rules --> contest
    combat-rules --> recompute
    combat-rules --> resource
    combat-rules --> rng
    combat-rules --> spatial
    combat-rules --> talent
    combat-rules --> timeline
    combat-rules --> voxel
  end

  subgraph C[组合根 · content]
    content --> combat
    content --> combat-rules
    content --> content-asset
    content --> content-data
    content --> crafting
    content --> recompute
    content --> rng
    content --> talent
    content --> timeline
    content --> voxel
  end

  subgraph P[表现层 · 5]
    app-core --> spatial
    app-visuals
    app-sim --> app-core
    app-sim --> app-visuals
    app-sim --> combat
    app-sim --> content
    app-sim --> content-asset
    app-sim --> resource
    app-sim --> rng
    app-sim --> spatial
    app-sim --> timeline
    app-sim --> value
    app-sim --> voxel
    app-render --> app-core
    app-render --> app-visuals
    app-render --> combat
    app-render --> content
    app-render --> content-asset
    app-render --> spatial
    app-render --> voxel
    app-hud --> app-core
    app-hud --> app-visuals
    app-hud --> combat
    app-hud --> content
    app-hud --> resource
    app-hud --> spatial
    app-hud --> timeline
    app-hud --> value
  end

  subgraph R[表现层组合根]
    app --> app-core
    app --> app-hud
    app --> app-render
    app --> app-sim
    app --> combat
    app --> content
    app --> resource
    app --> spatial
    app --> timeline
    app --> voxel
  end
```

**无环**，机制层只依赖 bevy 子 crate + 同层机制，领域层只向下依赖，方向整体健康。
问题集中在**表现层 → `content`（内容组合根）**这条边，以及两处 facade（见 §3）。

## 2. `content` 还剩什么

| 文件 | 行数 | 职责 |
|---|---|---|
| [`src/plugin.rs`](../crates/content/src/plugin.rs) | 182 | `ContentPlugin`：注册全部资产 loader、注册施法管线消息、配置 `ContentSet` 顺序、挂全部固定步长系统、调用 crafting/voxel 接线 |
| [`src/loaders/npc_loader.rs`](../crates/content/src/loaders/npc_loader.rs) | 225 | NPC 场景 loader：配置 → 运行时组件（属性块/池/天赋/装备/战斗数值） |
| [`src/lib.rs`](../crates/content/src/lib.rs) | 35 | facade re-export（`content::combat` / `content::attributes` …）+ `ContentPlugin` 导出 |
| [`src/loaders/mod.rs`](../crates/content/src/loaders/mod.rs) | 15 | 领域 loader re-export + `talent as talent_loader` |
| **合计** | **457** | — |

另有 12 个集成测试文件（约 5.6k 行）在 `crates/content/tests/`。

**它现在混了两个角色**：
1. **内容组合根**（合法且必要）：装配知识（loader 注册、系统顺序）必须有落点；
2. **迁移期 facade**（应退役）：`content::combat::*` 等旧路径仍被表现层大量使用。

## 3. 需要调整的地方

| 优先级 | 问题 | 证据 | 建议 |
|---|---|---|---|
| **P1** | 表现层 crate 依赖 `content` 只为拿领域类型 | `content::` 路径：app-sim 51 处、app-render 24 处、app-hud 21 处、app 3 处 | 迁移到 `combat_rules::*` / `talent::*` / `content_data::*` 直连；迁移后 app-hud 可完全去掉 content，app-sim/app-render 把 content 降为 dev-dependency |
| **P1** | `content` 的 facade re-export 层无人需要后即可删除 | `lib.rs` 35 行中 4 行是 re-export | P1 完成后删 facade，`content` 只剩组合根职责 |
| **P2** | `content/plugin.rs` 承担领域系统装配知识（182 行） | `ContentSet` 全链 + 全部系统挂载都在 content | `combat-rules` 暴露 `CombatRulesPlugin`、`crafting` 暴露 `CraftingPlugin`；`ContentPlugin` 变成 `add_plugins + loader 注册 + NPC loader`（≈100 行） |
| **P2** | `combat` crate 的 `pub use` 是历史 facade | `combat::{Deadline, DeadlineView, ReadyAt, ReadyAtView, Chance, Random, TilePos, Action, Targeting, Dead, HealthMut, ...}` 在 crate 外**零消费** | 删掉零消费的 re-export（保留 `Health` / `VitalsParams` 等真实用户） |
| **P3** | `content-data` 用整包 bevy，实际只用 asset / reflect / scene | 3 处 `use bevy::{asset,reflect,scene}` | 换 `bevy_asset` + `bevy_reflect` + `bevy_scene`（与 `combat` 的写法一致，减少重编译面） |
| **P3** | `app-sim → app-visuals`（`RenderUnit` / `UnitLook` 由 sim 打标、render 消费） | scene.rs 1 处 import | 表现数据由表现层自己决定：`app-render` 根据 `Name`/`TalentList` 推导 look，或把两个纯数据类型上移到 `app-core` |
| **P3** | `test_config`（1004 行）+ `test_tiled`（1918 行）作为 workspace 成员占编 | 拉入 `bevy_ecs_tiled` / `bevy_tweening` / `ron` | 移到 workspace 外的 `tools/`（或 `exclude`），CI 不再编译它们 |
| — | `app` 直接依赖 `voxel/combat/resource/spatial/timeline` | headless 统计/场景判定直接读玩法组件 | 可接受（`app` 是组合根）；若想收窄，把 headless 观测逻辑下沉到 `app-sim` |

## 4. 调整后的目标依赖图（P1+P2 完成后）

```mermaid
flowchart LR
  subgraph P[表现层]
    app-core --> spatial
    app-visuals
    app-sim --> app-core
    app-sim --> app-visuals
    app-sim --> combat
    app-sim --> combat-rules
    app-sim --> talent
    app-sim --> content-data
    app-sim --> voxel
    app-render --> app-core
    app-render --> app-visuals
    app-render --> combat
    app-render --> combat-rules
    app-render --> content-data
    app-render --> talent
    app-render --> voxel
    app-hud --> app-core
    app-hud --> app-visuals
    app-hud --> combat
    app-hud --> combat-rules
    app-hud --> talent
    app-hud --> content-data
  end
  subgraph C[内容组合根]
    content --> combat-rules
    content --> voxel
    content --> crafting
    content --> content-data
    content --> content-asset
  end
  subgraph R[表现层组合根]
    app --> app-hud
    app --> app-render
    app --> app-sim
    app --> content
  end
```

关键变化：**表现层只连领域 crate；`content` 只被 `app`（组合根）依赖**，角色边界清晰。

## 5. 结论

- `content` **不必删除**：loader 注册 + NPC loader + 装配需要落点；但当前 457 行里约一半是"帮别人写装配"和"迁移期 facade"。
- 最小改动、最大收益的是 **P1**（import 迁移 + Cargo.toml 重指向），纯机械、由测试兜底；完成后 `content` 只剩组合根职责，再按 P2 瘦身。
