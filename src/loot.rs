use std::fs;
use std::path::Path;

use bevy::prelude::*;
use rand::Rng;
use serde::{Deserialize, Serialize};

use crate::audio::{SoundEffect, SoundEngine};
use crate::effects::{EffectAssets, spawn_arrival_sparkles};
use crate::map::MapEntity;
use crate::player::{GameState, PLAYER_RADIUS, Player, ToastMessage};
use crate::weapon::{BlasterState, WeaponCatalog};

pub const LOOT_CONFIG_FILE: &str = "config/loot.toml";
pub const DEFAULT_HEALTH_RESTORE: i32 = 20;
const LOOT_LIFETIME_SECS: f32 = 28.0;
const LOOT_PICKUP_RADIUS: f32 = 1.15;

/// Type d'item pouvant apparaître à la mort d'un ennemi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LootDropKind {
    /// Soin qui restaure des points de vie (+20 PV par défaut).
    HealthPack { amount: i32 },
    /// Nouvelle arme tirée parmi les armes disponibles dans le `WeaponCatalog`.
    Weapon { weapon_index: usize },
}

/// Classe de configuration définissant les probabilités d'apparition des items
/// lâchés lorsqu'un ennemi est éliminé.
///
/// - `health_pack_chance` : probabilité (0.0 à 1.0) de faire apparaître un bonus `+20 PV`.
/// - `weapon_drop_chance` : probabilité (0.0 à 1.0) de faire apparaître une nouvelle arme.
/// - Le complément `1.0 - (health_pack_chance + weapon_drop_chance)` correspond à aucun drop.
///   Si la somme dépasse `1.0`, les deux probabilités sont normalisées proportionnellement.
#[derive(Resource, Debug, Clone, Serialize, Deserialize)]
pub struct LootDropProbabilities {
    pub health_pack_chance: f32,
    pub weapon_drop_chance: f32,
    #[serde(default = "default_health_restore")]
    pub health_restore_amount: i32,
}

impl Default for LootDropProbabilities {
    fn default() -> Self {
        Self {
            health_pack_chance: 0.45,
            weapon_drop_chance: 0.25,
            health_restore_amount: DEFAULT_HEALTH_RESTORE,
        }
    }
}

impl LootDropProbabilities {
    /// Crée une table de probabilités personnalisée avec le bonus de vie par défaut (+20 PV).
    #[allow(dead_code)]
    pub fn new(health_pack_chance: f32, weapon_drop_chance: f32) -> Self {
        Self {
            health_pack_chance: health_pack_chance.max(0.0),
            weapon_drop_chance: weapon_drop_chance.max(0.0),
            health_restore_amount: DEFAULT_HEALTH_RESTORE,
        }
    }

    /// Charge `config/loot.toml` s'il existe, sinon crée le fichier avec les probabilités par défaut.
    pub fn load_or_create() -> Self {
        let path = Path::new(LOOT_CONFIG_FILE);
        if let Ok(raw) = fs::read_to_string(path) {
            match toml::from_str::<Self>(&raw) {
                Ok(cfg) => return cfg.sanitized(),
                Err(err) => {
                    eprintln!(
                        "[Loot] Erreur TOML dans {}: {} — valeurs par défaut utilisées.",
                        path.display(),
                        err
                    );
                }
            }
        }

        let cfg = Self::default();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let content = format!(
            "# ==============================================================================\n\
             # Marthor - Probabilités d'apparition des items (Loot)\n\
             # ==============================================================================\n\
             # Valeurs entre 0.0 et 1.0. Le reste (1.0 - somme) correspond à aucun item.\n\
             # Si la somme dépasse 1.0, les probabilités sont normalisées proportionnellement.\n\n\
             health_pack_chance = {:.2}\n\
             weapon_drop_chance = {:.1}\n\
             health_restore_amount = {}\n",
            cfg.health_pack_chance, cfg.weapon_drop_chance, cfg.health_restore_amount
        );
        let _ = fs::write(path, content);
        cfg
    }

    /// Retourne les probabilités effectives `(p_health, p_weapon)` normalisées dans `[0.0, 1.0]`.
    pub fn effective_probabilities(&self) -> (f32, f32) {
        let h = self.health_pack_chance.max(0.0);
        let w = self.weapon_drop_chance.max(0.0);
        let sum = h + w;
        if sum <= 0.0 {
            (0.0, 0.0)
        } else if sum > 1.0 {
            (h / sum, w / sum)
        } else {
            (h, w)
        }
    }

