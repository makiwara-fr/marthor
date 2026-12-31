use std::collections::HashMap;

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use rand::Rng;

use crate::alpine_scenery::{ProceduralSceneryCache, apply_map_sky_and_atmosphere};
use crate::audio::{SoundEffect, SoundEngine};
use crate::config::{LogicalKeyState, ResolvedControls};
use crate::effects::{
    CHROMA_PALETTE, EffectAssets, PaintSplatter, spawn_arrival_sparkles, spawn_colorful_explosion,
    spawn_paint_burst, spawn_paint_splatter,
};
use crate::loader::{BuildMapMatchEvent, LoadingTracker, PreloadedWeaponAssets};
use crate::loot::{
    LootAssets, LootDropKind, LootDropProbabilities, LootItem, spawn_guaranteed_enemy_loot,
    try_spawn_enemy_loot,
};
use crate::map::{ArenaMap, MapCatalog, MapEntity, SunLight, spawn_map_environment};
use crate::player::{
    GameMode, GameState, MatchOutcome, MatchSession, PLAYER_EYE_HEIGHT, PLAYER_MAX_HP,
    PLAYER_RADIUS, Player, PlayerCamera, ReturnToMapSelectEvent, SelectedGameMode, Team,
    ToastMessage, UNFREEZE_HOLD_DURATION, UNFREEZE_INTERACT_RANGE, UnfreezeProgress,
    release_cursor,
};
use crate::weapon::{BlasterState, ChromaProjectile, HitZone, WeaponCatalog};

