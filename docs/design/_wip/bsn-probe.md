# BSN / AssetLoader 探针简报（Bevy 0.20.1）

> 探针代码：`crates/content/tests/bsn_probe.rs`（7 个 `#[test]`，全绿）
> fixtures：`crates/content/tests/fixtures/**`
> 验证命令：`cargo test --offline -p content --test bsn_probe`
> 源码依据：`C:\Users\lagudomeze\.cargo\registry\src\mirrors.ustc.edu.cn-38d0e5eb5da2abae\bevy_scene-0.20.1`
> / `bevy_asset-0.20.1` / `bevy_scene_macros-0.20.1` / `bevy_ecs-0.20.1`
> 环境：Windows + pwsh + 离线 cargo；`bevy = "0.20"`（full）经 `crates/content` 的 workspace 依赖使用。

## 0. 结论速览

| # | 问题 | 结论 | 推荐写法 | 主要坑 |
|---|------|------|----------|--------|
| 1 | `ScenePatch` 作自定义 `Asset`，`load_with` / 手工构造 | **都可行** | loader 里 `Ok(ScenePatch::load_with(load_context, scene))` | `resolve` 会 `take` 掉 `scene`，只做一次；手工构造务必回填 `dependencies`（保活） |
| 2 | `bsn!` 塞运行时 `Handle<T>` | **可行**（不止字符串字面量） | `Comp { field: {handle.clone()} }`；组件必须 `#[derive(FromTemplate)]` | `Handle<T>` 不是 `Unpin` → 普通 `Default+Clone` 组件会编译失败 |
| 3 | 私有 enum 的 `Scene` + 资产依赖 + 多组件合体 | **可行且稳定** | `register_dependencies` 登记路径，resolve 里 `context.assets.load(AssetPath::from(path))` 再 `bsn!` | 依赖路径是**资产根相对**，不是相对 `.scn.json` 所在目录；`&str` 只接受 `&'static str` |
| 4 | 无头 App + 复合扩展名 + 延迟 spawn | **可行** | `TaskPoolPlugin` + `AssetPlugin{file_path:绝对路径}` + `ScenePlugin`；`app.update()` 限时循环 | loader 注册在 `AssetPlugin` 之后；复合扩展名 = `get_full_extension()` 精确匹配 |
| 5 | `SceneComponent` derive / `Props` / 普通组件 | **可直接用** | `#[derive(SceneComponent)] #[scene(Props)]` + inherent `fn scene(props)` | Props 只需 `Default`（**不必须 serde**）；直接 `world.spawn(Comp)` 会报错日志 |

---

## 1. `ScenePatch` 作为 `AssetLoader::Asset`

### 1.1 结论

两条路都可行，**推荐 A**。

```rust
// A. 推荐：全局函数，内部自己枚举 + 加载依赖
#[derive(TypePath)]
struct NpcSceneLoader;

impl AssetLoader for NpcSceneLoader {
    type Asset = ScenePatch;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut content = String::new();
        reader.read_to_string(&mut content).await?;
        let comps: Vec<UnitComp> = serde_json::from_str(&content)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        Ok(ScenePatch::load_with(load_context, UnitComps(comps)))
    }

    fn extensions(&self) -> &[&str] { &["npc.scn.json"] }
}
```

```rust
// B. 手工构造（字段全 pub，可行）
let mut deps = SceneDependencies::default();
scene.register_dependencies(&mut deps);
let dependencies: Vec<UntypedHandle> = deps
    .iter()
    .map(|d| load_context.load_from_path_erased(d.type_id, d.path.clone()))
    .collect();
Ok(ScenePatch { scene: Some(Box::new(scene)), dependencies, resolved: None })
```

依据：`bevy_scene-0.20.1/src/scene_patch.rs` — `ScenePatch` 三个字段都是 `pub`，
`load_with` 就是「`register_dependencies` → `LoadContext::load_from_path_erased` → 填 `dependencies`」的封装；
`LoadContext` 实现了 `LoadFromPath`（`bevy_asset-0.20.1/src/reflect.rs`），所以 loader 里能直接传 `load_context`。

### 1.2 依赖跟踪到底靠哪条？

**两条都算，且互相叠加（去重）**：

