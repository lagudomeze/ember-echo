//! 角色：图集资产、实体层级、精灵帧动画（`bevy_tweening` 驱动）。
//!
//! 实体层级：
//! - **根节点**（`Character`）只保存逻辑状态（格子、朝向、缩放），世界位置由
//!   `movement` 插件的位移动画写进 `Transform`；
//! - **精灵子实体**（`CharacterSprite`）真正持有 `Sprite`，挂在根节点下，
//!   用 `TweenAnim` 播放帧动画（`Lens<Sprite>` 按播放比例取整选帧）。
//!
//! 分成两个实体是因为 `bevy_tweening` 每个实体只能挂一个 `TweenAnim`（一个动画实例
//! 只针对一个目标组件）；位移动画要写 `Transform`、帧动画要写 `Sprite`，
//! 拆成父子实体后两个 tween 可以同时跑。

use std::time::Duration;

use bevy::prelude::*;
use bevy_ecs_tiled::prelude::TilePos;
use bevy_tweening::{AnimCompletedEvent, AnimTargetKind, Lens, RepeatCount, Tween, TweenAnim};

use crate::DemoSet;
use crate::movement::MoveState;

/// 角色根节点的 z（相机 2D 默认 z 为 0，地图图块在 0 附近；角色恒在地图上层）。
pub const CHARACTER_Z: f32 = 100.0;

/// 角色图集：15 列 × 8 行，帧 128×128。
pub const SHEET_COLS: u32 = 15;
pub const SHEET_ROWS: u32 = 8;
pub const SHEET_FRAME: UVec2 = UVec2::new(128, 128);

/// 默认按 1:1 原生像素显示：角色帧 128px、本体约 64px（≈2 个 32px 图格高），
/// 这样 1 美术像素 = 1 世界像素，和地图像素大小一致。`[` / `]` 可实时调。
pub const DEFAULT_SPRITE_SCALE: f32 = 1.0;
pub const SPRITE_SCALE_STEP: f32 = 0.25;
pub const MIN_SPRITE_SCALE: f32 = 0.25;
pub const MAX_SPRITE_SCALE: f32 = 2.0;

/// 图集行 = 屏幕方向，顺时针 0=E：`E / SE / S / SW / W / NW / N / NE`。
/// 这是把逐帧 PNG 与图集逐行做像素比对得到的，不要随意改。
pub const ROW_NAMES: [&str; 8] = ["E", "SE", "S", "SW", "W", "NW", "N", "NE"];

/// 帧内 4×4 小格的格边长（像素）。
pub const SHEET_CELL: f32 = SHEET_FRAME.x as f32 / 4.0;

/// **结构锚点**：帧内「脚底 footprint」的中心（帧坐标）。
///
/// 128×128 帧切成 4×4 个 32px 小格；取**中间 4 格（中央 2×2）里的下方两格**
/// （帧坐标 x∈[32,96)、y∈[64,96)，合计 64×32）作为脚底 footprint。
/// 64×32 正好是一个地图砖块的 bbox（等距 64×32 菱形），
/// 所以放置规则是：**让这个 64×32 矩形的中心 (64, 80) 对齐当前格中心**。
/// 这是结构对齐，不依赖影子像素的质心（影子在美术里各方向本身略有偏移）。
pub const SPRITE_ANCHOR: Vec2 = Vec2::new(64.0, 80.0);

/// 角色动画：Idle / Walk 循环，Cast 播一次。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AnimKind {
    Idle,
    Walk,
    Cast,
}

impl AnimKind {
    /// 播放帧率（帧/秒）。
    pub fn fps(self) -> f32 {
        match self {
            Self::Idle => 10.0,
            Self::Walk => 15.0,
            Self::Cast => 18.0,
        }
    }

    /// 是否循环播放。
    pub fn loops(self) -> bool {
        !matches!(self, Self::Cast)
    }

    /// 播完一轮的时长。
    pub fn duration(self) -> Duration {
        Duration::from_secs_f32(SHEET_COLS as f32 / self.fps())
    }
}

/// 可切换的玩家外观（都是 15×8 / 128px 图集，共用同一套布局）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CharacterSkin {
    #[default]
    Wizard,
    Knight,
}

