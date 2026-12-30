use bevy::input::mouse::MouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, PrimaryWindow, WindowMode, WindowResolution};

use crate::audio::{SoundEffect, SoundEngine};
use crate::config::{ControlsConfig, LogicalKeyState, ResolvedControls, VideoAudioConfig};
use crate::map::{ArenaMap, MapCatalog, SunLight};
use crate::weapon::{BlasterState, WeaponCatalog};

pub const PLAYER_EYE_HEIGHT: f32 = 1.65;
pub const PLAYER_CROUCH_EYE_HEIGHT: f32 = 1.05;
pub const PLAYER_RADIUS: f32 = 0.55;
pub const PLAYER_HEIGHT: f32 = 1.85;
pub const PLAYER_CROUCH_HEIGHT: f32 = 1.20;
/// S'accroupir améliore la précision de +30 % (réduit la dispersion angulaire de 30 %).
pub const PLAYER_CROUCH_ACCURACY_BONUS: f32 = 0.30;
pub const PLAYER_MAX_HP: i32 = 100;

/// Multiplicateur appliqué à la dispersion de l'arme selon l'avancement de la posture accroupie
/// (`0.0` = debout -> `1.0`, `1.0` = accroupi -> `0.70`, soit +30 % de précision).
pub fn crouch_spread_multiplier(crouch_blend: f32) -> f32 {
    1.0 - PLAYER_CROUCH_ACCURACY_BONUS * crouch_blend.clamp(0.0, 1.0)
}

#[derive(States, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GameState {
    #[default]
    Loading,
    MapSelect,
    Playing,
    Paused,
    MatchEnded,
}

/// Mode de jeu sélectionnable sur la page d'accueil.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GameMode {
    /// Mode par défaut : éliminez tous les Orcs ennemis avant la fin du chrono.
    #[default]
    BattleRoyale,
    /// Mode « Chat » (Freeze Tag) : 2 équipes (joueur + IA vs IA), figer les ennemis et réactiver ses coéquipiers.
    FreezeTag,
}

impl GameMode {
    pub fn display_name(self) -> String {
        crate::i18n::t(match self {
            Self::BattleRoyale => "gamemode.battle_royale",
            Self::FreezeTag => "gamemode.freeze_tag",
        })
    }
}

/// Mode de jeu actuellement sélectionné sur la page d'accueil.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SelectedGameMode(pub GameMode);

/// Équipe d'un combattant (utilisée notamment en mode « Chat »).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Team {
    /// Équipe du joueur (le joueur + ses coéquipiers IA).
    PlayerTeam,
    /// Équipe adverse (IA uniquement).
    #[default]
    EnemyTeam,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchOutcome {
    /// Tous les ennemis de la carte ont été éliminés avant la fin du chrono (Battle Royal).
    VictoryAllEliminated,
    /// Toute l'équipe adverse est figée simultanément (mode Chat).
    VictoryAllEnemiesFrozen,
    /// Toute l'équipe du joueur est figée simultanément (mode Chat).
    DefeatAllAlliesFrozen,
    /// Temps écoulé et l'équipe du joueur a strictement plus de points/kills que les ennemis.
    VictoryByScore,
    /// Temps écoulé et égalité parfaite au score (mode Chat).
    DrawByScore,
    /// Temps écoulé et l'équipe du joueur n'a pas plus de points/kills que les ennemis.
    DefeatByScore,
}

impl MatchOutcome {
    pub fn is_victory(self) -> bool {
        matches!(
            self,
            Self::VictoryAllEliminated | Self::VictoryAllEnemiesFrozen | Self::VictoryByScore
        )
    }

    pub fn headline(self) -> String {
        crate::i18n::t(match self {
            Self::DrawByScore => "outcome.draw",
            _ if self.is_victory() => "outcome.victory",
            _ => "outcome.defeat",
        })
    }