pub const ENEMY_MAX_HP: f32 = 100.0;
const ENEMY_RADIUS: f32 = 0.72;
const ENEMY_HEIGHT: f32 = 2.15;
const ORC_MODEL_SCALE: f32 = 1.18;
const ORC_SHOT_DAMAGE: i32 = 12;
const ORC_MELEE_DAMAGE: i32 = 10;
const ORC_FIRE_RANGE: f32 = 28.0;
const ORC_DETECT_RANGE: f32 = 27.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrcGender {
    Male,
    Female,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrcOutfit {
    /// Tunique / corset de villageois, pantalon et bottes en cuir.
    Peasant,
    /// Tenue complète de rôdeur (veste, épaulière, brassards, ceintures, bottes) cheveux visibles.
    Ranger,
    /// Tenue complète de rôdeur avec capuche rabattue.
    RangerHooded,
}

#[derive(Resource)]
pub struct EnemyAssets {
    pub male_scene: Handle<Scene>,
    pub female_scene: Handle<Scene>,
    pub blaster_scene: Handle<Scene>,
    pub prism_mesh: Handle<Mesh>,
    pub ring_mesh: Handle<Mesh>,
    pub orc_shot_mesh: Handle<Mesh>,
    pub male_anim_graph: Handle<AnimationGraph>,
    pub male_sprint_node: AnimationNodeIndex,
    pub male_jog_node: AnimationNodeIndex,
    pub female_anim_graph: Handle<AnimationGraph>,
    pub female_sprint_node: AnimationNodeIndex,
    pub female_jog_node: AnimationNodeIndex,
    pub male_skin_variants: [Option<Handle<Image>>; 3],
    pub female_skin_variants: [Option<Handle<Image>>; 3],
    pub peasant_outfit_variants: [Option<Handle<Image>>; 3],
    pub ranger_outfit_variants: [Option<Handle<Image>>; 3],
    pub orb_mesh: Handle<Mesh>,
}

impl EnemyAssets {
    /// Retourne tous les handles d'assets externes (modèles 3D + textures) utilisés par les Orcs.
    pub fn tracked_handles(&self) -> Vec<UntypedHandle> {
        let mut handles = vec![
            self.male_scene.clone().untyped(),
            self.female_scene.clone().untyped(),
            self.blaster_scene.clone().untyped(),
        ];
        for h in self
            .male_skin_variants
            .iter()
            .chain(self.female_skin_variants.iter())
            .chain(self.peasant_outfit_variants.iter())
            .chain(self.ranger_outfit_variants.iter())
            .flatten()
        {
            handles.push(h.clone().untyped());
        }
        handles
    }
}

#[derive(Component)]
pub struct EnemyOrc {
    pub team: Team,
    pub frozen: bool,
    pub unfreeze_grace: f32,
    /// Temps cumulé (en secondes) à proximité d'un coéquipier figé pour le débloquer (mode « Chat »).
    pub rescue_timer: f32,
    pub gender: OrcGender,
    pub outfit: OrcOutfit,
    pub color_variant: usize,
    pub outfit_color_variant: usize,
    pub fast_runner: bool,
    pub home_pos: Vec3,
    pub patrol_phase: f32,
    pub alerted: bool,
    pub hp: f32,
    pub max_hp: f32,
    pub speed: f32,
    pub hit_bounce: f32,
    pub spawn_scale_t: f32,
    pub hop_timer: f32,
    pub velocity_y: f32,
    pub boop_cooldown: f32,
    pub strafe_sign: f32,
    pub shoot_timer: f32,
    pub blaster_color_index: usize,
}

#[derive(Component)]
pub struct EnemyHealthOrb {
    pub material: Handle<StandardMaterial>,
}

/// Conserve les matériaux normal et « figé bleuté » d'une maille d'Orc afin de basculer
/// instantanément son apparence en mode « Chat » lorsqu'il est figé ou réactivé.
#[derive(Component)]
pub struct OrcFreezeMaterial {
    pub orc_entity: Entity,
    pub normal: Handle<StandardMaterial>,
    pub frozen: Handle<StandardMaterial>,
    pub applied_frozen: bool,
}

#[derive(Component)]
pub struct OrcAnimAttached;

#[derive(Component)]
pub struct OrcSkinApplied;

#[derive(Component)]
pub struct OrcWeaponAttached;

#[derive(Component)]
pub struct OrcWeaponPrism;

/// Références directes vers les os animés du squelette glTF d'un Orc pour construire
/// ses hitboxes 3D en temps réel (tête, corps, bras/mains et jambes/pieds).
#[derive(Component, Debug, Clone, Copy)]
pub struct OrcHitboxBones {
    pub head: Entity,
    pub neck: Entity,
    pub pelvis: Entity,
    pub upperarm_l: Entity,
    pub lowerarm_l: Entity,
    pub hand_l: Entity,
    pub upperarm_r: Entity,
    pub lowerarm_r: Entity,
    pub hand_r: Entity,
    pub thigh_l: Entity,
    pub calf_l: Entity,
    pub foot_l: Entity,
    pub ball_l: Entity,
    pub thigh_r: Entity,
    pub calf_r: Entity,
    pub foot_r: Entity,
    pub ball_r: Entity,
}

/// Capsule 3D définie par son segment axial `[p0, p1]` et son rayon `radius`.
#[derive(Debug, Clone, Copy)]
pub struct HitCapsule {
    pub p0: Vec3,
    pub p1: Vec3,
    pub radius: f32,
}

/// Ensemble complet des volumes d'impact anatomiques d'un Orc dans le repère monde.
#[derive(Debug, Clone, Copy)]
pub struct OrcHitboxRig {
    pub scale: f32,
    pub head: HitCapsule,
    pub neck_origin: Vec3,
    pub head_up: Vec3,
    pub body: HitCapsule,
    pub hips_cutoff: Vec3,
    pub spine_up: Vec3,
    pub other: [HitCapsule; 10],
}

/// Résultat géométrique d'un impact de projectile sur un Orc.
#[derive(Debug, Clone, Copy)]
pub struct OrcProjectileHit {
    pub zone: HitZone,
    pub impact_pos: Vec3,
    pub distance_along_shot: f32,
}

/// Repère 3D placé exactement au bout du canon du fusil porté par un Orc.
#[derive(Component)]
pub struct OrcMuzzleAnchor {
    pub orc_entity: Entity,
}

/// Projectile coloré tiré par le fusil d'un Orc (ennemi ou allié IA en mode « Chat »).
#[derive(Component)]
pub struct OrcProjectile {
    pub team: Team,
    pub shooter: Entity,
    pub velocity: Vec3,
    pub age: f32,
    pub max_lifetime: f32,
    pub color_index: usize,
    pub damage: i32,
}

pub fn setup_enemy_assets(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut graphs: ResMut<Assets<AnimationGraph>>,
) {
    let male_scene: Handle<Scene> =
        asset_server.load(GltfAssetLabel::Scene(0).from_asset("models/orc_male.glb"));
    let female_scene: Handle<Scene> =
        asset_server.load(GltfAssetLabel::Scene(0).from_asset("models/orc_female.glb"));
    let blaster_scene: Handle<Scene> =
        asset_server.load(GltfAssetLabel::Scene(0).from_asset("models/whimsical_blaster.glb"));

    let mut male_graph = AnimationGraph::new();
    let male_sprint_node = male_graph.add_clip(
        asset_server.load(GltfAssetLabel::Animation(0).from_asset("models/orc_male.glb")),
        1.0,
        male_graph.root,
    );
    let male_jog_node = male_graph.add_clip(
        asset_server.load(GltfAssetLabel::Animation(1).from_asset("models/orc_male.glb")),
        1.0,
        male_graph.root,
    );

    let mut female_graph = AnimationGraph::new();
    let female_sprint_node = female_graph.add_clip(
        asset_server.load(GltfAssetLabel::Animation(0).from_asset("models/orc_female.glb")),
        1.0,
        female_graph.root,
    );
    let female_jog_node = female_graph.add_clip(
        asset_server.load(GltfAssetLabel::Animation(1).from_asset("models/orc_female.glb")),
        1.0,
        female_graph.root,
    );

    commands.insert_resource(EnemyAssets {
        male_scene,
        female_scene,
        blaster_scene,
        prism_mesh: meshes.add(Sphere::new(0.055).mesh().ico(0).unwrap()),
        ring_mesh: meshes.add(Torus::new(0.024, 0.052)),
        orc_shot_mesh: meshes.add(Sphere::new(0.24).mesh().ico(2).unwrap()),
        male_anim_graph: graphs.add(male_graph),
        male_sprint_node,
        male_jog_node,
        female_anim_graph: graphs.add(female_graph),
        female_sprint_node,
        female_jog_node,
        male_skin_variants: [
            None,
            Some(asset_server.load("textures/orc/orc_male_v2.png")),
            Some(asset_server.load("textures/orc/orc_male_v3.png")),
        ],
        female_skin_variants: [
            None,
            Some(asset_server.load("textures/orc/orc_female_v2.png")),
            Some(asset_server.load("textures/orc/orc_female_v3.png")),
        ],
        peasant_outfit_variants: [
            None,
            Some(asset_server.load("textures/orc/peasant_v2.png")),
            Some(asset_server.load("textures/orc/peasant_v3.png")),
        ],
        ranger_outfit_variants: [
            None,
            Some(asset_server.load("textures/orc/ranger_v2.png")),
            Some(asset_server.load("textures/orc/ranger_v3.png")),
        ],
        orb_mesh: meshes.add(Sphere::new(0.24).mesh().ico(2).unwrap()),
    });
}

/// Construit l'environnement 3D de la carte sélectionnée (déclenché par le loader),
/// place le joueur au point de respawn de son équipe, répartit aléatoirement les ennemis
/// et confie le suivi des assets graphiques au `LoadingTracker`.
pub fn handle_start_map_match(
    mut commands: Commands,
    mut build_events: EventReader<BuildMapMatchEvent>,
    mut loading: ResMut<LoadingTracker>,
    mut catalog: ResMut<MapCatalog>,
    selected_mode: Option<Res<SelectedGameMode>>,
    (mut session, mut blaster, weapon_catalog, preloaded_weapons): (
        ResMut<MatchSession>,
        Option<ResMut<BlasterState>>,
        Res<WeaponCatalog>,
        Option<Res<PreloadedWeaponAssets>>,
    ),
    (enemy_assets, effect_assets, asset_server): (
        Option<Res<EnemyAssets>>,
        Res<EffectAssets>,
        Res<AssetServer>,
    ),
    (mut meshes, mut materials, mut images, mut scenery_cache): (
        ResMut<Assets<Mesh>>,
        ResMut<Assets<StandardMaterial>>,
        ResMut<Assets<Image>>,
        ResMut<ProceduralSceneryCache>,
    ),
    mut player_q: Query<(&mut Player, &mut Transform), (Without<PlayerCamera>, Without<SunLight>)>,
    (mut cam_q, mut cam_entities_q, mut suns_q): (
        Query<&mut Transform, (With<PlayerCamera>, Without<SunLight>)>,
        Query<Entity, With<PlayerCamera>>,
        Query<(&mut DirectionalLight, &mut Transform), With<SunLight>>,
    ),
    cleanup_q: Query<
        Entity,
        Or<(
            With<MapEntity>,
            With<EnemyOrc>,
            With<OrcProjectile>,
            With<ChromaProjectile>,
        )>,
    >,
) {
    let Some(ev) = build_events.read().last().copied() else {
        return;
    };
    let Some(assets) = enemy_assets else {
        return;
    };
    if catalog.maps.is_empty() {
        return;
    }

    let map_idx = ev.map_index.min(catalog.maps.len() - 1);
    catalog.selected_index = map_idx;
    let map_def = catalog.maps[map_idx].clone();

    // 1. Nettoyage complet de la carte précédente et des entités actives
    for e in &cleanup_q {
        commands.entity(e).despawn();
    }

    // 2. Construction de l'environnement 3D de la carte choisie + ciel atmosphérique
    let new_arena = spawn_map_environment(
        &mut commands,
        &mut meshes,
        &mut materials,
        &mut images,
        &mut scenery_cache,
        &asset_server,
        &map_def,
    );
    apply_map_sky_and_atmosphere(
        &mut commands,
        &mut meshes,
        &mut materials,
        &mut images,
        &mut scenery_cache,
        map_def.environment.sky.as_ref(),
        &mut suns_q,
        &mut cam_entities_q,
    );

    // 3. Positionnement du joueur au point de respawn de l'équipe
    if let Ok((mut player, mut tf)) = player_q.single_mut() {
        player.hp = PLAYER_MAX_HP;
        player.hit_flash = 0.0;
        player.boop_invuln_timer = 1.5;
        player.yaw = new_arena.team_spawn_yaw;
        player.pitch = -0.04;
        player.velocity_y = 0.0;
        player.knockback = Vec3::ZERO;
        player.grounded = true;
        player.is_crouching = false;
        player.crouch_blend = 0.0;
        player.frozen = false;
        tf.translation = new_arena.team_spawn_pos;
        tf.rotation = Quat::from_rotation_y(new_arena.team_spawn_yaw);
    }
    if let Ok(mut cam_tf) = cam_q.single_mut() {
        cam_tf.translation = Vec3::new(0.0, PLAYER_EYE_HEIGHT, 0.0);
        cam_tf.rotation = Quat::from_rotation_x(-0.04);
    }

    if let Some(ref mut b) = blaster {
        b.reset_inventory_to_starter(&weapon_catalog);
    }

    // 4. Répartition des combattants selon le mode de jeu sélectionné
    let game_mode = selected_mode.map(|m| m.0).unwrap_or_default();
    let mut rng = rand::thread_rng();
    let mut chosen_spawns = map_def.choose_random_enemy_spawns(&mut rng);
    let outfit_cycle_offset: usize = rng.gen_range(0..3);

    let (spawn_plan, allies_total, enemies_total): (Vec<(Team, Vec3)>, usize, usize) =
        match game_mode {
            GameMode::BattleRoyale => {
                let count = chosen_spawns.len();
                let plan = chosen_spawns
                    .into_iter()
                    .map(|p| (Team::EnemyTeam, p))
                    .collect();
                (plan, 1, count)
            }
            GameMode::FreezeTag => {
                // Deux équipes équilibrées : joueur + IA alliées vs IA adverses
                let total_participants = (chosen_spawns.len() + 1).max(2);
                let team_size = total_participants / 2;
                let ally_ai_count = team_size.saturating_sub(1);
                let enemy_ai_count = team_size;

                // Les adversaires apparaissent sur les spawns les plus éloignés du joueur
                chosen_spawns.sort_by(|a, b| {
                    let da = a.distance_squared(new_arena.team_spawn_pos);
                    let db = b.distance_squared(new_arena.team_spawn_pos);
                    db.partial_cmp(&da).unwrap_or(std::cmp::Ordering::Equal)
                });

                let mut plan = Vec::with_capacity(ally_ai_count + enemy_ai_count);
                for raw_pos in chosen_spawns.into_iter().take(enemy_ai_count) {
                    plan.push((Team::EnemyTeam, raw_pos));
                }

                // Les IA alliées apparaissent en formation autour du point de spawn d'équipe
                let forward_yaw = new_arena.team_spawn_yaw;
                let base_forward = Vec3::new(-forward_yaw.sin(), 0.0, -forward_yaw.cos());
                let base_right = Vec3::new(forward_yaw.cos(), 0.0, -forward_yaw.sin());
                for idx in 0..ally_ai_count {
                    let frac = if ally_ai_count <= 1 {
                        0.0
                    } else {
                        (idx as f32 / (ally_ai_count - 1) as f32) * 2.0 - 1.0
                    };
                    let lateral = frac * (2.6 + (idx % 3) as f32 * 1.4);
                    let depth = 2.4 + (idx / 3) as f32 * 2.2;
                    let raw_ally =
                        new_arena.team_spawn_pos + base_right * lateral + base_forward * depth;
                    plan.push((Team::PlayerTeam, raw_ally));
                }

                (plan, team_size, enemy_ai_count)
            }
        };

    for (i, (team, raw_pos)) in spawn_plan.into_iter().enumerate() {
        let pos = new_arena.resolve_horizontal_circle(raw_pos, ENEMY_RADIUS, 0.0, ENEMY_HEIGHT);

        let orb_color = match (game_mode, team) {
            (GameMode::FreezeTag, Team::PlayerTeam) => Color::srgb(0.22, 0.96, 0.52),
            (GameMode::FreezeTag, Team::EnemyTeam) => Color::srgb(1.0, 0.28, 0.24),
            (GameMode::BattleRoyale, _) => Color::srgb(0.28, 0.96, 0.56),
        };
        let lin = orb_color.to_linear();
        let orb_mat = materials.add(StandardMaterial {
            base_color: orb_color,
            emissive: LinearRgba::new(lin.red * 2.0, lin.green * 2.0, lin.blue * 2.0, 1.0),
            perceptual_roughness: 0.2,
            ..default()
        });

        let gender = if i % 2 == 0 {
            OrcGender::Male
        } else {
            OrcGender::Female
        };
        let outfit = match (i / 2 + i + outfit_cycle_offset) % 3 {
            0 => OrcOutfit::Peasant,
            1 => OrcOutfit::Ranger,
            _ => OrcOutfit::RangerHooded,
        };
        let color_variant = rng.gen_range(0..3);
        let outfit_color_variant = rng.gen_range(0..3);
        let speed = 4.1 + rng.gen_range(-0.3..0.6);
        let fast_runner = speed >= 4.45;
        let scene = match gender {
            OrcGender::Male => assets.male_scene.clone(),
            OrcGender::Female => assets.female_scene.clone(),
        };

        let look_target = match team {
            Team::EnemyTeam => new_arena.team_spawn_pos,
            Team::PlayerTeam => Vec3::ZERO,
        };
        let to_target = (look_target - pos).with_y(0.0).normalize_or_zero();
        let init_rot = if to_target.length_squared() > 0.01 {
            Transform::default().looking_to(to_target, Vec3::Y).rotation
        } else {
            Quat::IDENTITY
        };

        commands
            .spawn((
                Transform::from_translation(pos)
                    .with_rotation(init_rot)
                    .with_scale(Vec3::splat(0.05)),
                Visibility::default(),
                EnemyOrc {
                    team,
                    frozen: false,
                    unfreeze_grace: 0.0,
                    rescue_timer: 0.0,
                    gender,
                    outfit,
                    color_variant,
                    outfit_color_variant,
                    fast_runner,
                    home_pos: pos,
                    patrol_phase: rng.gen_range(0.0..std::f32::consts::TAU),
                    alerted: game_mode == GameMode::FreezeTag,
                    hp: ENEMY_MAX_HP,
                    max_hp: ENEMY_MAX_HP,
                    speed,
                    hit_bounce: 0.0,
                    spawn_scale_t: 0.0,
                    hop_timer: rng.gen_range(1.6..4.0),
                    velocity_y: 0.0,
                    boop_cooldown: 0.0,
                    strafe_sign: if i % 2 == 0 { 1.0 } else { -1.0 },
                    shoot_timer: rng.gen_range(0.8..2.2),
                    blaster_color_index: i % CHROMA_PALETTE.len(),
                },
            ))
            .with_children(|parent| {
                parent.spawn((
                    SceneRoot(scene),
                    Transform::from_xyz(0.0, 0.0, 0.0)
                        .with_rotation(Quat::from_rotation_y(std::f32::consts::PI))
                        .with_scale(Vec3::splat(ORC_MODEL_SCALE)),
                ));

                parent.spawn((
                    Mesh3d(assets.orb_mesh.clone()),
                    MeshMaterial3d(orb_mat.clone()),
                    Transform::from_xyz(0.0, ENEMY_HEIGHT + 0.32, 0.0),
                    EnemyHealthOrb { material: orb_mat },
                ));
            });

        spawn_arrival_sparkles(&mut commands, &effect_assets, pos + Vec3::Y * 0.4);
    }

    // 5. Initialisation de la session de jeu (chrono + compteurs)
    *session = MatchSession {
        game_mode,
        map_index: map_idx,
        map_name: map_def.display_name(),
        duration_secs: map_def.duration_secs,
        time_remaining: map_def.duration_secs,
        total_enemies: enemies_total,
        enemies_remaining: enemies_total,
        allies_total,
        allies_active: allies_total,
        team_kills: 0,
        enemy_kills: 0,
        score: 0,
        outcome: None,
    };

    let mut tracked_handles = new_arena.tracked_assets.clone();
    tracked_handles.extend(assets.tracked_handles());
    if let Some(preloaded) = preloaded_weapons {
        tracked_handles.extend(preloaded.tracked_handles());
    }
    let mipmap_images = new_arena.mipmap_images.clone();

    commands.insert_resource(new_arena);

    let toast_msg = match game_mode {
        GameMode::BattleRoyale => crate::i18n::tf(
            "toast.map_started",
            &[
                ("map", &map_def.display_name()),
                ("enemies", &enemies_total.to_string()),
                ("duration", &map_def.formatted_duration()),
            ],
        ),
        GameMode::FreezeTag => crate::i18n::tf(
            "toast.map_started_tag",
            &[
                ("map", &map_def.display_name()),
                ("team_size", &allies_total.to_string()),
                ("duration", &map_def.formatted_duration()),
            ],
        ),
    };
    loading.register_built_map_assets(tracked_handles, mipmap_images, Some((toast_msg, 3.2)));
}

/// Retourne proprement à l'écran de sélection de carte.
pub fn handle_return_to_map_select(
    mut commands: Commands,
    mut events: EventReader<ReturnToMapSelectEvent>,
    mut next_state: ResMut<NextState<GameState>>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
    enemies: Query<Entity, With<EnemyOrc>>,
    orc_shots: Query<Entity, With<OrcProjectile>>,
    player_shots: Query<Entity, With<ChromaProjectile>>,
    splatters: Query<Entity, With<PaintSplatter>>,
    loot_items: Query<Entity, With<LootItem>>,
) {
    if events.is_empty() {
        return;
    }
    events.clear();

    for e in &enemies {
        commands.entity(e).despawn();
    }
    for e in &orc_shots {
        commands.entity(e).despawn();
    }
    for e in &player_shots {
        commands.entity(e).despawn();
    }
    for e in &splatters {
        commands.entity(e).despawn();
    }
    for e in &loot_items {
        commands.entity(e).despawn();
    }

    if let Ok(mut window) = windows.single_mut() {
        release_cursor(&mut window);
    }
    next_state.set(GameState::MapSelect);
}

/// Vérifie les conditions de victoire / fin de partie :
/// - En Battle Royal : victoire immédiate lorsque tous les ennemis sont éliminés, ou au temps.
/// - En mode « Chat » : arrêt si toute une équipe est figée, ou au temps (l'équipe avec le plus de points gagne).
pub fn evaluate_match_rules(
    state: Res<State<GameState>>,
    mut next_state: ResMut<NextState<GameState>>,
    time: Res<Time>,
    mut session: ResMut<MatchSession>,
    sound: Res<SoundEngine>,
    player_q: Query<&Player>,
    orcs_q: Query<&EnemyOrc>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
) {
    if *state.get() != GameState::Playing {
        return;
    }

    match session.game_mode {
        GameMode::BattleRoyale => {
            if session.total_enemies > 0 && session.enemies_remaining == 0 {
                session.outcome = Some(MatchOutcome::VictoryAllEliminated);
                sound.play(SoundEffect::WaveFanfare);
                if let Ok(mut window) = windows.single_mut() {
                    release_cursor(&mut window);
                }
                next_state.set(GameState::MatchEnded);
                return;
            }
        }
        GameMode::FreezeTag => {
            let player_active = player_q
                .single()
                .map(|p| usize::from(!p.frozen))
                .unwrap_or(0);
            let mut allies_active = player_active;
            let mut enemies_active = 0usize;
            for orc in &orcs_q {
                if !orc.frozen {
                    match orc.team {
                        Team::PlayerTeam => allies_active += 1,
                        Team::EnemyTeam => enemies_active += 1,
                    }
                }
            }
            session.allies_active = allies_active;
            session.enemies_remaining = enemies_active;

            if session.total_enemies > 0 && session.enemies_remaining == 0 {
                session.outcome = Some(MatchOutcome::VictoryAllEnemiesFrozen);
                sound.play(SoundEffect::WaveFanfare);
                if let Ok(mut window) = windows.single_mut() {
                    release_cursor(&mut window);
                }
                next_state.set(GameState::MatchEnded);
                return;
            }

            if session.allies_total > 0 && session.allies_active == 0 {
                session.outcome = Some(MatchOutcome::DefeatAllAlliesFrozen);
                sound.play(SoundEffect::GameOverChime);
                if let Ok(mut window) = windows.single_mut() {
                    release_cursor(&mut window);
                }
                next_state.set(GameState::MatchEnded);
                return;
            }
        }
    }

    session.time_remaining = (session.time_remaining - time.delta_secs()).max(0.0);
    if session.time_remaining <= 0.0 {
        let outcome = match session.game_mode {
            GameMode::BattleRoyale => {
                MatchSession::evaluate_timeout_outcome(session.team_kills, session.enemy_kills)
            }
            GameMode::FreezeTag => MatchSession::evaluate_freeze_tag_timeout_outcome(
                session.team_kills,
                session.enemy_kills,
            ),
        };
        if outcome.is_victory() {
            sound.play(SoundEffect::WaveFanfare);
        } else {
            sound.play(SoundEffect::GameOverChime);
        }
        session.outcome = Some(outcome);
        if let Ok(mut window) = windows.single_mut() {
            release_cursor(&mut window);
        }
        next_state.set(GameState::MatchEnded);
    }
}

fn find_ancestor_orc_entity(
    mut current: Entity,
    parents: &Query<&ChildOf>,
    orcs: &Query<&EnemyOrc>,
) -> Option<Entity> {
    // Les os des mains sont à ~12 niveaux sous l'entité Orc (SceneRoot + racine glTF + armature) :
    // la limite doit rester confortablement au-dessus de la profondeur réelle du squelette.
    for _ in 0..32 {
        if orcs.contains(current) {
            return Some(current);
        }
        let Ok(child_of) = parents.get(current) else {
            return None;
        };
        current = child_of.parent();
    }
    None
}

pub fn attach_orc_animations(
    mut commands: Commands,
    enemy_assets: Option<Res<EnemyAssets>>,
    parents: Query<&ChildOf>,
    orcs: Query<&EnemyOrc>,
    mut players: Query<(Entity, &mut AnimationPlayer), Without<OrcAnimAttached>>,
) {
    let Some(assets) = enemy_assets else {
        return;
    };
    for (entity, mut anim_player) in &mut players {
        let Some(orc_entity) = find_ancestor_orc_entity(entity, &parents, &orcs) else {
            continue;
        };
        let Ok(orc) = orcs.get(orc_entity) else {
            continue;
        };
        let (graph, node) = match (orc.gender, orc.fast_runner) {
            (OrcGender::Male, true) => (assets.male_anim_graph.clone(), assets.male_sprint_node),
            (OrcGender::Male, false) => (assets.male_anim_graph.clone(), assets.male_jog_node),
            (OrcGender::Female, true) => {
                (assets.female_anim_graph.clone(), assets.female_sprint_node)
            }
            (OrcGender::Female, false) => (assets.female_anim_graph.clone(), assets.female_jog_node),
        };
        commands
            .entity(entity)
            .insert((AnimationGraphHandle(graph), OrcAnimAttached));
        anim_player.play(node).repeat();
    }
}

pub fn attach_orc_weapons(
    mut commands: Commands,
    enemy_assets: Option<Res<EnemyAssets>>,
    effect_assets: Res<EffectAssets>,
    parents: Query<&ChildOf>,
    orcs: Query<&EnemyOrc>,
    bones: Query<(Entity, &Name), Without<OrcWeaponAttached>>,
) {
    let Some(assets) = enemy_assets else {
        return;
    };

    for (bone_entity, name) in &bones {
        if name.as_str() != "hand_r" {
            continue;
        }
        let Some(orc_entity) = find_ancestor_orc_entity(bone_entity, &parents, &orcs) else {
            continue;
        };
        let Ok(orc) = orcs.get(orc_entity) else {
            continue;
        };

        commands.entity(bone_entity).insert(OrcWeaponAttached);

        let accent_mat = effect_assets.palette_materials
            [orc.blaster_color_index % effect_assets.palette_materials.len()]
        .clone();

        commands.entity(bone_entity).with_children(|hand| {
            hand.spawn((
                Transform::from_xyz(0.0, 0.11, -0.02)
                    .with_rotation(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2))
                    .with_scale(Vec3::splat(0.86)),
                Visibility::default(),
            ))
            .with_children(|weapon| {
                weapon.spawn((
                    SceneRoot(assets.blaster_scene.clone()),
                    Transform::from_xyz(0.0, -0.10, 0.0)
                        .with_rotation(Quat::from_rotation_y(std::f32::consts::PI))
                        .with_scale(Vec3::splat(0.30)),
                ));

                weapon.spawn((
                    Mesh3d(assets.prism_mesh.clone()),
                    MeshMaterial3d(accent_mat.clone()),
                    Transform::from_xyz(0.0, 0.14, -0.02),
                    OrcWeaponPrism,
                ));

                weapon.spawn((
                    Mesh3d(assets.ring_mesh.clone()),
                    MeshMaterial3d(accent_mat),
                    Transform::from_xyz(0.0, 0.03, -0.34)
                        .with_rotation(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)),
                ));

                weapon.spawn((
                    Transform::from_xyz(0.0, 0.04, -0.46),
                    Visibility::default(),
                    OrcMuzzleAnchor { orc_entity },
                ));
            });
        });
    }
}

#[derive(Default)]
struct PartialOrcHitboxBones {
    head: Option<Entity>,
    neck: Option<Entity>,
    pelvis: Option<Entity>,
    upperarm_l: Option<Entity>,
    lowerarm_l: Option<Entity>,
    hand_l: Option<Entity>,
    upperarm_r: Option<Entity>,
    lowerarm_r: Option<Entity>,
    hand_r: Option<Entity>,
    thigh_l: Option<Entity>,
    calf_l: Option<Entity>,
    foot_l: Option<Entity>,
    ball_l: Option<Entity>,
    thigh_r: Option<Entity>,
    calf_r: Option<Entity>,
    foot_r: Option<Entity>,
    ball_r: Option<Entity>,
}

