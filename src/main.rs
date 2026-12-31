mod alpine_scenery;
mod audio;
mod config;
mod effects;
mod enemy;
mod facade;
mod garden_scenery;
mod hud;
mod i18n;
mod loader;
mod loot;
mod map;
mod player;
mod texture_mipmaps;
mod viewmodel_rig;
mod weapon;

use std::path::Path;

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use bevy::window::{Window, WindowPlugin, WindowResolution};

use alpine_scenery::ProceduralSceneryCache;
use audio::SoundEngine;
use config::{ControlsConfig, LogicalKeyState, VideoAudioConfig, update_logical_key_state};
use effects::{EffectAssets, update_effects};
use enemy::{
    apply_orc_color_variations, attach_orc_animations, attach_orc_hitbox_bones,
    attach_orc_weapons, evaluate_match_rules, handle_projectile_enemy_hits,
    handle_return_to_map_select, handle_start_map_match, setup_enemy_assets,
    sync_orc_frozen_visuals, update_enemies, update_freeze_tag_unfreeze, update_orc_projectiles,
};
use garden_scenery::{animate_garden, animate_village};
use hud::{
    handle_hud_buttons, install_ui_fonts, setup_hud, update_hud_gameplay, update_hud_overlays,
    update_hud_unfreeze, update_hud_vitals, update_loading_overlay, update_startup_splash_overlay,
};
use loader::{
    BuildMapMatchEvent, StartupSplash, drive_loading_pipeline, handle_start_map_requests,
    setup_loader_and_preload, update_startup_splash,
};
use loot::{LootDropProbabilities, setup_loot_assets, update_loot_items};
use map::{
    MapCatalog, animate_arena_scenery, setup_initial_map_preview, sync_initial_sky_and_fog,
};
use player::{
    GameState, MatchSession, ReturnToMapSelectEvent, SelectedGameMode, StartMapMatchEvent,
    ToastMessage, UnfreezeProgress, handle_pause_and_shortcuts, player_look, player_move,
    spawn_player,
};
use texture_mipmaps::{MipmapReadySet, generate_loaded_texture_mipmaps};
use weapon::{
    WeaponCatalog, animate_weapon_viewmodel, attach_weapon_articulated_parts,
    handle_weapon_fire_and_reload, sync_equipped_weapon_skin, update_projectiles,
};

fn main() {
    let video_audio_cfg = VideoAudioConfig::load_or_create();
    i18n::init(&video_audio_cfg.general.language);
    let controls_cfg = ControlsConfig::load_or_create();
    let resolved_controls = controls_cfg.resolve();
    let map_catalog = MapCatalog::load_or_create();
    let weapon_catalog = WeaponCatalog::load_or_create();
    let loot_probabilities = LootDropProbabilities::load_or_create();
    let sound_engine = SoundEngine::start(&video_audio_cfg.audio);

    let (width, height) = video_audio_cfg.video.resolution.dimensions();

    println!(
        "{}",
        i18n::tf(
            "console.banner",
            &[
                ("language", &i18n::translations().language),
                ("resolution", video_audio_cfg.video.resolution.label()),
                ("window_mode", &format!("{:?}", video_audio_cfg.video.window_mode)),
                ("layout", &resolved_controls.layout_preset.display_name()),
                ("input_mode", &format!("{:?}", resolved_controls.input_mode)),
                ("maps", &map_catalog.maps.len().to_string()),
                ("weapons", &weapon_catalog.weapons.len().to_string()),
            ],
        )
    );

    let asset_dir = if Path::new("assets").is_dir() {
        std::fs::canonicalize("assets")
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "assets".to_string())
    } else {
        "assets".to_string()
    };

    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(AssetPlugin {
                file_path: asset_dir,
                ..default()
            })
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: i18n::tf(
                        "window.title",
                        &[("resolution", video_audio_cfg.video.resolution.label())],
                    ),
                    resolution: WindowResolution::new(width, height),
                    present_mode: video_audio_cfg.video.present_mode(),
                    mode: video_audio_cfg.video.window_mode.to_bevy(),
                    resizable: true,
                    ..default()
                }),
                ..default()
            }),
    );

    install_ui_fonts(&mut app);

    app.init_state::<GameState>()
        .add_event::<StartMapMatchEvent>()
        .add_event::<BuildMapMatchEvent>()
        .add_event::<ReturnToMapSelectEvent>()
        .insert_resource(controls_cfg)
        .insert_resource(resolved_controls)
        .insert_resource(video_audio_cfg)
        .insert_resource(map_catalog)
        .insert_resource(weapon_catalog)
        .insert_resource(loot_probabilities)
        .insert_resource(sound_engine)
        .init_resource::<LogicalKeyState>()
        .init_resource::<SelectedGameMode>()
        .init_resource::<MatchSession>()
        .init_resource::<ToastMessage>()
        .init_resource::<UnfreezeProgress>()
        .init_resource::<ProceduralSceneryCache>()
        .init_resource::<MipmapReadySet>()
        .init_resource::<StartupSplash>()
        .add_systems(
            Startup,
            (
                setup_effect_assets,
                setup_loot_assets,
                setup_initial_map_preview,
                spawn_player,
                sync_initial_sky_and_fog,
                setup_enemy_assets,
                setup_loader_and_preload,
                setup_hud,
            )
                .chain(),
        )
        .add_systems(
            Update,
            (
                (
                    update_logical_key_state,
                    handle_pause_and_shortcuts,
                    handle_hud_buttons,
                    handle_start_map_requests,
                    update_startup_splash,
                    drive_loading_pipeline,
                    handle_start_map_match,
                    handle_return_to_map_select,
                    sync_equipped_weapon_skin,
                    attach_weapon_articulated_parts,
                    attach_orc_animations,
                    attach_orc_weapons,
                    attach_orc_hitbox_bones,
                    apply_orc_color_variations,
                    player_look,
                    player_move,
                )
                    .chain(),
                (
                    handle_weapon_fire_and_reload,
                    animate_weapon_viewmodel,
                    update_projectiles,
                    handle_projectile_enemy_hits,
                    update_enemies,
                    update_freeze_tag_unfreeze,
                    update_orc_projectiles,
                    sync_orc_frozen_visuals,
                    update_loot_items,
                    evaluate_match_rules,
                    update_effects,
                    animate_arena_scenery,
                    animate_garden,
                    animate_village,
                    generate_loaded_texture_mipmaps,
                )
                    .chain(),
                (
                    update_hud_gameplay,
                    update_hud_unfreeze,
                    update_hud_vitals,
                    update_hud_overlays,
                    update_loading_overlay,
                    update_startup_splash_overlay,
                )
                    .chain(),
            )
                .chain(),
        )
        .run();
}

fn setup_effect_assets(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let assets = EffectAssets::new(&mut meshes, &mut materials, &mut images);
    commands.insert_resource(assets);
}