impl CharacterSkin {
    pub const ALL: [CharacterSkin; 2] = [CharacterSkin::Wizard, CharacterSkin::Knight];

    pub const fn index(self) -> usize {
        match self {
            CharacterSkin::Wizard => 0,
            CharacterSkin::Knight => 1,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            CharacterSkin::Wizard => "WIZARD",
            CharacterSkin::Knight => "KNIGHT",
        }
    }

    /// (Idle, Walk, CastSpell) 三张 sheet 的资产路径。
    const fn paths(self) -> [&'static str; 3] {
        match self {
            CharacterSkin::Wizard => [
                "characters/3wizard/Idle.png",
                "characters/3wizard/Walk.png",
                "characters/3wizard/CastSpell.png",
            ],
            CharacterSkin::Knight => [
                "characters/knight/Idle.png",
                "characters/knight/Walk.png",
                "characters/knight/CastSpell.png",
            ],
        }
    }
}

/// 角色三张图集（同一套 `TextureAtlasLayout`）。
struct CharacterAssets {
    idle: Handle<Image>,
    walk: Handle<Image>,
    cast: Handle<Image>,
    layout: Handle<TextureAtlasLayout>,
}

impl CharacterAssets {
    fn image(&self, kind: AnimKind) -> Handle<Image> {
        match kind {
            AnimKind::Idle => self.idle.clone(),
            AnimKind::Walk => self.walk.clone(),
            AnimKind::Cast => self.cast.clone(),
        }
    }
}

/// 两套玩家外观 + 当前选择（`K` 切换）。
#[derive(Resource)]
pub struct CharacterSkins {
    assets: [CharacterAssets; CharacterSkin::ALL.len()],
    active: CharacterSkin,
}

impl CharacterSkins {
    fn active(&self) -> &CharacterAssets {
        &self.assets[self.active.index()]
    }

    pub fn active_label(&self) -> &'static str {
        self.active.label()
    }

    fn toggle(&mut self) {
        self.active = match self.active {
            CharacterSkin::Wizard => CharacterSkin::Knight,
            CharacterSkin::Knight => CharacterSkin::Wizard,
        };
    }
}

/// 角色根节点：逻辑状态（格子、朝向、缩放），World 位置由位移动画写进 `Transform`。
#[derive(Component)]
pub struct Character {
    /// 当前所在格（走一格的过程中仍记旧格，落格时才更新）。
    pub tile: TilePos,
    /// 图集行号（0=E，顺时针）。
    pub facing: usize,
    /// 精灵缩放倍数。
    pub scale: f32,
    /// 地图几何就绪后是否已把实体放到起始格。
    pub started: bool,
}

/// 精灵子实体标记（真正渲染 `Sprite` 的实体）。
#[derive(Component)]
pub struct CharacterSprite;

/// 当前精灵帧动画：记录已经建好的 tween 属于哪个动画 / 朝向，避免每帧重建。
#[derive(Component)]
pub struct AnimationState {
    pub kind: AnimKind,
    pub row: usize,
}

/// 正在施法（CastSpell 播完前不能移动）。
#[derive(Component)]
pub struct Casting;

/// 请求施法。
#[derive(Message)]
pub struct CastRequest;

pub struct CharacterPlugin;

impl Plugin for CharacterPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CastRequest>()
            .add_systems(Startup, (load_character_assets, spawn_character).chain())
            .add_systems(
                Update,
                (
                    switch_skin.in_set(DemoSet::Input),
                    begin_cast.in_set(DemoSet::CastIntent),
                    finish_cast.in_set(DemoSet::Completion),
                    (sync_sprite_transform, sync_animation)
                        .chain()
                        .in_set(DemoSet::Sync),
                ),
            );
    }
}

/// 结构锚点 → 精灵中心相对脚底的偏移（世界单位）。
///
/// `sprite_center = feet + (SPRITE_ANCHOR - 帧中心) * scale`（美术 y 向下、世界 y 向上），
/// 也就是固定偏移 `(0, +16*scale)`：脚底 footprint 的 64×32 矩形正好套在当前格上。
pub fn sprite_offset(scale: f32) -> Vec2 {
    Vec2::new(
        (SHEET_FRAME.x as f32 / 2.0 - SPRITE_ANCHOR.x) * scale,
        (SPRITE_ANCHOR.y - SHEET_FRAME.y as f32 / 2.0) * scale,
    )
}