impl PartialOrcHitboxBones {
    fn into_complete(self) -> Option<OrcHitboxBones> {
        Some(OrcHitboxBones {
            head: self.head?,
            neck: self.neck?,
            pelvis: self.pelvis?,
            upperarm_l: self.upperarm_l?,
            lowerarm_l: self.lowerarm_l?,
            hand_l: self.hand_l?,
            upperarm_r: self.upperarm_r?,
            lowerarm_r: self.lowerarm_r?,
            hand_r: self.hand_r?,
            thigh_l: self.thigh_l?,
            calf_l: self.calf_l?,
            foot_l: self.foot_l?,
            ball_l: self.ball_l?,
            thigh_r: self.thigh_r?,
            calf_r: self.calf_r?,
            foot_r: self.foot_r?,
            ball_r: self.ball_r?,
        })
    }
}

/// Associe une seule fois les entités d'os glTF (`Head`, `neck_01`, `pelvis`, bras, jambes)
/// à chaque `EnemyOrc` afin de suivre précisément ses animations lors des tirs.
pub fn attach_orc_hitbox_bones(
    mut commands: Commands,
    unrigged_orcs: Query<Entity, (With<EnemyOrc>, Without<OrcHitboxBones>)>,
    all_orcs: Query<&EnemyOrc>,
    parents: Query<&ChildOf>,
    bones: Query<(Entity, &Name)>,
) {
    if unrigged_orcs.is_empty() {
        return;
    }

    let mut partials: HashMap<Entity, PartialOrcHitboxBones> = HashMap::new();

    for (bone_entity, name) in &bones {
        let bone_name = name.as_str();
        let is_relevant = matches!(
            bone_name,
            "Head"
                | "neck_01"
                | "pelvis"
                | "upperarm_l"
                | "lowerarm_l"
                | "hand_l"
                | "upperarm_r"
                | "lowerarm_r"
                | "hand_r"
                | "thigh_l"
                | "calf_l"
                | "foot_l"
                | "ball_l"
                | "thigh_r"
                | "calf_r"
                | "foot_r"
                | "ball_r"
        );
        if !is_relevant {
            continue;
        }

        let Some(orc_entity) = find_ancestor_orc_entity(bone_entity, &parents, &all_orcs) else {
            continue;
        };
        if !unrigged_orcs.contains(orc_entity) {
            continue;
        }

        let entry = partials.entry(orc_entity).or_default();
        match bone_name {
            "Head" => entry.head = Some(bone_entity),
            "neck_01" => entry.neck = Some(bone_entity),
            "pelvis" => entry.pelvis = Some(bone_entity),
            "upperarm_l" => entry.upperarm_l = Some(bone_entity),
            "lowerarm_l" => entry.lowerarm_l = Some(bone_entity),
            "hand_l" => entry.hand_l = Some(bone_entity),
            "upperarm_r" => entry.upperarm_r = Some(bone_entity),
            "lowerarm_r" => entry.lowerarm_r = Some(bone_entity),
            "hand_r" => entry.hand_r = Some(bone_entity),
            "thigh_l" => entry.thigh_l = Some(bone_entity),
            "calf_l" => entry.calf_l = Some(bone_entity),
            "foot_l" => entry.foot_l = Some(bone_entity),
            "ball_l" => entry.ball_l = Some(bone_entity),
            "thigh_r" => entry.thigh_r = Some(bone_entity),
            "calf_r" => entry.calf_r = Some(bone_entity),
            "foot_r" => entry.foot_r = Some(bone_entity),
            "ball_r" => entry.ball_r = Some(bone_entity),
            _ => {}
        }
    }

    for (orc_entity, partial) in partials {
        if let Some(rig_bones) = partial.into_complete() {
            commands.entity(orc_entity).insert(rig_bones);
        }
    }
}

fn resolve_orc_mesh_node_name<'a>(
    entity: Entity,
    names: &'a Query<&Name>,
    parents: &Query<&ChildOf>,
) -> Option<&'a str> {
    if let Ok(parent) = parents.get(entity)
        && let Ok(parent_name) = names.get(parent.parent())
    {
        let s = parent_name.as_str();
        if s != "Armature" {
            return Some(s);
        }
    }
    names.get(entity).ok().map(|n| n.as_str())
}

pub fn apply_orc_color_variations(
    mut commands: Commands,
    enemy_assets: Option<Res<EnemyAssets>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    parents: Query<&ChildOf>,
    names: Query<&Name>,
    orcs: Query<&EnemyOrc>,
    mesh_mats: Query<(Entity, &MeshMaterial3d<StandardMaterial>), Without<OrcSkinApplied>>,
) {
    let Some(assets) = enemy_assets else {
        return;
    };

    for (entity, mat_handle) in &mesh_mats {
        let Some(orc_entity) = find_ancestor_orc_entity(entity, &parents, &orcs) else {
            continue;
        };
        let Ok(orc) = orcs.get(orc_entity) else {
            continue;
        };

        let Some(node_name) = resolve_orc_mesh_node_name(entity, &names, &parents) else {
            commands.entity(entity).insert(OrcSkinApplied);
            continue;
        };

        // Sélectionne les pièces de vêtements actives pour cet Orc et masque la coiffure sous la capuche
        let should_show = match node_name {
            n if n.starts_with("Outfit_Peasant") => orc.outfit == OrcOutfit::Peasant,
            n if n.starts_with("Outfit_Ranger_Hood") => orc.outfit == OrcOutfit::RangerHooded,
            n if n.starts_with("Outfit_Ranger") => {
                matches!(orc.outfit, OrcOutfit::Ranger | OrcOutfit::RangerHooded)
            }
            n if n.contains("_Hair") => orc.outfit != OrcOutfit::RangerHooded,
            _ => true,
        };

        if !should_show {
            commands
                .entity(entity)
                .insert((Visibility::Hidden, OrcSkinApplied));
            continue;
        }

        let variant_tex = if node_name.starts_with("Orc_") && node_name.contains("_Body") {
            match orc.gender {
                OrcGender::Male => assets.male_skin_variants[orc.color_variant % 3].clone(),
                OrcGender::Female => assets.female_skin_variants[orc.color_variant % 3].clone(),
            }
        } else if node_name.starts_with("Outfit_Peasant") {
            assets.peasant_outfit_variants[orc.outfit_color_variant % 3].clone()
        } else if node_name.starts_with("Outfit_Ranger") {
            assets.ranger_outfit_variants[orc.outfit_color_variant % 3].clone()
        } else {
            None
        };

        let final_normal_mat = if let Some(tex) = variant_tex {
            if let Some(base_mat) = materials.get(&mat_handle.0).cloned() {
                let mut custom_mat = base_mat;
                custom_mat.base_color_texture = Some(tex);
                let new_handle = materials.add(custom_mat);
                commands
                    .entity(entity)
                    .insert(MeshMaterial3d(new_handle.clone()));
                new_handle
            } else {
                mat_handle.0.clone()
            }
        } else {
            mat_handle.0.clone()
        };

        let frozen_mat = if let Some(base_mat) = materials.get(&final_normal_mat).cloned() {
            let mut icy = base_mat;
            icy.base_color = Color::srgb(0.32, 0.70, 1.0);
            icy.emissive = LinearRgba::new(0.16, 0.52, 1.35, 1.0);
            icy.perceptual_roughness = 0.22;
            icy.metallic = 0.14;
            materials.add(icy)
        } else {
            materials.add(StandardMaterial {
                base_color: Color::srgb(0.32, 0.70, 1.0),
                emissive: LinearRgba::new(0.16, 0.52, 1.35, 1.0),
                perceptual_roughness: 0.22,
                metallic: 0.14,
                ..default()
            })
        };

        commands.entity(entity).insert((
            OrcSkinApplied,
            OrcFreezeMaterial {
                orc_entity,
                normal: final_normal_mat,
                frozen: frozen_mat,
                applied_frozen: false,
            },
        ));
    }
}

/// Synchronise l'apparence bleutée, la pause d'animation et la couleur de l'orbe des Orcs
/// lorsqu'ils sont figés ou réactivés en mode « Chat ».
pub fn sync_orc_frozen_visuals(
    session: Res<MatchSession>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    parents: Query<&ChildOf>,
    orcs: Query<&EnemyOrc>,
    mut freeze_meshes: Query<(&mut OrcFreezeMaterial, &mut MeshMaterial3d<StandardMaterial>)>,
    mut anim_players: Query<(Entity, &mut AnimationPlayer), With<OrcAnimAttached>>,
    orbs: Query<(&ChildOf, &EnemyHealthOrb)>,
) {
    for (mut fm, mut mesh_mat) in &mut freeze_meshes {
        let Ok(orc) = orcs.get(fm.orc_entity) else {
            continue;
        };
        if orc.frozen != fm.applied_frozen {
            mesh_mat.0 = if orc.frozen {
                fm.frozen.clone()
            } else {
                fm.normal.clone()
            };
            fm.applied_frozen = orc.frozen;
        }
    }

    for (entity, mut anim_player) in &mut anim_players {
        let Some(orc_entity) = find_ancestor_orc_entity(entity, &parents, &orcs) else {
            continue;
        };
        let Ok(orc) = orcs.get(orc_entity) else {
            continue;
        };
        if orc.frozen {
            anim_player.pause_all();
        } else {
            anim_player.resume_all();
        }
    }

    if session.game_mode == GameMode::FreezeTag {
        for (child_of, orb) in &orbs {
            let Ok(orc) = orcs.get(child_of.parent()) else {
                continue;
            };
            let target_color = match orc.team {
                Team::PlayerTeam => Color::srgb(0.22, 0.96, 0.52),
                Team::EnemyTeam => Color::srgb(1.0, 0.28, 0.24),
            };
            if let Some(mat) = materials.get_mut(&orb.material) {
                if mat.base_color != target_color {
                    let lin = target_color.to_linear();
                    mat.base_color = target_color;
                    mat.emissive =
                        LinearRgba::new(lin.red * 2.2, lin.green * 2.2, lin.blue * 2.2, 1.0);
                }
            }
        }
    }
}

fn compute_adjacent_loot_pos(arena: Option<&ArenaMap>, enemy_pos: Vec3, incoming_dir: Vec3) -> Vec3 {
    let mut side = Vec3::new(-incoming_dir.z, 0.0, incoming_dir.x).normalize_or_zero();
    if side.length_squared() < 0.01 {
        side = Vec3::X;
    }
    let desired = enemy_pos + side * 1.45;
    if let Some(arena) = arena {
        arena.resolve_horizontal_circle(desired, 0.45, enemy_pos.y, 1.2)
    } else {
        desired
    }
}

