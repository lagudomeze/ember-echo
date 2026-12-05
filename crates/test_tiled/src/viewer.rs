//! 角色 / 动作查看器。
//!
//! 素材来自本地角色包：`tools/import_character_pack.py` 会把
//! `tield/Spritesheets/With shadow/<角色>/<动作>.png` 复制到
//! 仓库 `data/characters/pack/`（约 189MB，已在 `.gitignore` 里，不入库）。
//! 启动时扫描该目录得到「角色 → 动作列表」，并按需加载当前 sheet（一次只有一张图在显存里）。
//!
//! `V` 切换查看器模式；激活时禁用移动 / 施法 / 自动演示，角色原地播放选中的
//! 角色 + 动作 + 方向。右侧 UI（`ui` 插件）提供角色/动作/方向/速度/播放控制。

use std::path::Path;
use std::time::Duration;

use bevy::prelude::*;
use bevy_tweening::{PlaybackState, TweenAnim};

use crate::DemoSet;
use crate::character::{
    AnimKind, AnimationState, CharacterSprite, ROW_NAMES, SHEET_FRAME, SHEET_ROWS, frame_tween_with,
};
use crate::controller::DemoMode;

/// 素材包目录（相对资产根 `data/`，由 import 脚本生成；不入库）。
pub const PACK_DIR: &str = "characters/pack";
/// 查看器基础帧率（可用 speed 倍率调）。
const VIEWER_FPS: f32 = 15.0;

/// 启动时扫描出的「角色 → 动作」目录。
#[derive(Resource)]
pub struct CharacterCatalog {
    pub characters: Vec<CharacterEntry>,
}

pub struct CharacterEntry {
    /// 相对资产根 `data/` 的目录，例如 `characters/pack/3Wizard`。
    pub folder: String,
    /// 动作名（不含扩展名）。
    pub animations: Vec<String>,
}

impl CharacterCatalog {
    pub fn character_count(&self) -> usize {
        self.characters.len()
    }

    /// 角色显示名（取目录名，如 `3Wizard`）。
    pub fn character_name(&self, character: usize) -> String {
        self.characters
            .get(character)
            .map(|entry| {
                entry
                    .folder
                    .rsplit('/')
                    .next()
                    .unwrap_or(&entry.folder)
                    .to_string()
            })
            .unwrap_or_else(|| "-".to_string())
    }

    pub fn animation_count(&self, character: usize) -> usize {
        self.characters
            .get(character)
            .map(|entry| entry.animations.len())
            .unwrap_or(0)
    }

    pub fn animation_name(&self, character: usize, animation: usize) -> String {
        self.characters
            .get(character)
            .and_then(|entry| entry.animations.get(animation))
            .cloned()
            .unwrap_or_else(|| "-".to_string())
    }

    pub fn sheet_path(&self, character: usize, animation: usize) -> Option<String> {
        let entry = self.characters.get(character)?;
        let name = entry.animations.get(animation)?;
        Some(format!("{}/{}.png", entry.folder, name))
    }
}

/// 查看器状态（`V` 开关）。
#[derive(Resource)]
pub struct ViewerState {
    pub active: bool,
    pub character: usize,
    pub animation: usize,
    /// 图集行（0=E，顺时针）。
    pub row: usize,
    /// 播放速度倍率（0.25 ~ 2.0）。
    pub speed: f32,
    pub playing: bool,
}

impl Default for ViewerState {
    fn default() -> Self {
        Self {
            active: false,
            character: 0,
            animation: 0,
            row: 2, // 初始朝南
            speed: 1.0,
            playing: true,
        }
    }
}

/// 当前选中的 sheet（按需加载，替换时旧图释放）。
#[derive(Resource, Default)]
pub struct ViewerSheet {
    pub key: Option<(usize, usize)>,
    pub image: Option<Handle<Image>>,
    pub layout: Option<Handle<TextureAtlasLayout>>,
    pub cols: usize,
}

/// 标记：精灵当前由查看器接管（演示动画系统会跳过它）。
#[derive(Component)]
pub struct ViewerSprite;

/// 查看器已经应用到精灵上的参数（变化时重建 tween）。
#[derive(Component, Clone, Copy, PartialEq)]
struct ViewerApplied {
    character: usize,
    animation: usize,
    row: usize,
    speed: f32,
    playing: bool,
}

pub struct ViewerPlugin;

impl Plugin for ViewerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ViewerState>()
            .init_resource::<ViewerSheet>()
            .add_systems(Startup, build_catalog)
            .add_systems(
                Update,
                (
                    viewer_keyboard.in_set(DemoSet::Input),
                    request_viewer_sheet.in_set(DemoSet::Input),
                    create_viewer_layout.in_set(DemoSet::Input),
                    apply_viewer_sheet.in_set(DemoSet::Sync),
                    restore_demo_on_exit.in_set(DemoSet::Sync),
                ),
            );
    }
}