    /// Probabilité qu'aucun item n'apparaisse.
    #[allow(dead_code)]
    pub fn nothing_chance(&self) -> f32 {
        let (h, w) = self.effective_probabilities();
        (1.0 - (h + w)).max(0.0)
    }

    fn sanitized(mut self) -> Self {
        self.health_pack_chance = self.health_pack_chance.max(0.0);
        self.weapon_drop_chance = self.weapon_drop_chance.max(0.0);
        if self.health_restore_amount <= 0 {
            self.health_restore_amount = DEFAULT_HEALTH_RESTORE;
        }
        self
    }

    /// Calcule les probabilités effectives `(p_health, p_weapon)` en tenant compte des armes
    /// déjà possédées par le joueur ou déjà présentes au sol en tant que loot.
    ///
    /// - Le joueur démarre avec l'arme 01 (index `0`), qui ne fait pas partie du pool de loot.
    /// - Chaque autre arme (`1..available_weapons`) dispose d'une part égale de `weapon_drop_chance`.
    /// - Si une arme est déjà possédée ou déjà au sol, sa probabilité d'apparition est transférée
    ///   à celle du health pack (`p_health`). La probabilité de ne rien faire apparaître reste inchangée.
    pub fn adjusted_probabilities(
        &self,
        available_weapons: usize,
        unavailable_weapons: &[usize],
    ) -> (f32, f32) {
        let (p_health, p_weapon) = self.effective_probabilities();
        let total_lootable = available_weapons.saturating_sub(1);
        if total_lootable == 0 {
            return (p_health + p_weapon, 0.0);
        }

        let remaining_lootable = (1..available_weapons)
            .filter(|idx| !unavailable_weapons.contains(idx))
            .count();

        let effective_weapon = p_weapon * (remaining_lootable as f32 / total_lootable as f32);
        let transferred_to_health = p_weapon - effective_weapon;
        (p_health + transferred_to_health, effective_weapon)
    }

    /// Tire aléatoirement un item à faire apparaître (ou `None`) selon les probabilités ajustées.
    ///
    /// Seules les armes (`1..available_weapons`) absentes de `unavailable_weapons` peuvent tomber ;
    /// la probabilité des armes déjà possédées ou déjà au sol est reportée sur le health pack.
    pub fn roll_drop(
        &self,
        rng: &mut impl Rng,
        available_weapons: usize,
        unavailable_weapons: &[usize],
    ) -> Option<LootDropKind> {
        let (p_health, p_weapon) =
            self.adjusted_probabilities(available_weapons, unavailable_weapons);
        if p_health + p_weapon <= 0.0 {
            return None;
        }

        let roll: f32 = rng.gen_range(0.0..1.0);
        if roll < p_health {
            return Some(LootDropKind::HealthPack {
                amount: self.health_restore_amount.max(1),
            });
        }

        if roll < p_health + p_weapon {
            let candidates: Vec<usize> = (1..available_weapons)
                .filter(|idx| !unavailable_weapons.contains(idx))
                .collect();
            if !candidates.is_empty() {
                let chosen_weapon = candidates[rng.gen_range(0..candidates.len())];
                return Some(LootDropKind::Weapon {
                    weapon_index: chosen_weapon,
                });
            }
        }

        None
    }

    /// Comme `roll_drop`, mais garantit l'apparition d'un loot tant qu'au moins une probabilité
    /// est strictement positive (utilisé en mode « Chat » lorsqu'un ennemi est figé).
    /// Conserve le ratio configuré entre health pack et armes disponibles.
    pub fn roll_guaranteed_drop(
        &self,
        rng: &mut impl Rng,
        available_weapons: usize,
        unavailable_weapons: &[usize],
    ) -> Option<LootDropKind> {
        let (p_health, p_weapon) =
            self.adjusted_probabilities(available_weapons, unavailable_weapons);
        let total = p_health + p_weapon;
        if total <= 0.0 {
            return None;
        }

        let roll: f32 = rng.gen_range(0.0..total);
        if roll < p_health {
            return Some(LootDropKind::HealthPack {
                amount: self.health_restore_amount.max(1),
            });
        }

        let candidates: Vec<usize> = (1..available_weapons)
            .filter(|idx| !unavailable_weapons.contains(idx))
            .collect();
        if !candidates.is_empty() {
            let chosen_weapon = candidates[rng.gen_range(0..candidates.len())];
            Some(LootDropKind::Weapon {
                weapon_index: chosen_weapon,
            })
        } else {
            Some(LootDropKind::HealthPack {
                amount: self.health_restore_amount.max(1),
            })
        }
    }
}