    pub fn reason_text(self, mode: GameMode) -> String {
        crate::i18n::t(match (mode, self) {
            (_, Self::VictoryAllEliminated) => "outcome.victory_all_eliminated",
            (_, Self::VictoryAllEnemiesFrozen) => "outcome.victory_all_enemies_frozen",
            (_, Self::DefeatAllAlliesFrozen) => "outcome.defeat_all_allies_frozen",
            (GameMode::FreezeTag, Self::VictoryByScore) => "outcome.tag_victory_by_score",
            (GameMode::FreezeTag, Self::DefeatByScore) => "outcome.tag_defeat_by_score",
            (_, Self::DrawByScore) => "outcome.draw_by_score",
            (_, Self::VictoryByScore) => "outcome.victory_by_score",
            (_, Self::DefeatByScore) => "outcome.defeat_by_score",
        })
    }
}

/// État complet de la partie en cours sur la carte choisie.
#[derive(Resource, Debug, Clone)]
pub struct MatchSession {
    pub game_mode: GameMode,
    pub map_index: usize,
    pub map_name: String,
    pub duration_secs: f32,
    pub time_remaining: f32,
    pub total_enemies: usize,
    pub enemies_remaining: usize,
    pub allies_total: usize,
    pub allies_active: usize,
    pub team_kills: u32,
    pub enemy_kills: u32,
    pub score: u32,
    pub outcome: Option<MatchOutcome>,
}

impl Default for MatchSession {
    fn default() -> Self {
        Self {
            game_mode: GameMode::BattleRoyale,
            map_index: 0,
            map_name: "Cour Chromatique".to_string(),
            duration_secs: 180.0,
            time_remaining: 180.0,
            total_enemies: 10,
            enemies_remaining: 10,
            allies_total: 1,
            allies_active: 1,
            team_kills: 0,
            enemy_kills: 0,
            score: 0,
            outcome: None,
        }
    }
}

impl MatchSession {
    pub fn format_time_remaining(&self) -> String {
        let secs = self.time_remaining.ceil().max(0.0) as u32;
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }

    pub fn format_time_elapsed(&self) -> String {
        let elapsed = (self.duration_secs - self.time_remaining)
            .round()
            .clamp(0.0, self.duration_secs) as u32;
        format!("{:02}:{:02}", elapsed / 60, elapsed % 60)
    }

    /// Règle de fin au temps (Battle Royal) : victoire si et seulement si `team_kills > enemy_kills`.
    pub fn evaluate_timeout_outcome(team_kills: u32, enemy_kills: u32) -> MatchOutcome {
        if team_kills > enemy_kills {
            MatchOutcome::VictoryByScore
        } else {
            MatchOutcome::DefeatByScore
        }
    }

    /// Règle de fin au temps en mode « Chat » : l'équipe avec le plus de points gagne (égalité possible).
    pub fn evaluate_freeze_tag_timeout_outcome(team_points: u32, enemy_points: u32) -> MatchOutcome {
        if team_points > enemy_points {
            MatchOutcome::VictoryByScore
        } else if enemy_points > team_points {
            MatchOutcome::DefeatByScore
        } else {
            MatchOutcome::DrawByScore
        }
    }
}

/// Événement demandant le chargement d'une carte et le démarrage d'une partie.
#[derive(Event, Debug, Clone, Copy)]
pub struct StartMapMatchEvent {
    pub map_index: usize,
}

/// Événement demandant le retour à l'écran de choix de carte.
#[derive(Event, Default, Debug, Clone, Copy)]
pub struct ReturnToMapSelectEvent;

#[derive(Component)]
pub struct Player {
    pub yaw: f32,
    pub pitch: f32,
    pub velocity_y: f32,
    pub knockback: Vec3,
    pub grounded: bool,
    pub is_crouching: bool,
    pub crouch_blend: f32,
    pub walk_bob: f32,
    pub horizontal_speed: f32,
    pub hp: i32,
    pub max_hp: i32,
    pub hit_flash: f32,
    pub boop_invuln_timer: f32,
    /// En mode « Chat », indique si le joueur est figé en attendant qu'un coéquipier le réactive.
    pub frozen: bool,
}

impl Player {
    pub fn current_height(&self) -> f32 {
        PLAYER_HEIGHT + (PLAYER_CROUCH_HEIGHT - PLAYER_HEIGHT) * self.crouch_blend.clamp(0.0, 1.0)
    }

    pub fn current_eye_height(&self) -> f32 {
        PLAYER_EYE_HEIGHT
            + (PLAYER_CROUCH_EYE_HEIGHT - PLAYER_EYE_HEIGHT) * self.crouch_blend.clamp(0.0, 1.0)
    }
}

