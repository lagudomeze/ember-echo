//! 纯数据表：Boss / 主题 / 事件调度 / NPC 外观映射。

use app_visuals::UnitLook;

/// 已知 Boss id（程序化地图的 `boss` 标记与外观映射共用）。
pub const BOSS_IDS: [&str; 9] = [
    "ember_warlord",
    "tide_warlord",
    "rift_warlord",
    "frost_matron",
    "venom_mother",
    "ember_sovereign",
    "cinder_tyrant",
    "glacier_matron",
    "ruin_colossus",
];

/// 是否 Boss NPC（生成波次时打 `boss` 标记）。
pub(super) fn is_boss_npc(npc_id: &str) -> bool {
    BOSS_IDS.contains(&npc_id)
}

/// 按幕选程序化地图主题：第 3 幕火山、第 4 幕冰窟、之后交替；前两幕是手写图。
pub(super) fn theme_for_act(act_index: usize) -> voxel::generator::ArenaTheme {
    use voxel::generator::ArenaTheme;
    // 第 1/2 幕手写图；第 3 幕火山、第 4 幕冰窟、第 5 幕废墟；无尽里四档轮换（含虚空）。
    match act_index {
        0 | 1 => ArenaTheme::Verdant,
        2 => ArenaTheme::Ember,
        3 => ArenaTheme::Frost,
        4 => ArenaTheme::Ruin,
        _ => match (act_index - 5) % 4 {
            0 => ArenaTheme::Ember,
            1 => ArenaTheme::Frost,
            2 => ArenaTheme::Ruin,
            _ => ArenaTheme::Void,
        },
    }
}