/// 屏幕方向（世界向量）-> 图集行号（0=E，顺时针每 45° 一行）。
pub fn row_from_heading(heading: Vec2) -> usize {
    // 屏幕 y 向下 = 图集里的“南”，Bevy 世界 y 向上，所以取 -y 再算角度。
    let angle = (-heading.y).atan2(heading.x).to_degrees().rem_euclid(360.0);
    ((angle / 45.0).round() as usize) % SHEET_ROWS as usize
}

/// 帧动画的 lens：按播放比例把帧号映射到图集 index。
struct SpriteFrameLens {
    row: usize,
    frames: usize,
    cols: usize,
}

impl Lens<Sprite> for SpriteFrameLens {
    fn lerp(&mut self, mut target: Mut<Sprite>, ratio: f32) {
        let frame = ((ratio * self.frames as f32) as usize).min(self.frames.saturating_sub(1));
        if let Some(atlas) = &mut target.texture_atlas {
            atlas.index = self.row * self.cols + frame;
        }
    }
}

/// 通用帧动画 tween：`cols` 列 × 8 行图集，从 `row` 行第 0 帧开始，一轮 `duration`。
pub(crate) fn frame_tween_with(
    cols: usize,
    row: usize,
    frames: usize,
    duration: Duration,
    loops: bool,
) -> Tween {
    let mut tween = Tween::new(
        EaseFunction::Linear,
        duration,
        SpriteFrameLens {
            row: row % SHEET_ROWS as usize,
            frames: frames.max(1),
            cols: cols.max(1),
        },
    );
    tween.set_repeat_count(if loops {
        RepeatCount::Infinite
    } else {
        RepeatCount::Finite(1)
    });
    tween
}

/// 构造演示模式（3wizard 图集）某个动画/朝向的帧动画 tween。
fn frame_tween(kind: AnimKind, row: usize) -> Tween {
    frame_tween_with(
        SHEET_COLS as usize,
        row,
        SHEET_COLS as usize,
        kind.duration(),
        kind.loops(),
    )
}

fn load_character_assets(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut atlas_layouts: ResMut<Assets<TextureAtlasLayout>>,
) {
    // 三套图集共用一套布局（都是 15×8、128×128）
    let layout = atlas_layouts.add(TextureAtlasLayout::from_grid(
        SHEET_FRAME,
        SHEET_COLS,
        SHEET_ROWS,
        None,
        None,
    ));
    let assets = CharacterSkin::ALL.map(|skin| {
        let [idle, walk, cast] = skin.paths();
        CharacterAssets {
            idle: asset_server.load(idle),
            walk: asset_server.load(walk),
            cast: asset_server.load(cast),
            layout: layout.clone(),
        }
    });
    commands.insert_resource(CharacterSkins {
        assets,
        active: CharacterSkin::default(),
    });
}

/// spawn 角色根节点 + 精灵子实体（初始朝南、播 Idle）。
fn spawn_character(mut commands: Commands, skins: Res<CharacterSkins>) {
    let row = 2; // 初始朝向：S（面向镜头）
    let scale = DEFAULT_SPRITE_SCALE;
    let tile = TilePos { x: 10, y: 10 };
    let assets = skins.active();

    commands
        .spawn((
            Transform::from_xyz(0.0, 0.0, CHARACTER_Z),
            Visibility::default(),
            Character {
                tile,
                facing: row,
                scale,
                started: false,
            },
        ))
        .with_children(|parent| {
            parent.spawn((
                Sprite::from_atlas_image(
                    assets.image(AnimKind::Idle),
                    TextureAtlas {
                        layout: assets.layout.clone(),
                        index: row * SHEET_COLS as usize,
                    },
                ),
                Transform {
                    translation: sprite_offset(scale).extend(0.0),
                    scale: Vec3::splat(scale),
                    ..default()
                },
                CharacterSprite,
                AnimationState {
                    kind: AnimKind::Idle,
                    row,
                },
                TweenAnim::new(frame_tween(AnimKind::Idle, row)),
            ));
        });
}

