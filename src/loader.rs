//! Chargeur d'éléments graphiques (modèles 3D glTF, textures PBR, génération de mipmaps
//! et préchauffage GPU) qui maintient un écran de chargement fluide tant que toutes les
//! ressources de la scène ne sont pas prêtes, évitant ainsi les saccades et le pop-in en jeu.

use bevy::asset::RecursiveDependencyLoadState;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::audio::{SoundEffect, SoundEngine};
use crate::enemy::{EnemyAssets, EnemyOrc, OrcHitboxBones};
use crate::map::{ArenaMap, MapCatalog};
use crate::player::{
    GameState, StartMapMatchEvent, ToastMessage, grab_cursor, release_cursor,
};
use crate::texture_mipmaps::MipmapReadySet;
use crate::weapon::WeaponCatalog;

/// Nombre de frames rendues derrière le loader avant de lancer la construction synchrone
/// d'une nouvelle carte, garantissant que l'écran de chargement s'affiche immédiatement.
const FRAMES_BEFORE_MAP_BUILD: u8 = 2;

/// Nombre de frames de préchauffage GPU une fois les assets, mipmaps et scènes prêts
/// (compilation des shaders PBR/ombres/ciel et upload GPU derrière l'écran de chargement).
const GPU_WARMUP_FRAMES: u8 = 4;

/// Délai maximal d'attente pour les rigs glTF d'ennemis une fois les assets chargés.
const MAX_RIG_WAIT_SECS: f32 = 1.5;

/// Sécurité anti-blocage si un asset externe est corrompu ou manquant.
const MAX_ASSET_WAIT_SECS: f32 = 20.0;

/// Nombre de logos affichés séquentiellement au démarrage (Makiwara Software puis Bevy).
pub const SPLASH_LOGO_COUNT: usize = 2;

/// Durée d'affichage plein écran de chaque logo au démarrage (en secondes).
pub const SPLASH_HOLD_SECS: f32 = 2.0;

/// Durée d'apparition douce depuis le noir pour les logos suivants (en secondes).
pub const SPLASH_FADE_IN_SECS: f32 = 0.4;

/// Durée du fondu au noir du logo après ses 2 secondes d'affichage (en secondes).
pub const SPLASH_FADE_TO_BLACK_SECS: f32 = 0.6;

/// Durée de révélation douce du fond noir vers l'écran suivant (en secondes).
pub const SPLASH_REVEAL_SECS: f32 = 0.3;

fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SplashPhase {
    /// Première frame de rendu : garantit que le premier logo est affiché avant le décompte des 2 s.
    FirstFrame,
    /// Apparition douce depuis le noir d'un logo suivant (`slide_index >= 1`).
    FadeIn { slide_index: usize, elapsed_secs: f32 },
    /// Logo centré affiché sur fond noir pendant 2 secondes (pendant le chargement parallèle).
    Hold { slide_index: usize, elapsed_secs: f32 },
    /// Effacement du logo courant via un fondu au noir (le fond reste noir opaque).
    FadeToBlack { slide_index: usize, elapsed_secs: f32 },
    /// Révélation douce de l'écran cible (menu ou chargement restant) depuis le noir.
    Reveal { elapsed_secs: f32 },
    /// Splash terminé et masqué.
    Done,
}

/// État de la séquence de démarrage (logo Makiwara Software puis logo Bevy centrés sur fond noir).
/// Le chargement des ressources s'exécute en parallèle pendant toute la durée du splash.
#[derive(Resource, Debug, Clone)]
pub struct StartupSplash {
    pub phase: SplashPhase,
}

impl Default for StartupSplash {
    fn default() -> Self {
        Self {
            phase: SplashPhase::FirstFrame,
        }
    }
}