/// Déplacement, patrouille sur point de spawn, visée et tir au fusil des Orcs.
pub fn update_enemies(
    mut commands: Commands,
    state: Res<State<GameState>>,
    time: Res<Time>,
    arena: Res<ArenaMap>,
    (enemy_assets, effect_assets, sound): (
        Option<Res<EnemyAssets>>,
        Res<EffectAssets>,
        Res<SoundEngine>,
    ),
    (weapon_catalog, mut blaster): (Res<WeaponCatalog>, Option<ResMut<BlasterState>>),
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut session: ResMut<MatchSession>,
    mut toast: ResMut<ToastMessage>,
    mut player_q: Query<(&mut Player, &mut Transform), (Without<EnemyOrc>, Without<OrcWeaponPrism>)>,
    mut enemies: Query<(Entity, &mut Transform, &mut EnemyOrc), Without<OrcWeaponPrism>>,
    muzzles: Query<(&GlobalTransform, &OrcMuzzleAnchor)>,
    mut prisms: Query<&mut Transform, With<OrcWeaponPrism>>,
) {
    let dt = time.delta_secs().min(0.05);
    let elapsed = time.elapsed_secs();
    let is_playing = *state.get() == GameState::Playing;

    for mut prism_tf in &mut prisms {
        prism_tf.rotate_y(2.6 * dt);
    }

    let Ok((mut player, mut player_tf)) = player_q.single_mut() else {
        return;
    };
    let player_pos = player_tf.translation;
    let player_aim_pos = player_pos + Vec3::Y * 1.32;

    let positions: Vec<(Entity, Vec3, Team, bool)> = enemies
        .iter()
        .map(|(e, tf, orc)| (e, tf.translation, orc.team, orc.frozen))
        .collect();

    let game_mode = session.game_mode;
    let final_rush = session.time_remaining <= 45.0 || session.enemies_remaining <= 2;
    let mut rng = rand::thread_rng();
    let mut orcs_to_unfreeze: Vec<Entity> = Vec::new();

    for (entity, mut tf, mut orc) in &mut enemies {
        if orc.spawn_scale_t < 1.0 {
            orc.spawn_scale_t = (orc.spawn_scale_t + dt * 2.8).min(1.0);
        }
        orc.hit_bounce = (orc.hit_bounce - dt * 5.0).max(0.0);
        orc.boop_cooldown = (orc.boop_cooldown - dt).max(0.0);
        if orc.unfreeze_grace > 0.0 {
            orc.unfreeze_grace = (orc.unfreeze_grace - dt).max(0.0);
        }

        let pop = ease_out_back(orc.spawn_scale_t);
        if orc.frozen {
            // Un combattant figé reste totalement bloqué sur place
            orc.rescue_timer = 0.0;
            tf.scale = Vec3::splat(pop);
            continue;
        }

        let squash = 1.0 + (orc.hit_bounce * std::f32::consts::PI).sin() * 0.24;
        let stretch = 1.0 - (orc.hit_bounce * std::f32::consts::PI).sin() * 0.14;
        tf.scale = Vec3::new(pop * squash, pop * stretch, pop * squash);

        if !is_playing {
            continue;
        }

        // Choix de la cible selon le mode de jeu :
        // - Battle Royal : toujours le joueur.
        // - Mode Chat : priorité à la réactivation d'un coéquipier figé (en s'approchant 3s), sinon l'adversaire actif le plus proche.
        let mut target_pos = player_pos;
        let mut target_aim_pos = player_aim_pos;
        let mut target_is_player = true;
        let mut target_is_ally_rescue = false;
        let mut rescue_target_entity: Option<Entity> = None;
        let mut has_target = true;

        if game_mode == GameMode::FreezeTag {
            let mut nearest_frozen_ally: Option<(f32, Option<Entity>, Vec3, Vec3, bool)> = None;
            let mut nearest_active_enemy: Option<(f32, Vec3, Vec3, bool)> = None;

            // Prendre le joueur en compte
            let d_player = tf.translation.distance_squared(player_pos);
            if orc.team == Team::PlayerTeam {
                if player.frozen {
                    nearest_frozen_ally = Some((d_player, None, player_pos, player_aim_pos, true));
                }
            } else if !player.frozen {
                nearest_active_enemy = Some((d_player, player_pos, player_aim_pos, true));
            }

            // Prendre les autres IA en compte
            for &(other_e, other_pos, other_team, other_frozen) in &positions {
                if other_e == entity {
                    continue;
                }
                let d_sq = tf.translation.distance_squared(other_pos);
                let aim = other_pos + Vec3::Y * 1.35;
                if other_team == orc.team {
                    if other_frozen
                        && nearest_frozen_ally
                            .as_ref()
                            .is_none_or(|(best_d, _, _, _, _)| d_sq < *best_d)
                    {
                        nearest_frozen_ally = Some((d_sq, Some(other_e), other_pos, aim, false));
                    }
                } else if !other_frozen
                    && nearest_active_enemy
                        .as_ref()
                        .is_none_or(|(best_d, _, _, _)| d_sq < *best_d)
                {
                    nearest_active_enemy = Some((d_sq, other_pos, aim, false));
                }
            }

            let choose_rescue = match (&nearest_frozen_ally, &nearest_active_enemy) {
                (Some((d_ally, _, _, _, _)), Some((d_enemy, _, _, _))) => {
                    // Sauve en priorité un coéquipier figé, sauf si un ennemi est collé (< 5m) et l'allié loin (> 16m)
                    !(*d_enemy < 25.0 && *d_ally > 256.0)
                }
                (Some(_), None) => true,
                _ => false,
            };

            if choose_rescue {
                if let Some((_, ally_e, pos, aim, is_p)) = nearest_frozen_ally {
                    target_pos = pos;
                    target_aim_pos = aim;
                    target_is_player = is_p;
                    target_is_ally_rescue = true;
                    rescue_target_entity = ally_e;
                }
            } else if let Some((_, pos, aim, is_p)) = nearest_active_enemy {
                target_pos = pos;
                target_aim_pos = aim;
                target_is_player = is_p;
            } else {
                has_target = false;
            }
        }

        let to_target = Vec3::new(
            target_pos.x - tf.translation.x,
            0.0,
            target_pos.z - tf.translation.z,
        );
        let dist_to_target = to_target.length();
        let forward_dir = to_target.normalize_or_zero();

        let muzzle_pos = muzzles
            .iter()
            .find(|(_, m)| m.orc_entity == entity)
            .map(|(gtf, _)| gtf.translation())
            .unwrap_or(tf.translation + Vec3::Y * 1.48 + forward_dir * 0.75);

        let has_los = has_target
            && dist_to_target <= ORC_FIRE_RANGE
            && arena.has_line_of_sight(muzzle_pos, target_aim_pos);

        if !orc.alerted
            && (game_mode == GameMode::FreezeTag
                || final_rush
                || dist_to_target <= 12.0
                || (dist_to_target <= ORC_DETECT_RANGE && has_los))
        {
            orc.alerted = true;
        }

        let mut sep = Vec3::ZERO;
        for &(other_e, other_pos, _, _) in &positions {
            if other_e == entity {
                continue;
            }
            let diff = Vec3::new(
                tf.translation.x - other_pos.x,
                0.0,
                tf.translation.z - other_pos.z,
            );
            let d_sq = diff.length_squared();
            if d_sq > 0.001 && d_sq < 6.25 {
                sep += diff.normalize() * (2.5 - d_sq.sqrt());
            }
        }

        let (steer, move_speed, look_dir) = if orc.alerted && has_target {
            let right = Vec3::new(-forward_dir.z, 0.0, forward_dir.x);
            let (s, spd) = if target_is_ally_rescue {
                if dist_to_target <= UNFREEZE_INTERACT_RANGE * 0.78 {
                    (Vec3::ZERO, 0.0)
                } else {
                    ((forward_dir + sep * 0.45).normalize_or_zero(), orc.speed * 1.08)
                }
            } else if has_los && (5.5..11.5).contains(&dist_to_target) {
                (
                    (right * orc.strafe_sign + sep * 0.9).normalize_or_zero(),
                    orc.speed * 0.55,
                )
            } else if dist_to_target > 3.2 {
                (
                    (forward_dir + right * (0.30 * orc.strafe_sign) + sep * 0.85)
                        .normalize_or_zero(),
                    orc.speed,
                )
            } else {
                (
                    (-forward_dir * 0.45 + right * orc.strafe_sign + sep).normalize_or_zero(),
                    orc.speed * 0.75,
                )
            };
            (s, spd, forward_dir)
        } else {
            // Patrouille locale autour du point de spawn assigné à cet Orc
            let angle = elapsed * 0.85 + orc.patrol_phase;
            let patrol_target =
                orc.home_pos + Vec3::new(angle.cos() * 3.0, 0.0, angle.sin() * 3.0);
            let to_patrol = (patrol_target - tf.translation).with_y(0.0);
            let dir = (to_patrol.normalize_or_zero() + sep * 0.6).normalize_or_zero();
            (dir, orc.speed * 0.48, dir)
        };

        let before_xz = Vec2::new(tf.translation.x, tf.translation.z);
        let desired = tf.translation + steer * move_speed * dt;
        let mut next =
            arena.resolve_horizontal_circle(desired, ENEMY_RADIUS, tf.translation.y, ENEMY_HEIGHT);

        let actual_step = Vec2::new(next.x - before_xz.x, next.z - before_xz.y).length();
        if actual_step < move_speed * dt * 0.25 {
            orc.strafe_sign = -orc.strafe_sign;
        }

        orc.hop_timer -= dt;
        if orc.hop_timer <= 0.0 && next.y <= 0.02 {
            orc.velocity_y = 4.6;
            orc.hop_timer = 3.0 + (entity.index() % 5) as f32 * 0.45;
        }

        orc.velocity_y -= 17.5 * dt;
        next.y += orc.velocity_y * dt;
        if next.y < 0.0 {
            next.y = 0.0;
            orc.velocity_y = 0.0;
        }

        tf.translation = next;

        if look_dir.length_squared() > 0.01 {
            let target_rot = Transform::default().looking_to(look_dir, Vec3::Y).rotation;
            tf.rotation = tf.rotation.slerp(target_rot, (8.5 * dt).min(1.0));
        }

        // --- DÉBLOCAGE D'UN COÉQUIPIER FIGÉ PAR PROXIMITÉ (3s) ---
        if target_is_ally_rescue
            && dist_to_target <= UNFREEZE_INTERACT_RANGE
            && (target_pos.y - tf.translation.y).abs() <= 2.2
        {
            orc.rescue_timer += dt;
            if orc.rescue_timer >= UNFREEZE_HOLD_DURATION - 1e-4 {
                orc.rescue_timer = 0.0;
                if target_is_player && player.frozen {
                    player.frozen = false;
                    player.hp = player.max_hp;
                    player.boop_invuln_timer = 2.0;
                    spawn_arrival_sparkles(
                        &mut commands,
                        &effect_assets,
                        player_tf.translation + Vec3::Y * 0.9,
                    );
                    sound.play_pitched(SoundEffect::WeaponReloadReady, 1.25);
                    toast.show(crate::i18n::t("toast.player_unfrozen"), 2.4);
                } else if let Some(ally_e) = rescue_target_entity {
                    orcs_to_unfreeze.push(ally_e);
                }
            }
        } else {
            orc.rescue_timer = 0.0;
        }

        // --- TIR AU FUSIL DE L'ORC ---
        orc.shoot_timer -= dt;
        if orc.alerted
            && has_target
            && !target_is_ally_rescue
            && orc.shoot_timer <= 0.0
            && orc.spawn_scale_t >= 0.95
            && has_los
            && dist_to_target >= 1.8
        {
            orc.shoot_timer = 1.65 + rng.gen_range(0.0..0.75);

            if let Some(ref assets) = enemy_assets {
                let spread_amp = 0.042;
                let spread = Vec3::new(
                    rng.gen_range(-spread_amp..spread_amp),
                    rng.gen_range(-spread_amp * 0.5..spread_amp * 0.5),
                    rng.gen_range(-spread_amp..spread_amp),
                );
                let shot_dir = ((target_aim_pos - muzzle_pos).normalize_or_zero() + spread)
                    .normalize_or_zero();

                let color_idx = orc.blaster_color_index % effect_assets.palette_materials.len();
                let shot_mat = effect_assets.palette_materials[color_idx].clone();

                commands.spawn((
                    Mesh3d(assets.orc_shot_mesh.clone()),
                    MeshMaterial3d(shot_mat),
                    Transform::from_translation(muzzle_pos),
                    OrcProjectile {
                        team: orc.team,
                        shooter: entity,
                        velocity: shot_dir * 21.5,
                        age: 0.0,
                        max_lifetime: 3.0,
                        color_index: color_idx,
                        damage: ORC_SHOT_DAMAGE,
                    },
                ));

                orc.blaster_color_index = (orc.blaster_color_index + 1) % CHROMA_PALETTE.len();
                sound.play_pitched(SoundEffect::OrcBlasterPew, rng.gen_range(0.92..1.08));
            }
        }

        // Contact rapproché avec le joueur (uniquement pour les Orcs ennemis)
        let dist_to_player = Vec2::new(
            player_pos.x - tf.translation.x,
            player_pos.z - tf.translation.z,
        )
        .length();
        if orc.team == Team::EnemyTeam
            && target_is_player
            && !target_is_ally_rescue
            && dist_to_player < 1.55
            && (player_pos.y - tf.translation.y).abs() < 1.8
            && orc.boop_cooldown <= 0.0
        {
            orc.boop_cooldown = 1.6;
            if player.boop_invuln_timer <= 0.0 && !player.frozen {
                player.boop_invuln_timer = 1.1;
                player.hp = (player.hp - ORC_MELEE_DAMAGE).max(0);
                player.hit_flash = 1.0;

                let push = (player_pos - tf.translation)
                    .with_y(0.0)
                    .normalize_or_zero();
                player.knockback = push * 11.0;
                player.velocity_y = 4.0;
                sound.play(SoundEffect::PlayerBoop);

                if player.hp <= 0 {
                    if game_mode == GameMode::FreezeTag {
                        player.frozen = true;
                        player.knockback = Vec3::ZERO;
                        player.velocity_y = 0.0;
                        session.enemy_kills += 1;
                        toast.show(crate::i18n::t("toast.player_frozen"), 3.0);
                    } else {
                        if let Some(ref mut b) = blaster {
                            let idx = b.weapon_index;
                            b.reset_for_weapon(weapon_catalog.get(idx));
                        }
                        respawn_player_at_team_spawn(
                            &mut commands,
                            &effect_assets,
                            &mut materials,
                            &sound,
                            &arena,
                            &mut session,
                            &mut toast,
                            &mut player,
                            &mut player_tf,
                        );
                    }
                }
            }
        }
    }

    for ally_e in orcs_to_unfreeze {
        if let Ok((_, ally_tf, mut ally_orc)) = enemies.get_mut(ally_e) {
            if ally_orc.frozen {
                ally_orc.frozen = false;
                ally_orc.hp = ally_orc.max_hp;
                ally_orc.unfreeze_grace = 1.5;
                ally_orc.hit_bounce = 0.5;
                ally_orc.rescue_timer = 0.0;
                spawn_arrival_sparkles(
                    &mut commands,
                    &effect_assets,
                    ally_tf.translation + Vec3::Y * 0.9,
                );
                sound.play_pitched(SoundEffect::WeaponReloadReady, 1.22);
            }
        }
    }
}

/// En mode « Chat », permet au joueur de débloquer un coéquipier figé en s'approchant
/// et en maintenant la touche d'interaction (`E` par défaut) pendant 3 secondes.
pub fn update_freeze_tag_unfreeze(
    mut commands: Commands,
    state: Res<State<GameState>>,
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    logical_keys: Res<LogicalKeyState>,
    controls: Res<ResolvedControls>,
    session: Res<MatchSession>,
    effect_assets: Res<EffectAssets>,
    sound: Res<SoundEngine>,
    mut toast: ResMut<ToastMessage>,
    mut progress: ResMut<UnfreezeProgress>,
    player_q: Query<(&Player, &Transform)>,
    mut enemies: Query<(Entity, &Transform, &mut EnemyOrc)>,
) {
    if *state.get() != GameState::Playing || session.game_mode != GameMode::FreezeTag {
        progress.reset();
        return;
    }

    let Ok((player, player_tf)) = player_q.single() else {
        progress.reset();
        return;
    };
    if player.frozen {
        progress.reset();
        return;
    }

    let player_pos = player_tf.translation;
    let mut nearest_frozen: Option<(Entity, f32)> = None;
    for (entity, orc_tf, orc) in &enemies {
        if orc.team != Team::PlayerTeam || !orc.frozen {
            continue;
        }
        let horiz_dist = Vec2::new(
            orc_tf.translation.x - player_pos.x,
            orc_tf.translation.z - player_pos.z,
        )
        .length();
        let vert_dist = (orc_tf.translation.y - player_pos.y).abs();
        if horiz_dist <= UNFREEZE_INTERACT_RANGE
            && vert_dist <= 2.2
            && nearest_frozen.is_none_or(|(_, best_d)| horiz_dist < best_d)
        {
            nearest_frozen = Some((entity, horiz_dist));
        }
    }

    let Some((target_entity, _)) = nearest_frozen else {
        progress.reset();
        return;
    };

    progress.in_range = true;

    if controls.pressed(&controls.interact, &keys, &logical_keys) {
        if progress.target != Some(target_entity) {
            progress.target = Some(target_entity);
            progress.elapsed = 0.0;
        }
        progress.active = true;
        let dt = time.delta_secs().min(0.05);
        progress.elapsed = (progress.elapsed + dt).min(UNFREEZE_HOLD_DURATION);

        if progress.elapsed >= UNFREEZE_HOLD_DURATION - 1e-4 {
            if let Ok((_, orc_tf, mut orc)) = enemies.get_mut(target_entity) {
                if orc.frozen {
                    orc.frozen = false;
                    orc.hp = orc.max_hp;
                    orc.unfreeze_grace = 1.5;
                    orc.hit_bounce = 0.6;
                    orc.rescue_timer = 0.0;
                    spawn_arrival_sparkles(
                        &mut commands,
                        &effect_assets,
                        orc_tf.translation + Vec3::Y * 0.9,
                    );
                    sound.play_pitched(SoundEffect::WeaponReloadReady, 1.25);
                    toast.show(
                        crate::i18n::tf(
                            "toast.ally_unfrozen",
                            &[
                                ("team", &session.team_kills.to_string()),
                                ("enemy", &session.enemy_kills.to_string()),
                            ],
                        ),
                        2.2,
                    );
                }
            }
            progress.reset();
        }
    } else {
        progress.active = false;
        progress.target = None;
        progress.elapsed = 0.0;
    }
}