/// Maillages et matériaux partagés pour les items ramassables dans l'arène.
#[derive(Resource)]
pub struct LootAssets {
    pub cross_vertical: Handle<Mesh>,
    pub cross_horizontal: Handle<Mesh>,
    pub halo_ring: Handle<Mesh>,
    pub health_material: Handle<StandardMaterial>,
    pub health_halo_material: Handle<StandardMaterial>,
    pub weapon_halo_material: Handle<StandardMaterial>,
}

pub fn setup_loot_assets(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let health_color = Color::srgb(0.95, 0.14, 0.18);
    let health_lin = health_color.to_linear();
    let health_material = materials.add(StandardMaterial {
        base_color: health_color,
        emissive: LinearRgba::new(
            health_lin.red * 1.9,
            health_lin.green * 1.9,
            health_lin.blue * 1.9,
            1.0,
        ),
        perceptual_roughness: 0.20,
        metallic: 0.08,
        ..default()
    });

    let health_halo_material = materials.add(StandardMaterial {
        base_color: Color::srgb(1.0, 0.38, 0.40),
        emissive: LinearRgba::new(2.2, 0.35, 0.35, 1.0),
        perceptual_roughness: 0.25,
        ..default()
    });

    let weapon_halo_material = materials.add(StandardMaterial {
        base_color: Color::srgb(1.0, 0.84, 0.24),
        emissive: LinearRgba::new(2.4, 1.8, 0.35, 1.0),
        perceptual_roughness: 0.20,
        metallic: 0.25,
        ..default()
    });

    commands.insert_resource(LootAssets {
        cross_vertical: meshes.add(Cuboid::new(0.18, 0.56, 0.18)),
        cross_horizontal: meshes.add(Cuboid::new(0.56, 0.18, 0.18)),
        halo_ring: meshes.add(Torus::new(0.045, 0.46)),
        health_material,
        health_halo_material,
        weapon_halo_material,
    });
}

/// Composant porté par tout item ramassable au sol (soin +20 PV ou arme).
#[derive(Component)]
pub struct LootItem {
    pub kind: LootDropKind,
    pub base_y: f32,
    pub age: f32,
    pub lifetime: f32,
    pub phase: f32,
}

/// Tente de faire apparaître un item aléatoire à la position d'un ennemi éliminé.
/// Retourne le type d'item effectivement apparu (`None` si aucun loot n'a été généré).
pub fn try_spawn_enemy_loot(
    commands: &mut Commands,
    probabilities: &LootDropProbabilities,
    loot_assets: &LootAssets,
    weapon_catalog: &WeaponCatalog,
    asset_server: &AssetServer,
    unavailable_weapons: &[usize],
    ground_position: Vec3,
) -> Option<LootDropKind> {
    let mut rng = rand::thread_rng();
    let kind =
        probabilities.roll_drop(&mut rng, weapon_catalog.weapons.len(), unavailable_weapons)?;
    spawn_loot_item_entity(
        commands,
        loot_assets,
        weapon_catalog,
        asset_server,
        kind,
        ground_position,
        rng.gen_range(0.0..std::f32::consts::TAU),
    );
    Some(kind)
}

/// Fait apparaître un item garanti à côté d'un ennemi figé en mode « Chat »,
/// en respectant le ratio configuré et les armes déjà disponibles.
pub fn spawn_guaranteed_enemy_loot(
    commands: &mut Commands,
    probabilities: &LootDropProbabilities,
    loot_assets: &LootAssets,
    weapon_catalog: &WeaponCatalog,
    asset_server: &AssetServer,
    unavailable_weapons: &[usize],
    ground_position: Vec3,
) -> Option<LootDropKind> {
    let mut rng = rand::thread_rng();
    let kind = probabilities.roll_guaranteed_drop(
        &mut rng,
        weapon_catalog.weapons.len(),
        unavailable_weapons,
    )?;
    spawn_loot_item_entity(
        commands,
        loot_assets,
        weapon_catalog,
        asset_server,
        kind,
        ground_position,
        rng.gen_range(0.0..std::f32::consts::TAU),
    );
    Some(kind)
}