#[derive(Component)]
pub struct PlayerCamera;

/// Durée de maintien de la touche d'interaction (E) pour débloquer un coéquipier en mode « Chat ».
pub const UNFREEZE_HOLD_DURATION: f32 = 3.0;
/// Distance horizontale maximale pour débloquer un coéquipier figé (en mètres).
pub const UNFREEZE_INTERACT_RANGE: f32 = 3.2;

/// État courant de l'action de déblocage d'un coéquipier figé (mode « Chat »).
#[derive(Resource, Default, Debug, Clone)]
pub struct UnfreezeProgress {
    /// Vrai lorsqu'un coéquipier figé est à portée d'interaction.
    pub in_range: bool,
    /// Vrai tant que le joueur maintient la touche d'interaction pour le débloquer.
    pub active: bool,
    /// Entité du coéquipier actuellement en cours de déblocage.
    pub target: Option<Entity>,
    /// Temps cumulé en secondes (0.0 → `UNFREEZE_HOLD_DURATION`).
    pub elapsed: f32,
}

impl UnfreezeProgress {
    pub fn reset(&mut self) {
        self.in_range = false;
        self.active = false;
        self.target = None;
        self.elapsed = 0.0;
    }

    pub fn ratio(&self) -> f32 {
        (self.elapsed / UNFREEZE_HOLD_DURATION).clamp(0.0, 1.0)
    }

    pub fn remaining_secs(&self) -> f32 {
        (UNFREEZE_HOLD_DURATION - self.elapsed).max(0.0)
    }
}

#[derive(Resource, Default)]
pub struct ToastMessage {
    pub text: String,
    pub timer: f32,
}

impl ToastMessage {
    pub fn show(&mut self, msg: impl Into<String>, duration: f32) {
        self.text = msg.into();
        self.timer = duration;
    }
}

pub fn spawn_player(
    mut commands: Commands,
    video_cfg: Res<VideoAudioConfig>,
    catalog: Res<MapCatalog>,
) {
    let initial_spawn = Vec3::from_array(catalog.current().team_spawn.position);

    commands
        .spawn((
            Transform::from_translation(initial_spawn),
            Visibility::default(),
            Player {
                yaw: 0.0,
                pitch: -0.04,
                velocity_y: 0.0,
                knockback: Vec3::ZERO,
                grounded: true,
                is_crouching: false,
                crouch_blend: 0.0,
                walk_bob: 0.0,
                horizontal_speed: 0.0,
                hp: PLAYER_MAX_HP,
                max_hp: PLAYER_MAX_HP,
                hit_flash: 0.0,
                boop_invuln_timer: 0.0,
                frozen: false,
            },
        ))
        .with_children(|parent| {
            parent.spawn((
                Camera3d::default(),
                Projection::Perspective(PerspectiveProjection {
                    fov: video_cfg.video.fov_degrees.to_radians(),
                    near: 0.05,
                    far: 900.0,
                    ..default()
                }),
                video_cfg.video.msaa.to_bevy(),
                Transform::from_xyz(0.0, PLAYER_EYE_HEIGHT, 0.0),
                PlayerCamera,
            ));
        });
}

