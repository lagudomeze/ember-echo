# UI-07 · 职业分组、技能书与快捷栏换装

> **状态**：草案（2026-12-06，按第 2 轮反馈修订）
> **优先级**：P1（“可配置快捷栏”的 UI 落点）
> **规模**：L
> **依赖**：UI-02（10 格 / SkillLoadout / ActiveSkills）
> **对应反馈**：② 技能太多了、按职业分；快捷栏固定数目但可配置

---

## 1. 现状

### 1.1 职业系统已经存在，但界面只显示一个标题

- 7 个职业 × 3 条分支由 `PlayerClass` / `BRANCHES` 定义（[`app-core/src/lib.rs`](../../crates/app-core/src/shared/class.rs#L9-L90)、[`BRANCHES`](../../crates/app-core/src/shared/class.rs#L107-L238)）；
- 选择方式只有命令行：`--class` / `--branch`（[`main.rs`](../../crates/app/src/main.rs#L176-L181)）；
- HUD 只有左上角一行 `PYROMANCER / EMBER`（[`update_class_title`](../../crates/app-hud/src/counters.rs#L267) 附近）；
- 技能栏把职业核心、通用、分支签名、反应技混在一起，没有任何分组标记；
- tooltip 只有 `[键] 名称 消耗 CD 射程`（[`skill_tooltip_text`](../../crates/app-hud/src/skill_tooltip.rs#L54-L98)），看不出“这是职业技还是通用技/分支技”；
- 没有技能书/换装入口：玩家不能决定 10 个固定格子里放什么，只能接受 NPC 数据里的顺序。

### 1.2 数据里有 `class_id` / `branch`，但加载器丢弃了

每个天赋文件带：

```json
"meta": { "id": "fireball", "name": "火球", "class_id": "pyromancer", "branch": "inferno" }
```

但 [`TalentMeta`](../../crates/talent/src/lib.rs#L1049-L1056) 只解析 `id` / `name`，`class_id` / `branch` 没有变成组件，HUD 也读不到（[`TalentLoader`](../../crates/talent/src/lib.rs#L1058-L1102)）。

### 1.3 现有 `class_id` 数据本身不一致

抽查：

| 技能 | 数据写的 | 实际使用 |
|---|---|---|
| `warcry` | `pyromancer / ember` | 法师、守卫、游侠、武僧、祭司都用 |
| `magma_step` | `pyromancer / scorched` | 7 职业都用 |
| `intercept` | `common / reaction` | 7 职业都用（反应技） |
| `smite` | `priest / ash` | 祭司 + 咒术师都用 |
| `curse` | `priest / ash` | 祭司 + 咒术师都用 |

直接把 `class_id` 当 UI 分组依据，会把“通用技”错标成法师/祭司专属。
所以本 issue 不把“修 78 个天赋的 meta”作为前置，而是先在表现层建立**显式分组规则**；数据化留作后续。

---

## 2. 目标

1. 技能栏能一眼看出：哪些是**职业核心**、哪些是**通用**、哪一条是**分支签名**。
2. 反应技不再混在主动栏（UI-02 已分离），但 tooltip/技能书里能解释它“只在反应窗口可用”。
3. tooltip 增加 `CLASS / BRANCH` 行，玩家知道自己在玩什么流派。
4. 分组规则只有一份实现，有纯函数测试覆盖 7 职业 × 3 分支。
5. **提供最小的技能书/换装 UI**：固定 10 格里放什么由玩家决定，配置按 `class:branch` 持久化。
6. 不改玩法数值，不把 UI 分组变成规则判定。

---

## 3. 方案

### 3.1 先在 `app-core` 定义 `SkillGroup`，分类函数放表现层

`app-core` 只放纯枚举与组件（保持“只依赖 bevy + spatial”的现状，不新增 `talent` 依赖）：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillGroup {
    Core,      // 职业核心
    Common,    // 通用（战吼/位移/击退等）
    Branch,    // 分支签名
    Reaction,  // 反应技（不占主动格）
}
```

分类函数放在 `app-hud`（或 `app-sim`，两者都已依赖 `talent`）：

```rust
/// 纯函数：给定职业、分支、技能 id/种类，返回 UI 分组。
pub fn skill_group(
    class: PlayerClass,
    branch: BranchChoice,
    talent_id: &str,
    kind: TalentKind,
) -> SkillGroup;
```

规则（v1）：

1. `TalentKind::Reaction` → `Reaction`（优先级最高）；
2. 技能 id 在该分支的 `BranchInfo.talents` 里 → `Branch`；
3. 技能 id 在 `COMMON_SKILL_IDS` 白名单里 → `Common`；
4. 其它 → `Core`。

`COMMON_SKILL_IDS` 放 `app-hud`（或 `app-sim`）的分类模块，只列**实际跨职业共享**的技能：

```rust
/// 跨职业通用技（v1 用显式白名单，避免依赖不一致的 class_id）。
pub const COMMON_SKILL_IDS: &[&str] = &[
    "warcry",
    "magma_step",
    "trample",
    "charge",
    "intercept", // Reaction，分组时会被第 1 条覆盖
];
```

> 白名单是“表现层分组”，不是规则；如果以后把 `class_id` 数据修好，可以替换成组件查询，HUD 不用改。

### 3.2 `ActiveSkills` 上带分组

UI-02 会产出 `ActiveSkills(Vec<Entity>)`。建议同时产出：

```rust
#[derive(Component, Debug, Clone, Default)]
pub struct ActiveSkillGroups(pub Vec<Option<SkillGroup>>); // 与 ActiveSkills 同序；空槽 None
```

- 由 `app-sim` 的 `ActiveSkills` 重建系统一起填充（不要改领域层 `sync_talents`）；
- HUD 只读；不重新分类；
- 如果组长度不一致，HUD 回退为“全部 Core”，不 panic。

### 3.3 技能栏分组视觉

10 格仍在一行，但用**轻量分组标记**，不额外占高度。默认法师 preset 大致是：

```text
[1][2][3][4][5][6][7] │ [8][9] │ [0]
      CORE (7)          COMMON(2)  BRANCH(1)
```

- **分组是每格属性，不强制槽位顺序**：玩家换装后可以 Core/Common/Branch 穿插；
- 每个槽底边加 2px 组色条（Core 金 / Common 灰蓝 / Branch 紫），按该槽当前技能着色；
- 不再按“相邻槽”画分隔线（配置后可能不连续）；需要视觉区分时用组色条 + hover 标签；
- 组标签只在 tooltip/技能书里显示，避免底部太挤；
- 分支格额外加一个小角标（Kenney `hexagon_brown` 或 `iconCircle_brown`）；
- 与 UI-01 的 Kenney 方按钮叠加：组色只 tint 边框/底条，不覆盖按钮纹理。

### 3.4 左上职业徽章

- 现有标题 `PYROMANCER / EMBER` 升级为：
  - Kenney `hexagon_brown` 底 + 职业短名；
  - 分支名作为副标题；
  - 组色与技能栏一致，形成“标题 → 技能栏”的视觉对应。
- 不在本 issue 做完整职业选择界面（CLI 仍在）；如果要做开局选择，另立 issue，避免和战斗 HUD 绑在一起。

### 3.5 Tooltip 增加分组行（与 UI-08 的两行式一致）

现有：

```text
[2] Fireball   14 MANA   CD 5.0s   RANGE 8
```

建议压成两行：

```text
[2] Fireball Lv1   14 MANA  CD 5.0s  RANGE 8
CORE - PYROMANCER / INFERNO - AoE r1  GROUND
```

- 第一行：键位 + 名称 + 等级 + 消耗/CD/射程；
- 第二行：`GROUP - CLASS / BRANCH - SHAPE/TARGET`（沿用 UI-05 的 shape/target 扩展）；
- 反应技显示 `REACTION - SPACE WHEN PROMPTED`，不显示主动键；
- 更长的描述/成长曲线放技能书，不塞 tooltip；
- 文本仍 ASCII，避免缺字形。

### 3.6 技能书 / 换装（v1 必需，保持最小）

`B` 打开技能书；左侧是固定 10 格快捷栏，右侧是技能池：

```text
+-- EQUIPPED (10) ---------------+  +-- POOL ---------------------------+
| [1] Spark     CORE    Lv1      |  | CORE                             |
| [2] Fireball  CORE    Lv3      |  |  Fireball / Ignite / ...         |
| ...                            |  | COMMON                           |
| [0] (empty)                    |  |  Warcry / Magma Step / Trample   |
+--------------------------------+  | BRANCH                           |
                                    |  Ember Burst / ...               |
                                    +----------------------------------+
  CLICK POOL SKILL -> CLICK SLOT    RMB / ESC CLOSE
```

交互（v1）：

1. 点右侧池里的技能 → 技能进入“待放置”高亮；
2. 点左侧任一槽 → 放入/替换；若该技能已在别的槽，先清空旧槽（不允许重复）；
3. 点已装备技能 → `REMOVE`（清空该槽）；
4. 反应技在池里显示 `REACTION`，点击只显示提示，不能放入主动槽；
5. 空槽显示 `-`；关闭时保存到 `MetaProfile.loadouts[{class}:{branch}]`；
6. 面板打开时 `PointerMode::Modal`，世界输入关闭；**建议只在决策暂停/波间打开**，不额外引入新的暂停理由；如果玩家在时间流动时按 `B`，只提示 `OPEN IN YOUR TURN`。

信息精炼：

- 左侧每行只显示 `键位 + 名称 + 分组 + Lv`；
- 右侧池按 `CORE / COMMON / BRANCH / REACTION` 分组；
- 详细数值（CD/资源/形状）放悬停 tooltip，不在列表里堆；
- 池里默认未装备的技能标 `POOL`，已装备标 `EQUIPPED`。

> v1 不做拖拽、不做多套 preset、不做技能树；先把“固定 10 格 + 可配置 + 持久化”跑通，观察玩家怎么配，再决定下一步。

### 3.7 与默认 preset 的关系

- 默认 preset 由 UI-02 §3.3 定义；技能书打开时以它为基础；
- 玩家改过之后，以 `MetaProfile.loadouts` 为准；
- 切换职业/分支时，读取对应 key；没有则用默认 preset；
- 默认 preset 不因为玩家改动而变；`RESET TO DEFAULT` 可以后续再加（v1 可不做）。

### 3.8 数据化后续（不在本 issue 实现）

如果以后想让分组完全数据驱动：

1. `TalentMeta` 增加 `class_id` / `branch` 字段并校验；
2. 修 78 个天赋的 `class_id`（把 `warcry`/`magma_step` 等改成 `common`，`smite`/`curse` 决定是 common 还是 cross-class）；
3. `TalentParts` 增加 `class_id()` / `branch()`；
4. `skill_group` 改为读组件，删除白名单；
5. `content_pipeline` 锁定“每个玩家主动技都有合法 class_id”。

在数据修好之前，**不要**把 `class_id` 直接接到 UI；会得到错误的“法师专属战吼”。

---

## 4. 验收

### 4.1 自动

- [ ] `skill_group` 纯函数测试：
  - 7 职业 × 3 分支，每个分支签名 → `Branch`；
  - `intercept` → `Reaction`；
  - `warcry`/`magma_step` 在任意职业 → `Common`；
  - `spark`/`fireball` 在法师 → `Core`；
  - 未知 id → `Core`，不 panic。
- [ ] `ActiveSkillGroups.len() == ActiveSkills.len()`（空槽 `None`）；不一致时 HUD 回退不 panic。
- [ ] `COMMON_SKILL_IDS` 里的每个 id 都存在于 `data/talents/**`（内容测试）。
- [ ] 7 职业首帧 HUD smoke：10 格 + 分组条渲染，无 B0001。
- [ ] 换装纯逻辑：放入/替换/移除/重复拒绝/反应技拒绝各一条；换装后 `TalentLevel` 不变。
- [ ] `MetaProfile.loadouts` 按 `class:branch` 持久化：写入后重建 App 能读回。
- [ ] 面板打开时 `PointerMode::Modal`，点池/槽不会穿透到世界。

### 4.2 人工

- [ ] 法师默认：7 格 CORE、2 格 COMMON、1 格 BRANCH，组色条/角标可见但不抢眼。
- [ ] 切换 `--class warden/ranger/monk/priest/warlock/shade`：标题与分组跟着变。
- [ ] tooltip 能看到 `CLASS / BRANCH - GROUP`，反应技显示 `REACTION`。
- [ ] `B` 打开技能书：把 `oil_flask` 从池放进空槽，关闭后按对应键可用；再移除，等级不丢。
- [ ] 同一技能不能放两个槽；反应技不能放主动槽。
- [ ] 关闭技能书后配置持久化；重开一局/换角色后仍按 `class:branch` 恢复。
- [ ] 1280×720 下 10 格 + 分组间距不溢出；与右侧 `CHAIN/GEAR` 不重叠。
- [ ] 色觉三档下组色仍有文字/角标，不只靠颜色。

---

## 5. 风险 / 不做

| 风险 | 缓解 |
|---|---|
| 白名单与数据漂移 | 内容测试断言 id 存在；未来数据化后删除白名单 |
| 分组色与 Kenney 皮肤冲突 | 只用底边条/小角标 tint，不覆盖按钮纹理；截图评审 |
| 10 格里再塞组标题太挤 | 默认只画每格底条/角标；组名放 tooltip/技能书 |
| 玩家不知道 `--class` 怎么选 | 本轮不做完整选择界面；HUD 标题明确显示当前职业/分支，README/暂停提示写清 CLI |
| `class_id` 数据继续腐烂 | 文档标注“当前未消费”；数据化时统一修 + 内容测试 |

**不做**

- 不做开局职业选择界面（另立 issue；本轮保留 `--class`/`--branch`）。
- 不做拖拽换装、多套 preset、技能树/技能点重置。
- 不做“自动推荐最优配置”算法；默认 preset 是手工表。
- 不做中文技能名/本地化。
- 不改 `TalentLoader` 的 schema（除非后续数据化 issue 单独做）。
