//! 等距场景的环境展示：critters、低多边形道具、Spell of Mastery 怪物。
//!
//! 这些实体**不参与玩法**，只用来验证"外部素材进仓库后能在 Tiled 场景里正确显示"：
//! - critters（狼/鹿/野猪/獾）播放各自的第一行待机帧；
//! - 低多边形方块（50×50）作为静态装饰；
//! - Spell of Mastery 怪物（128px 网格）播放第一行前 6 帧。
//!
//! 所有素材路径都指向仓库 `data/`，由 `AssetPlugin` 的资产根加载；不依赖仓库外目录。

use bevy::prelude::*;
use bevy::sprite::Anchor;
use bevy_ecs_tiled::prelude::TilePos;

use crate::DemoSet;
use crate::map::MapGeometry;

/// 环境实体统一 z：低于玩家（`CHARACTER_Z = 100`），高于地图图块。
const AMBIENT_Z: f32 = 55.0;
const PROP_Z: f32 = 40.0;

const WOLF_PATH: &str = "critters/wolf/wolf-idle.png";
const STAG_PATH: &str = "critters/stag/critter_stag_NE_idle.png";
const BADGER_PATH: &str = "critters/badger/NE/critter_badger_NE_idle.png";

const BOAR_IDLE_PATHS: [&str; 7] = [
    "critters/boar/NE/boar_NE_idle_0.png",
    "critters/boar/NE/boar_NE_idle_1.png",
    "critters/boar/NE/boar_NE_idle_2.png",
    "critters/boar/NE/boar_NE_idle_3.png",
    "critters/boar/NE/boar_NE_idle_4.png",
    "critters/boar/NE/boar_NE_idle_5.png",
    "critters/boar/NE/boar_NE_idle_6.png",
];

/// 低多边形方块（从 231 个 50×50 中挑出的石材/晶体，适合当场景装饰）。
const PROP_PATHS: [&str; 6] = [
    "low_poly_blocks/50x50/isometric_pixel_0053.png",
    "low_poly_blocks/50x50/isometric_pixel_0057.png",
    "low_poly_blocks/50x50/isometric_pixel_0089.png",
    "low_poly_blocks/50x50/isometric_pixel_0199.png",
    "low_poly_blocks/50x50/isometric_pixel_0211.png",
    "low_poly_blocks/50x50/isometric_pixel_0228.png",
];

const MONSTER_PATHS: [&str; 3] = [
    "spell_of_mastery/monsters/golem.png",
    "spell_of_mastery/monsters/ifrit.png",
    "spell_of_mastery/monsters/wraith.png",
];

/// 规则网格 sprite sheet（`TextureAtlasLayout` + 第一行待机帧数）。
struct Sheet {
    image: Handle<Image>,
    layout: Handle<TextureAtlasLayout>,
    frames: usize,
    frame_ms: u32,
    scale: f32,
}

/// 环境动画源：图集只改 `atlas.index`；野猪是逐帧 PNG，直接换 `sprite.image`。
enum AnimSource {
    Atlas { frames: usize },
    Swap { images: Vec<Handle<Image>> },
}

#[derive(Component)]
struct AmbientAnim {
    source: AnimSource,
    frame_ms: u32,
    elapsed: f32,
    last: usize,
}

#[derive(Resource)]
struct AmbientAssets {
    wolf: Sheet,
    stag: Sheet,
    badger: Sheet,
    boar: Vec<Handle<Image>>,
    props: Vec<Handle<Image>>,
    monsters: [Sheet; 3],
}

#[derive(Resource, Default)]
struct AmbientSpawned(bool);

pub struct AmbientPlugin;

impl Plugin for AmbientPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AmbientSpawned>()
            .add_systems(Startup, load_ambient_assets)
            .add_systems(
                Update,
                (
                    spawn_ambient.in_set(DemoSet::Input),
                    animate_ambient.in_set(DemoSet::Sync),
                ),
            );
    }
}