fn spawn_loot_item_entity(
    commands: &mut Commands,
    loot_assets: &LootAssets,
    weapon_catalog: &WeaponCatalog,
    asset_server: &AssetServer,
    kind: LootDropKind,
    ground_position: Vec3,
    phase: f32,
) {
    let base_y = ground_position.y.max(0.0) + 0.78;
    let spawn_pos = Vec3::new(ground_position.x, base_y, ground_position.z);

    match kind {
        LootDropKind::HealthPack { .. } => {
            commands
                .spawn((
                    Transform::from_translation(spawn_pos).with_scale(Vec3::splat(0.1)),
                    Visibility::default(),
                    LootItem {
                        kind,
                        base_y,
                        age: 0.0,
                        lifetime: LOOT_LIFETIME_SECS,
                        phase,
                    },
                    MapEntity,
                ))
                .with_children(|parent| {
                    // Croix rouge lumineuse (+20 PV)
                    parent.spawn((
                        Mesh3d(loot_assets.cross_vertical.clone()),
                        MeshMaterial3d(loot_assets.health_material.clone()),
                        Transform::default(),
                    ));
                    parent.spawn((
                        Mesh3d(loot_assets.cross_horizontal.clone()),
                        MeshMaterial3d(loot_assets.health_material.clone()),
                        Transform::default(),
                    ));
                    // Anneau de mise en valeur au sol
                    parent.spawn((
                        Mesh3d(loot_assets.halo_ring.clone()),
                        MeshMaterial3d(loot_assets.health_halo_material.clone()),
                        Transform::from_xyz(0.0, -0.45, 0.0),
                    ));
                    parent.spawn((
                        PointLight {
                            color: Color::srgb(1.0, 0.22, 0.24),
                            intensity: 45_000.0,
                            range: 5.5,
                            shadows_enabled: false,
                            ..default()
                        },
                        Transform::from_xyz(0.0, 0.15, 0.0),
                    ));
                });
        }
        LootDropKind::Weapon { weapon_index } => {
            let def = weapon_catalog.get(weapon_index);
            let scene_handle: Handle<Scene> =
                asset_server.load(GltfAssetLabel::Scene(0).from_asset(def.skin.model_path.clone()));
            let raw_scale = if def.skin.model_scale >= 0.80 {
                def.skin.model_scale * 0.88
            } else {
                def.skin.model_scale * 1.45
            };
            let model_scale = raw_scale.clamp(0.25, 0.92);

            commands
                .spawn((
                    Transform::from_translation(spawn_pos).with_scale(Vec3::splat(0.1)),
                    Visibility::default(),
                    LootItem {
                        kind,
                        base_y,
                        age: 0.0,
                        lifetime: LOOT_LIFETIME_SECS,
                        phase,
                    },
                    MapEntity,
                ))
                .with_children(|parent| {
                    parent.spawn((
                        SceneRoot(scene_handle),
                        Transform::from_xyz(0.0, 0.05, 0.0)
                            .with_rotation(Quat::from_rotation_z(0.18))
                            .with_scale(Vec3::splat(model_scale)),
                    ));
                    parent.spawn((
                        Mesh3d(loot_assets.halo_ring.clone()),
                        MeshMaterial3d(loot_assets.weapon_halo_material.clone()),
                        Transform::from_xyz(0.0, -0.45, 0.0),
                    ));
                    parent.spawn((
                        PointLight {
                            color: Color::srgb(1.0, 0.85, 0.30),
                            intensity: 55_000.0,
                            range: 6.0,
                            shadows_enabled: false,
                            ..default()
                        },
                        Transform::from_xyz(0.0, 0.2, 0.0),
                    ));
                });
        }
    }
}