/// Met à jour les projectiles tirés par les Orcs :
/// - En Battle Royal : réduit les PV du joueur et gère son respawn à 0 PV.
/// - En mode « Chat » : fige les adversaires (+1 point + loot à côté) et réactive les coéquipiers figés (score inchangé).
pub fn update_orc_projectiles(
    mut commands: Commands,
    state: Res<State<GameState>>,
    time: Res<Time>,
    arena: Res<ArenaMap>,
    (effect_assets, sound): (Res<EffectAssets>, Res<SoundEngine>),
    (loot_probs, loot_assets, weapon_catalog, asset_server): (
        Res<LootDropProbabilities>,
        Res<LootAssets>,
        Res<WeaponCatalog>,
        Res<AssetServer>,
    ),
    (mut blaster, mut materials, mut session, mut toast): (
        Option<ResMut<BlasterState>>,
        ResMut<Assets<StandardMaterial>>,
        ResMut<MatchSession>,
        ResMut<ToastMessage>,
    ),
    mut player_q: Query<(&mut Player, &mut Transform), (Without<OrcProjectile>, Without<EnemyOrc>)>,
    mut enemies: Query<(Entity, &Transform, &mut EnemyOrc), Without<OrcProjectile>>,
    existing_loots: Query<&LootItem>,
    mut projectiles: Query<(Entity, &mut Transform, &mut OrcProjectile)>,
) {
    if *state.get() != GameState::Playing {
        return;
    }

    let dt = time.delta_secs().min(0.05);
    let Ok((mut player, mut player_tf)) = player_q.single_mut() else {
        return;
    };
    let game_mode = session.game_mode;

    let mut unavailable_weapons: Vec<usize> = blaster
        .as_ref()
        .map(|b| b.unlocked_weapons.clone())
        .unwrap_or_else(|| vec![0]);
    for loot in &existing_loots {
        if let LootDropKind::Weapon { weapon_index } = loot.kind {
            if !unavailable_weapons.contains(&weapon_index) {
                unavailable_weapons.push(weapon_index);
            }
        }
    }

    for (entity, mut tf, mut proj) in &mut projectiles {
        proj.age += dt;
        if proj.age >= proj.max_lifetime {
            commands.entity(entity).despawn();
            continue;
        }

        let player_pos = player_tf.translation;
        let steps = 3;
        let step_delta = proj.velocity * (dt / steps as f32);
        let mut world_hit = None;
        let mut hit_player = false;
        let mut hit_orc: Option<Entity> = None;

        for _ in 0..steps {
            let prev = tf.translation;
            let next = prev + step_delta;

            // Vérification collision joueur
            let can_hit_player = match game_mode {
                GameMode::BattleRoyale => proj.team == Team::EnemyTeam,
                GameMode::FreezeTag => proj.team == Team::EnemyTeam && !player.frozen,
            };
            if can_hit_player {
                let horiz_dist = Vec2::new(next.x - player_pos.x, next.z - player_pos.z).length();
                let in_height = next.y >= player_pos.y - 0.1
                    && next.y <= player_pos.y + player.current_height() + 0.15;

                if horiz_dist <= PLAYER_RADIUS + 0.24 && in_height {
                    tf.translation = next;
                    hit_player = true;
                    break;
                }
            }

            // En mode Chat, les projectiles des IA peuvent aussi figer les adversaires
            if game_mode == GameMode::FreezeTag {
                for (orc_e, orc_tf, orc) in &enemies {
                    if orc_e == proj.shooter {
                        continue;
                    }
                    // Un tir allié traverse les coéquipiers (actifs ou figés)
                    if orc.team == proj.team {
                        continue;
                    }
                    let horiz_dist = Vec2::new(
                        next.x - orc_tf.translation.x,
                        next.z - orc_tf.translation.z,
                    )
                    .length();
                    let in_height = next.y >= orc_tf.translation.y - 0.1
                        && next.y <= orc_tf.translation.y + ENEMY_HEIGHT + 0.15;
                    if horiz_dist <= ENEMY_RADIUS + 0.28 && in_height {
                        tf.translation = next;
                        hit_orc = Some(orc_e);
                        break;
                    }
                }
                if hit_orc.is_some() {
                    break;
                }
            }

            if let Some(hit) = arena.trace_world_hit(prev, next, 0.20) {
                tf.translation = hit.position;
                world_hit = Some(hit);
                break;
            }
            tf.translation = next;
        }

        if hit_player {
            spawn_paint_burst(&mut commands, &effect_assets, tf.translation, proj.color_index);
            commands.entity(entity).despawn();

            if game_mode == GameMode::FreezeTag {
                if proj.team == Team::EnemyTeam {
                    if !player.frozen && player.boop_invuln_timer <= 0.0 {
                        player.hp = (player.hp - proj.damage).max(0);
                        player.hit_flash = 1.0;
                        sound.play_pitched(SoundEffect::PlayerBoop, 0.95);
                        if player.hp <= 0 {
                            player.frozen = true;
                            player.knockback = Vec3::ZERO;
                            player.velocity_y = 0.0;
                            session.enemy_kills += 1;
                            toast.show(crate::i18n::t("toast.player_frozen"), 3.0);
                        }
                    }
                }
            } else if player.boop_invuln_timer <= 0.0 {
                player.hp = (player.hp - proj.damage).max(0);
                player.hit_flash = 1.0;
                sound.play_pitched(SoundEffect::PlayerBoop, 0.95);

                if player.hp <= 0 {
                    if let Some(ref mut b) = blaster {
                        let idx = b.weapon_index;
                        b.reset_for_weapon(weapon_catalog.get(idx));
                    }
                    respawn_player_at_team_spawn(
                        &mut commands,
                        &effect_assets,
                        &mut materials,
                        &sound,
                        &arena,
                        &mut session,
                        &mut toast,
                        &mut player,
                        &mut player_tf,
                    );
                }
            }
        } else if let Some(target_orc_e) = hit_orc {
            commands.entity(entity).despawn();
            if let Ok((_, orc_tf, mut orc)) = enemies.get_mut(target_orc_e) {
                if orc.team != proj.team {
                    if !orc.frozen && orc.unfreeze_grace <= 0.0 {
                        orc.hp = (orc.hp - proj.damage as f32).max(0.0);
                        orc.hit_bounce = 0.6;
                        if orc.hp <= 0.0 {
                            orc.frozen = true;
                            orc.hit_bounce = 0.8;
                            match proj.team {
                                Team::PlayerTeam => session.team_kills += 1,
                                Team::EnemyTeam => session.enemy_kills += 1,
                            }
                            spawn_paint_burst(&mut commands, &effect_assets, tf.translation, 1);
                            sound.play_pitched(SoundEffect::OrcBoing, 0.85);
                            let loot_pos = compute_adjacent_loot_pos(
                                Some(&arena),
                                orc_tf.translation,
                                proj.velocity,
                            );
                            if let Some(LootDropKind::Weapon { weapon_index }) =
                                spawn_guaranteed_enemy_loot(
                                    &mut commands,
                                    &loot_probs,
                                    &loot_assets,
                                    &weapon_catalog,
                                    &asset_server,
                                    &unavailable_weapons,
                                    loot_pos,
                                )
                            {
                                if !unavailable_weapons.contains(&weapon_index) {
                                    unavailable_weapons.push(weapon_index);
                                }
                            }
                        } else {
                            spawn_paint_burst(
                                &mut commands,
                                &effect_assets,
                                tf.translation,
                                proj.color_index,
                            );
                            sound.play_pitched(SoundEffect::OrcBoing, 1.0);
                        }
                    } else {
                        spawn_paint_burst(&mut commands, &effect_assets, tf.translation, 1);
                    }
                }
            }
        } else if let Some(hit) = world_hit {
            if hit.can_splat {
                spawn_paint_splatter(
                    &mut commands,
                    &effect_assets,
                    hit.position,
                    hit.normal,
                    proj.color_index,
                    hit.max_splat_radius,
                );
            }
            spawn_paint_burst(
                &mut commands,
                &effect_assets,
                hit.position + hit.normal * 0.12,
                proj.color_index,
            );
            commands.entity(entity).despawn();
        }
    }
}

fn respawn_player_at_team_spawn(
    commands: &mut Commands,
    effect_assets: &EffectAssets,
    materials: &mut Assets<StandardMaterial>,
    sound: &SoundEngine,
    arena: &ArenaMap,
    session: &mut MatchSession,
    toast: &mut ToastMessage,
    player: &mut Player,
    player_tf: &mut Transform,
) {
    let old_center = player_tf.translation + Vec3::Y * 1.1;
    spawn_colorful_explosion(commands, effect_assets, materials, old_center);
    sound.play(SoundEffect::GameOverChime);

    session.enemy_kills += 1;

    player.hp = PLAYER_MAX_HP;
    player.hit_flash = 0.0;
    player.boop_invuln_timer = 2.0; // Courte protection au point de respawn de l'équipe
    player.velocity_y = 0.0;
    player.knockback = Vec3::ZERO;
    player.grounded = true;
    player.is_crouching = false;
    player.crouch_blend = 0.0;
    player.yaw = arena.team_spawn_yaw;
    player.pitch = -0.04;

    let mut rng = rand::thread_rng();
    let angle = rng.gen_range(0.0..std::f32::consts::TAU);
    let r = rng.gen_range(0.0..(arena.team_spawn_radius * 0.35));
    let respawn_pos = arena.team_spawn_pos + Vec3::new(angle.cos() * r, 0.0, angle.sin() * r);

    player_tf.translation = respawn_pos;
    player_tf.rotation = Quat::from_rotation_y(arena.team_spawn_yaw);

    spawn_arrival_sparkles(commands, effect_assets, respawn_pos + Vec3::Y * 0.35);
    toast.show(
        crate::i18n::tf(
            "toast.respawn",
            &[
                ("team", &session.team_kills.to_string()),
                ("enemy", &session.enemy_kills.to_string()),
            ],
        ),
        2.8,
    );
}

/// Calcule les points les plus proches `(s, t, c1, c2)` entre deux segments 3D `[p1, q1]` et `[p2, q2]`.
pub fn closest_points_segments(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> (f32, f32, Vec3, Vec3) {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);

    let (s, t) = if a <= 1e-8 && e <= 1e-8 {
        (0.0, 0.0)
    } else if a <= 1e-8 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1e-8 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s_val = if denom > 1e-8 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let t_nom = b * s_val + f;
            let t_val = if t_nom < 0.0 {
                s_val = (-c / a).clamp(0.0, 1.0);
                0.0
            } else if t_nom > e {
                s_val = ((b - c) / a).clamp(0.0, 1.0);
                1.0
            } else {
                t_nom / e
            };
            (s_val, t_val)
        }
    };

    (s, t, p1 + d1 * s, p2 + d2 * t)
}

/// Construit les capsules d'impact 3D d'un Orc à partir des transformations globales de ses os animés.
pub fn build_orc_hitbox_rig_from_bones(
    enemy_tf: &Transform,
    gender: OrcGender,
    bones: &OrcHitboxBones,
    global_tfs: &Query<&GlobalTransform>,
) -> Option<OrcHitboxRig> {
    let scale = enemy_tf
        .scale
        .x
        .abs()
        .max(enemy_tf.scale.y.abs())
        .max(0.15);

    let head_gtf = global_tfs.get(bones.head).ok()?;
    let neck_gtf = global_tfs.get(bones.neck).ok()?;
    let pelvis_gtf = global_tfs.get(bones.pelvis).ok()?;

    // Vérifie que la propagation des GlobalTransform de la scène glTF a bien eu lieu
    let head_origin = head_gtf.translation();
    if (head_origin - enemy_tf.translation).length_squared() > 36.0
        || (head_origin.y - enemy_tf.translation.y) < 0.35 * scale
    {
        return None;
    }

    let upperarm_l = global_tfs.get(bones.upperarm_l).ok()?.translation();
    let lowerarm_l = global_tfs.get(bones.lowerarm_l).ok()?.translation();
    let hand_l_gtf = global_tfs.get(bones.hand_l).ok()?;
    let upperarm_r = global_tfs.get(bones.upperarm_r).ok()?.translation();
    let lowerarm_r = global_tfs.get(bones.lowerarm_r).ok()?.translation();
    let hand_r_gtf = global_tfs.get(bones.hand_r).ok()?;

    let thigh_l = global_tfs.get(bones.thigh_l).ok()?.translation();
    let calf_l = global_tfs.get(bones.calf_l).ok()?.translation();
    let foot_l = global_tfs.get(bones.foot_l).ok()?.translation();
    let ball_l = global_tfs.get(bones.ball_l).ok()?.translation();

    let thigh_r = global_tfs.get(bones.thigh_r).ok()?.translation();
    let calf_r = global_tfs.get(bones.calf_r).ok()?.translation();
    let foot_r = global_tfs.get(bones.foot_r).ok()?.translation();
    let ball_r = global_tfs.get(bones.ball_r).ok()?.translation();

    let neck_origin = neck_gtf.translation();
    let head_p0 = head_gtf.transform_point(Vec3::new(0.0, 0.035, 0.01));
    let head_p1 = head_gtf.transform_point(Vec3::new(0.0, 0.125, 0.015));
    let head_up = (head_p1 - neck_origin)
        .try_normalize()
        .unwrap_or(Vec3::Y);
    let head_radius = match gender {
        OrcGender::Male => 0.175,
        OrcGender::Female => 0.170,
    } * scale;

    let pelvis_pos = pelvis_gtf.translation();
    let spine_up = (neck_origin - pelvis_pos)
        .try_normalize()
        .unwrap_or(Vec3::Y);
    let hips_cutoff = pelvis_pos - spine_up * (0.11 * scale);
    let body_radius = match gender {
        OrcGender::Male => 0.215,
        OrcGender::Female => 0.195,
    } * scale;
    let body = HitCapsule {
        p0: pelvis_pos + spine_up * (0.09 * scale),
        p1: neck_origin - spine_up * (0.16 * scale),
        radius: body_radius,
    };

    let hand_tip_l = hand_l_gtf.transform_point(Vec3::new(0.0, 0.14, 0.0));
    let hand_tip_r = hand_r_gtf.transform_point(Vec3::new(0.0, 0.16, 0.0));

    let other = [
        HitCapsule {
            p0: upperarm_l,
            p1: lowerarm_l,
            radius: 0.115 * scale,
        },
        HitCapsule {
            p0: lowerarm_l,
            p1: hand_tip_l,
            radius: 0.110 * scale,
        },
        HitCapsule {
            p0: upperarm_r,
            p1: lowerarm_r,
            radius: 0.115 * scale,
        },
        HitCapsule {
            p0: lowerarm_r,
            p1: hand_tip_r,
            radius: 0.115 * scale,
        },
        HitCapsule {
            p0: thigh_l,
            p1: calf_l,
            radius: 0.145 * scale,
        },
        HitCapsule {
            p0: calf_l,
            p1: foot_l,
            radius: 0.125 * scale,
        },
        HitCapsule {
            p0: foot_l,
            p1: ball_l,
            radius: 0.115 * scale,
        },
        HitCapsule {
            p0: thigh_r,
            p1: calf_r,
            radius: 0.145 * scale,
        },
        HitCapsule {
            p0: calf_r,
            p1: foot_r,
            radius: 0.125 * scale,
        },
        HitCapsule {
            p0: foot_r,
            p1: ball_r,
            radius: 0.115 * scale,
        },
    ];

    Some(OrcHitboxRig {
        scale,
        head: HitCapsule {
            p0: head_p0,
            p1: head_p1,
            radius: head_radius,
        },
        neck_origin,
        head_up,
        body,
        hips_cutoff,
        spine_up,
        other,
    })
}

/// Construit les capsules d'impact 3D de référence à partir du `Transform` de l'Orc
/// (utilisé pendant la première frame de chargement glTF ou dans les tests unitaires sans assets).
pub fn build_orc_fallback_hitbox_rig(enemy_tf: &Transform, gender: OrcGender) -> OrcHitboxRig {
    let scale = enemy_tf
        .scale
        .x
        .abs()
        .max(enemy_tf.scale.y.abs())
        .max(0.15);

    let (neck_local, head_p0_local, head_p1_local, head_r, body_p1_y, body_r) = match gender {
        OrcGender::Male => (
            Vec3::new(0.0, 1.79, 0.02),
            Vec3::new(0.0, 1.93, 0.0),
            Vec3::new(0.0, 2.04, 0.0),
            0.175,
            1.62,
            0.215,
        ),
        OrcGender::Female => (
            Vec3::new(0.0, 1.73, 0.04),
            Vec3::new(0.0, 1.85, 0.02),
            Vec3::new(0.0, 1.96, 0.02),
            0.170,
            1.57,
            0.195,
        ),
    };

    let neck_origin = enemy_tf.transform_point(neck_local);
    let head_p0 = enemy_tf.transform_point(head_p0_local);
    let head_p1 = enemy_tf.transform_point(head_p1_local);
    let pelvis_pos = enemy_tf.transform_point(Vec3::new(0.0, 1.13, 0.02));
    let hips_cutoff = enemy_tf.transform_point(Vec3::new(0.0, 1.02, 0.02));
    let head_up = (head_p1 - neck_origin)
        .try_normalize()
        .unwrap_or(Vec3::Y);
    let spine_up = (neck_origin - pelvis_pos)
        .try_normalize()
        .unwrap_or(Vec3::Y);

    let body = HitCapsule {
        p0: enemy_tf.transform_point(Vec3::new(0.0, 1.22, 0.01)),
        p1: enemy_tf.transform_point(Vec3::new(0.0, body_p1_y, 0.02)),
        radius: body_r * scale,
    };

    let tp = |x: f32, y: f32, z: f32| enemy_tf.transform_point(Vec3::new(x, y, z));
    let other = [
        HitCapsule {
            p0: tp(-0.22, 1.66, 0.0),
            p1: tp(-0.52, 1.56, -0.06),
            radius: 0.115 * scale,
        },
        HitCapsule {
            p0: tp(-0.52, 1.56, -0.06),
            p1: tp(-0.88, 1.52, -0.10),
            radius: 0.110 * scale,
        },
        HitCapsule {
            p0: tp(0.22, 1.66, 0.0),
            p1: tp(0.50, 1.54, -0.14),
            radius: 0.115 * scale,
        },
        HitCapsule {
            p0: tp(0.50, 1.54, -0.14),
            p1: tp(0.82, 1.50, -0.26),
            radius: 0.115 * scale,
        },
        HitCapsule {
            p0: tp(-0.10, 1.14, 0.0),
            p1: tp(-0.10, 0.59, 0.03),
            radius: 0.145 * scale,
        },
        HitCapsule {
            p0: tp(-0.10, 0.59, 0.03),
            p1: tp(-0.10, 0.07, 0.06),
            radius: 0.125 * scale,
        },
        HitCapsule {
            p0: tp(-0.10, 0.07, 0.06),
            p1: tp(-0.10, 0.02, -0.14),
            radius: 0.115 * scale,
        },
        HitCapsule {
            p0: tp(0.10, 1.14, 0.0),
            p1: tp(0.10, 0.59, 0.03),
            radius: 0.145 * scale,
        },
        HitCapsule {
            p0: tp(0.10, 0.59, 0.03),
            p1: tp(0.10, 0.07, 0.06),
            radius: 0.125 * scale,
        },
        HitCapsule {
            p0: tp(0.10, 0.07, 0.06),
            p1: tp(0.10, 0.02, -0.14),
            radius: 0.115 * scale,
        },
    ];

    OrcHitboxRig {
        scale,
        head: HitCapsule {
            p0: head_p0,
            p1: head_p1,
            radius: head_r * scale,
        },
        neck_origin,
        head_up,
        body,
        hips_cutoff,
        spine_up,
        other,
    }
}