/// 扫描资产目录，生成角色/动作列表；找不到 pack 时退回提交在库里的 3wizard + knight。
fn build_catalog(mut commands: Commands) {
    let assets = std::path::PathBuf::from(crate::data_dir());
    let mut characters = scan_characters(&assets.join(PACK_DIR)).unwrap_or_default();
    if characters.is_empty() {
        warn!(
            "未找到 {PACK_DIR}，退回 characters/3wizard + characters/knight（先跑 tools/import_character_pack.py 导入完整素材）"
        );
        for folder in ["characters/3wizard", "characters/knight"] {
            characters.push(CharacterEntry {
                folder: folder.to_string(),
                animations: vec![
                    "Idle".to_string(),
                    "Walk".to_string(),
                    "CastSpell".to_string(),
                ],
            });
        }
    }
    for entry in &characters {
        info!(
            "角色 {}：{} 个动作",
            entry.folder.rsplit('/').next().unwrap_or(&entry.folder),
            entry.animations.len()
        );
    }
    commands.insert_resource(CharacterCatalog { characters });
}

fn scan_characters(dir: &Path) -> Option<Vec<CharacterEntry>> {
    let mut dirs: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();

    let mut characters = Vec::new();
    for character_dir in dirs {
        let mut animations: Vec<String> = std::fs::read_dir(&character_dir)
            .ok()?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "png"))
            .filter_map(|path| {
                path.file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
            })
            .collect();
        if animations.is_empty() {
            continue;
        }
        sort_animations(&mut animations);
        let name = character_dir.file_name()?.to_string_lossy().into_owned();
        characters.push(CharacterEntry {
            folder: format!("{PACK_DIR}/{name}"),
            animations,
        });
    }
    (!characters.is_empty()).then_some(characters)
}

/// 常用动作排前面，其余按字母序。
fn sort_animations(animations: &mut [String]) {
    const PRIORITY: [&str; 8] = [
        "Idle",
        "Walk",
        "Run",
        "CastSpell",
        "Attack1",
        "Attack2",
        "Attack3",
        "Die",
    ];
    animations.sort_by_key(|name| {
        let rank = PRIORITY
            .iter()
            .position(|candidate| candidate == name)
            .unwrap_or(usize::MAX);
        (rank, name.clone())
    });
}

/// 查看器键盘：`V` 开关；`1..9` 选角色；`,`/`.`（或 ←/→）切动作；
/// `↑`/`↓` 切方向；`P` 暂停。
fn viewer_keyboard(
    keys: Res<ButtonInput<KeyCode>>,
    catalog: Res<CharacterCatalog>,
    mut viewer: ResMut<ViewerState>,
    mut demo: ResMut<DemoMode>,
) {
    if keys.just_pressed(KeyCode::KeyV) {
        viewer.active = !viewer.active;
        if viewer.active {
            demo.auto = false;
        }
        clamp_viewer(&catalog, &mut viewer);
        return;
    }
    if !viewer.active {
        return;
    }

    const DIGITS: [KeyCode; 9] = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ];
    for (index, key) in DIGITS.iter().enumerate() {
        if keys.just_pressed(*key) && index < catalog.character_count() {
            viewer.character = index;
            viewer.animation = 0;
            clamp_viewer(&catalog, &mut viewer);
        }
    }

    let count = catalog.animation_count(viewer.character).max(1) as isize;
    let previous = keys.just_pressed(KeyCode::Comma) || keys.just_pressed(KeyCode::ArrowLeft);
    let next = keys.just_pressed(KeyCode::Period) || keys.just_pressed(KeyCode::ArrowRight);
    if previous || next {
        let delta = if next { 1 } else { -1 };
        viewer.animation = (viewer.animation as isize + delta).rem_euclid(count) as usize;
    }

    let rows = ROW_NAMES.len();
    if keys.just_pressed(KeyCode::ArrowUp) {
        viewer.row = (viewer.row + rows - 1) % rows;
    }
    if keys.just_pressed(KeyCode::ArrowDown) {
        viewer.row = (viewer.row + 1) % rows;
    }

    if keys.just_pressed(KeyCode::KeyP) {
        viewer.playing = !viewer.playing;
    }
}