pub fn handle_pause_and_shortcuts(
    state: Res<State<GameState>>,
    mut next_state: ResMut<NextState<GameState>>,
    (mut start_events, mut return_menu_events): (
        EventWriter<StartMapMatchEvent>,
        EventWriter<ReturnToMapSelectEvent>,
    ),
    mut catalog: ResMut<MapCatalog>,
    mut selected_mode: ResMut<SelectedGameMode>,
    (mut weapon_catalog, mut blaster): (ResMut<WeaponCatalog>, Option<ResMut<BlasterState>>),
    session: Res<MatchSession>,
    (physical_keys, logical_keys): (Res<ButtonInput<KeyCode>>, Res<LogicalKeyState>),
    (mut controls, mut controls_cfg, mut video_cfg): (
        ResMut<ResolvedControls>,
        ResMut<ControlsConfig>,
        ResMut<VideoAudioConfig>,
    ),
    sound: Res<SoundEngine>,
    mut toast: ResMut<ToastMessage>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
    mut cameras: Query<(&mut Projection, &mut Msaa), With<PlayerCamera>>,
    mut suns: Query<&mut DirectionalLight, With<SunLight>>,
) {
    let Ok(mut window) = windows.single_mut() else {
        return;
    };

    match state.get() {
        GameState::Loading => {}
        GameState::MapSelect => {
            if physical_keys.just_pressed(KeyCode::ArrowLeft) {
                selected_mode.0 = GameMode::BattleRoyale;
            }
            if physical_keys.just_pressed(KeyCode::ArrowRight) {
                selected_mode.0 = GameMode::FreezeTag;
            }
            if !catalog.maps.is_empty() {
                if physical_keys.just_pressed(KeyCode::ArrowUp) && catalog.selected_index > 0 {
                    catalog.selected_index -= 1;
                }
                if physical_keys.just_pressed(KeyCode::ArrowDown)
                    && catalog.selected_index + 1 < catalog.maps.len()
                {
                    catalog.selected_index += 1;
                }
                if physical_keys.just_pressed(KeyCode::Enter)
                    || physical_keys.just_pressed(KeyCode::Space)
                {
                    start_events.write(StartMapMatchEvent {
                        map_index: catalog.selected_index,
                    });
                }
            }
        }
        GameState::Playing => {
            if controls.just_pressed(&controls.pause, &physical_keys, &logical_keys) {
                next_state.set(GameState::Paused);
                release_cursor(&mut window);
            }
        }
        GameState::Paused => {
            if controls.just_pressed(&controls.pause, &physical_keys, &logical_keys)
                || physical_keys.just_pressed(KeyCode::Enter)
            {
                next_state.set(GameState::Playing);
                grab_cursor(&mut window);
            } else if physical_keys.just_pressed(KeyCode::Tab) {
                return_menu_events.write(ReturnToMapSelectEvent);
                release_cursor(&mut window);
            }
        }
        GameState::MatchEnded => {
            if physical_keys.just_pressed(KeyCode::Enter) {
                start_events.write(StartMapMatchEvent {
                    map_index: session.map_index,
                });
            } else if physical_keys.just_pressed(KeyCode::Tab)
                || controls.just_pressed(&controls.pause, &physical_keys, &logical_keys)
            {
                return_menu_events.write(ReturnToMapSelectEvent);
                release_cursor(&mut window);
            }
        }
    }

    // Bascule plein écran (F11 par défaut)
    if controls.just_pressed(&controls.toggle_fullscreen, &physical_keys, &logical_keys) {
        window.mode = match window.mode {
            WindowMode::Windowed => {
                WindowMode::BorderlessFullscreen(bevy::window::MonitorSelection::Current)
            }
            _ => WindowMode::Windowed,
        };
    }

    // Couper / réactiver le son (M par défaut)
    if controls.just_pressed(&controls.toggle_mute, &physical_keys, &logical_keys) {
        let muted = sound.toggle_mute();
        toast.show(
            crate::i18n::t(if muted { "toast.sound_off" } else { "toast.sound_on" }),
            2.2,
        );
    }

    // Rechargement à chaud des fichiers TOML (F5 par défaut)
    if controls.just_pressed(&controls.reload_config, &physical_keys, &logical_keys) {
        let new_controls_cfg = ControlsConfig::load_or_create();
        let new_resolved = new_controls_cfg.resolve();
        *controls_cfg = new_controls_cfg;
        *controls = new_resolved;

        let new_video_cfg = VideoAudioConfig::load_or_create();
        let (w, h) = new_video_cfg.video.resolution.dimensions();
        window.title = crate::i18n::tf(
            "window.title",
            &[("resolution", new_video_cfg.video.resolution.label())],
        );
        window.resolution = WindowResolution::new(w, h);
        window.present_mode = new_video_cfg.video.present_mode();
        window.mode = new_video_cfg.video.window_mode.to_bevy();

        for (mut proj, mut msaa) in &mut cameras {
            if let Projection::Perspective(ref mut persp) = *proj {
                persp.fov = new_video_cfg.video.fov_degrees.to_radians();
            }
            *msaa = new_video_cfg.video.msaa.to_bevy();
        }
        for mut sun in &mut suns {
            sun.shadows_enabled = new_video_cfg.video.shadows;
        }
        sound.apply_settings(&new_video_cfg.audio);
        *video_cfg = new_video_cfg;

        // Recharge aussi les catalogues de cartes (`maps/`) et d'armes (`weapons/`)
        let selected = catalog.selected_index;
        let mut reloaded_catalog = MapCatalog::load_or_create();
        reloaded_catalog.selected_index = selected.min(reloaded_catalog.maps.len() - 1);
        *catalog = reloaded_catalog;

        *weapon_catalog = WeaponCatalog::load_or_create();
        if let Some(ref mut b) = blaster {
            b.sanitize_unlocked_weapons(weapon_catalog.weapons.len());
            let idx = b.weapon_index.min(weapon_catalog.weapons.len() - 1);
            b.weapon_index = idx;
            b.reset_for_weapon(weapon_catalog.get(idx));
            b.skin_dirty = true;
        }

        toast.show(
            crate::i18n::tf(
                "toast.config_reloaded",
                &[
                    ("layout", &controls.layout_preset.display_name()),
                    ("video", video_cfg.video.resolution.label()),
                ],
            ),
            3.0,
        );
    }
}