fn check_head_capsule_hit(
    rig: &OrcHitboxRig,
    seg_start: Vec3,
    seg_end: Vec3,
    proj_radius: f32,
) -> Option<(f32, Vec3)> {
    let r = rig.head.radius + proj_radius * 0.28;
    let (s, _t, c_ray, c_axis) =
        closest_points_segments(seg_start, seg_end, rig.head.p0, rig.head.p1);
    if (c_ray - c_axis).length_squared() <= r * r
        && (c_ray - rig.neck_origin).dot(rig.head_up) >= -0.015 * rig.scale
    {
        Some((s, c_ray))
    } else {
        None
    }
}

fn check_body_capsule_hit(
    rig: &OrcHitboxRig,
    seg_start: Vec3,
    seg_end: Vec3,
    proj_radius: f32,
) -> Option<(f32, Vec3)> {
    let r = rig.body.radius + proj_radius * 0.32;
    let (s, _t, c_ray, c_axis) =
        closest_points_segments(seg_start, seg_end, rig.body.p0, rig.body.p1);
    if (c_ray - c_axis).length_squared() <= r * r
        && (c_ray - rig.hips_cutoff).dot(rig.spine_up) >= 0.0
        && (c_ray - rig.neck_origin).dot(rig.head_up) <= 0.03 * rig.scale
    {
        Some((s, c_ray))
    } else {
        None
    }
}

/// Évalue l'impact d'un segment de projectile `[seg_start, seg_end]` contre les hitboxes 3D d'un Orc :
/// - `HitZone::Head`  : tête (au-dessus de la ligne du cou) -> -100% PV
/// - `HitZone::Body`  : torse / poitrine / abdomen / bassin -> -100% du fire damage
/// - `HitZone::Other` : bras, mains, jambes, pieds et extrémités -> -20% du fire damage
///
/// Lorsqu'un bras est levé devant le torse ou le visage (`allow_penetration_lookahead = true`),
/// la ligne de tir traverse le bras pour vérifier si la trajectoire atteint la tête ou le corps derrière.
pub fn evaluate_orc_projectile_hit(
    rig: &OrcHitboxRig,
    seg_start: Vec3,
    seg_end: Vec3,
    proj_radius: f32,
    allow_penetration_lookahead: bool,
) -> Option<OrcProjectileHit> {
    // Pré-filtre sphérique rapide englobant tout l'Orc
    let bound_r = 2.35 * rig.scale + proj_radius;
    let (_sb, _tb, c_broad, _) =
        closest_points_segments(seg_start, seg_end, rig.hips_cutoff, rig.hips_cutoff);
    if (c_broad - rig.hips_cutoff).length_squared() > bound_r * bound_r {
        return None;
    }

    let seg_vec = seg_end - seg_start;
    let seg_len = seg_vec.length();

    let mut first_s = f32::INFINITY;
    let mut first_pos = Vec3::ZERO;

    if let Some((s, pos)) = check_head_capsule_hit(rig, seg_start, seg_end, proj_radius) {
        first_s = s;
        first_pos = pos;
    }
    if let Some((s, pos)) = check_body_capsule_hit(rig, seg_start, seg_end, proj_radius)
        && s < first_s
    {
        first_s = s;
        first_pos = pos;
    }
    for cap in &rig.other {
        let r = cap.radius + proj_radius * 0.55;
        let (s, _t, c_ray, c_axis) = closest_points_segments(seg_start, seg_end, cap.p0, cap.p1);
        if (c_ray - c_axis).length_squared() <= r * r && s < first_s {
            first_s = s;
            first_pos = c_ray;
        }
    }

    if !first_s.is_finite() {
        return None;
    }

    let distance_along_shot = first_s * seg_len;
    let lookahead_end = if allow_penetration_lookahead && seg_len > 1e-5 {
        seg_end + (seg_vec / seg_len) * (0.50 * rig.scale)
    } else {
        seg_end
    };

    if let Some((_s, head_pos)) = check_head_capsule_hit(rig, seg_start, lookahead_end, proj_radius)
    {
        return Some(OrcProjectileHit {
            zone: HitZone::Head,
            impact_pos: head_pos,
            distance_along_shot,
        });
    }

    if let Some((_s, body_pos)) = check_body_capsule_hit(rig, seg_start, lookahead_end, proj_radius)
    {
        return Some(OrcProjectileHit {
            zone: HitZone::Body,
            impact_pos: body_pos,
            distance_along_shot,
        });
    }

    Some(OrcProjectileHit {
        zone: HitZone::Other,
        impact_pos: first_pos,
        distance_along_shot,
    })
}

/// Détection d'impact localisée (tête / corps / reste) des projectiles du joueur sur les Orcs,
/// suivie de la finalisation des impacts sur les murs/obstacles si aucun ennemi n'était devant.
/// En mode « Chat », toucher un ennemi le fige (+1 point + loot à côté) et toucher un allié figé le réactive.
pub fn handle_projectile_enemy_hits(
    mut commands: Commands,
    effect_assets: Res<EffectAssets>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    (mut session, mut toast, arena): (
        ResMut<MatchSession>,
        Option<ResMut<ToastMessage>>,
        Option<Res<ArenaMap>>,
    ),
    mut blaster: Option<ResMut<BlasterState>>,
    sound: Res<SoundEngine>,
    (loot_probs, loot_assets, weapon_catalog, asset_server): (
        Res<LootDropProbabilities>,
        Res<LootAssets>,
        Res<WeaponCatalog>,
        Res<AssetServer>,
    ),
    projectiles: Query<(Entity, &Transform, &ChromaProjectile), Without<EnemyHealthOrb>>,
    mut enemies: Query<
        (
            Entity,
            &Transform,
            &mut EnemyOrc,
            Option<&OrcHitboxBones>,
            &Children,
        ),
        Without<EnemyHealthOrb>,
    >,
    global_tfs: Query<&GlobalTransform>,
    existing_loots: Query<&LootItem>,
    mut orbs: Query<
        (&mut Transform, &EnemyHealthOrb),
        (Without<EnemyOrc>, Without<ChromaProjectile>),
    >,
) {
    let game_mode = session.game_mode;
    let mut newly_alerted_positions: Vec<Vec3> = Vec::new();
    let mut unavailable_weapons: Vec<usize> = blaster
        .as_ref()
        .map(|b| b.unlocked_weapons.clone())
        .unwrap_or_else(|| vec![0]);
    for loot in &existing_loots {
        if let LootDropKind::Weapon { weapon_index } = loot.kind {
            if !unavailable_weapons.contains(&weapon_index) {
                unavailable_weapons.push(weapon_index);
            }
        }
    }

    for (proj_entity, proj_tf, proj) in &projectiles {
        let seg_start = proj.prev_pos;
        let seg_end = proj_tf.translation;
        let allow_lookahead =
            proj.pending_world_hit.is_none() && (seg_end - seg_start).length_squared() > 1e-6;

        let mut best_hit: Option<(Entity, OrcProjectileHit)> = None;

        for (enemy_entity, enemy_tf, orc, hitbox_bones, _) in &enemies {
            match game_mode {
                GameMode::BattleRoyale => {
                    if orc.hp <= 0.0 {
                        continue;
                    }
                }
                GameMode::FreezeTag => {
                    // Les tirs du joueur traversent ses coéquipiers (actifs ou figés :
                    // la réactivation se fait en s'approchant et en maintenant E pendant 3s).
                    if orc.team == Team::PlayerTeam {
                        continue;
                    }
                }
            }

            let rig = hitbox_bones
                .and_then(|bones| {
                    build_orc_hitbox_rig_from_bones(enemy_tf, orc.gender, bones, &global_tfs)
                })
                .unwrap_or_else(|| build_orc_fallback_hitbox_rig(enemy_tf, orc.gender));

            if let Some(hit) = evaluate_orc_projectile_hit(
                &rig,
                seg_start,
                seg_end,
                proj.radius,
                allow_lookahead,
            ) && best_hit
                .as_ref()
                .is_none_or(|(_, prev)| hit.distance_along_shot < prev.distance_along_shot)
            {
                best_hit = Some((enemy_entity, hit));
            }
        }

        if let Some((hit_enemy_entity, hit_info)) = best_hit {
            let Ok((enemy_entity, enemy_tf, mut orc, _, children)) =
                enemies.get_mut(hit_enemy_entity)
            else {
                continue;
            };

            commands.entity(proj_entity).despawn();

            if game_mode == GameMode::FreezeTag {
                if orc.team == Team::EnemyTeam {
                    if !orc.frozen && orc.unfreeze_grace <= 0.0 {
                        let damage_dealt = hit_info.zone.compute_damage(proj.damage, orc.max_hp);
                        orc.hp = (orc.hp - damage_dealt).max(0.0);
                        orc.hit_bounce = match hit_info.zone {
                            HitZone::Head | HitZone::Body => 1.0,
                            HitZone::Other => 0.45,
                        };
                        if let Some(ref mut b) = blaster {
                            b.register_hit_feedback(hit_info.zone, damage_dealt);
                        }

                        if orc.hp <= 0.0 {
                            orc.frozen = true;
                            session.team_kills += 1;
                            session.score += 100;
                            spawn_paint_burst(&mut commands, &effect_assets, hit_info.impact_pos, 1);
                            if hit_info.zone == HitZone::Head {
                                sound.play_pitched(SoundEffect::ConfettiExplosion, 1.18);
                            } else {
                                sound.play_pitched(SoundEffect::ConfettiExplosion, 1.05);
                            }

                            let loot_pos = compute_adjacent_loot_pos(
                                arena.as_deref(),
                                enemy_tf.translation,
                                proj.velocity,
                            );
                            if let Some(LootDropKind::Weapon { weapon_index }) =
                                spawn_guaranteed_enemy_loot(
                                    &mut commands,
                                    &loot_probs,
                                    &loot_assets,
                                    &weapon_catalog,
                                    &asset_server,
                                    &unavailable_weapons,
                                    loot_pos,
                                )
                            {
                                if !unavailable_weapons.contains(&weapon_index) {
                                    unavailable_weapons.push(weapon_index);
                                }
                            }

                            if let Some(ref mut t) = toast {
                                t.show(
                                    crate::i18n::tf(
                                        "toast.enemy_frozen",
                                        &[
                                            ("team", &session.team_kills.to_string()),
                                            ("enemy", &session.enemy_kills.to_string()),
                                        ],
                                    ),
                                    2.0,
                                );
                            }
                        } else {
                            let hp_ratio = (orc.hp / orc.max_hp.max(1.0)).clamp(0.0, 1.0);
                            spawn_paint_burst(
                                &mut commands,
                                &effect_assets,
                                hit_info.impact_pos,
                                proj.color_index,
                            );
                            let boing_pitch = match hit_info.zone {
                                HitZone::Head | HitZone::Body => 1.0 + (1.0 - hp_ratio) * 0.35,
                                HitZone::Other => 0.80 + (1.0 - hp_ratio) * 0.15,
                            };
                            sound.play_pitched(SoundEffect::OrcBoing, boing_pitch);
                        }
                    } else {
                        spawn_paint_burst(&mut commands, &effect_assets, hit_info.impact_pos, 1);
                    }
                }
                continue;
            }

            let damage_dealt = hit_info.zone.compute_damage(proj.damage, orc.max_hp);
            orc.hp = (orc.hp - damage_dealt).max(0.0);
            orc.hit_bounce = match hit_info.zone {
                HitZone::Head | HitZone::Body => 1.0,
                HitZone::Other => 0.45,
            };
            orc.alerted = true;
            newly_alerted_positions.push(enemy_tf.translation);

            if let Some(ref mut b) = blaster {
                b.register_hit_feedback(hit_info.zone, damage_dealt);
            }

            let enemy_center = enemy_tf.translation + Vec3::Y * (ENEMY_HEIGHT * 0.52);

            if orc.hp <= 0.0 {
                if hit_info.zone == HitZone::Head {
                    spawn_paint_burst(
                        &mut commands,
                        &effect_assets,
                        hit_info.impact_pos,
                        proj.color_index,
                    );
                    sound.play_pitched(SoundEffect::ConfettiExplosion, 1.18);
                } else {
                    sound.play(SoundEffect::ConfettiExplosion);
                }
                spawn_colorful_explosion(
                    &mut commands,
                    &effect_assets,
                    &mut materials,
                    enemy_center,
                );
                session.team_kills += 1;
                session.enemies_remaining = session.enemies_remaining.saturating_sub(1);
                session.score += 100;
                if let Some(LootDropKind::Weapon { weapon_index }) = try_spawn_enemy_loot(
                    &mut commands,
                    &loot_probs,
                    &loot_assets,
                    &weapon_catalog,
                    &asset_server,
                    &unavailable_weapons,
                    enemy_tf.translation,
                ) {
                    if !unavailable_weapons.contains(&weapon_index) {
                        unavailable_weapons.push(weapon_index);
                    }
                }
                commands.entity(enemy_entity).despawn();
            } else {
                let hp_ratio = (orc.hp / orc.max_hp.max(1.0)).clamp(0.0, 1.0);
                spawn_paint_burst(
                    &mut commands,
                    &effect_assets,
                    hit_info.impact_pos,
                    proj.color_index,
                );
                let boing_pitch = match hit_info.zone {
                    HitZone::Head | HitZone::Body => 1.0 + (1.0 - hp_ratio) * 0.35,
                    HitZone::Other => 0.80 + (1.0 - hp_ratio) * 0.15,
                };
                sound.play_pitched(SoundEffect::OrcBoing, boing_pitch);

                let next_color = if hp_ratio > 0.70 {
                    CHROMA_PALETTE[3] // Vert menthe (légèrement égratigné)
                } else if hp_ratio > 0.40 {
                    CHROMA_PALETTE[2] // Jaune soleil
                } else {
                    CHROMA_PALETTE[0] // Rose bonbon (prêt à éclater !)
                };
                let lin = next_color.to_linear();
                for child in children.iter() {
                    if let Ok((mut orb_tf, orb)) = orbs.get_mut(child) {
                        orb_tf.scale = Vec3::splat(0.60 + hp_ratio * 0.45);
                        if let Some(mat) = materials.get_mut(&orb.material) {
                            mat.base_color = next_color;
                            mat.emissive = LinearRgba::new(
                                lin.red * 2.4,
                                lin.green * 2.4,
                                lin.blue * 2.4,
                                1.0,
                            );
                        }
                    }
                }
            }
        } else if let Some(hit) = proj.pending_world_hit {
            if hit.can_splat {
                spawn_paint_splatter(
                    &mut commands,
                    &effect_assets,
                    hit.position,
                    hit.normal,
                    proj.color_index,
                    hit.max_splat_radius,
                );
            }
            spawn_paint_burst(
                &mut commands,
                &effect_assets,
                hit.position + hit.normal * 0.12,
                proj.color_index,
            );
            sound.play_pitched(SoundEffect::PaintSplash, 1.0);
            commands.entity(proj_entity).despawn();
        }
    }

    // Alerte les Orcs proches d'un camarade touché
    if !newly_alerted_positions.is_empty() {
        for (_, tf, mut orc, _, _) in &mut enemies {
            if !orc.alerted
                && newly_alerted_positions
                    .iter()
                    .any(|p| p.distance_squared(tf.translation) <= 144.0)
            {
                orc.alerted = true;
            }
        }
    }
}