/// `K` 切换玩家外观：立即换当前帧的图片；`sync_animation` 之后会沿用新 skin。
fn switch_skin(
    keys: Res<ButtonInput<KeyCode>>,
    mut skins: ResMut<CharacterSkins>,
    characters: Query<&Children, With<Character>>,
    mut sprites: Query<(&mut Sprite, &AnimationState), With<CharacterSprite>>,
) {
    if !keys.just_pressed(KeyCode::KeyK) {
        return;
    }
    skins.toggle();
    for children in &characters {
        for child in children.iter() {
            if let Ok((mut sprite, state)) = sprites.get_mut(child) {
                sprite.image = skins.active().image(state.kind);
            }
        }
    }
    info!("character skin = {}", skins.active_label());
}

/// 施法意图 → 挂上 `Casting`；动画同步系统会把它切到 Cast 动画。
fn begin_cast(
    mut commands: Commands,
    mut requests: MessageReader<CastRequest>,
    characters: Query<(Entity, Has<Casting>, Has<MoveState>), With<Character>>,
) {
    if requests.read().last().is_none() {
        return;
    }
    for (entity, casting, moving) in &characters {
        if !casting && !moving {
            commands.entity(entity).insert(Casting);
        }
    }
}

/// Cast 动画播完：移除 `Casting`，动画同步系统会切回 Idle。
fn finish_cast(
    mut commands: Commands,
    mut completed: MessageReader<AnimCompletedEvent>,
    parents: Query<&ChildOf>,
    characters: Query<Entity, With<Character>>,
) {
    for event in completed.read() {
        let AnimTargetKind::Component { entity } = event.target else {
            continue;
        };
        let Ok(child_of) = parents.get(entity) else {
            continue;
        };
        let root = child_of.parent();
        if characters.get(root).is_ok() {
            commands.entity(root).remove::<Casting>();
        }
    }
}

/// 朝向 / 缩放变化时，更新精灵子实体的偏移与缩放（根节点的位移由 tween 负责）。
fn sync_sprite_transform(
    characters: Query<(&Character, &Children), Changed<Character>>,
    mut sprite_transforms: Query<&mut Transform, With<CharacterSprite>>,
) {
    for (character, children) in &characters {
        let offset = sprite_offset(character.scale);
        for child in children.iter() {
            if let Ok(mut transform) = sprite_transforms.get_mut(child) {
                transform.translation = offset.extend(0.0);
                transform.scale = Vec3::splat(character.scale);
            }
        }
    }
}

/// 精灵子实体的动画查询（含查看器接管标记）。
type SpriteAnimationQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Sprite,
        &'static mut AnimationState,
        Option<&'static mut TweenAnim>,
        Has<crate::viewer::ViewerSprite>,
    ),
    With<CharacterSprite>,
>;

/// 动画状态（施法中 > 走格中 > 待机）变化时，重建精灵帧动画 tween。
/// 查看器模式（精灵上有 `ViewerSprite`）时由 `viewer` 插件接管，这里不碰。
fn sync_animation(
    mut commands: Commands,
    skins: Res<CharacterSkins>,
    characters: Query<(&Character, &Children, Has<Casting>, Has<MoveState>)>,
    mut sprites: SpriteAnimationQuery,
) {
    for (character, children, casting, moving) in &characters {
        let kind = if casting {
            AnimKind::Cast
        } else if moving {
            AnimKind::Walk
        } else {
            AnimKind::Idle
        };
        let row = character.facing % SHEET_ROWS as usize;
        for child in children.iter() {
            let Ok((mut sprite, mut state, anim, viewer_owned)) = sprites.get_mut(child) else {
                continue;
            };
            if viewer_owned {
                continue;
            }
            if state.kind == kind && state.row == row {
                continue;
            }
            sprite.image = skins.active().image(kind);
            let tween = frame_tween(kind, row);
            match anim {
                Some(mut anim) => {
                    let _ = anim.set_tweenable(tween);
                }
                None => {
                    commands.entity(child).insert(TweenAnim::new(tween));
                }
            }
            state.kind = kind;
            state.row = row;
        }
    }
}