pub fn grab_cursor(window: &mut Window) {
    window.cursor_options.grab_mode = CursorGrabMode::Locked;
    window.cursor_options.visible = false;
}

pub fn release_cursor(window: &mut Window) {
    window.cursor_options.grab_mode = CursorGrabMode::None;
    window.cursor_options.visible = true;
}

pub fn player_look(
    state: Res<State<GameState>>,
    time: Res<Time>,
    mut motion_events: EventReader<MouseMotion>,
    controls: Res<ResolvedControls>,
    weapon_catalog: Res<WeaponCatalog>,
    mut blaster: Option<ResMut<BlasterState>>,
    mut player_q: Query<(&mut Player, &mut Transform)>,
    mut camera_q: Query<&mut Transform, (With<PlayerCamera>, Without<Player>)>,
) {
    if *state.get() != GameState::Playing {
        motion_events.clear();
        return;
    }

    let mut delta = Vec2::ZERO;
    for ev in motion_events.read() {
        delta += ev.delta;
    }

    let dt = time.delta_secs().min(0.05);
    let mut recoil_pitch_step = 0.0f32;
    let mut recoil_yaw_step = 0.0f32;
    let mut ads_sens_mult = 1.0f32;

    if let Some(ref mut b) = blaster {
        let def = weapon_catalog.get(b.weapon_index);
        if def.ads.enabled {
            ads_sens_mult =
                1.0 - b.ads_blend * (1.0 - def.ads.zoom_fov_multiplier.clamp(0.45, 1.0));
        }
        if delta != Vec2::ZERO {
            b.sway_target = (b.sway_target + delta * 0.014)
                .clamp(Vec2::splat(-1.25), Vec2::splat(1.25));
        }
        if b.pending_camera_pitch_kick.abs() > 1e-6 || b.pending_camera_yaw_kick.abs() > 1e-6 {
            let consume = (24.0 * dt).clamp(0.15, 1.0);
            recoil_pitch_step = b.pending_camera_pitch_kick * consume;
            recoil_yaw_step = b.pending_camera_yaw_kick * consume;
            b.pending_camera_pitch_kick -= recoil_pitch_step;
            b.pending_camera_yaw_kick -= recoil_yaw_step;
        }
    }

    if delta == Vec2::ZERO && recoil_pitch_step == 0.0 && recoil_yaw_step == 0.0 {
        return;
    }

    let Ok((mut player, mut player_tf)) = player_q.single_mut() else {
        return;
    };
    let Ok(mut cam_tf) = camera_q.single_mut() else {
        return;
    };

    let sens = controls.mouse_sensitivity * 0.012 * ads_sens_mult;
    let y_sign = if controls.invert_y { 1.0 } else { -1.0 };

    player.yaw -= delta.x * sens - recoil_yaw_step;
    player.pitch = (player.pitch + delta.y * sens * y_sign + recoil_pitch_step).clamp(-1.42, 1.42);

    player_tf.rotation = Quat::from_rotation_y(player.yaw);
    cam_tf.rotation = Quat::from_rotation_x(player.pitch);
}