1. `LoadContext::load` / `load_from_path_erased` 会把依赖 handle 的 index 记进 `LoadContext::dependencies`
   （`bevy_asset-0.20.1/src/loader_builders.rs`）。
2. `LoadContext::finish` 会调用 `value.visit_dependencies(...)`；`ScenePatch` 的
   `dependencies: Vec<UntypedHandle>` 带 `#[dependency]`，derive 出的 `visit_dependencies`
   会遍历这个字段（`bevy_asset-0.20.1/src/lib.rs` + `bevy_asset_macros-0.20.1/src/lib.rs`）。

两条汇成 `LoadedAsset.dependencies`；asset 系统在**递归依赖全部 Loaded** 后才发
`AssetEvent::LoadedWithDependencies`（`bevy_asset-0.20.1/src/server/info.rs`）。

`ScenePlugin` 的 `resolve_scene_patches` 只在收到这个事件时 resolve：
`take` 走 `scene` → `ResolvedSceneRoot::resolve` → 写 `patch.resolved`
（`bevy_scene-0.20.1/src/spawn.rs`，`ScenePlugin` 见 `lib.rs`）。

探针验证（`q1_*` 三个测试）：

- `load_with` 路：`patch.dependencies.len() == 1`；收到 `ScenePatch::LoadedWithDependencies` 时
  `Assets<TalentAsset>` 里已有依赖；`patch.resolved.is_some()` 且 `patch.scene.is_none()`。
- 手工构造 + 回填 `dependencies` 路：同上。
- **对照组**：手工构造但 `dependencies: Vec::new()`，依赖只经 `LoadContext::load` 发起——
  `LoadedWithDependencies` 仍然等依赖（说明 `LoadContext::dependencies` 是主路径），
  但**依赖资产加载完后可能被 AssetServer 当 Unused 回收**（探针里 `Assets<TalentAsset>` 变空，
  测试侧需要自己拿一个 witness 强 handle 才稳定）。→ 生产 loader **一律回填 `dependencies`**。

### 1.3 坑

- `resolve` 会 `scene.take()`；同一 `ScenePatch` 第二次 `resolve` 会 `MissingScene`。不要手动 resolve 两次。
- 没有 `ScenePlugin` 时 `resolve_scene_patches` 不存在，需要自己：
  `asset_server.is_loaded_with_dependencies(&h)` 之后再 `patch.resolve(&asset_server, &assets)`，然后 `patch.spawn(world)`。
- 依赖路径是**资产根相对**（`LoadContext::load` 不按当前文件目录解析），例如
  `npcs/wolf.npc.scn.json` 里写 `"talents/bite.talent.json"` 指的是 assets 根下 `talents/bite.talent.json`。
- `.scn.json` 里引用的二级资产类型（如 `TalentAsset`）必须 `init_asset::<T>()` + 注册其 loader，否则依赖加载失败。

---

## 2. `bsn!` 里注入运行时 `Handle<T>`

### 2.1 结论：可行，三种写法都验证过

```rust
#[derive(Component, FromTemplate)] // 关键：必须 derive FromTemplate
struct TalentRef {
    talent: Handle<TalentAsset>,
}

// 写法 1：运行时作用域里的 Handle 表达式（最常用）
let handle: Handle<TalentAsset> = context.assets.load(AssetPath::from(path));
bsn! { TalentRef { talent: {handle} } }

// 写法 2：字符串字面量（等价于 spawn 时 `AssetServer::load(path)`）
bsn! { TalentRef { talent: "talents/bite.talent.json" } }

// 写法 3：不在 bsn! 里写字段，resolve 期直接 patch 组件模板
use bevy::scene::PatchFromTemplate;
TalentRef::patch(move |template, _ctx| {
    template.talent = HandleTemplate::Handle(handle.clone());
})
```

原理：`bsn!` 对字段值统一生成 `{expr}.into()`（`bevy_scene_macros-0.20.1/src/bsn/codegen.rs`）；
带 `Handle<T>` 字段的组件 derive `FromTemplate` 后，字段模板类型是
`<Handle<T> as FromTemplate>::Template = HandleTemplate<T>`（`bevy_ecs-0.20.1/src/template.rs`），
而 bevy_asset 提供 `impl From<Handle<T>> for HandleTemplate<T>` →
`HandleTemplate::Handle` 变体（`bevy_asset-0.20.1/src/handle.rs`）。
字符串字面量走 `HandleTemplate::Path`。