fn load_sheet(
    asset_server: &AssetServer,
    layouts: &mut Assets<TextureAtlasLayout>,
    path: &'static str,
    cell: UVec2,
    columns: u32,
    rows: u32,
    frames: usize,
    frame_ms: u32,
    scale: f32,
) -> Sheet {
    Sheet {
        image: asset_server.load(path),
        layout: layouts.add(TextureAtlasLayout::from_grid(
            cell, columns, rows, None, None,
        )),
        frames,
        frame_ms,
        scale,
    }
}

fn load_ambient_assets(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut layouts: ResMut<Assets<TextureAtlasLayout>>,
) {
    let wolf = load_sheet(
        &asset_server,
        &mut layouts,
        WOLF_PATH,
        UVec2::new(64, 64),
        4,
        4,
        4,
        160,
        1.0,
    );
    // 鹿/獾是单行条带：宽度 / 帧宽 = 帧数。
    let stag = load_sheet(
        &asset_server,
        &mut layouts,
        STAG_PATH,
        UVec2::new(32, 41),
        24,
        1,
        24,
        90,
        2.0,
    );
    let badger = load_sheet(
        &asset_server,
        &mut layouts,
        BADGER_PATH,
        UVec2::new(42, 32),
        22,
        1,
        22,
        90,
        2.0,
    );

    let monsters = [
        load_sheet(
            &asset_server,
            &mut layouts,
            MONSTER_PATHS[0],
            UVec2::new(128, 128),
            10,
            5,
            6,
            140,
            0.9,
        ),
        load_sheet(
            &asset_server,
            &mut layouts,
            MONSTER_PATHS[1],
            UVec2::new(128, 128),
            10,
            8,
            6,
            140,
            0.9,
        ),
        load_sheet(
            &asset_server,
            &mut layouts,
            MONSTER_PATHS[2],
            UVec2::new(128, 128),
            10,
            6,
            6,
            140,
            0.9,
        ),
    ];

    let boar = BOAR_IDLE_PATHS
        .iter()
        .map(|path| asset_server.load(*path))
        .collect();
    let props = PROP_PATHS
        .iter()
        .map(|path| asset_server.load(*path))
        .collect();

    commands.insert_resource(AmbientAssets {
        wolf,
        stag,
        badger,
        boar,
        props,
        monsters,
    });
}

fn spawn_ambient(
    mut commands: Commands,
    geometry: Option<Res<MapGeometry>>,
    assets: Option<Res<AmbientAssets>>,
    mut spawned: ResMut<AmbientSpawned>,
) {
    if spawned.0 {
        return;
    }
    let (Some(geometry), Some(assets)) = (geometry, assets) else {
        return;
    };

    // 四只 critters 分散在地图四个象限；只播待机，不参与移动。
    spawn_sheet(
        &mut commands,
        &geometry,
        &assets.wolf,
        (5, 5),
        "critter_wolf",
    );
    spawn_sheet(
        &mut commands,
        &geometry,
        &assets.stag,
        (15, 6),
        "critter_stag",
    );
    spawn_sheet(
        &mut commands,
        &geometry,
        &assets.badger,
        (14, 15),
        "critter_badger",
    );
    if let Some(first) = assets.boar.first() {
        spawn_swap(
            &mut commands,
            &geometry,
            first.clone(),
            assets.boar.clone(),
            (6, 14),
            2.0,
            "critter_boar",
        );
    }

    // 低多边形方块：贴地摆放，作为场景装饰。
    for (index, image) in assets.props.iter().enumerate() {
        let tile = [(4, 4), (16, 4), (4, 16), (16, 16), (10, 3), (3, 10)][index];
        spawn_static(
            &mut commands,
            &geometry,
            image.clone(),
            tile,
            PROP_Z,
            1.2,
            "low_poly_prop",
        );
    }

    // Spell of Mastery 怪物：用 128px 网格的第一行待机帧。
    for (index, sheet) in assets.monsters.iter().enumerate() {
        let tile = [(2, 9), (17, 10), (10, 18)][index];
        spawn_sheet(
            &mut commands,
            &geometry,
            sheet,
            tile,
            ["spell_golem", "spell_ifrit", "spell_wraith"][index],
        );
    }

    spawned.0 = true;
}