pub fn player_move(
    state: Res<State<GameState>>,
    time: Res<Time>,
    physical_keys: Res<ButtonInput<KeyCode>>,
    logical_keys: Res<LogicalKeyState>,
    controls: Res<ResolvedControls>,
    (weapon_catalog, blaster): (Res<WeaponCatalog>, Option<Res<BlasterState>>),
    arena: Res<ArenaMap>,
    sound: Res<SoundEngine>,
    mut player_q: Query<(&mut Player, &mut Transform)>,
    mut camera_q: Query<&mut Transform, (With<PlayerCamera>, Without<Player>)>,
) {
    let dt = time.delta_secs().min(0.05);
    let Ok((mut player, mut tf)) = player_q.single_mut() else {
        return;
    };

    if player.boop_invuln_timer > 0.0 {
        player.boop_invuln_timer = (player.boop_invuln_timer - dt).max(0.0);
    }
    if player.hit_flash > 0.0 {
        player.hit_flash = (player.hit_flash - dt * 3.2).max(0.0);
    }

    // Vue panoramique rotative au-dessus de l'arène pendant l'écran de sélection de carte
    if *state.get() == GameState::MapSelect {
        let angle = time.elapsed_secs() * 0.22;
        let radius = (arena.half_size * 0.82).max(20.0);
        let cam_orbit = Vec3::new(angle.cos() * radius, 15.5, angle.sin() * radius);
        let look_tf = Transform::from_translation(cam_orbit).looking_at(Vec3::new(0.0, 1.8, 0.0), Vec3::Y);
        tf.translation = look_tf.translation;
        tf.rotation = look_tf.rotation;
        if let Ok(mut cam_tf) = camera_q.single_mut() {
            cam_tf.translation = Vec3::ZERO;
            cam_tf.rotation = Quat::IDENTITY;
        }
        return;
    }

    if *state.get() != GameState::Playing {
        return;
    }

    if player.frozen {
        player.horizontal_speed = 0.0;
        player.velocity_y = 0.0;
        player.knockback = Vec3::ZERO;
        return;
    }

    let mut input = Vec2::ZERO;
    if controls.moving_forward(&physical_keys, &logical_keys) {
        input.y += 1.0;
    }
    if controls.moving_backward(&physical_keys, &logical_keys) {
        input.y -= 1.0;
    }
    if controls.moving_right(&physical_keys, &logical_keys) {
        input.x += 1.0;
    }
    if controls.moving_left(&physical_keys, &logical_keys) {
        input.x -= 1.0;
    }

    let forward = Vec3::new(-player.yaw.sin(), 0.0, -player.yaw.cos());
    let right = Vec3::new(player.yaw.cos(), 0.0, -player.yaw.sin());

    let (ads_blend, ads_move_mult) = blaster
        .as_ref()
        .map(|b| {
            let def = weapon_catalog.get(b.weapon_index);
            if def.ads.enabled {
                (b.ads_blend, def.ads.move_speed_multiplier.clamp(0.4, 1.0))
            } else {
                (0.0, 1.0)
            }
        })
        .unwrap_or((0.0, 1.0));

    let wants_crouch = controls.pressed(&controls.crouch, &physical_keys, &logical_keys);
    player.is_crouching = wants_crouch;
    let crouch_target = if player.is_crouching { 1.0 } else { 0.0 };
    let crouch_speed = 11.0;
    if player.crouch_blend < crouch_target {
        player.crouch_blend = (player.crouch_blend + dt * crouch_speed).min(crouch_target);
    } else if player.crouch_blend > crouch_target {
        player.crouch_blend = (player.crouch_blend - dt * crouch_speed).max(crouch_target);
    }

    let move_dir = (forward * input.y + right * input.x).normalize_or_zero();
    let sprinting = !player.is_crouching
        && ads_blend < 0.15
        && controls.pressed(&controls.sprint, &physical_keys, &logical_keys);
    let base_speed = if sprinting {
        12.6
    } else {
        8.6 + (4.8 - 8.6) * player.crouch_blend
    };
    let speed = base_speed * (1.0 - ads_blend * (1.0 - ads_move_mult));

    let mut next_pos = tf.translation + (move_dir * speed + player.knockback) * dt;
    player.knockback *= (1.0 - 7.0 * dt).max(0.0);

    if player.grounded && controls.just_pressed(&controls.jump, &physical_keys, &logical_keys) {
        player.velocity_y = 8.4;
        player.grounded = false;
        sound.play(SoundEffect::Jump);
    }

    player.velocity_y -= 21.5 * dt;
    next_pos.y += player.velocity_y * dt;

    next_pos =
        arena.resolve_horizontal_circle(next_pos, PLAYER_RADIUS, next_pos.y, player.current_height());

    let ground_y =
        arena.ground_height_under(next_pos.x, next_pos.z, PLAYER_RADIUS, tf.translation.y);
    if next_pos.y <= ground_y {
        next_pos.y = ground_y;
        player.velocity_y = 0.0;
        player.grounded = true;
    } else {
        player.grounded = false;
    }

    let moved_xz =
        Vec2::new(next_pos.x - tf.translation.x, next_pos.z - tf.translation.z).length();
    player.horizontal_speed = moved_xz / dt.max(0.0001);
    tf.translation = next_pos;

    if let Ok(mut cam_tf) = camera_q.single_mut() {
        let eye_height = player.current_eye_height();
        if player.grounded && player.horizontal_speed > 0.6 {
            player.walk_bob += dt * (7.5 + player.horizontal_speed * 0.45);
            let bob_amp =
                0.055 * (1.0 - 0.80 * ads_blend) * (1.0 - 0.35 * player.crouch_blend);
            let target_y = eye_height + player.walk_bob.sin().abs() * bob_amp;
            cam_tf.translation.y = cam_tf.translation.y.lerp(target_y, (18.0 * dt).min(1.0));
        } else {
            cam_tf.translation.y = cam_tf
                .translation
                .y
                .lerp(eye_height, (14.0 * dt).min(1.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_wins_only_when_team_has_strictly_more_kills() {
        assert_eq!(
            MatchSession::evaluate_timeout_outcome(5, 3),
            MatchOutcome::VictoryByScore
        );
        assert_eq!(
            MatchSession::evaluate_timeout_outcome(4, 4),
            MatchOutcome::DefeatByScore
        );
        assert_eq!(
            MatchSession::evaluate_timeout_outcome(2, 6),
            MatchOutcome::DefeatByScore
        );
    }

    #[test]
    fn default_game_mode_is_battle_royale_and_freeze_tag_timeout_compares_points() {
        assert_eq!(SelectedGameMode::default().0, GameMode::BattleRoyale);
        assert_eq!(
            MatchSession::evaluate_freeze_tag_timeout_outcome(7, 4),
            MatchOutcome::VictoryByScore
        );
        assert_eq!(
            MatchSession::evaluate_freeze_tag_timeout_outcome(3, 6),
            MatchOutcome::DefeatByScore
        );
        assert_eq!(
            MatchSession::evaluate_freeze_tag_timeout_outcome(5, 5),
            MatchOutcome::DrawByScore
        );
    }

    #[test]
    fn crouch_improves_accuracy_by_thirty_percent_and_lowers_camera() {
        assert!((crouch_spread_multiplier(0.0) - 1.0).abs() < 1e-6);
        assert!((crouch_spread_multiplier(1.0) - 0.70).abs() < 1e-6);
        assert!((crouch_spread_multiplier(0.5) - 0.85).abs() < 1e-6);

        let mut player = Player {
            yaw: 0.0,
            pitch: 0.0,
            velocity_y: 0.0,
            knockback: Vec3::ZERO,
            grounded: true,
            is_crouching: false,
            crouch_blend: 0.0,
            walk_bob: 0.0,
            horizontal_speed: 0.0,
            hp: PLAYER_MAX_HP,
            max_hp: PLAYER_MAX_HP,
            hit_flash: 0.0,
            boop_invuln_timer: 0.0,
            frozen: false,
        };
        assert!((player.current_eye_height() - PLAYER_EYE_HEIGHT).abs() < 1e-6);
        assert!((player.current_height() - PLAYER_HEIGHT).abs() < 1e-6);

        player.is_crouching = true;
        player.crouch_blend = 1.0;
        assert!((player.current_eye_height() - PLAYER_CROUCH_EYE_HEIGHT).abs() < 1e-6);
        assert!((player.current_height() - PLAYER_CROUCH_HEIGHT).abs() < 1e-6);
        assert!(player.current_eye_height() < PLAYER_EYE_HEIGHT);
        assert!(player.current_height() < PLAYER_HEIGHT);
    }
}