/// Anime les items au sol (flottement, rotation, disparition en fin de vie)
/// et applique leur effet lorsque le joueur passe dessus.
pub fn update_loot_items(
    mut commands: Commands,
    state: Res<State<GameState>>,
    time: Res<Time>,
    effect_assets: Res<EffectAssets>,
    weapon_catalog: Res<WeaponCatalog>,
    sound: Res<SoundEngine>,
    mut blaster: Option<ResMut<BlasterState>>,
    mut toast: ResMut<ToastMessage>,
    mut player_q: Query<(&mut Player, &Transform), Without<LootItem>>,
    mut items_q: Query<(Entity, &mut Transform, &mut LootItem)>,
) {
    let dt = time.delta_secs();
    let t = time.elapsed_secs();
    let is_playing = *state.get() == GameState::Playing;

    let mut player_entry = player_q.single_mut().ok();

    for (entity, mut tf, mut item) in &mut items_q {
        item.age += dt;
        if item.age >= item.lifetime {
            commands.entity(entity).despawn();
            continue;
        }

        // Animation de flottement, rotation et apparition/disparition fluide
        tf.translation.y = item.base_y + (t * 2.8 + item.phase).sin() * 0.14;
        tf.rotate_y(2.1 * dt);

        let scale = if item.age < 0.22 {
            let p = item.age / 0.22;
            1.0 - (1.0 - p).powi(3)
        } else {
            let remaining = item.lifetime - item.age;
            if remaining < 0.6 {
                (remaining / 0.6).clamp(0.0, 1.0)
            } else {
                1.0
            }
        };
        tf.scale = Vec3::splat(scale.max(0.01));

        if !is_playing || item.age < 0.25 {
            continue;
        }

        let Some((ref mut player, player_tf)) = player_entry else {
            continue;
        };

        let horiz_dist = Vec2::new(
            player_tf.translation.x - tf.translation.x,
            player_tf.translation.z - tf.translation.z,
        )
        .length();
        let vert_dist = (player_tf.translation.y + 0.9 - tf.translation.y).abs();

        if horiz_dist > PLAYER_RADIUS + LOOT_PICKUP_RADIUS || vert_dist > 1.9 {
            continue;
        }

        match item.kind {
            LootDropKind::HealthPack { amount } => {
                // Ne consomme pas le soin si le joueur a déjà tous ses PV
                if player.hp >= player.max_hp {
                    continue;
                }
                let before = player.hp;
                player.hp = (player.hp + amount).min(player.max_hp);
                let gained = player.hp - before;

                spawn_arrival_sparkles(&mut commands, &effect_assets, tf.translation);
                sound.play_pitched(SoundEffect::WeaponReloadReady, 1.28);
                toast.show(
                    format!("+{} PV ! ({}/{})", gained, player.hp, player.max_hp),
                    2.0,
                );
                commands.entity(entity).despawn();
            }
            LootDropKind::Weapon { weapon_index } => {
                if let Some(ref mut b) = blaster {
                    let def = weapon_catalog.get(weapon_index);
                    let newly_unlocked = b.unlock_weapon(weapon_index);
                    let switched_weapon = b.weapon_index != weapon_index;
                    b.weapon_index = weapon_index;
                    b.reset_for_weapon(def);
                    if newly_unlocked || switched_weapon {
                        b.skin_dirty = true;
                        toast.show(
                            crate::i18n::tf("toast.weapon_new", &[("weapon", &def.display_name())]),
                            2.5,
                        );
                    } else {
                        toast.show(
                            crate::i18n::tf("toast.weapon_picked", &[("weapon", &def.display_name())]),
                            2.0,
                        );
                    }
                    spawn_arrival_sparkles(&mut commands, &effect_assets, tf.translation);
                    sound.play_pitched(SoundEffect::WaveFanfare, 1.15);
                    commands.entity(entity).despawn();
                }
            }
        }
    }
}