/// 程序化地图按幕选 Boss：第 3/4/5 幕各一个主题 Boss，第 6 幕起进入无尽轮换。
///
/// 返回值 `(npc id, 面板标题)`；地图难度缩放仍由 `act_enemy_power_stacks` 负责。
/// 下一幕（`next_act` = 目标幕索引）→ 幕间事件 id。
///
/// 第 3/4/5 幕分别用火山/冰窟/废墟主题事件；其余幕回落到 [`app_core::event_id_for`] 轮转。
pub(super) fn event_for_next_act(next_act: usize) -> Option<&'static str> {
    match next_act {
        2 => Some("magma_forge"),
        3 => Some("frost_cache"),
        4 => Some("ruin_offering"),
        // 无尽里程碑：第 10/15 幕前触发深渊事件（试炼 / 王座）。
        9 => Some("abyss_trial"),
        14 => Some("abyss_crown"),
        24 => Some("abyss_ascension"),
        // 深层里程碑：第 20 幕前回响、第 30 幕前空洞。
        19 => Some("abyss_echo"),
        29 => Some("abyss_hollow"),
        // 终局事件：第 35/40/50 幕前。
        34 => Some("void_feast"),
        39 => Some("abyss_throne"),
        49 => Some("abyss_core"),
        // 超深层终局：第 60/75 幕前。
        44 => Some("void_communion"),
        59 => Some("abyss_zenith"),
        74 => Some("abyss_eternity"),
        89 => Some("abyss_tempest"),
        119 => Some("abyss_apex"),
        149 => Some("abyss_origin"),
        169 => Some("abyss_singularity"),
        189 => Some("void_apotheosis"),
        209 => Some("abyss_horizon"),
        229 => Some("void_requiem"),
        249 => Some("abyss_zenith_gate"),
        269 => Some("void_eternity_gate"),
        289 => Some("abyss_crown_final"),
        309 => Some("void_last_word"),
        329 => Some("abyss_last_light"),
        349 => Some("void_end"),
        369 => Some("abyss_dawn"),
        389 => Some("void_epilogue"),
        409 => Some("abyss_eclipse"),
        429 => Some("void_absolution"),
        449 => Some("abyss_requiem"),
        469 => Some("void_finale"),
        489 => Some("abyss_heart"),
        509 => Some("void_farewell"),
        529 => Some("abyss_core_final"),
        549 => Some("void_last_song"),
        569 => Some("abyss_soul"),
        589 => Some("void_lullaby"),
        609 => Some("abyss_memory"),
        629 => Some("void_silence_final"),
        649 => Some("abyss_crown_silence"),
        669 => Some("void_crown_silence"),
        689 => Some("abyss_final_whisper"),
        709 => Some("void_last_echo"),
        729 => Some("abyss_quiet"),
        749 => Some("void_quiet_final"),
        769 => Some("abyss_twilight"),
        789 => Some("void_twilight"),
        809 => Some("abyss_night"),
        829 => Some("void_night_final"),
        849 => Some("abyss_void_dawn"),
        869 => Some("void_dawn_final"),
        889 => Some("abyss_last_light_final"),
        909 => Some("void_last_light_final"),
        929 => Some("abyss_star"),
        949 => Some("void_star"),
        969 => Some("abyss_throne_star"),
        989 => Some("void_throne_star"),
        1009 => Some("abyss_zenith_crown"),
        1029 => Some("void_zenith_crown"),
        1049 => Some("abyss_silent_throne"),
        1069 => Some("void_silent_throne"),
        1089 => Some("abyss_last_crown"),
        1109 => Some("void_last_crown"),
        1129 => Some("abyss_empyrean"),
        1149 => Some("void_empyrean"),
        1169 => Some("abyss_boundless"),
        1189 => Some("void_boundless"),
        1209 => Some("abyss_sublime"),
        1229 => Some("void_sublime"),
        1249 => Some("abyss_ascendant"),
        1269 => Some("void_ascendant"),
        1289 => Some("abyss_transcendent"),
        1309 => Some("void_transcendent"),
        1329 => Some("abyss_beatific"),
        1349 => Some("void_beatific"),
        1369 => Some("abyss_seraphic"),
        1389 => Some("void_seraphic"),
        1409 => Some("abyss_cherubic"),
        1429 => Some("void_cherubic"),
        1449 => Some("abyss_archangelic"),
        1469 => Some("void_archangelic"),
        1489 => Some("abyss_throne_everlasting"),
        1509 => Some("void_throne_everlasting"),
        1529 => Some("abyss_serene_throne"),
        1549 => Some("void_serene_throne"),
        1569 => Some("abyss_star_throne"),
        1589 => Some("void_star_throne"),
        1609 => Some("abyss_crown_star"),
        1629 => Some("void_crown_star"),
        1649 => Some("abyss_radiant_throne"),
        1669 => Some("void_radiant_throne"),
        1689 => Some("abyss_celestial_throne"),
        1709 => Some("void_celestial_throne"),
        1729 => Some("abyss_astral_throne"),
        1749 => Some("void_astral_throne"),
        1769 => Some("abyss_ethereal_throne"),
        1789 => Some("void_ethereal_throne"),
        1809 => Some("abyss_shimmer_throne"),
        1829 => Some("void_shimmer_throne"),
        1849 => Some("abyss_glimmer_throne"),
        1869 => Some("void_glimmer_throne"),
        1889 => Some("abyss_luminous_throne"),
        1909 => Some("void_luminous_throne"),
        1929 => Some("abyss_aurora_throne"),
        1949 => Some("void_aurora_throne"),
        1969 => Some("abyss_solar_throne"),
        1989 => Some("void_solar_throne"),
        1999 => Some("abyss_millennium_throne"),
        2019 => Some("void_millennium_throne"),
        2029 => Some("abyss_lunar_throne"),
        2049 => Some("void_lunar_throne"),
        2069 => Some("abyss_sidereal_throne"),
        2089 => Some("void_sidereal_throne"),
        2109 => Some("abyss_nebular_throne"),
        2129 => Some("void_nebular_throne"),
        2149 => Some("abyss_cometary_throne"),
        2169 => Some("void_cometary_throne"),
        2189 => Some("abyss_titan_throne"),
        2209 => Some("void_titan_throne"),
        2229 => Some("abyss_leviathan_throne"),
        2249 => Some("void_leviathan_throne"),
        2269 => Some("abyss_kraken_throne"),
        2289 => Some("void_kraken_throne"),
        2309 => Some("abyss_charybdis_throne"),
        2329 => Some("void_charybdis_throne"),
        2349 => Some("abyss_scylla_throne"),
        2369 => Some("void_scylla_throne"),
        2389 => Some("abyss_hydra_throne"),
        2409 => Some("void_hydra_throne"),
        2429 => Some("abyss_cerberus_throne"),
        2449 => Some("void_cerberus_throne"),
        2469 => Some("abyss_minotaur_throne"),
        2489 => Some("void_minotaur_throne"),
        2509 => Some("abyss_chimera_throne"),
        2529 => Some("void_chimera_throne"),
        2549 => Some("abyss_basilisk_throne"),
        2569 => Some("void_basilisk_throne"),
        499 => Some("abyss_choice"),
        599 => Some("void_verdict"),
        99 => Some("abyss_vow"),
        199 => Some("void_covenant"),
        299 => Some("void_trial"),
        399 => Some("abyss_reward"),
        // 第 6 幕起：深层事件跟随即将进入的地图主题（火山/冰窟/废墟仪式）。
        deep if deep >= 5 => Some(match theme_for_act(deep) {
            voxel::generator::ArenaTheme::Ember => "ember_rites",
            voxel::generator::ArenaTheme::Frost => "frost_rites",
            voxel::generator::ArenaTheme::Ruin => "ruin_rites",
            // 虚空深层沿用回声室（无专属仪式时用通用探索事件）。
            voxel::generator::ArenaTheme::Void => "void_rites",
            voxel::generator::ArenaTheme::Verdant => "echo_chamber",
        }),
        _ => app_core::event_id_for(next_act),
    }
}

