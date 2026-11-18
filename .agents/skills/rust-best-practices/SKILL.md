---
name: rust-best-practices
description: >-
  在 ember-echo 写、改、审 Rust 或 Bevy ECS 代码时使用。约束错误与 panic、所有权与借用、
  API 形状、文档与测试、Bevy 系统参数与 ECS 静默 bug。触发于任何 .rs / Cargo.toml /
  系统 / clippy / cargo test 相关改动。Use whenever touching Rust, Bevy, clippy, or tests.
---

# Rust / Bevy 实践（余烬回响）

**规则以根目录 [`AGENTS.md`](../../../AGENTS.md) 为准**；本文只给做法与反例。

## 动手前 30 秒

1. 查 `prototype` 有没有现成机制（[工程约束 §2](../../../docs/design/工程约束-v1.md)）；有就复用，不好用就改它。
2. 数值进 `data/**.scn.json`，Rust 里只留规则和结构。
3. 先定类型再写实现：互斥状态 → enum；单位 / ID → newtype；缺失 → `Option`。

## 错误与 panic

```rust
// ❌ 资产缺失直接崩，调用方无从处理
let scene = load_scene(path).unwrap();

// ✅ 可恢复
let scene = load_scene(path)?;

// ✅ 缺失是正常分支
let Some(scene) = load_scene(path) else { return; };

// ❌ 先检查再 unwrap
if slot.is_some() { slot.unwrap() }

// ✅
let Some(slot) = slot else { return; };

// ✅ panic 必须说明"为什么不可能"
let config = CONFIG.get().expect("init_config 在 main 里先于所有系统执行");
```

`panic!` 只留给被违反的不变量；`expect` 的消息写原因，不要复述条件。

## 所有权与借用

不要为了让 borrow checker 闭嘴而 `clone`。按顺序试：命名中间量 → 块作用域缩短借用 →
`std::mem::take` / `Option::take` → 拆分结构体 → 返回索引。确实要复制时注释说明。

```rust
// 从 &mut 枚举里搬走 String，而不是 clone
fn a_to_b(e: &mut MyEnum) {
    if let MyEnum::A { name, x: 0 } = e {
        *e = MyEnum::B { name: std::mem::take(name) };
    }
}
```

```rust
// ❌ &String / &Vec<T>
fn describe(name: &String, tags: &Vec<String>) {}

// ✅
fn describe(name: &str, tags: &[String]) {}
```

`&str` / `&[T]` / `&T` 优先；需要保存或消费时才收 `T`。`Rc` / `Arc` / `RefCell` 只在设计上确实需要
共享所有权或内部可变性时使用，不要出现在公开签名里。

## API 形状

- 命名：getter 不带 `get_`（`fn health(&self)`）；`as_`（免费借用转换）/ `to_`（有代价）/ `into_`（消费）；
  `try_new` 失败构造；错误类型按"动词-对象-Error"（`ParseSceneError`）。
- 公开签名不要 `bool` 参数：`spawn(.., Side::Enemy)` 而不是 `spawn(.., true)`。
- 字段默认私有；纯数据组件例外（见下）。公开 enum / 公开字段跨 crate 时考虑 `#[non_exhaustive]`。
- 派生 `Debug` 等标准 trait；实现 `From` / `TryFrom`，不要直接实现 `Into` / `TryInto`；
  不要手写 `Ord` 却留着派生的 `PartialEq`。

## 文档

```rust
/// 读取并合并 `{ meta, scenes }`，include 只能指向同领域文件。
///
/// # Errors
///
/// 文件不是合法 JSON、include 指向别的领域、或 include 出现在自有指令之后时返回 `io::Error`。
pub async fn compose_scene_file(..) -> io::Result<..> {
```

公共项一行摘要，按需 `# Errors` / `# Panics` / `# Safety`；示例用 `?` 不用 `unwrap()`。

## Bevy 系统

```rust
// ❌ 通用 Rust 建议在这里是错的：系统参数不要加引用
fn tick(time: &Res<Time>, mut health: Query<&mut Health>) {}

// ❌ 首帧 B0001：两个查询可能同时可变访问 Health
fn tick(
    mut players: Query<&mut Health, With<Player>>,
    mut enemies: Query<&mut Health, With<Enemy>>,
) {}

// ✅
fn tick(time: Res<Time>) {}

// ✅ 用 With/Without 让两个集合互斥
fn tick(
    mut players: Query<&mut Health, (With<Player>, Without<Enemy>)>,
    mut enemies: Query<&mut Health, (With<Enemy>, Without<Player>)>,
) {}
```

- 系统参数按值；`use bevy::prelude::*` 是对的；纯数据组件可以 `pub` 字段。
- 读写同一资源 / 消息 / 组件的系统必须显式排序（`SystemSet` + `chain()`）；`Commands` 在同步点才生效。
- 不要 `.single().unwrap()`：用 `Single<D, F>` 或 `let Ok(..) else`。
- 详见 [`AGENTS.md` §3–§4](../../../AGENTS.md)。

## 测试

```rust
#[test]
fn units_move_by_velocity() {
    let mut app = App::new();
    app.init_resource::<Time>().add_systems(Update, move_units);
    let unit = app
        .world_mut()
        .spawn((Position(Vec2::ZERO), Velocity(Vec2::X * 10.0)))
        .id();
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(Duration::from_secs(2));

    app.update();

    assert_eq!(
        app.world().get::<Position>(unit),
        Some(&Position(Vec2::X * 20.0))
    );
}
```

无头 `App` + 手动推进时间：不要 `DefaultPlugins`，不要 sleep。每个 plugin 加一个 `app.update()` 两次的
smoke test，查询冲突与缺资源才会暴露。

## 交付前

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## 来源

改编自 [BeautifulRust](https://github.com/morganlinton/BeautifulRust)（MIT，© 2026 Morgan Linton，
提交 `b9718436`）的 `rust-best-practices`；例子按本项目的定点数值、资产加载与 Bevy 0.20 改写。
完整规则与英文原文见该仓库 `skills/rust-best-practices/`。