fn default_health_restore() -> i32 {
    DEFAULT_HEALTH_RESTORE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_probabilities_sum_within_unit_interval() {
        let p = LootDropProbabilities::default();
        let (h, w) = p.effective_probabilities();
        assert!((h - 0.45).abs() < 1e-5);
        assert!((w - 0.25).abs() < 1e-5);
        assert!((p.nothing_chance() - 0.30).abs() < 1e-5);
        assert_eq!(p.health_restore_amount, 20);
    }

    #[test]
    fn probabilities_above_one_are_normalized() {
        let p = LootDropProbabilities::new(0.8, 0.8);
        let (h, w) = p.effective_probabilities();
        assert!((h - 0.5).abs() < 1e-5);
        assert!((w - 0.5).abs() < 1e-5);
        assert!(p.nothing_chance() <= 1e-5);
    }

    #[test]
    fn zero_probabilities_never_drop() {
        let p = LootDropProbabilities::new(0.0, 0.0);
        let mut rng = rand::thread_rng();
        for _ in 0..64 {
            assert_eq!(p.roll_drop(&mut rng, 3, &[0]), None);
        }
    }

    #[test]
    fn guaranteed_health_drop_restores_twenty_hp() {
        let p = LootDropProbabilities::new(1.0, 0.0);
        let mut rng = rand::thread_rng();
        for _ in 0..32 {
            assert_eq!(
                p.roll_drop(&mut rng, 3, &[0]),
                Some(LootDropKind::HealthPack { amount: 20 })
            );
        }
    }

    #[test]
    fn guaranteed_weapon_drop_only_picks_unowned_non_starter_weapons() {
        let p = LootDropProbabilities::new(0.0, 1.0);
        let mut rng = rand::thread_rng();
        // Avec 2 armes (01 départ, 02 non possédée) : 100% arme 02
        for _ in 0..32 {
            assert_eq!(
                p.roll_drop(&mut rng, 2, &[0]),
                Some(LootDropKind::Weapon { weapon_index: 1 })
            );
        }
        // Avec 3 armes dont la 02 déjà possédée : 50% arme 03 et 50% health pack (jamais 01 ni 02)
        for _ in 0..64 {
            match p.roll_drop(&mut rng, 3, &[0, 1]) {
                Some(LootDropKind::Weapon { weapon_index: 2 })
                | Some(LootDropKind::HealthPack { amount: 20 }) => {}
                other => panic!(
                    "attendait l'arme 2 ou un health pack (proba transférée), obtenu {:?}",
                    other
                ),
            }
        }
    }

    #[test]
    fn existing_weapon_probability_is_added_to_health_pack_chance() {
        let p = LootDropProbabilities::default(); // 0.45 health, 0.25 weapon, 0.30 nothing

        // 2 armes au catalogue (01 départ + 02 lootable) :
        let (h0, w0) = p.adjusted_probabilities(2, &[0]);
        assert!((h0 - 0.45).abs() < 1e-5);
        assert!((w0 - 0.25).abs() < 1e-5);

        // Si l'arme 02 est déjà possédée ou déjà au sol, sa proba (0.25) s'ajoute au health pack -> 0.70
        let (h1, w1) = p.adjusted_probabilities(2, &[0, 1]);
        assert!((h1 - 0.70).abs() < 1e-5);
        assert!(w1.abs() < 1e-5);

        // 3 armes au catalogue (01 départ + 02 et 03 lootables, 0.125 chacune) :
        let (h_partial, w_partial) = p.adjusted_probabilities(3, &[0, 1]);
        assert!((h_partial - 0.575).abs() < 1e-5);
        assert!((w_partial - 0.125).abs() < 1e-5);

        // Toutes les armes déjà possédées -> toute la proba d'arme passe sur le health pack
        let (h_all, w_all) = p.adjusted_probabilities(3, &[0, 1, 2]);
        assert!((h_all - 0.70).abs() < 1e-5);
        assert!(w_all.abs() < 1e-5);

        // Catalogue avec uniquement l'arme 01 -> toute la proba d'arme passe sur le health pack
        let (h_single, w_single) = p.adjusted_probabilities(1, &[0]);
        assert!((h_single - 0.70).abs() < 1e-5);
        assert!(w_single.abs() < 1e-5);
    }

    #[test]
    fn weapon_drop_becomes_health_pack_when_all_weapons_already_exist() {
        let p = LootDropProbabilities::new(0.0, 1.0);
        let mut rng = rand::thread_rng();
        for _ in 0..32 {
            assert_eq!(
                p.roll_drop(&mut rng, 2, &[0, 1]),
                Some(LootDropKind::HealthPack { amount: 20 })
            );
        }
    }
}