fn ease_out_back(x: f32) -> f32 {
    let c1 = 1.70158;
    let c3 = c1 + 1.0;
    1.0 + c3 * (x - 1.0).powi(3) + c1 * (x - 1.0).powi(2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use crate::config::video_audio::AudioSettings;
    use crate::weapon::WeaponDefinition;

    fn dummy_orc() -> EnemyOrc {
        EnemyOrc {
            team: Team::EnemyTeam,
            frozen: false,
            unfreeze_grace: 0.0,
            rescue_timer: 0.0,
            gender: OrcGender::Male,
            outfit: OrcOutfit::Ranger,
            color_variant: 0,
            outfit_color_variant: 0,
            fast_runner: false,
            home_pos: Vec3::ZERO,
            patrol_phase: 0.0,
            alerted: false,
            hp: ENEMY_MAX_HP,
            max_hp: ENEMY_MAX_HP,
            speed: 4.1,
            hit_bounce: 0.0,
            spawn_scale_t: 1.0,
            hop_timer: 2.0,
            velocity_y: 0.0,
            boop_cooldown: 0.0,
            strafe_sign: 1.0,
            shoot_timer: 1.5,
            blaster_color_index: 0,
        }
    }

    #[test]
    fn hit_zone_damage_matches_head_100pct_hp_body_100pct_fire_and_rest_20pct_fire() {
        // Fusil Chromatique (fire damage = 40.0) sur un Orc à 100 PV
        assert!(
            (HitZone::Head.compute_damage(40.0, 100.0) - 100.0).abs() < 1e-4,
            "un tir dans la tête doit retirer 100% des PV"
        );
        assert!(
            (HitZone::Body.compute_damage(40.0, 100.0) - 40.0).abs() < 1e-4,
            "un tir dans le corps doit retirer 100% du fire damage"
        );
        assert!(
            (HitZone::Other.compute_damage(40.0, 100.0) - 8.0).abs() < 1e-4,
            "un tir dans le reste doit retirer 20% du fire damage"
        );

        // HK416F (fire damage = 42.0) + cible à PV max différents (ex: 150 PV)
        assert!((HitZone::Head.compute_damage(42.0, 150.0) - 150.0).abs() < 1e-4);
        assert!((HitZone::Body.compute_damage(42.0, 150.0) - 42.0).abs() < 1e-4);
        assert!((HitZone::Other.compute_damage(42.0, 150.0) - 8.4).abs() < 1e-4);
    }

    #[test]
    fn hitbox_rig_distinguishes_head_body_limbs_and_arm_penetration() {
        let tf = Transform::IDENTITY;
        let rig = build_orc_fallback_hitbox_rig(&tf, OrcGender::Male);
        let proj_r = 0.14;

        // 1. Tir direct dans la tête (y = 1.98) -> Head (même avec pas rapide de 4 m)
        let head_hit = evaluate_orc_projectile_hit(
            &rig,
            Vec3::new(0.0, 1.98, 2.0),
            Vec3::new(0.0, 1.98, -2.0),
            proj_r,
            true,
        )
        .expect("doit toucher la tête");
        assert_eq!(head_hit.zone, HitZone::Head);

        // 2. Tir plein torse / poitrine (y = 1.48) -> Body
        let chest_hit = evaluate_orc_projectile_hit(
            &rig,
            Vec3::new(0.0, 1.48, 2.0),
            Vec3::new(0.0, 1.48, -2.0),
            proj_r,
            true,
        )
        .expect("doit toucher le corps");
        assert_eq!(chest_hit.zone, HitZone::Body);

        // 3. Tir abdomen / bassin (y = 1.15) -> Body
        let belly_hit = evaluate_orc_projectile_hit(
            &rig,
            Vec3::new(0.0, 1.15, 2.0),
            Vec3::new(0.0, 1.15, -2.0),
            proj_r,
            true,
        )
        .expect("doit toucher le bas du torse");
        assert_eq!(belly_hit.zone, HitZone::Body);

        // 4. Tir dans la jambe / cuisse (x = 0.10, y = 0.65) -> Other (-20%)
        let leg_hit = evaluate_orc_projectile_hit(
            &rig,
            Vec3::new(0.10, 0.65, 2.0),
            Vec3::new(0.10, 0.65, -2.0),
            proj_r,
            true,
        )
        .expect("doit toucher la jambe");
        assert_eq!(leg_hit.zone, HitZone::Other);

        // 5. Tir dans le pied / cheville (x = -0.10, y = 0.10) -> Other (-20%)
        let foot_hit = evaluate_orc_projectile_hit(
            &rig,
            Vec3::new(-0.10, 0.10, 2.0),
            Vec3::new(-0.10, 0.10, -2.0),
            proj_r,
            true,
        )
        .expect("doit toucher le pied");
        assert_eq!(foot_hit.zone, HitZone::Other);

        // 6. Tir dans le bras écarté sur le côté (x = 0.55, y = 1.54) -> Other (-20%)
        let arm_hit = evaluate_orc_projectile_hit(
            &rig,
            Vec3::new(0.55, 1.54, 2.0),
            Vec3::new(0.55, 1.54, -2.0),
            proj_r,
            true,
        )
        .expect("doit toucher le bras");
        assert_eq!(arm_hit.zone, HitZone::Other);

        // 7. Bras placé juste devant le torse : un tir centré sur la poitrine qui touche l'avant-bras
        //    à z = 0.30 sur cette frame doit tout de même compter comme un tir dans le corps !
        let mut arm_in_front_rig = rig;
        arm_in_front_rig.other[0] = HitCapsule {
            p0: Vec3::new(-0.20, 1.48, 0.32),
            p1: Vec3::new(0.20, 1.48, 0.32),
            radius: 0.12,
        };
        let through_arm_to_chest = evaluate_orc_projectile_hit(
            &arm_in_front_rig,
            Vec3::new(0.0, 1.48, 1.20),
            Vec3::new(0.0, 1.48, 0.26),
            proj_r,
            true,
        )
        .expect("doit toucher le bras devant le torse");
        assert_eq!(
            through_arm_to_chest.zone,
            HitZone::Body,
            "un bras devant la poitrine ne doit pas réduire un tir plein torse à 20%"
        );

        // 8. Tir passant au-dessus de la tête ou largement à côté -> aucun impact
        assert!(
            evaluate_orc_projectile_hit(
                &rig,
                Vec3::new(0.0, 2.55, 2.0),
                Vec3::new(0.0, 2.55, -2.0),
                proj_r,
                true,
            )
            .is_none()
        );
        assert!(
            evaluate_orc_projectile_hit(
                &rig,
                Vec3::new(1.40, 1.40, 2.0),
                Vec3::new(1.40, 1.40, -2.0),
                proj_r,
                true,
            )
            .is_none()
        );
    }

    #[test]
    fn projectile_enemy_hits_system_applies_head_kill_body_100pct_and_limb_20pct_damage() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .init_asset::<Scene>();

        let effect_assets = {
            let mut meshes = app.world_mut().resource_mut::<Assets<Mesh>>();
            let cube = meshes.add(Cuboid::new(0.1, 0.1, 0.1));
            drop(meshes);
            let mut mats = app.world_mut().resource_mut::<Assets<StandardMaterial>>();
            let m = mats.add(StandardMaterial::default());
            drop(mats);
            EffectAssets {
                confetti_cube: cube.clone(),
                bubble_sphere: cube.clone(),
                star_diamond: cube.clone(),
                shockwave_sphere: cube.clone(),
                splatter_quad: cube.clone(),
                palette_materials: vec![m.clone(); 7],
                splatter_materials: vec![vec![m]; 7],
                splatter_seq: std::sync::atomic::AtomicU32::new(0),
            }
        };

        let loot_assets = {
            let mut meshes = app.world_mut().resource_mut::<Assets<Mesh>>();
            let m_mesh = meshes.add(Cuboid::new(0.1, 0.1, 0.1));
            drop(meshes);
            let mut mats = app.world_mut().resource_mut::<Assets<StandardMaterial>>();
            let m_mat = mats.add(StandardMaterial::default());
            drop(mats);
            LootAssets {
                cross_vertical: m_mesh.clone(),
                cross_horizontal: m_mesh.clone(),
                halo_ring: m_mesh,
                health_material: m_mat.clone(),
                health_halo_material: m_mat.clone(),
                weapon_halo_material: m_mat,
            }
        };

        app.insert_resource(effect_assets)
            .insert_resource(loot_assets)
            .insert_resource(LootDropProbabilities::new(0.0, 0.0))
            .insert_resource(WeaponCatalog {
                weapons: vec![
                    WeaponDefinition::builtin_fusil_chromatique(),
                    WeaponDefinition::builtin_hk416f(),
                ],
            })
            .insert_resource(SoundEngine::start(&AudioSettings {
                enabled: false,
                ..default()
            }))
            .insert_resource(MatchSession {
                total_enemies: 3,
                enemies_remaining: 3,
                ..default()
            })
            .add_systems(Update, handle_projectile_enemy_hits);

        // Spawn 3 Orcs espacés sur l'axe X (chacun avec un enfant afin que &Children soit présent)
        let orc_head_e = app
            .world_mut()
            .spawn((Transform::from_xyz(0.0, 0.0, 0.0), dummy_orc()))
            .with_children(|p| {
                p.spawn(Transform::default());
            })
            .id();
        let orc_body_e = app
            .world_mut()
            .spawn((Transform::from_xyz(5.0, 0.0, 0.0), dummy_orc()))
            .with_children(|p| {
                p.spawn(Transform::default());
            })
            .id();
        let orc_limb_e = app
            .world_mut()
            .spawn((Transform::from_xyz(10.0, 0.0, 0.0), dummy_orc()))
            .with_children(|p| {
                p.spawn(Transform::default());
            })
            .id();

        // 1) Tir dans la tête sur orc_head_e (fire damage = 40.0, mais tête = -100% PV -> éliminé d'un coup !)
        app.world_mut().spawn((
            Transform::from_xyz(0.0, 1.98, -0.5),
            ChromaProjectile {
                prev_pos: Vec3::new(0.0, 1.98, 1.5),
                velocity: Vec3::new(0.0, 0.0, -50.0),
                age: 0.02,
                max_lifetime: 2.0,
                color_index: 0,
                damage: 40.0,
                radius: 0.20,
                pending_world_hit: None,
            },
        ));

        // 2) Tir dans le corps sur orc_body_e (fire damage = 40.0 -> -40 PV, reste 60 PV)
        app.world_mut().spawn((
            Transform::from_xyz(5.0, 1.45, -0.5),
            ChromaProjectile {
                prev_pos: Vec3::new(5.0, 1.45, 1.5),
                velocity: Vec3::new(0.0, 0.0, -50.0),
                age: 0.02,
                max_lifetime: 2.0,
                color_index: 1,
                damage: 40.0,
                radius: 0.20,
                pending_world_hit: None,
            },
        ));

        // 3) Tir dans la jambe ("reste") sur orc_limb_e (fire damage = 40.0 -> -20% = -8 PV, reste 92 PV)
        app.world_mut().spawn((
            Transform::from_xyz(10.10, 0.55, -0.5),
            ChromaProjectile {
                prev_pos: Vec3::new(10.10, 0.55, 1.5),
                velocity: Vec3::new(0.0, 0.0, -50.0),
                age: 0.02,
                max_lifetime: 2.0,
                color_index: 2,
                damage: 40.0,
                radius: 0.14,
                pending_world_hit: None,
            },
        ));

        app.update();

        assert!(
            app.world().get_entity(orc_head_e).is_err(),
            "l'Orc touché à la tête (-100% PV) doit être éliminé immédiatement"
        );
        let session = app.world().resource::<MatchSession>();
        assert_eq!(session.team_kills, 1);
        assert_eq!(session.enemies_remaining, 2);

        let orc_body = app.world().get::<EnemyOrc>(orc_body_e).unwrap();
        assert!(
            (orc_body.hp - 60.0).abs() < 1e-4,
            "l'Orc touché au corps doit perdre 100% du fire damage (attendu 60 PV, obtenu {})",
            orc_body.hp
        );

        let orc_limb = app.world().get::<EnemyOrc>(orc_limb_e).unwrap();
        assert!(
            (orc_limb.hp - 92.0).abs() < 1e-4,
            "l'Orc touché dans le reste doit perdre 20% du fire damage (attendu 92 PV, obtenu {})",
            orc_limb.hp
        );
    }

    #[test]
    fn gltf_male_and_female_orcs_attach_hitbox_bones_and_resolve_all_three_zones() {
        let asset_dir = std::fs::canonicalize("assets")
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin {
                file_path: asset_dir,
                ..default()
            },
            bevy::scene::ScenePlugin,
            TransformPlugin,
            ImagePlugin::default(),
            bevy::gltf::GltfPlugin::default(),
        ))
        .register_type::<Visibility>()
        .register_type::<InheritedVisibility>()
        .register_type::<ViewVisibility>()
        .register_type::<bevy::render::view::VisibilityClass>()
        .register_type::<Name>()
        .register_type::<ChildOf>()
        .register_type::<Children>()
        .register_type::<Mesh3d>()
        .register_type::<MeshMaterial3d<StandardMaterial>>()
        .register_type::<bevy::render::primitives::Aabb>()
        .register_type::<bevy::animation::AnimationTarget>()
        .register_type::<bevy::animation::AnimationPlayer>()
        .register_type::<bevy::render::mesh::morph::MorphWeights>()
        .register_type::<bevy::render::mesh::morph::MeshMorphWeights>()
        .register_type::<bevy::render::mesh::skinning::SkinnedMesh>()
        .init_asset::<Mesh>()
        .init_asset::<Shader>()
        .init_asset::<StandardMaterial>()
        .init_asset::<bevy::render::mesh::skinning::SkinnedMeshInverseBindposes>()
        .init_asset::<bevy::animation::AnimationClip>()
        .init_asset::<bevy::animation::graph::AnimationGraph>()
        .add_systems(Update, attach_orc_hitbox_bones);

        app.finish();
        app.cleanup();

        let (male_scene, female_scene): (Handle<Scene>, Handle<Scene>) = {
            let server = app.world().resource::<AssetServer>();
            (
                server.load(GltfAssetLabel::Scene(0).from_asset("models/orc_male.glb")),
                server.load(GltfAssetLabel::Scene(0).from_asset("models/orc_female.glb")),
            )
        };

        let male_orc = app
            .world_mut()
            .spawn((
                Transform::from_xyz(0.0, 0.0, 0.0),
                GlobalTransform::default(),
                dummy_orc(),
            ))
            .with_children(|p| {
                p.spawn((
                    SceneRoot(male_scene),
                    Transform::from_rotation(Quat::from_rotation_y(std::f32::consts::PI))
                        .with_scale(Vec3::splat(ORC_MODEL_SCALE)),
                    GlobalTransform::default(),
                ));
            })
            .id();

        let mut female_data = dummy_orc();
        female_data.gender = OrcGender::Female;
        let female_orc = app
            .world_mut()
            .spawn((
                Transform::from_xyz(6.0, 0.0, 0.0),
                GlobalTransform::default(),
                female_data,
            ))
            .with_children(|p| {
                p.spawn((
                    SceneRoot(female_scene),
                    Transform::from_rotation(Quat::from_rotation_y(std::f32::consts::PI))
                        .with_scale(Vec3::splat(ORC_MODEL_SCALE)),
                    GlobalTransform::default(),
                ));
            })
            .id();

        let mut both_rigged = false;
        for _ in 0..400 {
            app.update();
            if app.world().get::<OrcHitboxBones>(male_orc).is_some()
                && app.world().get::<OrcHitboxBones>(female_orc).is_some()
            {
                // Une mise à jour supplémentaire garantit la propagation PostUpdate des GlobalTransform
                app.update();
                both_rigged = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            both_rigged,
            "OrcHitboxBones doit être attaché automatiquement sur orc_male.glb et orc_female.glb"
        );

        for (entity, base_x, gender, head_y) in [
            (male_orc, 0.0f32, OrcGender::Male, 1.98f32),
            (female_orc, 6.0f32, OrcGender::Female, 1.91f32),
        ] {
            let tf = *app.world().get::<Transform>(entity).unwrap();
            let bones = *app.world().get::<OrcHitboxBones>(entity).unwrap();
            let head_gtf = *app.world().get::<GlobalTransform>(bones.head).unwrap();
            assert!(
                head_gtf.translation().y > 1.70,
                "l'os Head glTF doit être propagé à hauteur de tête (obtenu {:?})",
                head_gtf.translation()
            );

            let built_rig = app
                .world_mut()
                .run_system_once(move |gtfs: Query<&GlobalTransform>| {
                    build_orc_hitbox_rig_from_bones(&tf, gender, &bones, &gtfs)
                })
                .unwrap()
                .expect("build_orc_hitbox_rig_from_bones doit réussir après propagation glTF");

            let h = evaluate_orc_projectile_hit(
                &built_rig,
                Vec3::new(base_x, head_y, 2.0),
                Vec3::new(base_x, head_y, -2.0),
                0.14,
                true,
            )
            .expect("tir tête glTF");
            assert_eq!(h.zone, HitZone::Head);

            let b = evaluate_orc_projectile_hit(
                &built_rig,
                Vec3::new(base_x, 1.42, 2.0),
                Vec3::new(base_x, 1.42, -2.0),
                0.14,
                true,
            )
            .expect("tir corps glTF");
            assert_eq!(b.zone, HitZone::Body);

            let l = evaluate_orc_projectile_hit(
                &built_rig,
                Vec3::new(base_x + 0.09, 0.55, 2.0),
                Vec3::new(base_x + 0.09, 0.55, -2.0),
                0.14,
                true,
            )
            .expect("tir jambe glTF");
            assert_eq!(l.zone, HitZone::Other);
        }
    }

    #[test]
    fn freeze_tag_hit_freezes_enemy_spawns_adjacent_loot_and_teammate_shot_unfreezes_without_changing_score() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .init_asset::<Scene>();

        let effect_assets = {
            let mut meshes = app.world_mut().resource_mut::<Assets<Mesh>>();
            let cube = meshes.add(Cuboid::new(0.1, 0.1, 0.1));
            drop(meshes);
            let mut mats = app.world_mut().resource_mut::<Assets<StandardMaterial>>();
            let m = mats.add(StandardMaterial::default());
            drop(mats);
            EffectAssets {
                confetti_cube: cube.clone(),
                bubble_sphere: cube.clone(),
                star_diamond: cube.clone(),
                shockwave_sphere: cube.clone(),
                splatter_quad: cube.clone(),
                palette_materials: vec![m.clone(); 7],
                splatter_materials: vec![vec![m]; 7],
                splatter_seq: std::sync::atomic::AtomicU32::new(0),
            }
        };

        let loot_assets = {
            let mut meshes = app.world_mut().resource_mut::<Assets<Mesh>>();
            let m_mesh = meshes.add(Cuboid::new(0.1, 0.1, 0.1));
            drop(meshes);
            let mut mats = app.world_mut().resource_mut::<Assets<StandardMaterial>>();
            let m_mat = mats.add(StandardMaterial::default());
            drop(mats);
            LootAssets {
                cross_vertical: m_mesh.clone(),
                cross_horizontal: m_mesh.clone(),
                halo_ring: m_mesh,
                health_material: m_mat.clone(),
                health_halo_material: m_mat.clone(),
                weapon_halo_material: m_mat,
            }
        };

        let (normal_mat, frozen_mat) = {
            let mut mats = app.world_mut().resource_mut::<Assets<StandardMaterial>>();
            (
                mats.add(StandardMaterial {
                    base_color: Color::srgb(0.4, 0.8, 0.4),
                    ..default()
                }),
                mats.add(StandardMaterial {
                    base_color: Color::srgb(0.32, 0.70, 1.0),
                    ..default()
                }),
            )
        };

        app.insert_resource(effect_assets)
            .insert_resource(loot_assets)
            .insert_resource(LootDropProbabilities::default())
            .insert_resource(WeaponCatalog {
                weapons: vec![
                    WeaponDefinition::builtin_fusil_chromatique(),
                    WeaponDefinition::builtin_hk416f(),
                ],
            })
            .insert_resource(SoundEngine::start(&AudioSettings {
                enabled: false,
                ..default()
            }))
            .insert_resource(MatchSession {
                game_mode: GameMode::FreezeTag,
                total_enemies: 2,
                enemies_remaining: 2,
                allies_total: 2,
                allies_active: 2,
                team_kills: 0,
                enemy_kills: 1,
                ..default()
            })
            .add_systems(Update, (handle_projectile_enemy_hits, sync_orc_frozen_visuals).chain());

        // 1) Ennemi actif à x = 0
        let enemy_e = app
            .world_mut()
            .spawn((Transform::from_xyz(0.0, 0.0, 0.0), dummy_orc()))
            .with_children(|p| {
                p.spawn(Transform::default());
            })
            .id();
        let enemy_mesh_e = app
            .world_mut()
            .spawn((
                MeshMaterial3d(normal_mat.clone()),
                OrcFreezeMaterial {
                    orc_entity: enemy_e,
                    normal: normal_mat.clone(),
                    frozen: frozen_mat.clone(),
                    applied_frozen: false,
                },
            ))
            .id();

        // 2) Coéquipier figé à x = 8 (avec 0 PV)
        let mut frozen_ally = dummy_orc();
        frozen_ally.team = Team::PlayerTeam;
        frozen_ally.hp = 0.0;
        frozen_ally.frozen = true;
        let ally_e = app
            .world_mut()
            .spawn((Transform::from_xyz(8.0, 0.0, 0.0), frozen_ally))
            .with_children(|p| {
                p.spawn(Transform::default());
            })
            .id();

        // Tir 1 (corps = -40 PV sur 100 PV) -> ne fige PAS encore l'ennemi !
        app.world_mut().spawn((
            Transform::from_xyz(0.0, 1.45, -0.5),
            ChromaProjectile {
                prev_pos: Vec3::new(0.0, 1.45, 1.5),
                velocity: Vec3::new(0.0, 0.0, -50.0),
                age: 0.02,
                max_lifetime: 2.0,
                color_index: 0,
                damage: 40.0,
                radius: 0.20,
                pending_world_hit: None,
            },
        ));

        app.update();

        let enemy_after_first = app.world().get::<EnemyOrc>(enemy_e).unwrap();
        assert!(!enemy_after_first.frozen, "l'ennemi ne doit pas être figé tant qu'il a des PV");
        assert!((enemy_after_first.hp - 60.0).abs() < 1e-4);
        assert_eq!(app.world().resource::<MatchSession>().team_kills, 0);
        assert_eq!(
            app.world_mut()
                .query_filtered::<&Transform, With<LootItem>>()
                .iter(app.world())
                .count(),
            0
        );

        // Tir 2 (tête = -100% PV -> 0 PV) -> fige l'ennemi (ne le despawn pas), +1 point, loot à côté, matériau bleu
        app.world_mut().spawn((
            Transform::from_xyz(0.0, 1.98, -0.5),
            ChromaProjectile {
                prev_pos: Vec3::new(0.0, 1.98, 1.5),
                velocity: Vec3::new(0.0, 0.0, -50.0),
                age: 0.02,
                max_lifetime: 2.0,
                color_index: 0,
                damage: 40.0,
                radius: 0.20,
                pending_world_hit: None,
            },
        ));

        // Tir du joueur sur son coéquipier figé -> ne le réactive PAS (il faut s'approcher + maintenir E 3s)
        app.world_mut().spawn((
            Transform::from_xyz(8.0, 1.45, -0.5),
            ChromaProjectile {
                prev_pos: Vec3::new(8.0, 1.45, 1.5),
                velocity: Vec3::new(0.0, 0.0, -50.0),
                age: 0.02,
                max_lifetime: 2.0,
                color_index: 1,
                damage: 40.0,
                radius: 0.20,
                pending_world_hit: None,
            },
        ));

        app.update();

        // L'ennemi existe toujours mais est figé (0 PV) et passé en matériau bleuté
        let enemy_orc = app
            .world()
            .get::<EnemyOrc>(enemy_e)
            .expect("en mode Chat, l'ennemi touché ne doit pas disparaître");
        assert!(enemy_orc.frozen, "l'ennemi à 0 PV doit être figé");
        assert!(enemy_orc.hp <= 0.0);
        let applied_mat = app.world().get::<MeshMaterial3d<StandardMaterial>>(enemy_mesh_e).unwrap();
        assert_eq!(
            applied_mat.0, frozen_mat,
            "le matériau de l'ennemi figé doit basculer vers le matériau bleuté"
        );

        // Un loot est apparu à côté de l'ennemi figé
        let loot_positions: Vec<Vec3> = app
            .world_mut()
            .query_filtered::<&Transform, With<LootItem>>()
            .iter(app.world())
            .map(|tf| tf.translation)
            .collect();
        assert_eq!(loot_positions.len(), 1, "un loot doit apparaître à côté de l'ennemi figé");
        let horiz_offset = Vec2::new(loot_positions[0].x, loot_positions[0].z).length();
        assert!(
            horiz_offset > 0.5 && horiz_offset < 2.5,
            "le loot doit apparaître à côté de l'ennemi (décalage horizontal: {horiz_offset})"
        );

        // Le coéquipier figé reste figé après un tir (le déblocage exige proximité + E pendant 3s)
        let ally_orc = app.world().get::<EnemyOrc>(ally_e).unwrap();
        assert!(ally_orc.frozen, "un tir ne doit plus débloquer un coéquipier figé");

        // +1 point pour l'équipe du joueur (ennemi figé)
        let session = app.world().resource::<MatchSession>();
        assert_eq!(session.team_kills, 1);
        assert_eq!(session.enemy_kills, 1);
    }

    #[test]
    fn freeze_tag_unfreezes_ally_by_holding_e_nearby_for_3_seconds() {
        use std::time::Duration;
        use bevy::time::TimeUpdateStrategy;
        use crate::config::ControlsConfig;

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::state::app::StatesPlugin))
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(50)))
            .init_state::<GameState>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<Assets<Image>>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<LogicalKeyState>()
            .insert_resource(ControlsConfig::default().resolve())
            .insert_resource(SoundEngine::start(&AudioSettings {
                enabled: false,
                ..default()
            }))
            .insert_resource(MatchSession {
                game_mode: GameMode::FreezeTag,
                team_kills: 2,
                enemy_kills: 1,
                ..default()
            })
            .init_resource::<ToastMessage>()
            .init_resource::<UnfreezeProgress>()
            .add_systems(Update, update_freeze_tag_unfreeze);

        let effect_assets = {
            let mut meshes = app.world_mut().resource_mut::<Assets<Mesh>>();
            let mut mats = Assets::<StandardMaterial>::default();
            let mut imgs = Assets::<Image>::default();
            EffectAssets::new(&mut meshes, &mut mats, &mut imgs)
        };
        app.insert_resource(effect_assets);

        app.world_mut()
            .resource_mut::<NextState<GameState>>()
            .set(GameState::Playing);
        app.update();

        // Joueur loin du coéquipier figé
        let player_e = app
            .world_mut()
            .spawn((
                Transform::from_xyz(0.0, 0.0, 0.0),
                Player {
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
                },
            ))
            .id();

        let mut frozen_ally = dummy_orc();
        frozen_ally.team = Team::PlayerTeam;
        frozen_ally.hp = 0.0;
        frozen_ally.frozen = true;
        let ally_e = app
            .world_mut()
            .spawn((Transform::from_xyz(10.0, 0.0, 0.0), frozen_ally))
            .id();

        // 1) Trop loin + E maintenu -> aucune progression
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyE);
        app.update();
        {
            let prog = app.world().resource::<UnfreezeProgress>();
            assert!(!prog.in_range);
            assert!(!prog.active);
            assert_eq!(prog.elapsed, 0.0);
        }

        // 2) À portée, sans appuyer sur E -> in_range = true, active = false
        app.world_mut()
            .get_mut::<Transform>(player_e)
            .unwrap()
            .translation = Vec3::new(8.5, 0.0, 0.0);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(KeyCode::KeyE);
        app.update();
        {
            let prog = app.world().resource::<UnfreezeProgress>();
            assert!(prog.in_range);
            assert!(!prog.active);
            assert_eq!(prog.elapsed, 0.0);
        }

        // 3) Maintien de E pendant 1.5s (30 ticks de 50ms) -> progression à 50%, encore figé
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyE);
        for _ in 0..30 {
            app.update();
        }
        {
            let prog = app.world().resource::<UnfreezeProgress>();
            assert!(prog.in_range);
            assert!(prog.active);
            assert!((prog.ratio() - 0.5).abs() < 0.05, "ratio attendu ~0.5, obtenu {}", prog.ratio());
            assert!(app.world().get::<EnemyOrc>(ally_e).unwrap().frozen);
        }

        // 4) Relâchement de E -> réinitialisation de la progression
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(KeyCode::KeyE);
        app.update();
        {
            let prog = app.world().resource::<UnfreezeProgress>();
            assert!(prog.in_range);
            assert!(!prog.active);
            assert_eq!(prog.elapsed, 0.0);
        }

        // 5) Maintien continu de E pendant 3.0s (60 ticks de 50ms) -> coéquipier débloqué !
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyE);
        for _ in 0..60 {
            app.update();
        }
        let ally = app.world().get::<EnemyOrc>(ally_e).unwrap();
        assert!(!ally.frozen, "le coéquipier doit être débloqué après 3s de maintien de E");
        assert!((ally.hp - ally.max_hp).abs() < 1e-4);
        let prog = app.world().resource::<UnfreezeProgress>();
        assert!(!prog.active);
        assert_eq!(prog.elapsed, 0.0);
        let session = app.world().resource::<MatchSession>();
        assert_eq!(session.team_kills, 2);
        assert_eq!(session.enemy_kills, 1);
    }

    #[test]
    fn freeze_tag_match_ends_when_entire_team_is_frozen() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::state::app::StatesPlugin))
            .init_state::<GameState>()
            .insert_resource(SoundEngine::start(&AudioSettings {
                enabled: false,
                ..default()
            }))
            .insert_resource(MatchSession {
                game_mode: GameMode::FreezeTag,
                time_remaining: 120.0,
                total_enemies: 2,
                enemies_remaining: 2,
                allies_total: 2,
                allies_active: 2,
                ..default()
            })
            .add_systems(Update, evaluate_match_rules);

        app.world_mut()
            .resource_mut::<NextState<GameState>>()
            .set(GameState::Playing);
        app.update();

        // Joueur actif + 1 allié actif + 2 ennemis tous figés -> victoire immédiate !
        app.world_mut().spawn(Player {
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
        });
        let mut ally = dummy_orc();
        ally.team = Team::PlayerTeam;
        app.world_mut().spawn(ally);

        for _ in 0..2 {
            let mut e = dummy_orc();
            e.team = Team::EnemyTeam;
            e.frozen = true;
            app.world_mut().spawn(e);
        }

        app.update();
        app.update();

        assert_eq!(
            *app.world().resource::<State<GameState>>().get(),
            GameState::MatchEnded
        );
        assert_eq!(
            app.world().resource::<MatchSession>().outcome,
            Some(MatchOutcome::VictoryAllEnemiesFrozen)
        );
    }
}
