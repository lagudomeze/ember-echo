# `_wip/` 实施期中间产物（存档）

> **状态**：存档（2026-11-18 整理）。这里的东西**不是规范**，是实施过程中产生的中间稿。
> 需要现行口径时看 [../../00-goal.md](../../00-goal.md)、[../../ROADMAP.md](../../ROADMAP.md)
> 和 [../配置化内容层-v1.md](../配置化内容层-v1.md)。

| 文件 | 当时用来干什么 | 现在还能用吗 |
|---|---|---|
| `配置内容清单-v1.md` | 把设计文档里的数值整理成可誊抄进 `.scn.json` 的清单（8 个领域） | 部分：`data/` 的数值来源，但内容已超出它 |
| `数据自检.md` | talents/npcs/objects 落盘自检（task-7） | 历史记录 |
| `api-brief.md` | 写 `content` 之前的 API 侦查（Bevy 0.20.1 写法 + 选型） | 参考：Bevy 版本已变，写法可能过时 |
| `bsn-probe.md` | BSN / AssetLoader 可行性探针简报（7 个测试全绿） | 结论仍成立（见 `content/tests/bsn_probe.rs`） |
| `天赋实例-关系输入.md` | 天赋从 owner 读值的关系输入设计 | ❌ 已被取代（2026-11-13，`util` 模块收敛） |
| `m1-preview/` | M1 场景/HUD/美术的预览图与生成脚本 | 参考图，可用 `build_previews.py` 复现 |

**规则**：新东西不要再往这里放。要长期保留的写进 `docs/design/` 并在
[../README.md](../README.md) 登记；一次性的就留在 `discussions/` 里按日期归档。