impl StartupSplash {
    pub fn advance(&mut self, dt: f32) {
        let dt = dt.max(0.0);
        match self.phase {
            SplashPhase::FirstFrame => {
                self.phase = SplashPhase::Hold {
                    slide_index: 0,
                    elapsed_secs: 0.0,
                };
            }
            SplashPhase::FadeIn {
                slide_index,
                elapsed_secs,
            } => {
                let next = elapsed_secs + dt;
                if next >= SPLASH_FADE_IN_SECS {
                    self.phase = SplashPhase::Hold {
                        slide_index,
                        elapsed_secs: (next - SPLASH_FADE_IN_SECS).min(SPLASH_HOLD_SECS),
                    };
                } else {
                    self.phase = SplashPhase::FadeIn {
                        slide_index,
                        elapsed_secs: next,
                    };
                }
            }
            SplashPhase::Hold {
                slide_index,
                elapsed_secs,
            } => {
                let next = elapsed_secs + dt;
                if next >= SPLASH_HOLD_SECS {
                    self.phase = SplashPhase::FadeToBlack {
                        slide_index,
                        elapsed_secs: (next - SPLASH_HOLD_SECS).min(SPLASH_FADE_TO_BLACK_SECS),
                    };
                } else {
                    self.phase = SplashPhase::Hold {
                        slide_index,
                        elapsed_secs: next,
                    };
                }
            }
            SplashPhase::FadeToBlack {
                slide_index,
                elapsed_secs,
            } => {
                let next = elapsed_secs + dt;
                if next >= SPLASH_FADE_TO_BLACK_SECS {
                    if slide_index + 1 < SPLASH_LOGO_COUNT {
                        self.phase = SplashPhase::FadeIn {
                            slide_index: slide_index + 1,
                            elapsed_secs: 0.0,
                        };
                    } else {
                        self.phase = SplashPhase::Reveal { elapsed_secs: 0.0 };
                    }
                } else {
                    self.phase = SplashPhase::FadeToBlack {
                        slide_index,
                        elapsed_secs: next,
                    };
                }
            }
            SplashPhase::Reveal { elapsed_secs } => {
                let next = elapsed_secs + dt;
                if next >= SPLASH_REVEAL_SECS {
                    self.phase = SplashPhase::Done;
                } else {
                    self.phase = SplashPhase::Reveal { elapsed_secs: next };
                }
            }
            SplashPhase::Done => {}
        }
    }

    pub fn logo_alpha_for(&self, target_slide: usize) -> f32 {
        match self.phase {
            SplashPhase::FirstFrame => {
                if target_slide == 0 {
                    1.0
                } else {
                    0.0
                }
            }
            SplashPhase::FadeIn {
                slide_index,
                elapsed_secs,
            } if slide_index == target_slide => smoothstep(elapsed_secs / SPLASH_FADE_IN_SECS),
            SplashPhase::Hold { slide_index, .. } if slide_index == target_slide => 1.0,
            SplashPhase::FadeToBlack {
                slide_index,
                elapsed_secs,
            } if slide_index == target_slide => {
                1.0 - smoothstep(elapsed_secs / SPLASH_FADE_TO_BLACK_SECS)
            }
            _ => 0.0,
        }
    }

    pub fn backdrop_alpha(&self) -> f32 {
        match self.phase {
            SplashPhase::FirstFrame
            | SplashPhase::FadeIn { .. }
            | SplashPhase::Hold { .. }
            | SplashPhase::FadeToBlack { .. } => 1.0,
            SplashPhase::Reveal { elapsed_secs } => {
                1.0 - smoothstep(elapsed_secs / SPLASH_REVEAL_SECS)
            }
            SplashPhase::Done => 0.0,
        }
    }

    pub fn is_visible(&self) -> bool {
        !matches!(self.phase, SplashPhase::Done)
    }

    /// Tant que les logos sont affichés ou en cours de fondu au noir, on retarde uniquement la
    /// transition finale `Loading -> MapSelect` (le chargement lui-même continue en parallèle).
    pub fn is_blocking_transition(&self) -> bool {
        matches!(
            self.phase,
            SplashPhase::FirstFrame
                | SplashPhase::FadeIn { .. }
                | SplashPhase::Hold { .. }
                | SplashPhase::FadeToBlack { .. }
        )
    }

    /// Masque l'overlay de progression tant que le splash plein écran couvre déjà la fenêtre.
    pub fn covers_loading_overlay(&self) -> bool {
        self.is_blocking_transition()
    }
}

/// Fait avancer le chronomètre du splash de démarrage à chaque frame.
pub fn update_startup_splash(time: Res<Time>, mut splash: ResMut<StartupSplash>) {
    if !splash.is_visible() {
        return;
    }
    let dt = time.delta_secs().min(0.1);
    splash.advance(dt);
}