### 2.2 坑

- **组件必须 `#[derive(FromTemplate)]`**。`Handle<T>` 特意用「Unpin 特化」禁用了 blanket
  `FromTemplate for T: Clone + Default + Unpin`（`handle.rs`），因此
  `#[derive(Component, Default, Clone)] struct X { h: Handle<T> }` 不会实现 `FromTemplate`，
  `bsn!` 会报 `SpecializeFromTemplate` 未实现（探针里编译验证过这个错误）。
- derive `FromTemplate` 会生成私有伴生结构体 `XTemplate`，字段模板类型自动替换；**原字段是私有的话
  模板字段也私有**——只在定义模块内可直接改，跨模块请走 `bsn!` / `#[template(...)]`。
- 在 `Scene::resolve` 里 `context.assets.load(path)` 只是「拿 Handle（必要时发起加载）」；
  **依赖必须同时在 `register_dependencies` 里登记**，否则 `ScenePatch::resolve` 可能早于资产加载。
- `AssetServer::load` 对 `&str` 只有 `&'static str` 有 `Into<AssetPath>`；运行时 `String` 要
  `AssetPath::from(string)`，否则报 “borrowed value does not live long enough / requires 'static”。

---

## 3. 私有 enum 的 `Scene` 实现（test_config 模式的泛化）

### 3.1 结论：可行；一个 loader 里多组件合成同一实体稳定

```rust
#[derive(Debug, Clone, Deserialize)]
enum UnitComp {
    Health(HealthProps),
    TalentRef(TalentRefProps),
}

impl Scene for UnitComp {
    fn resolve(self, context: &mut ResolveContext, scene: &mut ResolvedScene)
        -> Result<(), ResolveSceneError>
    {
        match self {
            UnitComp::Health(p) => Health::scene(p).resolve(context, scene),
            UnitComp::TalentRef(p) => {
                let handle: Handle<TalentAsset> =
                    context.assets.load(AssetPath::from(p.path));
                bsn! { TalentRef { talent: {handle} } }.resolve(context, scene)
            }
        }
    }

    fn register_dependencies(&self, deps: &mut SceneDependencies) {
        if let UnitComp::TalentRef(p) = self {
            deps.register::<TalentAsset>(AssetPath::from(p.path.clone()));
        }
    }
}

/// 外层：把 Vec 里的所有条目合并到同一个 ResolvedScene（= 同一个实体）
struct UnitComps(Vec<UnitComp>);
impl Scene for UnitComps {
    fn resolve(self, context: &mut ResolveContext, scene: &mut ResolvedScene)
        -> Result<(), ResolveSceneError>
    {
        for comp in self.0 { comp.resolve(context, scene)?; }
        Ok(())
    }
    fn register_dependencies(&self, deps: &mut SceneDependencies) {
        for comp in &self.0 { comp.register_dependencies(deps); }
    }
}
```

探针 `q3_*`：同一个 `wolf.npc.scn.json` 里 `Health` + `Npc` + `TalentRef` 三个条目 → 同一实体上
三种组件齐全；连续 spawn 3 个实例结果稳定；resolve 时依赖的 `TalentAsset` 必定已加载
（`Assets<TalentAsset>::get` 拿得到）。

### 3.2 坑

- 多个条目 patch 同一个组件类型时：按数组顺序 resolve，**后写的字段覆盖先写的**（patch 语义）。
- `resolve` 里可以任意嵌套 `bsn!{...}.resolve(context, scene)`，不必手搓 `ResolvedScene` API。
- `SceneComponent`（`@` 语法）本身也会生成组件 + `SceneComponentInfo`；**不要**直接
  `world.spawn(Health)`，debug 构建里 `SceneComponentInfo` 的 `on_add` 会打错误日志。
- 资产路径统一资产根相对；同一路径重复 load 返回同一个 handle（AssetServer 按 path 缓存），
  在 resolve 里再 load 一次是安全的。

---

## 4. 无头 App 集成测试 + 复合扩展名

### 4.1 最小可用配置（已验证）

