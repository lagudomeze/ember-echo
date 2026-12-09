# UI-02 · 固定 10 格可配置快捷栏、反应技分离、修复 20 条溢出

> **状态**：草案（2026-12-06，按第 2 轮反馈修订）
> **优先级**：P0
> **规模**：L（数据模型 + 默认 preset + 换装 + 存档 + HUD/输入）
> **依赖**：UI-06（点击技能格路由）、UI-03（瞄准态）；换装 UI 由 UI-07 落地
> **对应反馈**：② 快捷栏固定数目、可配置；按职业特点推荐体系；先跑通主循环

---

## 1. 现状

### 1.1 默认法师 20 条天赋，但只有 18 个格子/键位

- HUD 常量：`SKILL_SLOTS = 18`（[`skill_bar.rs`](../../crates/app-hud/src/skill_bar.rs#L23)）；
- 键盘映射：`skill_keys()` 18 个键，`1-9 / 0 / Q / E / R / T / Y / U / I / O`（[`input.rs`](../../crates/app-sim/src/input.rs#L97-L118)）；
- 法师基础 18 条（[`player_pyromancer.npc.scn.json`](../../data/npcs/player_pyromancer.npc.scn.json#L26-L44)）；
- 默认 `EMBER` 分支追加 2 条：`ember_burst` + `oil_flask`（[`BRANCHES`](../../crates/app-core/src/shared/class.rs#L107-L113)）；
- 测试明确断言默认 EMBER 是 20 条（[`scene/tests.rs`](../../crates/app-sim/src/scene/tests.rs#L2822)）。

**18 + 2 = 20 > 18**，HUD 只显示前 18 条基础技能，`ember_burst` 和 `oil_flask` 两条分支签名都没有键位/格子，默认局即不可用。
这不是未来内容，是当前 `cargo run -p app` 的默认状态。

### 1.2 反应技占主动格，但永远不能主动施放

`intercept` 是 `TalentKind::Reaction`（[`intercept.talent.scn.json`](../../data/talents/intercept.talent.scn.json#L8-L13)），`cast_start_system` 明确拒绝反应技（[`cast.rs`](../../crates/combat-rules/src/combat/systems/cast.rs#L86)）。
但它在每个职业的 `talent_book` 里，HUD 显示 `READY`、有键位，按下去没有反应。

也就是说：法师基础 18 条里 **17 条主动 + 1 条死格**；其他职业 7 条里 **6 条主动 + 1 条死格**。

### 1.3 `oil_flask` 是什么

`oil_flask`（油瓶）目前是 **EMBER 分支的一条天赋**，不是道具：

- `Targeting::Ground`，`Circle radius 0`，射程 6；
- 执行树是 `surface: oil, radius 1`，即在地面铺一块油；
- 10 Mana / CD 9s / 前摇 0.3s（[`oil_flask.talent.scn.json`](../../data/talents/oil_flask.talent.scn.json#L1-L37)）。

它和现有 `G` 火焰瓶（`ThrowFireFlask`）的交互高度重叠：都是“往地上丢一瓶东西，铺地表”。既然本轮目标是跑通主循环，**不急着把它改成道具或删掉**：

- 保留 `data/talents/oil_flask` 作为技能池内容；
- 默认 preset 不装备它；
- 以后可以二选一：转成 `G` 类主动道具，或保留为技能池里的“铺油”技能。

### 1.4 18 格在 1280×720 下已经挤满

截图基线 `docs/screenshots/combat.png` 里，18 格从屏幕最左排到最右，字号 10–12px，`CHAIN x3` 等状态文字只能塞在格子里；再加一条就会溢出。
固定 10 格不仅解决溢出，也给“可配置快捷栏”留出稳定布局。

---

## 2. 已拍板的设计方向

根据第 2 轮反馈：

1. **快捷栏固定 10 格**，不随技能数量伸缩；
2. **快捷栏可配置**：玩家把技能池里的技能放进 10 个格子；
3. **默认 preset 按职业特点推荐**，不是“随便塞满”；
4. **不删除技能内容**：默认不装备的技能进池，后续可换装/做掉落/给敌人用；
5. **反应技不占主动格**，仍走 `SPACE`；
6. **先跑通主循环**：v1 只做“默认 preset + 技能书换装”，不做拖拽、多套配置、技能树。

---

## 3. 数据模型

### 3.1 三个概念分开

| 概念 | 含义 | 存放 |
|---|---|---|
| **技能池** | 该职业（含当前分支签名）拥有的全部天赋实例 | `TalentList`（现有，全部实例） |
| **快捷栏配置** | 10 个槽位各放哪个技能 id | 新 `SkillLoadout`（`[Option<SkillId>; 10]`） |
| **当前主动技能** | 按槽位顺序解析出的 10 个实例（含空槽） | 新 `ActiveSkills(Vec<Option<Entity>>)` |

- `TalentList` 仍然包含全部实例（反应技也在），`TalentLevel` / 冷却/触发都挂在实例上；
- 现有 `TalentLoadout` 是“句柄列表”（[`talent_instance.rs`](../../crates/combat-rules/src/combat/talent_instance.rs#L58-L70)），注释写着“顺序即技能栏/输入槽位顺序”；改完后这个语义要改成“技能池顺序”，快捷栏顺序由 `SkillLoadout` 决定。不要拿 `TalentLoadout` 当下标配置；新 `SkillLoadout` 只存 10 个技能 id；
- `ActiveSkills` 只是“哪 10 个实例在快捷栏里”的投影，**不重新 spawn 实例**，所以换装不会丢技能等级/冷却；
- `PlayerCastIntent.slot` 索引 `ActiveSkills`（0..10），不再索引 `TalentList`；
- 反应技不进 `ActiveSkills`；反应窗口仍按 `TalentList` 里的 `ReactSpec` 找。

> 这样 20 条实例可以同时存在，但快捷栏只显示 10 个；`oil_flask` 在池里，不装备就没有格子/键位。

### 3.2 固定 10 格

```rust
/// 快捷栏固定格数；不含反应技。
pub const MAX_ACTIVE_SKILLS: usize = 10;
```

- HUD 构建循环 `0..MAX_ACTIVE_SKILLS`；
- 键位 `1..9` + `0`，`skill_key_label(10)` 返回 `"-"`；
- 空槽显示为空/暗格，不显示键位提示或显示 `-`；
- 不再保留 `Q/E/R/T/Y/U/I/O` 作为技能键（`R` 是重开，`F/G/V/P` 是道具/面板）。

### 3.3 默认 preset 按职业特点

默认 preset 是“推荐配置”，不是强制；玩家可在技能书里换。
每个职业的默认快捷栏建议如下（最多 10 格；分支按默认第 1 条，其他分支只替换最后一条分支签名）：

| 职业 | 默认主动（按槽位顺序） | 槽位数 | 职业特点 |
|---|---|---|---|
| 法师 PYROMANCER | `spark` / `fireball` / `ignite` / `detonate` / `scorch` / `meteor` / `conflagration` / `warcry` / `magma_step` / `ember_burst` | 10 | 普攻 → 火球 → DoT → 引爆 → AoE → 大招；自 buff + 位移；EMBER 爆发 |
| 守卫 WARDEN | `cleave` / `shield_slam` / `charge` / `trample` / `warcry` / `magma_step` / `iron_guard` | 7 | 近战压制、盾撞、冲锋/击退、自 buff |
| 游侠 RANGER | `quick_shot` / `aimed_shot` / `hunter_mark` / `trample` / `warcry` / `magma_step` / `piercing_arrow` | 7 | 远程点杀、标记、穿透；保留近身解 |
| 武僧 MONK | `jab` / `roundhouse` / `flurry` / `warcry` / `trample` / `magma_step` / `palm_strike` | 7 | 徒手连击、击退、连击门槛 |
| 祭司 PRIEST | `smite` / `mend` / `judgement` / `curse` / `warcry` / `magma_step` / `ash_ward` | 7 | 心智伤害 + 治疗 + 减益 |
| 咒术师 WARLOCK | `hex_bolt` / `drain_life` / `plague` / `curse` / `smite` / `magma_step` / `soul_rot` | 7 | DoT + 吸血 + 诅咒 |
| 影刃 SHADE | `shadow_slash` / `throwing_fan` / `smoke_veil` / `venom_strike` / `assassinate` / `magma_step` / `umbra_veil` | 7 | 高速暴击、毒/流血、烟幕 |

> 10 是**上限**，不是必须塞满。守卫/游侠等只有 7 条默认主动，就显示 7 格 + 3 个空槽；以后加内容再填。
>
> 法师默认 10 条里，基础 9 条 + 分支签名 1 条；`oil_flask`、`summon_familiar`、`charge`、`trample`、`water_jet`、`shock`、`fire_seed`、`fire_wall`、`execution_ember`、`intercept`（反应）都在池里，可换装但不默认装备。

### 3.4 技能池与换装

- 技能池 = `TalentList` 里的全部非反应技 + 反应技单独通道；
- 默认 preset 只是初始 `SkillLoadout`；
- 玩家在技能书（UI-07）里：
  - 点池里的技能 → 点空槽/已有技能的槽 → 放入/替换；
  - 点已装备技能 → `REMOVE` 清空槽；
  - 同一技能不能重复占两个槽；
  - 反应技在池里显示 `REACTION`，不能放进主动槽；
- `SkillLoadout` 变化后重建 `ActiveSkills`，**不 despawn 实例**，所以 `TalentLevel`/冷却保留；
- 关闭技能书时写 `MetaProfile.loadouts`（按 `class:branch` 键），下次开局恢复。

### 3.5 存档

`RunSave` 增加：

```rust
#[serde(default)]
pub class: Option<String>,
#[serde(default)]
pub branch: Option<usize>,
/// 当前快捷栏的 10 个技能 id（空槽为 None）。
#[serde(default)]
pub active_skills: Vec<Option<String>>,
/// 按技能 id 存等级，避免重排/换装错配。
#[serde(default)]
pub skill_levels: BTreeMap<String, u8>,
/// 旧格式，仅用于读旧档。
#[serde(default)]
pub talent_levels: Vec<u8>,
```

- 写档：`active_skills` + `skill_levels` + `class/branch`；
- 读档：
  - `class/branch` 存在且与当前选择不一致 → 拒绝并提示（避免把等级/配置套到另一职业）；
  - 优先 `skill_levels`；
  - 只有旧 `talent_levels` 时，按当前 `TalentList` 顺序 best-effort 映射，并写日志；
  - `active_skills` 缺失 → 用当前职业/分支的默认 preset；
  - 配置里有不存在的 id/重复 id → 跳过并日志，不 panic。
- `MetaProfile.loadouts: BTreeMap<String, Vec<Option<String>>>`，`#[serde(default)]`；旧档没有就用默认 preset。

---

## 4. 运行时与 HUD

### 4.1 输入

- `skill_keys()` 固定 10 个：`1..9` + `0`；
- 按空槽 → 不产生意图，可提示 `EMPTY SLOT`（或静默）；
- 按反应技（如果它不在主动栏）→ 不再有键位；`SPACE` 走反应；
- `PlayerCastIntent.slot` 是 `ActiveSkills` 下标。

### 4.2 HUD

- 固定 10 格；空槽显示暗格 + `-`；
- 每格显示：键位、图标/短名、状态（READY/WAIT/CD/NO RES/CHAIN）；
- 反应技不再占格；反应窗口提示独立；
- 技能栏分组（UI-07）按 `CORE / COMMON / BRANCH` 着色，但**槽位顺序由玩家配置**，分组只是信息，不强制排序；
- 默认 preset 下，法师 10 格，其他职业 7 格 + 3 空。

### 4.3 防溢出

- `ActiveSkills` 严格 10 个 `Option<Entity>`；
- 内容测试保证默认 preset 不超过 10；
- 运行时配置超过 10 不可能（槽位固定）；如果数据/旧档给出 >10，截断并日志。

---

## 5. 内容测试与回归锁

- [ ] `PlayerClass::ALL × branches()` 每个组合的默认 preset `≤ 10`；
- [ ] 默认 preset 里不含 `TalentKind::Reaction`；
- [ ] 法师默认 preset == 10，且包含当前分支签名；
- [ ] `intercept` 不在任何默认 `ActiveSkills` 里；
- [ ] `oil_flask` 在技能池里，但不在默认 preset；
- [ ] 同一技能在 `SkillLoadout` 里只能出现一次；
- [ ] 换装后 `TalentLevel` 不变（同一实例）；
- [ ] 旧存档 `talent_levels` 读取不 panic；新存档按 id 恢复；
- [ ] HUD 首帧 smoke：10 格 + 空槽，无 B0001/B0002；
- [ ] `skill_key_label(0..=9)` 与 `skill_keys()` 一致；`skill_key_label(10) == "-"`。

---

## 6. 验收

### 6.1 自动

- [ ] 上述内容测试全绿。
- [ ] `--headless --stg` 仍能跑通“槽空 → 下意图 → 施法/移动 → 槽空”。
- [ ] `--headless --acceptance` 的脚本按技能 id 找槽，换 preset 后仍能选到技能。
- [ ] `--headless --balance` 用新默认 preset 重跑一次，基线写入 `docs/design/平衡曲线-v1.md`（不要求数值不变，只要求记录）。
- [ ] 默认法师开局：`ActiveSkills.len() == 10`，`oil_flask` 不可用但池里可换。
- [ ] 默认守卫开局：7 个主动 + 3 空槽，空槽按键无效。

### 6.2 人工

- [ ] 默认法师 10 格；每一格都有键位/技能，没有隐形技能。
- [ ] 默认守卫/游侠等 7 格 + 3 个暗格，不强行塞满。
- [ ] 打开技能书，把 `oil_flask` 从池里放进一个空槽，关闭后按对应键可用；再换掉，等级不丢。
- [ ] 反应窗口出现时 `SPACE` 仍可用；`intercept` 不再显示为主动 READY。
- [ ] 1280×720 下 10 格居中，右侧 `GEAR/SHIELD` 不被挤压。
- [ ] 存档/读档后快捷栏配置和技能等级都保留。

---

## 7. 风险 / 不做

| 风险 | 缓解 |
|---|---|
| 换装让玩家把技能栏配成“全大招”或“无普攻” | 默认 preset 给推荐；不强制校验，但技能书可提示 `NO BASIC`；先观察主循环 |
| 实例保留但配置变化导致输入/冷却错位 | `ActiveSkills` 只做投影；冷却/等级挂实例；换装不重建实例 |
| 旧存档按索引存等级 | 新格式按 id；旧档 best-effort + 日志 |
| 内容测试与 headless 脚本引用旧槽位 | `slot_of` 改成按 `ActiveSkills`；被移出默认的技能返回 `None`，脚本自然跳过 |
| 10 格对只有 7 条技能的职业显得空 | 空槽显示暗格/`-`；不为了填满硬塞技能；后续内容再加 |
| 换装 UI 范围膨胀 | UI-07 只做“点技能 → 点槽”的最小交互；不做拖拽、多套 preset、技能树 |

**不做**

- 不做技能树/技能点/技能升级树；等级仍走现有 `TalentLevelUp`。
- 不做多套 preset 命名保存（v1 每 `class:branch` 一套）。
- 不做“自动推荐最优解”算法；默认 preset 是手工表。
- 不删除 `oil_flask` 或任何技能资产；先放池里。
- 不改伤害/行动槽公式。