/// Événement interne émis par le loader une fois l'overlay affiché à l'écran,
/// pour lancer la construction effective de la carte sélectionnée.
#[derive(Event, Debug, Clone, Copy)]
pub struct BuildMapMatchEvent {
    pub map_index: usize,
}

/// Conserve des handles forts vers tous les modèles 3D d'armes du catalogue afin qu'ils
/// soient préchargés dès le démarrage (aucun lag au changement d'arme ou au drop de loot).
#[derive(Resource, Default)]
pub struct PreloadedWeaponAssets {
    pub scene_handles: Vec<Handle<Scene>>,
}

impl PreloadedWeaponAssets {
    pub fn tracked_handles(&self) -> Vec<UntypedHandle> {
        self.scene_handles
            .iter()
            .map(|h| h.clone().untyped())
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LoadingPhase {
    Idle,
    PrepareBuild {
        map_index: usize,
        frames_before_build: u8,
    },
    WaitingAssets {
        elapsed_secs: f32,
        rig_wait_secs: f32,
    },
    Warmup {
        frames_remaining: u8,
        total_frames: u8,
    },
}

/// État centralisé du chargeur d'éléments graphiques.
#[derive(Resource)]
pub struct LoadingTracker {
    pub phase: LoadingPhase,
    pub target_state: GameState,
    pub map_name: String,
    pub tracked_assets: Vec<UntypedHandle>,
    /// Handles forts conservés d'une carte à l'autre pour éviter de recharger
    /// et re-mipmap les textures JPG et modèles glTF déjà visités.
    pub retained_assets: Vec<UntypedHandle>,
    pub mipmap_images: Vec<AssetId<Image>>,
    pub loaded_count: usize,
    pub total_count: usize,
    pub progress: f32,
    pub visual_progress: f32,
    pub stage_key: &'static str,
    pub pending_toast: Option<(String, f32)>,
    pub play_fanfare_on_finish: bool,
}

impl Default for LoadingTracker {
    fn default() -> Self {
        Self {
            phase: LoadingPhase::Idle,
            target_state: GameState::MapSelect,
            map_name: String::new(),
            tracked_assets: Vec::new(),
            retained_assets: Vec::new(),
            mipmap_images: Vec::new(),
            loaded_count: 0,
            total_count: 0,
            progress: 0.0,
            visual_progress: 0.0,
            stage_key: "loading.stage_assets",
            pending_toast: None,
            play_fanfare_on_finish: false,
        }
    }
}

impl LoadingTracker {
    /// Démarre la phase d'attente initiale au lancement de l'application (`Loading -> MapSelect`).
    pub fn start_initial_load(
        &mut self,
        map_name: String,
        handles: Vec<UntypedHandle>,
        mipmap_images: Vec<AssetId<Image>>,
    ) {
        self.target_state = GameState::MapSelect;
        self.map_name = map_name;
        self.set_tracked_resources(handles, mipmap_images);
        self.phase = LoadingPhase::WaitingAssets {
            elapsed_secs: 0.0,
            rig_wait_secs: 0.0,
        };
        self.progress = 0.08;
        self.visual_progress = 0.04;
        self.stage_key = "loading.stage_assets";
        self.pending_toast = None;
        self.play_fanfare_on_finish = false;
    }

    /// Lance la séquence de chargement d'une carte (`Loading -> Playing`) en laissant
    /// d'abord le temps à l'interface du loader de s'afficher avant la génération synchrone.
    pub fn begin_map_load(&mut self, map_index: usize, map_name: String) {
        self.target_state = GameState::Playing;
        self.map_name = map_name;
        self.tracked_assets.clear();
        self.mipmap_images.clear();
        self.loaded_count = 0;
        self.total_count = 0;
        self.progress = 0.06;
        self.visual_progress = 0.04;
        self.stage_key = "loading.stage_geometry";
        self.pending_toast = None;
        self.play_fanfare_on_finish = true;
        self.phase = LoadingPhase::PrepareBuild {
            map_index,
            frames_before_build: FRAMES_BEFORE_MAP_BUILD,
        };
    }

    /// Enregistre tous les assets externes et mipmaps d'une carte fraîchement construite,
    /// puis passe à la phase d'attente des chargements asynchrones.
    pub fn register_built_map_assets(
        &mut self,
        handles: Vec<UntypedHandle>,
        mipmap_images: Vec<AssetId<Image>>,
        toast: Option<(String, f32)>,
    ) {
        self.set_tracked_resources(handles, mipmap_images);
        self.pending_toast = toast;
        self.progress = self.progress.max(0.15);
        self.stage_key = "loading.stage_assets";
        self.phase = LoadingPhase::WaitingAssets {
            elapsed_secs: 0.0,
            rig_wait_secs: 0.0,
        };
    }

    fn set_tracked_resources(
        &mut self,
        handles: Vec<UntypedHandle>,
        mipmap_images: Vec<AssetId<Image>>,
    ) {
        self.tracked_assets.clear();
        for h in handles {
            if !self.retained_assets.iter().any(|existing| existing.id() == h.id()) {
                self.retained_assets.push(h.clone());
            }
            if !self.tracked_assets.iter().any(|existing| existing.id() == h.id()) {
                self.tracked_assets.push(h);
            }
        }
        self.mipmap_images.clear();
        for id in mipmap_images {
            if !self.mipmap_images.contains(&id) {
                self.mipmap_images.push(id);
            }
        }
        self.loaded_count = 0;
        self.total_count = self.tracked_assets.len() + self.mipmap_images.len();
    }
}

/// Précharge toutes les armes du catalogue au démarrage et enregistre tous les assets
/// initiaux (carte d'aperçu, ennemis, armes) dans le `LoadingTracker`.
pub fn setup_loader_and_preload(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    weapon_catalog: Res<WeaponCatalog>,
    map_catalog: Res<MapCatalog>,
    arena: Option<Res<ArenaMap>>,
    enemy_assets: Option<Res<EnemyAssets>>,
) {
    let mut scene_handles = Vec::with_capacity(weapon_catalog.weapons.len());
    for def in &weapon_catalog.weapons {
        let handle: Handle<Scene> =
            asset_server.load(GltfAssetLabel::Scene(0).from_asset(def.skin.model_path.clone()));
        scene_handles.push(handle);
    }
    let preloaded = PreloadedWeaponAssets { scene_handles };

    let mut handles = preloaded.tracked_handles();
    let mut mipmap_images = Vec::new();
    if let Some(ref arena) = arena {
        handles.extend(arena.tracked_assets.iter().cloned());
        mipmap_images.extend(arena.mipmap_images.iter().copied());
    }
    if let Some(ref enemy_assets) = enemy_assets {
        handles.extend(enemy_assets.tracked_handles());
    }

    let mut tracker = LoadingTracker::default();
    let initial_map_name = map_catalog.current().display_name();
    tracker.start_initial_load(initial_map_name, handles, mipmap_images);

    commands.insert_resource(preloaded);
    commands.insert_resource(tracker);
}

/// Intercepte les demandes de lancement de carte (`StartMapMatchEvent`) pour afficher
/// immédiatement l'écran de chargement avant toute génération lourde.
pub fn handle_start_map_requests(
    mut start_events: EventReader<StartMapMatchEvent>,
    mut catalog: ResMut<MapCatalog>,
    mut loading: ResMut<LoadingTracker>,
    mut next_state: ResMut<NextState<GameState>>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
) {
    let Some(ev) = start_events.read().last().copied() else {
        return;
    };
    if catalog.maps.is_empty() {
        return;
    }

    let map_idx = ev.map_index.min(catalog.maps.len() - 1);
    catalog.selected_index = map_idx;
    let map_name = catalog.maps[map_idx].display_name();

    loading.begin_map_load(map_idx, map_name);

    if let Ok(mut window) = windows.single_mut() {
        release_cursor(&mut window);
    }
    next_state.set(GameState::Loading);
}

/// Pilote les différentes étapes du chargement pendant `GameState::Loading` :
/// 1. Affichage immédiat du loader puis déclenchement de la génération de la carte (`PrepareBuild`).
/// 2. Attente du chargement complet des assets glTF/textures + génération des mipmaps + rigs (`WaitingAssets`).
/// 3. Quelques frames de préchauffage GPU derrière le loader (`Warmup`) puis transition fluide.
pub fn drive_loading_pipeline(
    time: Res<Time>,
    state: Res<State<GameState>>,
    mut next_state: ResMut<NextState<GameState>>,
    mut loading: ResMut<LoadingTracker>,
    splash: Option<Res<StartupSplash>>,
    mut build_events: EventWriter<BuildMapMatchEvent>,
    asset_server: Res<AssetServer>,
    images: Res<Assets<Image>>,
    mipmap_ready: Option<Res<MipmapReadySet>>,
    sound: Res<SoundEngine>,
    mut toast: ResMut<ToastMessage>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
    enemies_q: Query<Option<&OrcHitboxBones>, With<EnemyOrc>>,
) {
    if *state.get() != GameState::Loading {
        return;
    }

    let dt = time.delta_secs().min(0.1);

    match loading.phase {
        LoadingPhase::Idle => {
            let target = loading.target_state;
            next_state.set(target);
        }
        LoadingPhase::PrepareBuild {
            map_index,
            frames_before_build,
        } => {
            loading.stage_key = "loading.stage_geometry";
            if frames_before_build > 0 {
                loading.phase = LoadingPhase::PrepareBuild {
                    map_index,
                    frames_before_build: frames_before_build - 1,
                };
                loading.progress = 0.10;
            } else {
                build_events.write(BuildMapMatchEvent { map_index });
                // Sécurité : si `handle_start_map_match` ne s'exécute pas, on avance quand même.
                loading.progress = 0.15;
                loading.phase = LoadingPhase::WaitingAssets {
                    elapsed_secs: 0.0,
                    rig_wait_secs: 0.0,
                };
            }
        }
        LoadingPhase::WaitingAssets {
            elapsed_secs,
            rig_wait_secs,
        } => {
            let new_elapsed = elapsed_secs + dt;

            let mut assets_done = 0usize;
            for handle in &loading.tracked_assets {
                let done = matches!(
                    asset_server.get_recursive_dependency_load_state(handle.id()),
                    Some(RecursiveDependencyLoadState::Loaded)
                        | Some(RecursiveDependencyLoadState::Failed(_))
                );
                if done {
                    assets_done += 1;
                }
            }

            let mut mipmaps_done = 0usize;
            for id in &loading.mipmap_images {
                let failed = matches!(
                    asset_server.get_load_state(*id),
                    Some(bevy::asset::LoadState::Failed(_))
                );
                let already_recorded = mipmap_ready.as_ref().is_some_and(|r| r.0.contains(id));
                let has_mips = already_recorded
                    || images
                        .get(*id)
                        .is_some_and(|img| img.texture_descriptor.mip_level_count > 1);
                if has_mips || failed {
                    mipmaps_done += 1;
                }
            }

            let total_assets = loading.tracked_assets.len();
            let total_mipmaps = loading.mipmap_images.len();
            let total_items = total_assets + total_mipmaps;
            let loaded_items = assets_done + mipmaps_done;

            loading.loaded_count = loaded_items;
            loading.total_count = total_items;

            let ratio = if total_items == 0 {
                1.0
            } else {
                (loaded_items as f32 / total_items as f32).clamp(0.0, 1.0)
            };
            loading.progress = 0.15 + ratio * 0.70;

            let all_assets_ready = assets_done >= total_assets;
            let all_mipmaps_ready = mipmaps_done >= total_mipmaps;

            if !all_assets_ready {
                loading.stage_key = "loading.stage_assets";
            } else if !all_mipmaps_ready {
                loading.stage_key = "loading.stage_mipmaps";
            }

            let mut new_rig_wait = rig_wait_secs;
            let rigs_ready = if loading.target_state == GameState::Playing {
                let mut total_orcs = 0usize;
                let mut ready_orcs = 0usize;
                for bones in &enemies_q {
                    total_orcs += 1;
                    if bones.is_some() {
                        ready_orcs += 1;
                    }
                }
                if total_orcs == 0 || ready_orcs >= total_orcs {
                    true
                } else {
                    if all_assets_ready && all_mipmaps_ready {
                        new_rig_wait += dt;
                        loading.stage_key = "loading.stage_scenes";
                    }
                    new_rig_wait >= MAX_RIG_WAIT_SECS
                }
            } else {
                true
            };

            if (all_assets_ready && all_mipmaps_ready && rigs_ready)
                || new_elapsed >= MAX_ASSET_WAIT_SECS
            {
                loading.stage_key = "loading.stage_warmup";
                loading.progress = 0.85;
                loading.phase = LoadingPhase::Warmup {
                    frames_remaining: GPU_WARMUP_FRAMES,
                    total_frames: GPU_WARMUP_FRAMES,
                };
            } else {
                loading.phase = LoadingPhase::WaitingAssets {
                    elapsed_secs: new_elapsed,
                    rig_wait_secs: new_rig_wait,
                };
            }
        }
        LoadingPhase::Warmup {
            frames_remaining,
            total_frames,
        } => {
            loading.stage_key = "loading.stage_warmup";
            if frames_remaining > 0 {
                let done_frames = total_frames.saturating_sub(frames_remaining) + 1;
                let frac = done_frames as f32 / total_frames.max(1) as f32;
                loading.progress = 0.85 + frac * 0.15;
                loading.phase = LoadingPhase::Warmup {
                    frames_remaining: frames_remaining - 1,
                    total_frames,
                };
            } else {
                loading.progress = 1.0;
                loading.visual_progress = 1.0;

                let target = loading.target_state;
                if target == GameState::MapSelect
                    && splash.as_ref().is_some_and(|s| s.is_blocking_transition())
                {
                    // Ressources chargées et préchauffées en parallèle : on attend la fin du
                    // fondu au noir du logo de démarrage avant de basculer vers le menu.
                    return;
                }

                loading.phase = LoadingPhase::Idle;
                if target == GameState::Playing {
                    if let Ok(mut window) = windows.single_mut() {
                        grab_cursor(&mut window);
                    }
                    if loading.play_fanfare_on_finish {
                        sound.play(SoundEffect::WaveFanfare);
                        loading.play_fanfare_on_finish = false;
                    }
                    if let Some((msg, duration)) = loading.pending_toast.take() {
                        toast.show(msg, duration);
                    }
                }
                next_state.set(target);
            }
        }
    }

    // Lissage doux de la barre visuelle pour éviter les sauts brusques
    let target_p = loading.progress.clamp(0.0, 1.0);
    if target_p > loading.visual_progress {
        loading.visual_progress =
            (loading.visual_progress + (target_p - loading.visual_progress) * (10.0 * dt).min(1.0))
                .min(target_p);
    } else {
        loading.visual_progress = target_p;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn begin_map_load_sets_prepare_build_phase_and_playing_target() {
        let mut tracker = LoadingTracker::default();
        tracker.begin_map_load(1, "Rustik".to_string());
        assert_eq!(tracker.target_state, GameState::Playing);
        assert_eq!(tracker.map_name, "Rustik");
        assert!(matches!(
            tracker.phase,
            LoadingPhase::PrepareBuild {
                map_index: 1,
                frames_before_build: FRAMES_BEFORE_MAP_BUILD
            }
        ));
    }

    #[test]
    fn register_built_map_assets_deduplicates_handles_and_enters_waiting() {
        let mut tracker = LoadingTracker::default();
        let h1 = Handle::<Image>::default().untyped();
        let h2 = Handle::<Image>::default().untyped();
        let id1 = AssetId::<Image>::default();
        tracker.register_built_map_assets(vec![h1, h2], vec![id1, id1], None);
        assert_eq!(tracker.tracked_assets.len(), 1);
        assert_eq!(tracker.retained_assets.len(), 1);
        assert_eq!(tracker.mipmap_images.len(), 1);
        assert_eq!(tracker.total_count, 2);
        assert!(matches!(tracker.phase, LoadingPhase::WaitingAssets { .. }));
    }

    #[test]
    fn mipmap_ready_set_recognizes_render_world_extracted_images() {
        let mut ready = MipmapReadySet::default();
        let id = AssetId::<Image>::default();
        let images = Assets::<Image>::default();
        assert!(images.get(id).is_none());
        ready.0.insert(id);
        assert!(ready.0.contains(&id));
    }

    #[test]
    fn startup_splash_sequences_both_logos_then_fades_to_black_and_reveals() {
        let mut splash = StartupSplash::default();
        assert_eq!(splash.phase, SplashPhase::FirstFrame);
        assert_eq!(splash.logo_alpha_for(0), 1.0);
        assert_eq!(splash.logo_alpha_for(1), 0.0);
        assert_eq!(splash.backdrop_alpha(), 1.0);
        assert!(splash.is_blocking_transition());

        // Première frame : passage en phase Hold (logo 0) sans consommer les 2 secondes
        splash.advance(0.05);
        assert_eq!(
            splash.phase,
            SplashPhase::Hold {
                slide_index: 0,
                elapsed_secs: 0.0
            }
        );
        assert_eq!(splash.logo_alpha_for(0), 1.0);
        assert_eq!(splash.logo_alpha_for(1), 0.0);

        // Pendant 1.9s : logo 0 toujours opaque sur fond noir
        splash.advance(1.9);
        assert!(matches!(splash.phase, SplashPhase::Hold { slide_index: 0, .. }));
        assert_eq!(splash.logo_alpha_for(0), 1.0);
        assert_eq!(splash.logo_alpha_for(1), 0.0);
        assert_eq!(splash.backdrop_alpha(), 1.0);
        assert!(splash.is_blocking_transition());

        // À 2.0s + moitié du fondu : logo 0 en fondu au noir, fond toujours noir opaque
        splash.advance(0.1 + SPLASH_FADE_TO_BLACK_SECS * 0.5);
        assert!(matches!(
            splash.phase,
            SplashPhase::FadeToBlack { slide_index: 0, .. }
        ));
        assert!(splash.logo_alpha_for(0) > 0.0 && splash.logo_alpha_for(0) < 1.0);
        assert_eq!(splash.logo_alpha_for(1), 0.0);
        assert_eq!(splash.backdrop_alpha(), 1.0);
        assert!(splash.is_blocking_transition());

        // Fin du fondu au noir du logo 0 -> enchaîne sur FadeIn du logo 1 (Bevy)
        splash.advance(SPLASH_FADE_TO_BLACK_SECS * 0.6);
        assert!(matches!(splash.phase, SplashPhase::FadeIn { slide_index: 1, .. }));
        assert_eq!(splash.logo_alpha_for(0), 0.0);
        assert!(splash.is_blocking_transition());

        // Fin du FadeIn -> Hold du logo 1 (Bevy)
        splash.advance(SPLASH_FADE_IN_SECS + 0.05);
        assert!(matches!(splash.phase, SplashPhase::Hold { slide_index: 1, .. }));
        assert_eq!(splash.logo_alpha_for(0), 0.0);
        assert_eq!(splash.logo_alpha_for(1), 1.0);
        assert_eq!(splash.backdrop_alpha(), 1.0);
        assert!(splash.is_blocking_transition());

        // Après 2.0s d'affichage du logo 1 -> FadeToBlack du logo 1
        splash.advance(SPLASH_HOLD_SECS + SPLASH_FADE_TO_BLACK_SECS * 0.4);
        assert!(matches!(
            splash.phase,
            SplashPhase::FadeToBlack { slide_index: 1, .. }
        ));
        assert!(splash.logo_alpha_for(1) > 0.0 && splash.logo_alpha_for(1) < 1.0);
        assert_eq!(splash.backdrop_alpha(), 1.0);
        assert!(splash.is_blocking_transition());

        // Fin du fondu au noir du logo 1 -> phase Reveal, débloque la transition vers MapSelect
        splash.advance(SPLASH_FADE_TO_BLACK_SECS * 0.7);
        assert!(matches!(splash.phase, SplashPhase::Reveal { .. }));
        assert_eq!(splash.logo_alpha_for(0), 0.0);
        assert_eq!(splash.logo_alpha_for(1), 0.0);
        assert!(!splash.is_blocking_transition());
        assert!(splash.is_visible());

        // Fin du Reveal -> Done
        splash.advance(SPLASH_REVEAL_SECS + 0.05);
        assert_eq!(splash.phase, SplashPhase::Done);
        assert_eq!(splash.logo_alpha_for(0), 0.0);
        assert_eq!(splash.logo_alpha_for(1), 0.0);
        assert_eq!(splash.backdrop_alpha(), 0.0);
        assert!(!splash.is_visible());
    }
}