```rust
fn fixtures_dir() -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests").join("fixtures").to_string_lossy().into_owned()
}

let mut app = App::new();
app.add_plugins((
    TaskPoolPlugin::default(),                                       // 异步 IO / 任务池
    AssetPlugin { file_path: fixtures_dir(), ..default() },          // 绝对路径可用
    ScenePlugin,                                                     // init_asset::<ScenePatch>() + resolve/spawn 系统
));
app.init_asset::<TalentAsset>()
   .register_asset_loader(TalentLoader)
   .register_asset_loader(NpcSceneLoader)
   .register_asset_loader(HeroSceneLoader);
app.finish();
app.cleanup();
```

```rust
// 限时推进（绝不死等）
const TIMEOUT: Duration = Duration::from_secs(10);
let start = Instant::now();
loop {
    app.update();
    if asset_server.is_loaded_with_dependencies(&handle)
        && app.world().resource::<Assets<ScenePatch>>().get(&handle)
              .is_some_and(|p| p.resolved.is_some()) { break; }
    assert!(start.elapsed() < TIMEOUT, "等待超时");
    std::thread::sleep(Duration::from_millis(2));
}
```

`ScenePlugin` 会：`resolve_scene_patches`（在 `SpawnScene` 调度、`Update` 之后 `PostUpdate` 之前）
消费 `LoadedWithDependencies` 事件并填 `resolved`，随后 `spawn_queued` 把
`ScenePatchInstance` 实体补全。因此：

- `world.spawn(ScenePatchInstance(handle))` 可以**先于**资产加载；实体会进 `WaitingScenes`，
  在依赖就绪那一帧被 apply（探针 `q4_*` 验证）。
- `ScenePatchInstance` 所在实体就是 scene 的**根实体**，组件直接加在它身上。
- 至少需要两三帧 `app.update()` 才能走完「事件 → resolve → spawn」；用上面的循环即可。

### 4.2 复合扩展名匹配规则（重点）

`AssetPath::get_full_extension()` 返回文件名**第一个 `.` 之后的所有内容**
（`bevy_asset-0.20.1/src/path.rs`）：

| 资产路径 | `get_full_extension()` | 命中 `&["npc.scn.json"]` | 命中 `&["scn.json"]` |
|---|---|---|---|
| `npcs/wolf.npc.scn.json` | `npc.scn.json` | ✅ 精确 | 仅靠次级回退 |
| `hero.scn.json` | `scn.json` | ❌ | ✅ |

loader 选择顺序（`bevy_asset-0.20.1/src/server/loaders.rs` `find`）：
先按 Asset 类型筛候选 → **full extension 精确匹配** → 次级扩展名回退（`npc.scn.json` → `scn.json` → `json`）
→ 兜底并 warn。

结论：

- 想按领域拆分 loader，就注册**复合扩展名**（`npc.scn.json` / `talent.scn.json` / `item.scn.json`）。
  只注册裸 `scn.json` 会把所有 `*.scn.json` 都吃掉（次级扩展名回退）。
- 同一个 Asset 类型（`ScenePatch`）注册多个 loader 是正常用法：按扩展名区分；探针里
  `&["npc.scn.json"]` 与 `&["scn.json"]` 两个 loader 共存，`wolf.npc.scn.json` → NPC loader，
  `hero.scn.json` → hero loader，互不抢。
- 如果某路径找不到 loader：`asset_server.load` 仍返回一个 handle，但加载会失败
  （日志里有 `MissingAssetLoaderForExtensionError`）；等待循环会超时，先看日志
  （测试里可监听 `AssetLoadFailedEvent`）。

### 4.3 无头测试其他坑

- `AssetPlugin` 必须在 `register_asset_loader`/`init_asset` **之前**加（它们要访问 `AssetServer` 资源）。
- 自定义 `Asset` 类型要 `init_asset::<T>()`；`ScenePatch`/`SceneListPatch` 由 `ScenePlugin` 初始化。
- `AssetPlugin::file_path` 绝对路径可行：`FileAssetReader::new` 做 `get_base_path().join(path)`，
  join 到绝对路径会整体替换根（`bevy_asset-0.20.1/src/io/file/mod.rs`）。
  相对路径默认相对 `CARGO_MANIFEST_DIR`（运行时 env），测试里建议用 `env!("CARGO_MANIFEST_DIR")` 拼绝对路径。
