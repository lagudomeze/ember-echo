//! 幕间事件领域：`data/events/{id}.event.scn.json`（标题/正文/两个选项/效果）。
//!
//! 选项效果只描述数值与效果 id，运行时由 app-sim 统一结算：
//! - `gold` / `potions` / `heal` / `hp_cost`（直接改资源）；
//! - `effect`（状态效果 id + 层数，loader 解析成句柄）；
//! - `modifiers`（本局永久属性修正，复用装备的 `ModifierSpec` 形态）。

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, Handle, LoadContext};
use bevy::reflect::TypePath;
use serde::Deserialize;

use crate::loaders::effect_loader::EffectAsset;
use crate::loaders::object_loader::{ModifierSpec, ObjectAsset};
use bevy::scene::ScenePatch;

/// 一个事件选项。
#[derive(Debug, Clone, PartialEq)]
pub struct EventOption {
    /// 按钮标签（ASCII，如 `PRAY`）。
    pub label: String,
    /// 效果说明（ASCII，如 `gain 30s empower`）。
    pub detail: String,
    /// 金币变化（可负）。
    pub gold: i32,
    /// 药水数量变化（可负）。
    pub potions: i32,
    /// 回复生命。
    pub heal: i32,
    /// 失去生命（风险代价）。
    pub hp_cost: i32,
    /// 施加的状态效果（可选）。
    pub effect: Option<Handle<EffectAsset>>,
    /// 效果层数。
    pub stacks: u8,
    /// 本局永久属性修正。
    pub modifiers: Vec<ModifierSpec>,
    /// 直接发放一件装备（对象 id；loader 解析成句柄，结算时按槽位自动装备）。
    pub object: Option<Handle<ObjectAsset>>,
    /// 赌装备：从当前掉落池随机抽一件 + 随机稀有度/词缀。
    pub gamble: bool,
    /// 召唤敌人伏击：NPC id（loader 解析成 scene patch 句柄，结算时刷在玩家附近）。
    pub spawn: Option<String>,
    /// `spawn` 对应的 NPC 场景句柄。
    pub spawn_patch: Option<Handle<ScenePatch>>,
    /// 需要已持有的剧情旗标（None = 无条件）。
    pub requires: Option<String>,
    /// 选择后写入的剧情旗标（None = 不写）。
    pub sets: Option<String>,
}

/// 幕间事件资产。
#[derive(Asset, TypePath, Debug, Clone, PartialEq)]
pub struct EventAsset {
    pub id: String,
    /// 中文名（日志用）。
    pub name: String,
    /// 面板标题（ASCII）。
    pub title: String,
    /// 正文说明（ASCII）。
    pub body: String,
    /// 选项（通常 2 个）。
    pub options: Vec<EventOption>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct EventMeta {
    id: String,
    name: String,
    title: String,
    body: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct EventFile {
    options: Vec<RawOption>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawOption {
    label: String,
    detail: String,
    gold: i32,
    potions: i32,
    heal: i32,
    hp_cost: i32,
    effect: Option<String>,
    stacks: u8,
    modifiers: Vec<ModifierSpec>,
    /// 发放装备的对象 id（可选）。
    grant: Option<String>,
    /// 赌装备（从掉落池随机抽）。
    #[serde(default)]
    gamble: bool,
    /// 召唤伏击的 NPC id（可选）。
    spawn: Option<String>,
    /// 需要已持有的剧情旗标（可选；缺失时该选项锁定）。
    requires: Option<String>,
    /// 选择后写入的剧情旗标（可选）。
    sets: Option<String>,
}

impl EventFile {
    fn build(
        self,
        meta: EventMeta,
        load_context: &mut LoadContext<'_>,
    ) -> Result<EventAsset, std::io::Error> {
        let mut options = Vec::new();
        for raw in self.options {
            if raw.label.trim().is_empty() {
                return Err(invalid("event: 选项 label 不能为空"));
            }
            let effect = raw
                .effect
                .as_deref()
                .map(|id| load_context.load::<EffectAsset>(content_asset::effect_path(id)));
            let object = raw
                .grant
                .as_deref()
                .map(|id| load_context.load::<ObjectAsset>(content_asset::object_path(id)));
            let spawn_patch = raw
                .spawn
                .as_deref()
                .map(|id| load_context.load::<ScenePatch>(content_asset::npc_path(id)));
            options.push(EventOption {
                label: raw.label,
                detail: raw.detail,
                gold: raw.gold,
                potions: raw.potions,
                heal: raw.heal,
                hp_cost: raw.hp_cost,
                effect,
                stacks: raw.stacks.max(1),
                modifiers: raw.modifiers,
                object,
                gamble: raw.gamble,
                spawn: raw.spawn,
                spawn_patch,
                requires: raw.requires,
                sets: raw.sets,
            });
        }
        if options.len() < 2 {
            return Err(invalid(format!("event {}: 至少需要 2 个选项", meta.id)));
        }
        Ok(EventAsset {
            id: meta.id,
            name: meta.name,
            title: meta.title,
            body: meta.body,
            options,
        })
    }
}

fn invalid(message: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message.into())
}

/// 幕间事件 loader：`&["event.scn.json"]`。
#[derive(TypePath)]
pub struct EventLoader;

impl AssetLoader for EventLoader {
    type Asset = EventAsset;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let (meta, merged) =
            content_asset::compose_scene_file(load_context, "events", "event.scn.json", reader)
                .await?;
        let meta: EventMeta = serde_json::from_value(meta).map_err(content_asset::invalid_data)?;
        let file: EventFile =
            serde_json::from_value(merged).map_err(content_asset::invalid_data)?;
        if meta.id.trim().is_empty() {
            return Err(invalid("event: id 不能为空"));
        }
        if meta.title.trim().is_empty() {
            return Err(invalid(format!("event {}: title 不能为空", meta.id)));
        }
        file.build(meta, load_context)
    }

    fn extensions(&self) -> &[&str] {
        &["event.scn.json"]
    }
}

/// 转发 `content_asset::event_path`：`events/{id}.event.scn.json`。
pub fn event_path(id: &str) -> bevy::asset::AssetPath<'static> {
    content_asset::event_path(id)
}