pub(super) fn boss_for_act(act_index: usize) -> (&'static str, &'static str) {
    // 第 3/4/5 幕的 Boss 与地图主题一一对应：火山→余烬暴君、冰窟→冰川女巫、废墟→废墟巨像。
    const THEMED: [(&str, &str); 3] = [
        ("cinder_tyrant", "CINDER TYRANT"),
        ("glacier_matron", "GLACIER MATRON"),
        ("ruin_colossus", "RUIN COLOSSUS"),
    ];
    // 无尽（第 6 幕起）在 9 个 Boss 间轮换，保证深层 Boss 阵容不重复得太快。
    const ROTATION: [(&str, &str); 9] = [
        ("cinder_tyrant", "CINDER TYRANT"),
        ("glacier_matron", "GLACIER MATRON"),
        ("ruin_colossus", "RUIN COLOSSUS"),
        ("rift_warlord", "RIFT WARLORD"),
        ("ember_sovereign", "EMBER SOVEREIGN"),
        ("venom_mother", "VENOM MOTHER"),
        ("frost_matron", "FROST MATRON"),
        ("cinder_tyrant", "CINDER TYRANT"),
        ("ruin_colossus", "RUIN COLOSSUS"),
    ];
    match act_index {
        2..=4 => THEMED[act_index - 2],
        index if index >= 5 => ROTATION[(index - 5) % ROTATION.len()],
        _ => ("rift_warlord", "RIFT WARLORD"),
    }
}

/// 第 30 幕起第二个 Boss：与主 Boss 错开的轮换搭档。
pub(super) fn second_boss_for(primary: &str) -> &'static str {
    match primary {
        "cinder_tyrant" => "glacier_matron",
        "glacier_matron" => "ruin_colossus",
        "ruin_colossus" => "cinder_tyrant",
        "rift_warlord" => "ember_sovereign",
        "ember_sovereign" => "venom_mother",
        "venom_mother" => "frost_matron",
        "frost_matron" => "cinder_tyrant",
        _ => "rift_warlord",
    }
}

/// 第 50 幕起第三个 Boss：与主/副 Boss 都不重复的终局核心。
pub(super) fn third_boss_for(primary: &str, second: &str) -> &'static str {
    for boss in [
        "rift_warlord",
        "ember_sovereign",
        "venom_mother",
        "frost_matron",
    ] {
        if boss != primary && boss != second {
            return boss;
        }
    }
    "ruin_colossus"
}

/// 玩家职业 → 外观：Warden 用 HD 骑士，其余职业继续用法师。
pub(super) fn player_look(class: app_core::PlayerClass) -> UnitLook {
    match class {
        app_core::PlayerClass::Warden => UnitLook::PlayerKnight,
        _ => UnitLook::Player,
    }
}

/// NPC 内容 id → 立绘（未知 id 用训练木桩兜底，不 panic）。
pub(super) fn look_for_npc(npc_id: &str) -> UnitLook {
    match npc_id {
        "player_warden" => UnitLook::PlayerKnight,
        "player_pyromancer" | "player_ranger" | "player_monk" | "player_priest"
        | "player_warlock" => UnitLook::Player,
        "wolf" | "wolf_elite" | "ember_hound" => UnitLook::Wolf,
        "goblin_archer"
        | "goblin_archer_elite"
        | "ember_acolyte"
        | "goblin_shaman"
        | "frost_wisp"
        | "void_wraith"
        | "void_weaver"
        | "ash_priest" => UnitLook::GoblinArcher,
        // 主题 Boss 用 Spell of Mastery 的 128px 怪物立绘（含主分支新增的 3 个 Boss）。
        "glacier_matron" => UnitLook::SpellWraith,
        "rift_warlord" => UnitLook::SpellGolem,
        "ember_sovereign" | "cinder_tyrant" => UnitLook::SpellIfrit,
        "frost_matron" => UnitLook::SpellWraith,
        "ruin_colossus" => UnitLook::SpellGolem,
        "venom_mother" => UnitLook::GoblinArcher,
        "shield_guard" | "shield_guard_elite" | "abyss_templar" | "ember_warlord"
        | "tide_warlord" => UnitLook::ShieldGuard,
        _ => UnitLook::TrainingDummy,
    }
}