- 默认 `UnapprovedPathMode::Forbid`：资产请求路径不要用 `..` 逃出根目录。
- `.meta` 文件不是必须的（默认 meta 即可）。
- Bevy 0.20 的资产事件是 **Message**：`MessageReader<AssetEvent<ScenePatch>>`，不是 `EventReader`。
- **重要坑**：同一个系统里读多个 `MessageReader<AssetEvent<T>>` 时，读取顺序 ≠ 事件真实发生顺序
  （同帧内必然先读完 A 类型再读 B 类型）。要判断「依赖是否先就绪」，应在收到父资产事件的时刻
  去查依赖资产状态（`Assets<T>` / `asset_server.is_loaded(...)`），而不是比对两个 reader 的先后。

---

## 5. `SceneComponent` / `Props` / 普通 `Component`

### 5.1 结论

| 问题 | 结论 |
|---|---|
| `#[derive(SceneComponent)]` 在自定义 crate 能否直接用 | ✅ 可以（`use bevy::scene::SceneComponent;`）|
| `#[scene(Props)]` 的 Props 必须 serde 吗 | ❌ 不必须；**只需要 `Default`**（探针 `ManaProps` 只有 `Debug + Default` 通过）|
| Props 必须 Default 吗 | ✅ 必须（trait 定义 `type Props: Default`；bsn 生成 `Props::default()` 再按 `@field` 赋值）|
| 非 SceneComponent 的普通 Component 能否 `Comp { field: value }` | ✅ `Default + Clone` 即可（带 `Handle` 字段例外，见 §2）|

```rust
#[derive(Default, SceneComponent, Debug, Clone, Copy)]
#[scene(HealthProps)]
struct Health;

#[derive(Debug, Default, Clone, Copy, Deserialize)] // serde 只是「私有 enum 能从 JSON 反序列化」需要
struct HealthProps { max: f32 }

// derive 生成的 SceneComponent::scene 会调用 Self::scene(props)，这个 inherent 函数必须自己写
impl Health {
    fn scene(props: HealthProps) -> impl Scene {
        let max = props.max;
        bsn! { HealthValue { max: {max}, current: {max} } }
    }
}

// bsn! 用法：`@` 表示 scene component，`@field` 表示 props
world.spawn_scene(bsn! { @Health { @max: 42.0 } });
```

普通组件：

```rust
#[derive(Component, Default, Clone)]
struct PlainComp { a: u32, b: f32 }

// 多次 patch 合并：a=7, b=2.5（未提及字段保留默认值/前一次的值）
bsn! { PlainComp { a: 7 } PlainComp { b: 2.5 } }
```

### 5.2 坑

- SceneComponent 只能通过 scene API（`spawn_scene` / `ScenePatchInstance`）生成；直接
  `world.spawn(Health)` 在 debug 构建里由 `SceneComponentInfo` 打错误日志（不 panic）。
- Props 没有 patch 语义：先 `Props::default()` 再赋值，未设置字段就是 `Default`，不继承任何上下文。
- `#[derive(SceneComponent)]` 会额外 make 一个 required component `SceneComponentInfo`；
  `SceneComponent` 还需要 `FromTemplate<Template: Default>`（普通 struct 自动满足；含 Handle 的字段要自己 derive FromTemplate）。
- derive SceneComponent 生成的实现里调用了 `template_value(...)`（0.20 已把它标记 deprecated）。
  当前宏展开不产生可见 warning，但升级 Bevy 时留意该 API 被移除/替换。
- `SceneComponent` 的 trait 方法 `scene(props)` 与被 derive 调用的 inherent `fn scene(props)` 同名；
  **忘了写 inherent 版本**会变成 trait 方法递归调用（编译期通常报递归 impl 错误 / 运行期栈溢出），别省略。

---

## 6. 给 `content` crate 的落地建议（与采购的 5 问对应）

1. **一个领域 = 一个 loader + 一个私有 enum + 一个 `UnitComps` 包装**：
   `NpcSceneLoader`（`npc.scn.json`）、`TalentSceneLoader`（`talent.scn.json`）、
   `ItemSceneLoader`（`item.scn.json`）、`EffectSceneLoader`（`effect.scn.json`）……
   全部 `type Asset = ScenePatch`，返回 `ScenePatch::load_with(...)`。