fn clamp_viewer(catalog: &CharacterCatalog, viewer: &mut ViewerState) {
    let characters = catalog.character_count().max(1);
    viewer.character = viewer.character.min(characters - 1);
    let animations = catalog.animation_count(viewer.character).max(1);
    viewer.animation = viewer.animation.min(animations - 1);
    viewer.row %= ROW_NAMES.len();
}

/// 选中项变化时加载对应 sheet。
fn request_viewer_sheet(
    asset_server: Res<AssetServer>,
    catalog: Res<CharacterCatalog>,
    viewer: Res<ViewerState>,
    mut sheet: ResMut<ViewerSheet>,
) {
    if !viewer.active {
        return;
    }
    let key = (viewer.character, viewer.animation);
    if sheet.key == Some(key) {
        return;
    }
    let Some(path) = catalog.sheet_path(viewer.character, viewer.animation) else {
        return;
    };
    sheet.key = Some(key);
    sheet.image = Some(asset_server.load(path));
    sheet.layout = None;
    sheet.cols = 0;
}

/// sheet 图片加载完成后按实际尺寸建图集布局（15 列 × 8 行、128 帧）。
fn create_viewer_layout(
    images: Res<Assets<Image>>,
    mut atlas_layouts: ResMut<Assets<TextureAtlasLayout>>,
    mut sheet: ResMut<ViewerSheet>,
) {
    if sheet.layout.is_some() {
        return;
    }
    let Some(image) = sheet.image.as_ref().and_then(|handle| images.get(handle)) else {
        return;
    };
    let cols = image.width() / SHEET_FRAME.x;
    let cols = if cols == 0 { 1 } else { cols };
    let rows = image.height() / SHEET_FRAME.y;
    let layout = atlas_layouts.add(TextureAtlasLayout::from_grid(
        SHEET_FRAME,
        cols,
        rows,
        None,
        None,
    ));
    sheet.layout = Some(layout);
    sheet.cols = cols as usize;
}

/// 查看器要写入的精灵查询。
type ViewerSpriteQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut Sprite,
        &'static mut AnimationState,
        Option<&'static mut TweenAnim>,
        Option<&'static ViewerApplied>,
    ),
    With<CharacterSprite>,
>;

/// 把当前 sheet / 朝向 / 速度 / 播放状态应用到精灵（变化时才重建 tween）。
fn apply_viewer_sheet(
    mut commands: Commands,
    viewer: Res<ViewerState>,
    sheet: Res<ViewerSheet>,
    mut sprites: ViewerSpriteQuery,
) {
    if !viewer.active {
        return;
    }
    let (Some(image), Some(layout)) = (sheet.image.clone(), sheet.layout.clone()) else {
        return;
    };
    let cols = sheet.cols.max(1);
    let Ok((entity, mut sprite, _state, anim, applied)) = sprites.single_mut() else {
        return;
    };
    let want = ViewerApplied {
        character: viewer.character,
        animation: viewer.animation,
        row: viewer.row % SHEET_ROWS as usize,
        speed: viewer.speed,
        playing: viewer.playing,
    };
    if applied.is_some_and(|applied| *applied == want) {
        return;
    }

    sprite.image = image;
    match &mut sprite.texture_atlas {
        Some(atlas) => {
            atlas.layout = layout;
            atlas.index = want.row * cols;
        }
        None => {
            sprite.texture_atlas = Some(TextureAtlas {
                layout,
                index: want.row * cols,
            });
        }
    }

    let seconds = cols as f32 / (VIEWER_FPS * want.speed.max(0.05));
    let tween = frame_tween_with(cols, want.row, cols, Duration::from_secs_f32(seconds), true);
    let playback = if want.playing {
        PlaybackState::Playing
    } else {
        PlaybackState::Paused
    };
    match anim {
        Some(mut anim) => {
            let _ = anim.set_tweenable(tween);
            anim.playback_state = playback;
        }
        None => {
            let mut anim = TweenAnim::new(tween);
            anim.playback_state = playback;
            commands.entity(entity).insert(anim);
        }
    }
    commands.entity(entity).insert((ViewerSprite, want));
}

/// 退出查看器：交还动画控制权给演示系统（把 `AnimationState` 标脏，下一帧重建 Idle/Walk）。
fn restore_demo_on_exit(
    mut commands: Commands,
    viewer: Res<ViewerState>,
    mut sprites: Query<(Entity, &mut AnimationState), With<ViewerSprite>>,
) {
    if viewer.active {
        return;
    }
    for (entity, mut state) in &mut sprites {
        commands
            .entity(entity)
            .remove::<(ViewerSprite, ViewerApplied)>();
        // row 设成越界值，让 demo 的 sync_animation 下一帧强制重建
        state.kind = AnimKind::Idle;
        state.row = usize::MAX;
    }
}