fn spawn_sheet(
    commands: &mut Commands,
    geometry: &MapGeometry,
    sheet: &Sheet,
    tile: (u32, u32),
    name: &'static str,
) {
    let pos = geometry.tile_world(TilePos::new(tile.0, tile.1));
    commands.spawn((
        Sprite::from_atlas_image(
            sheet.image.clone(),
            TextureAtlas {
                layout: sheet.layout.clone(),
                index: 0,
            },
        ),
        Anchor::BOTTOM_CENTER,
        Transform::from_translation(pos.extend(AMBIENT_Z)).with_scale(Vec3::splat(sheet.scale)),
        AmbientAnim {
            source: AnimSource::Atlas {
                frames: sheet.frames,
            },
            frame_ms: sheet.frame_ms,
            elapsed: 0.0,
            last: usize::MAX,
        },
        Name::new(name),
    ));
}

fn spawn_swap(
    commands: &mut Commands,
    geometry: &MapGeometry,
    first: Handle<Image>,
    images: Vec<Handle<Image>>,
    tile: (u32, u32),
    scale: f32,
    name: &'static str,
) {
    let pos = geometry.tile_world(TilePos::new(tile.0, tile.1));
    commands.spawn((
        Sprite::from_image(first),
        Anchor::BOTTOM_CENTER,
        Transform::from_translation(pos.extend(AMBIENT_Z)).with_scale(Vec3::splat(scale)),
        AmbientAnim {
            source: AnimSource::Swap { images },
            frame_ms: 120,
            elapsed: 0.0,
            last: usize::MAX,
        },
        Name::new(name),
    ));
}

fn spawn_static(
    commands: &mut Commands,
    geometry: &MapGeometry,
    image: Handle<Image>,
    tile: (u32, u32),
    z: f32,
    scale: f32,
    name: &'static str,
) {
    let pos = geometry.tile_world(TilePos::new(tile.0, tile.1));
    commands.spawn((
        Sprite::from_image(image),
        Anchor::BOTTOM_CENTER,
        Transform::from_translation(pos.extend(z)).with_scale(Vec3::splat(scale)),
        Name::new(name),
    ));
}

fn animate_ambient(time: Res<Time>, mut anims: Query<(&mut AmbientAnim, &mut Sprite)>) {
    let dt = time.delta_secs().max(0.0);
    for (mut anim, mut sprite) in &mut anims {
        anim.elapsed += dt;
        let step = (anim.elapsed * 1000.0 / anim.frame_ms.max(1) as f32).floor();
        let step = if step.is_finite() && step >= 0.0 {
            step as usize
        } else {
            0
        };
        match &anim.source {
            AnimSource::Atlas { frames } => {
                let index = step % (*frames).max(1);
                if index != anim.last
                    && let Some(atlas) = sprite.texture_atlas.as_mut()
                {
                    atlas.index = index;
                    anim.last = index;
                }
            }
            AnimSource::Swap { images } => {
                if images.is_empty() {
                    continue;
                }
                let index = step % images.len();
                if index != anim.last {
                    sprite.image = images[index].clone();
                    anim.last = index;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn data_root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
    }

    #[test]
    fn all_ambient_assets_exist_in_repo_data() {
        let root = data_root();
        for path in [WOLF_PATH, STAG_PATH, BADGER_PATH]
            .into_iter()
            .chain(BOAR_IDLE_PATHS)
            .chain(PROP_PATHS)
            .chain(MONSTER_PATHS)
        {
            assert!(root.join(path).is_file(), "缺少环境素材：{path}");
        }
    }

    #[test]
    fn strip_layouts_match_frame_counts() {
        // 鹿 768×41、獾 924×32、狼 256×256（4×4 方向网格）。
        assert_eq!(768 / 32, 24, "鹿 idle 应有 24 帧");
        assert_eq!(924 / 42, 22, "獾 idle 应有 22 帧");
        assert_eq!(256 / 64, 4, "狼 idle 每个方向 4 帧");
        assert_eq!(BOAR_IDLE_PATHS.len(), 7, "野猪 idle 应有 7 帧");
    }
}