2. **跨领域引用**：enum variant 里放路径字符串，`register_dependencies` 里
   `deps.register::<TargetAsset>(AssetPath::from(path))`，resolve 里
   `context.assets.load(AssetPath::from(path))` + `bsn!` 注入 Handle。
3. **运行时入口**：`AssetServer::load::<ScenePatch>("npcs/wolf.npc.scn.json")` →
   `commands.spawn(ScenePatchInstance(handle))`；不需要手动等加载（ScenePlugin 会等），
   但 UI/生成逻辑若要立刻判断，用 `asset_server.is_loaded_with_dependencies(&handle)`。
4. **测试**：照 `crates/content/tests/bsn_probe.rs` 的
   `probe_app()` + `drive()` 模式写各领域 loader 的集成测试；fixtures 放
   `crates/content/tests/fixtures/<domain>/...`，**不要**往仓库根 `data/` 放测试资产。

---

## 7. 源码证据（Bevy 0.20.1）

| 事实 | 位置 |
|---|---|
| `ScenePatch { scene, dependencies, resolved }` 字段全 pub；`load_with` 实现 | `bevy_scene-0.20.1/src/scene_patch.rs` |
| `LoadContext: LoadFromPath`（loader 内可直接 `load_with`） | `bevy_asset-0.20.1/src/reflect.rs` |
| `LoadContext::finish` 调 `visit_dependencies`；`#[dependency]` 参与依赖登记 | `bevy_asset-0.20.1/src/loader.rs`、`bevy_asset_macros-0.20.1/src/lib.rs` |
| `load_from_path_erased` 记入 `LoadContext::dependencies`；路径不相对当前文件 | `bevy_asset-0.20.1/src/loader_builders.rs` |
| 递归依赖全部完成才发 `LoadedWithDependencies` | `bevy_asset-0.20.1/src/server/info.rs` |
| `ScenePlugin`：resolve 读事件、`scene.take()`、`resolved` 填充、`ScenePatchInstance` 观察者 | `bevy_scene-0.20.1/src/spawn.rs`、`src/lib.rs` |
| `SpawnScene` 调度位于 `Update` 与 `PostUpdate` 之间 | `bevy_app-0.20.1/src/main_schedule.rs` |
| `get_full_extension` / 次级扩展名回退 | `bevy_asset-0.20.1/src/path.rs`、`src/server/loaders.rs` |
| `Handle<T>: !Unpin` 特化、`HandleTemplate`、`From<Handle<T>>` | `bevy_asset-0.20.1/src/handle.rs` |
| blanket `Template` / `FromTemplate`（`Clone + Default + Unpin`） | `bevy_ecs-0.20.1/src/template.rs` |
| derive `FromTemplate` 生成 `XTtemplate`（字段模板类型替换）+ 禁用 Unpin | `bevy_ecs_macros-0.20.1/src/template.rs` |
| `SceneComponent: Component + FromTemplate<Template: Default>`、`Props: Default` | `bevy_scene-0.20.1/src/scene_component.rs` |
| bsn 字段值 `.into()`；props 先 `Default` 再赋值 | `bevy_scene_macros-0.20.1/src/bsn/codegen.rs` |
| `FileAssetReader::new` = base_path.join(file_path)（绝对路径可替换根） | `bevy_asset-0.20.1/src/io/file/mod.rs` |

## 8. 探针运行结果

```
cargo test --offline -p content --test bsn_probe
running 7 tests
q1_load_with_tracks_dependencies_and_triggers_loaded_with_dependencies ... ok
q1_manual_scene_patch_construction_also_tracks_dependencies ... ok
q1_manual_scene_patch_waits_for_deps_loaded_via_load_context_only ... ok
q2_bsn_accepts_runtime_handle_expressions ... ok
q3_private_enum_scene_merges_components_with_asset_handle ... ok
q4_headless_app_compound_extension_and_deferred_spawn ... ok
q5_scene_component_derive_and_plain_component_in_bsn ... ok
test result: ok. 7 passed; 0 failed
```

> 稳定性：连续 5 次 + `--test-threads=1` 重跑均为 7/7 通过（异步加载靠限时 `app.update()` 循环，无 sleep 竞态）。
