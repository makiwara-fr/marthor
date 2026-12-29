use std::fs;
use std::path::Path;

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::input::mouse::MouseWheel;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use rand::Rng;
use serde::{Deserialize, Serialize};

use crate::audio::{SoundEffect, SoundEngine};
use crate::config::{LogicalKeyState, ResolvedControls, VideoAudioConfig};
use crate::effects::{CHROMA_PALETTE, EffectAssets};
use crate::map::{ArenaMap, WorldHit};
use crate::player::{
    GameState, Player, PlayerCamera, ToastMessage, crouch_spread_multiplier,
};

pub const WEAPONS_DIR: &str = "weapons";
pub const DEFAULT_WEAPON_FILE: &str = "weapons/01_fusil_chromatique.toml";
pub const HK416F_WEAPON_FILE: &str = "weapons/02_hk416f.toml";
const BUILTIN_FIRST_WEAPON_TOML: &str = include_str!("../weapons/01_fusil_chromatique.toml");
const BUILTIN_HK416F_WEAPON_TOML: &str = include_str!("../weapons/02_hk416f.toml");

/// Zone anatomique touchée lors d'un tir sur un ennemi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitZone {
    /// Tir dans la tête : retire 100 % des PV (-100 % PV, élimination immédiate).
    Head,
    /// Tir dans le corps (torse, poitrine, abdomen, bassin) : -100 % du fire damage.
    Body,
    /// Reste (bras, mains, jambes, pieds, extrémités) : -20 % du fire damage.
    Other,
}

impl HitZone {
    pub const HEAD_MAX_HP_RATIO: f32 = 1.0;
    pub const BODY_FIRE_DAMAGE_MULTIPLIER: f32 = 1.0;
    pub const OTHER_FIRE_DAMAGE_MULTIPLIER: f32 = 0.20;

    /// Calcule les dégâts infligés (PV retirés) selon la zone d'impact :
    /// - `Head`  : 100 % des PV max de la cible (`-100% PV`)
    /// - `Body`  : 100 % du `fire_damage` de l'arme (`-100% du fire damage`)
    /// - `Other` : 20 % du `fire_damage` de l'arme (`-20% du fire damage`)
    pub fn compute_damage(self, fire_damage: f32, target_max_hp: f32) -> f32 {
        let fire_dmg = fire_damage.max(0.0);
        let max_hp = target_max_hp.max(0.0);
        match self {
            Self::Head => max_hp * Self::HEAD_MAX_HP_RATIO,
            Self::Body => fire_dmg * Self::BODY_FIRE_DAMAGE_MULTIPLIER,
            Self::Other => fire_dmg * Self::OTHER_FIRE_DAMAGE_MULTIPLIER,
        }
    }

    pub fn label_fr(self) -> &'static str {
        match self {
            Self::Head => "TÊTE",
            Self::Body => "CORPS",
            Self::Other => "EXTRÉMITÉ",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaponFirepower {
    pub label: String,
    pub damage: f32,
    #[serde(default = "default_proj_speed")]
    pub projectile_speed: f32,
    #[serde(default = "default_proj_radius")]
    pub projectile_radius: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaponFireRate {
    pub label: String,
    pub rounds_per_second: f32,
    #[serde(default = "default_true")]
    pub automatic: bool,
}

impl WeaponFireRate {
    pub fn shot_interval_secs(&self) -> f32 {
        1.0 / self.rounds_per_second.max(0.2)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaponMagazine {
    pub capacity: u32,
    #[serde(default = "default_reload_secs")]
    pub reload_duration_secs: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaponAccuracy {
    pub label: String,
    /// Libellé de précision affiché en visée optique Red Dot / ADS (ex: "Excellente").
    #[serde(default)]
    pub ads_label: Option<String>,
    /// Indice normalisé entre 0.0 et 1.0 (ex: 0.86 = Bonne précision).
    pub rating: f32,
    /// Indice normalisé en visée Red Dot (ex: 0.98 = Excellente précision).
    #[serde(default)]
    pub ads_rating: Option<f32>,
    /// Cône de dispersion angulaire minimal en degrés (tir normal au jugé).
    pub base_spread_deg: f32,
    /// Cône de dispersion angulaire minimal en visée Red Dot / ADS.
    #[serde(default)]
    pub ads_base_spread_deg: Option<f32>,
    /// Ouverture supplémentaire par tir consécutif en degrés.
    pub bloom_per_shot_deg: f32,
    /// Multiplicateur de bloom appliqué en visée Red Dot.
    #[serde(default = "default_one")]
    pub ads_bloom_multiplier: f32,
    /// Dispersion maximale en degrés (tir normal).
    pub max_spread_deg: f32,
    /// Dispersion maximale en degrés en visée Red Dot lors d'un tir soutenu à cadence élevée.
    #[serde(default)]
    pub ads_max_spread_deg: Option<f32>,
    /// Vitesse de resserrement du viseur en degrés/seconde.
    pub recovery_deg_per_sec: f32,
    /// Délai avant que la précision ne commence à se resserrer après un tir (pénalise un rythme trop élevé).
    #[serde(default)]
    pub bloom_recovery_delay_secs: f32,
    /// Stress de cadence ajouté à chaque tir (s'accumule si le rythme de tir dépasse la récupération).
    #[serde(default)]
    pub cadence_stress_per_shot: f32,
    /// Vitesse de dissipation du stress de cadence par seconde.
    #[serde(default = "default_cadence_stress_decay")]
    pub cadence_stress_decay_per_sec: f32,
    /// Facteur d'amplification non linéaire du bloom lorsque le rythme de tir est trop élevé.
    #[serde(default)]
    pub cadence_bloom_escalation: f32,
    #[serde(default = "default_move_penalty")]
    pub move_penalty_multiplier: f32,
    #[serde(default = "default_air_penalty")]
    pub air_penalty_multiplier: f32,
}

impl WeaponAccuracy {
    pub fn base_spread_at(&self, ads_blend: f32) -> f32 {
        let b = ads_blend.clamp(0.0, 1.0);
        let ads_base = self.ads_base_spread_deg.unwrap_or(self.base_spread_deg);
        self.base_spread_deg + (ads_base - self.base_spread_deg) * b
    }

    pub fn max_spread_at(&self, ads_blend: f32) -> f32 {
        let b = ads_blend.clamp(0.0, 1.0);
        let ads_max = self.ads_max_spread_deg.unwrap_or(self.max_spread_deg);
        self.max_spread_deg + (ads_max - self.max_spread_deg) * b
    }

    /// Calcule l'augmentation de dispersion d'un tir en tenant compte de la visée Red Dot
    /// et de la pénalité d'emballement lorsque le rythme de tir est trop élevé.
    pub fn shot_bloom_increment(&self, ads_blend: f32, cadence_stress: f32) -> f32 {
        let b = ads_blend.clamp(0.0, 1.0);
        let ads_mult = 1.0 + (self.ads_bloom_multiplier - 1.0) * b;
        let cadence_mult = 1.0 + cadence_stress.max(0.0) * self.cadence_bloom_escalation.max(0.0);
        self.bloom_per_shot_deg * ads_mult * cadence_mult
    }

    /// Retourne le qualificatif de précision effectif en temps réel ("Bonne", "Excellente",
    /// ou dégradé vers "Moyenne" / "Faible" si la cadence de tir soutenue est trop élevée).
    pub fn effective_label<'a>(&'a self, ads_blend: f32, dynamic_bloom_deg: f32) -> &'a str {
        let in_ads = ads_blend >= 0.5;
        let base_label = if in_ads {
            self.ads_label.as_deref().unwrap_or(self.label.as_str())
        } else {
            self.label.as_str()
        };

        let max_bloom = (self.max_spread_at(ads_blend) - self.base_spread_at(ads_blend)).max(0.25);
        let bloom_ratio = (dynamic_bloom_deg / max_bloom).clamp(0.0, 1.0);

        if bloom_ratio < 0.28 {
            base_label
        } else if bloom_ratio < 0.60 {
            if in_ads && base_label.eq_ignore_ascii_case("excellente") {
                "Bonne"
            } else {
                "Moyenne"
            }
        } else if bloom_ratio < 0.84 {
            "Moyenne"
        } else {
            "Faible"
        }
    }
}

/// Configuration de la visée épaulée (clic droit / ADS — optique Red Dot).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaponAdsConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_ads_zoom_fov_mult")]
    pub zoom_fov_multiplier: f32,
    #[serde(default = "default_ads_viewmodel_offset")]
    pub viewmodel_offset: [f32; 3],
    #[serde(default = "default_ads_transition_speed")]
    pub transition_speed: f32,
    #[serde(default = "default_ads_recoil_mult")]
    pub recoil_multiplier: f32,
    #[serde(default = "default_ads_sway_mult")]
    pub sway_multiplier: f32,
    #[serde(default = "default_ads_move_speed_mult")]
    pub move_speed_multiplier: f32,
    #[serde(default)]
    pub red_dot_reticle: bool,
}

impl Default for WeaponAdsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            zoom_fov_multiplier: default_ads_zoom_fov_mult(),
            viewmodel_offset: default_ads_viewmodel_offset(),
            transition_speed: default_ads_transition_speed(),
            recoil_multiplier: default_ads_recoil_mult(),
            sway_multiplier: default_ads_sway_mult(),
            move_speed_multiplier: default_ads_move_speed_mult(),
            red_dot_reticle: false,
        }
    }
}

/// Configuration de la position et de l'écartement des mains 3D de l'opérateur sur l'arme.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaponHandsConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub right_grip_offset: Option<[f32; 3]>,
    #[serde(default)]
    pub right_grip_euler_deg: Option<[f32; 3]>,
    #[serde(default)]
    pub grip_half_width: Option<f32>,
    #[serde(default)]
    pub left_grip_offset: Option<[f32; 3]>,
    #[serde(default)]
    pub left_grip_euler_deg: Option<[f32; 3]>,
    #[serde(default)]
    pub forend_half_width: Option<f32>,
}

impl Default for WeaponHandsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            right_grip_offset: None,
            right_grip_euler_deg: None,
            grip_half_width: None,
            left_grip_offset: None,
            left_grip_euler_deg: None,
            forend_half_width: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ResolvedHandsGrip {
    pub enabled: bool,
    pub right_pos: Vec3,
    pub right_rot: Quat,
    pub grip_half_width: f32,
    pub left_pos: Vec3,
    pub left_rot: Quat,
    pub forend_half_width: f32,
}

impl WeaponHandsConfig {
    pub fn resolve(&self, skin: &WeaponSkin, reload_style: ReloadAnimationStyle) -> ResolvedHandsGrip {
        let is_tactical =
            reload_style == ReloadAnimationStyle::Tactical || skin.model_path.contains("hk416");

        let (def_r_pos, def_r_deg, def_grip_hw, def_l_pos, def_l_deg, def_forend_hw) =
            if is_tactical {
                (
                    [0.0, -0.068, 0.056],
                    [-14.0, -7.0, 5.0],
                    0.017,
                    [0.0, -0.050, -0.235],
                    [7.0, 12.0, -8.0],
                    0.029,
                )
            } else {
                (
                    [0.0, -0.062, -0.010],
                    [-12.0, -8.0, 6.0],
                    0.028,
                    [0.0, -0.038, -0.195],
                    [6.0, 14.0, -10.0],
                    0.072,
                )
            };

        let r_deg = self.right_grip_euler_deg.unwrap_or(def_r_deg);
        let l_deg = self.left_grip_euler_deg.unwrap_or(def_l_deg);

        ResolvedHandsGrip {
            enabled: self.enabled,
            right_pos: Vec3::from_array(self.right_grip_offset.unwrap_or(def_r_pos)),
            right_rot: Quat::from_euler(
                EulerRot::YXZ,
                r_deg[1].to_radians(),
                r_deg[0].to_radians(),
                r_deg[2].to_radians(),
            ),
            grip_half_width: self.grip_half_width.unwrap_or(def_grip_hw).clamp(0.010, 0.080),
            left_pos: Vec3::from_array(self.left_grip_offset.unwrap_or(def_l_pos)),
            left_rot: Quat::from_euler(
                EulerRot::YXZ,
                l_deg[1].to_radians(),
                l_deg[0].to_radians(),
                l_deg[2].to_radians(),
            ),
            forend_half_width: self
                .forend_half_width
                .unwrap_or(def_forend_hw)
                .clamp(0.015, 0.120),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaponSkin {
    pub model_path: String,
    #[serde(default = "default_model_scale")]
    pub model_scale: f32,
    #[serde(default = "default_viewmodel_offset")]
    pub viewmodel_offset: [f32; 3],
    #[serde(default = "default_model_local_offset")]
    pub model_local_offset: [f32; 3],
    #[serde(default = "default_rot_y")]
    pub rotation_y_deg: f32,
    #[serde(default = "default_true")]
    pub rainbow_prism: bool,
    #[serde(default = "default_true")]
    pub muzzle_ring: bool,
    #[serde(default)]
    pub realistic_muzzle_flash: bool,
    #[serde(default = "default_muzzle_offset")]
    pub muzzle_offset: [f32; 3],
    #[serde(default)]
    pub hands: WeaponHandsConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReloadAnimationStyle {
    /// Pirouette ludique à 360° (Fusil Chromatique).
    #[default]
    Spin,
    /// Rechargement militaire réaliste en 4 temps (éjection chargeur, insertion, armement culasse).
    Tactical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WeaponSoundStyle {
    #[default]
    ChromaBlaster,
    TacticalRifle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaponAnimation {
    #[serde(default)]
    pub reload_style: ReloadAnimationStyle,
    #[serde(default)]
    pub sound_style: WeaponSoundStyle,
    #[serde(default = "default_equip_secs")]
    pub equip_duration_secs: f32,
    #[serde(default = "default_recoil_kick")]
    pub recoil_kickback: f32,
    #[serde(default = "default_recoil_lift")]
    pub recoil_lift: f32,
    #[serde(default = "default_recoil_pitch")]
    pub recoil_pitch_deg: f32,
    #[serde(default = "default_recoil_recovery")]
    pub recoil_recovery_speed: f32,
    #[serde(default)]
    pub camera_recoil_pitch_deg: f32,
    #[serde(default)]
    pub camera_recoil_yaw_deg: f32,
    #[serde(default = "default_walk_bob_x")]
    pub walk_bob_x: f32,
    #[serde(default = "default_walk_bob_y")]
    pub walk_bob_y: f32,
    #[serde(default = "default_idle_bob_y")]
    pub idle_bob_y: f32,
    #[serde(default = "default_reload_tilt")]
    pub reload_tilt_deg: f32,
    #[serde(default = "default_reload_drop")]
    pub reload_drop: f32,
    #[serde(default = "default_reload_spins")]
    pub reload_spin_turns: f32,
    #[serde(default = "default_prism_spin")]
    pub prism_idle_spin_speed: f32,
    #[serde(default = "default_prism_boost")]
    pub prism_fire_spin_boost: f32,
}

/// Définition complète d'une arme :
/// - puissance de tir (`firepower`)
/// - cadence de tir (`fire_rate`)
/// - taille de chargeur (`magazine`)
/// - précision (`accuracy`)
/// - visée optique / Red Dot (`ads`)
/// - skin et animation (`skin` & `animation`)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaponDefinition {
    pub id: String,
    pub name: String,
    pub description: String,
    pub firepower: WeaponFirepower,
    pub fire_rate: WeaponFireRate,
    pub magazine: WeaponMagazine,
    pub accuracy: WeaponAccuracy,
    #[serde(default)]
    pub ads: WeaponAdsConfig,
    pub skin: WeaponSkin,
    pub animation: WeaponAnimation,
}

impl WeaponDefinition {
    pub fn builtin_fusil_chromatique() -> Self {
        toml::from_str(BUILTIN_FIRST_WEAPON_TOML)
            .expect("weapons/01_fusil_chromatique.toml intégré doit être valide")
    }

    pub fn builtin_hk416f() -> Self {
        toml::from_str(BUILTIN_HK416F_WEAPON_TOML)
            .expect("weapons/02_hk416f.toml intégré doit être valide")
    }
}

/// Catalogue des armes disponibles chargées depuis `weapons/*.toml`.
#[derive(Resource, Debug, Clone)]
pub struct WeaponCatalog {
    pub weapons: Vec<WeaponDefinition>,
}

impl WeaponCatalog {
    pub fn load_or_create() -> Self {
        let dir = Path::new(WEAPONS_DIR);
        if !dir.exists() {
            let _ = fs::create_dir_all(dir);
            let _ = fs::write(DEFAULT_WEAPON_FILE, BUILTIN_FIRST_WEAPON_TOML);
            let _ = fs::write(HK416F_WEAPON_FILE, BUILTIN_HK416F_WEAPON_TOML);
        }

        let mut paths = Vec::new();
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("toml") {
                    paths.push(path);
                }
            }
        }
        paths.sort();

        let mut weapons = Vec::new();
        for path in paths {
            match fs::read_to_string(&path) {
                Ok(raw) => match toml::from_str::<WeaponDefinition>(&raw) {
                    Ok(w) => weapons.push(w),
                    Err(err) => {
                        eprintln!("[Weapons] Erreur TOML dans {}: {}", path.display(), err)
                    }
                },
                Err(err) => eprintln!("[Weapons] Impossible de lire {}: {}", path.display(), err),
            }
        }

        if weapons.is_empty() {
            let _ = fs::create_dir_all(dir);
            let _ = fs::write(DEFAULT_WEAPON_FILE, BUILTIN_FIRST_WEAPON_TOML);
            let _ = fs::write(HK416F_WEAPON_FILE, BUILTIN_HK416F_WEAPON_TOML);
            weapons.push(WeaponDefinition::builtin_fusil_chromatique());
            weapons.push(WeaponDefinition::builtin_hk416f());
        }

        Self { weapons }
    }

    pub fn get(&self, index: usize) -> &WeaponDefinition {
        &self.weapons[index.min(self.weapons.len() - 1)]
    }
}

/// État dynamique de l'arme équipée par le joueur (chargeur, rechargement, visée Red Dot, précision, animations).
#[derive(Resource)]
pub struct BlasterState {
    pub weapon_index: usize,
    pub ammo_in_mag: u32,
    pub magazine_capacity: u32,
    pub is_reloading: bool,
    pub reload_elapsed: f32,
    pub reload_duration: f32,
    pub reload_stage_mask: u8,
    pub equip_progress: f32,
    pub cooldown: f32,
    pub recoil: f32,
    pub recoil_yaw_kick: f32,
    pub is_aiming: bool,
    pub ads_blend: f32,
    pub fire_cadence_stress: f32,
    pub time_since_last_shot: f32,
    pub dynamic_bloom_deg: f32,
    pub effective_spread_deg: f32,
    pub sway_offset: Vec2,
    pub sway_target: Vec2,
    pub pending_camera_pitch_kick: f32,
    pub pending_camera_yaw_kick: f32,
    pub color_index: usize,
    pub crosshair_pulse: f32,
    pub last_hit_zone: Option<HitZone>,
    pub last_hit_damage: f32,
    pub hit_feedback_timer: f32,
    pub skin_dirty: bool,
    pub prism_material: Handle<StandardMaterial>,
    pub ring_material: Handle<StandardMaterial>,
    pub red_dot_material: Handle<StandardMaterial>,
}

impl BlasterState {
    /// Réinitialise le chargeur plein et relance l'animation d'équipement (début de carte / respawn / changement d'arme).
    pub fn reset_for_weapon(&mut self, def: &WeaponDefinition) {
        self.magazine_capacity = def.magazine.capacity.max(1);
        self.ammo_in_mag = self.magazine_capacity;
        self.is_reloading = false;
        self.reload_elapsed = 0.0;
        self.reload_duration = def.magazine.reload_duration_secs.max(0.25);
        self.reload_stage_mask = 0;
        self.equip_progress = 0.0;
        self.cooldown = 0.22;
        self.recoil = 0.0;
        self.recoil_yaw_kick = 0.0;
        self.is_aiming = false;
        self.ads_blend = 0.0;
        self.fire_cadence_stress = 0.0;
        self.time_since_last_shot = 10.0;
        self.dynamic_bloom_deg = 0.0;
        self.effective_spread_deg = def.accuracy.base_spread_deg;
        self.sway_offset = Vec2::ZERO;
        self.sway_target = Vec2::ZERO;
        self.pending_camera_pitch_kick = 0.0;
        self.pending_camera_yaw_kick = 0.0;
        self.last_hit_zone = None;
        self.last_hit_damage = 0.0;
        self.hit_feedback_timer = 0.0;
    }

    pub fn register_hit_feedback(&mut self, zone: HitZone, damage_dealt: f32) {
        self.last_hit_zone = Some(zone);
        self.last_hit_damage = damage_dealt;
        self.hit_feedback_timer = match zone {
            HitZone::Head => 0.90,
            HitZone::Body => 0.60,
            HitZone::Other => 0.52,
        };
        self.crosshair_pulse = match zone {
            HitZone::Head => 1.85,
            HitZone::Body => 1.35,
            HitZone::Other => 0.75,
        };
    }

    pub fn reload_progress(&self) -> f32 {
        if !self.is_reloading {
            1.0
        } else {
            (self.reload_elapsed / self.reload_duration.max(0.01)).clamp(0.0, 1.0)
        }
    }

    pub fn start_reload(&mut self, def: &WeaponDefinition) -> bool {
        if self.is_reloading || self.ammo_in_mag >= self.magazine_capacity {
            return false;
        }
        self.is_reloading = true;
        self.is_aiming = false;
        self.reload_elapsed = 0.0;
        self.reload_stage_mask = 0;
        self.reload_duration = def.magazine.reload_duration_secs.max(0.25);
        true
    }

    /// Simule un tir sur l'état de précision/cadence (utilisé par le système de tir et les tests unitaires).
    pub fn register_shot_accuracy(&mut self, def: &WeaponDefinition) {
        let acc = &def.accuracy;
        let increment = acc.shot_bloom_increment(self.ads_blend, self.fire_cadence_stress);
        let max_bloom = (acc.max_spread_at(self.ads_blend) - acc.base_spread_at(self.ads_blend)).max(0.0);
        self.dynamic_bloom_deg = (self.dynamic_bloom_deg + increment).min(max_bloom);
        self.fire_cadence_stress = (self.fire_cadence_stress + acc.cadence_stress_per_shot).min(4.0);
        self.time_since_last_shot = 0.0;
    }

    /// Fait évoluer la récupération du cône de précision et du stress de cadence sur un pas de temps `dt`.
    pub fn step_accuracy_recovery(&mut self, def: &WeaponDefinition, dt: f32, movement_mult: f32) {
        let acc = &def.accuracy;
        self.time_since_last_shot += dt;
        self.fire_cadence_stress =
            (self.fire_cadence_stress - dt * acc.cadence_stress_decay_per_sec).max(0.0);

        if self.time_since_last_shot >= acc.bloom_recovery_delay_secs {
            // La récupération est ralentie tant que le stress de cadence reste élevé
            let stress_damping = 1.0 / (1.0 + self.fire_cadence_stress * 0.55);
            self.dynamic_bloom_deg =
                (self.dynamic_bloom_deg - dt * acc.recovery_deg_per_sec * stress_damping).max(0.0);
        }

        let base_spread = acc.base_spread_at(self.ads_blend);
        let max_spread = acc.max_spread_at(self.ads_blend);
        let max_bloom = (max_spread - base_spread).max(0.0);
        self.dynamic_bloom_deg = self.dynamic_bloom_deg.min(max_bloom);

        // En visée Red Dot immobile au sol, la pénalité de mouvement est neutralisée
        self.effective_spread_deg =
            ((base_spread + self.dynamic_bloom_deg) * movement_mult)
                .min(max_spread * acc.air_penalty_multiplier);
    }
}

#[derive(Component)]
pub struct WeaponViewmodel {
    pub rest_pos: Vec3,
}

/// Pivot interne portant le corps 3D de l'arme (permet les pirouettes 360° sans tordre les bras de l'opérateur).
#[derive(Component)]
pub struct WeaponBodyPivot;

/// Main droite de l'opérateur tenant la poignée pistolet et la détente.
#[derive(Component)]
pub struct OperatorRightHand {
    pub rest_pos: Vec3,
    pub rest_rot: Quat,
}

/// Main gauche de soutien de l'opérateur tenant le garde-main / fût avant (et manipulant le chargeur / levier).
#[derive(Component)]
pub struct OperatorLeftHand {
    pub rest_pos: Vec3,
    pub rest_rot: Quat,
}

/// Index droit de l'opérateur posé sur la queue de détente (se replie légèrement à chaque tir).
#[derive(Component)]
pub struct OperatorTriggerFinger {
    pub rest_pos: Vec3,
    pub rest_rot: Quat,
}

/// Maillages et matériaux PBR partagés pour le rendu 3D des mains, mitaines tactiques et avant-bras de l'opérateur.
#[derive(Resource, Clone)]
pub struct OperatorHandAssets {
    pub unit_sphere: Handle<Mesh>,
    pub unit_cylinder: Handle<Mesh>,
    pub unit_box: Handle<Mesh>,
    pub watch_ring: Handle<Mesh>,
    pub skin_mat: Handle<StandardMaterial>,
    pub nail_mat: Handle<StandardMaterial>,
    pub glove_mat: Handle<StandardMaterial>,
    pub knuckle_mat: Handle<StandardMaterial>,
    pub strap_mat: Handle<StandardMaterial>,
    pub sleeve_mat: Handle<StandardMaterial>,
    pub cuff_mat: Handle<StandardMaterial>,
    pub watch_case_mat: Handle<StandardMaterial>,
    pub watch_screen_mat: Handle<StandardMaterial>,
}

impl OperatorHandAssets {
    pub fn new(
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Self {
        let skin_tex = images.add(build_skin_micrograin_texture());
        let fabric_tex = images.add(build_tactical_fabric_texture());

        let skin_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.87, 0.68, 0.55),
            base_color_texture: Some(skin_tex),
            perceptual_roughness: 0.58,
            metallic: 0.0,
            reflectance: 0.36,
            ..default()
        });
        let nail_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.93, 0.77, 0.67),
            perceptual_roughness: 0.34,
            metallic: 0.0,
            reflectance: 0.45,
            ..default()
        });
        let glove_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.19, 0.21, 0.24),
            base_color_texture: Some(fabric_tex.clone()),
            perceptual_roughness: 0.78,
            metallic: 0.04,
            ..default()
        });
        let knuckle_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.11, 0.12, 0.14),
            perceptual_roughness: 0.36,
            metallic: 0.24,
            ..default()
        });
        let strap_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.47, 0.42, 0.32),
            base_color_texture: Some(fabric_tex.clone()),
            perceptual_roughness: 0.75,
            metallic: 0.02,
            ..default()
        });
        let sleeve_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.20, 0.26, 0.33),
            base_color_texture: Some(fabric_tex),
            perceptual_roughness: 0.82,
            metallic: 0.02,
            ..default()
        });
        let cuff_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.13, 0.15, 0.18),
            perceptual_roughness: 0.88,
            metallic: 0.0,
            ..default()
        });
        let watch_case_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.25, 0.27, 0.30),
            perceptual_roughness: 0.30,
            metallic: 0.78,
            ..default()
        });
        let watch_screen_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.16, 0.92, 0.78),
            emissive: LinearRgba::new(0.35, 2.1, 1.7, 1.0),
            perceptual_roughness: 0.16,
            metallic: 0.10,
            ..default()
        });

        Self {
            unit_sphere: meshes.add(Sphere::new(1.0).mesh().uv(18, 12)),
            unit_cylinder: meshes.add(Cylinder::new(1.0, 1.0).mesh().resolution(16)),
            unit_box: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
            watch_ring: meshes.add(Torus::new(0.0028, 0.0135)),
            skin_mat,
            nail_mat,
            glove_mat,
            knuckle_mat,
            strap_mat,
            sleeve_mat,
            cuff_mat,
            watch_case_mat,
            watch_screen_mat,
        }
    }
}

fn build_skin_micrograin_texture() -> Image {
    const SIZE: usize = 64;
    let mut pixels = vec![0u8; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let h = (x as u32)
                .wrapping_mul(374_761_393)
                .wrapping_add((y as u32).wrapping_mul(668_265_263));
            let h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
            let grain = ((h >> 24) as f32 / 255.0 - 0.5) * 11.0;
            let crease = ((y as f32 * 0.42 + (x as f32 * 0.18).sin() * 1.4).sin()) * 3.5;
            let v = (244.0 + grain + crease).clamp(220.0, 255.0) as u8;
            let warm_r = (v as f32 * 1.01).min(255.0) as u8;
            let warm_g = (v as f32 * 0.985) as u8;
            let warm_b = (v as f32 * 0.965) as u8;
            let idx = (y * SIZE + x) * 4;
            pixels[idx] = warm_r;
            pixels[idx + 1] = warm_g;
            pixels[idx + 2] = warm_b;
            pixels[idx + 3] = 255;
        }
    }
    let mut img = Image::new(
        Extent3d {
            width: SIZE as u32,
            height: SIZE as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.sampler = ImageSampler::linear();
    img
}

fn build_tactical_fabric_texture() -> Image {
    const SIZE: usize = 64;
    let mut pixels = vec![0u8; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let ripstop = if x % 8 == 0 || y % 8 == 0 { -13i32 } else { 0 };
            let weave = if (x + y) % 2 == 0 { 6i32 } else { -5i32 };
            let base = (236 + ripstop + weave).clamp(195, 252) as u8;
            let idx = (y * SIZE + x) * 4;
            pixels[idx] = base;
            pixels[idx + 1] = base;
            pixels[idx + 2] = (base as u16 + 3).min(255) as u8;
            pixels[idx + 3] = 255;
        }
    }
    let mut img = Image::new(
        Extent3d {
            width: SIZE as u32,
            height: SIZE as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.sampler = ImageSampler::linear();
    img
}

#[derive(Component)]
pub struct WeaponPrismCrystal;

#[derive(Component)]
pub struct WeaponBarrelRing;

#[derive(Component)]
pub struct MuzzleFlashLight {
    pub timer: f32,
}

/// Marqueur évitant de ré-inspecter chaque entité glTF de l'arme à chaque frame.
#[derive(Component)]
pub struct WeaponPartInspected;

#[derive(Component)]
pub struct WeaponPartMagazine {
    pub rest_pos: Vec3,
    pub rest_rot: Quat,
}

#[derive(Component)]
pub struct WeaponPartBolt {
    pub rest_pos: Vec3,
}

#[derive(Component)]
pub struct WeaponPartChargingHandle {
    pub rest_pos: Vec3,
}

#[derive(Component)]
pub struct WeaponPartRedDotReticle {
    pub rest_scale: Vec3,
}

#[derive(Component)]
pub struct ChromaProjectile {
    pub prev_pos: Vec3,
    pub velocity: Vec3,
    pub age: f32,
    pub max_lifetime: f32,
    pub color_index: usize,
    pub damage: f32,
    pub radius: f32,
    pub pending_world_hit: Option<WorldHit>,
}

#[derive(Resource)]
pub struct ProjectileAssets {
    pub unit_sphere_mesh: Handle<Mesh>,
}

/// Initialise et reconstruit dynamiquement le skin 3D de l'arme active et les mains de l'opérateur sur la caméra FPS.
pub fn sync_equipped_weapon_skin(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    catalog: Res<WeaponCatalog>,
    (mut meshes, mut materials, mut images): (
        ResMut<Assets<Mesh>>,
        ResMut<Assets<StandardMaterial>>,
        ResMut<Assets<Image>>,
    ),
    hand_assets: Option<Res<OperatorHandAssets>>,
    mut blaster: Option<ResMut<BlasterState>>,
    camera_q: Query<Entity, With<PlayerCamera>>,
    existing_vm: Query<Entity, With<WeaponViewmodel>>,
) {
    let Ok(cam_entity) = camera_q.single() else {
        return;
    };

    let hands_res = match hand_assets {
        Some(existing) => existing.clone(),
        None => {
            let created = OperatorHandAssets::new(&mut meshes, &mut materials, &mut images);
            commands.insert_resource(created.clone());
            created
        }
    };

    if blaster.is_none() {
        let def = catalog.get(0);
        let initial_color = CHROMA_PALETTE[0];
        let lin = initial_color.to_linear();
        let prism_mat = materials.add(StandardMaterial {
            base_color: initial_color,
            emissive: LinearRgba::new(lin.red * 2.8, lin.green * 2.8, lin.blue * 2.8, 1.0),
            perceptual_roughness: 0.1,
            metallic: 0.15,
            ..default()
        });
        let ring_mat = materials.add(StandardMaterial {
            base_color: initial_color,
            emissive: LinearRgba::new(lin.red * 3.2, lin.green * 3.2, lin.blue * 3.2, 1.0),
            perceptual_roughness: 0.15,
            ..default()
        });
        let red_dot_mat = materials.add(StandardMaterial {
            base_color: Color::srgba(1.0, 0.12, 0.10, 0.96),
            emissive: LinearRgba::new(6.5, 0.16, 0.12, 1.0),
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            cull_mode: None,
            ..default()
        });

        let mut state = BlasterState {
            weapon_index: 0,
            ammo_in_mag: def.magazine.capacity,
            magazine_capacity: def.magazine.capacity,
            is_reloading: false,
            reload_elapsed: 0.0,
            reload_duration: def.magazine.reload_duration_secs,
            reload_stage_mask: 0,
            equip_progress: 0.0,
            cooldown: 0.0,
            recoil: 0.0,
            recoil_yaw_kick: 0.0,
            is_aiming: false,
            ads_blend: 0.0,
            fire_cadence_stress: 0.0,
            time_since_last_shot: 10.0,
            dynamic_bloom_deg: 0.0,
            effective_spread_deg: def.accuracy.base_spread_deg,
            sway_offset: Vec2::ZERO,
            sway_target: Vec2::ZERO,
            pending_camera_pitch_kick: 0.0,
            pending_camera_yaw_kick: 0.0,
            color_index: 0,
            crosshair_pulse: 0.0,
            last_hit_zone: None,
            last_hit_damage: 0.0,
            hit_feedback_timer: 0.0,
            skin_dirty: false,
            prism_material: prism_mat.clone(),
            ring_material: ring_mat.clone(),
            red_dot_material: red_dot_mat,
        };
        state.reset_for_weapon(def);

        commands.insert_resource(ProjectileAssets {
            unit_sphere_mesh: meshes.add(Sphere::new(1.0).mesh().ico(3).unwrap()),
        });

        spawn_weapon_viewmodel_hierarchy(
            &mut commands,
            cam_entity,
            &asset_server,
            &mut meshes,
            &hands_res,
            def,
            prism_mat,
            ring_mat,
        );
        commands.insert_resource(state);
        return;
    }

    let Some(ref mut blaster) = blaster else {
        return;
    };
    if !blaster.skin_dirty {
        return;
    }

    blaster.skin_dirty = false;
    for vm_entity in &existing_vm {
        commands.entity(vm_entity).despawn();
    }

    let def = catalog.get(blaster.weapon_index);
    spawn_weapon_viewmodel_hierarchy(
        &mut commands,
        cam_entity,
        &asset_server,
        &mut meshes,
        &hands_res,
        def,
        blaster.prism_material.clone(),
        blaster.ring_material.clone(),
    );
}

fn spawn_capsule_segment(
    parent: &mut ChildSpawnerCommands,
    assets: &OperatorHandAssets,
    material: &Handle<StandardMaterial>,
    a: Vec3,
    b: Vec3,
    radius_a: f32,
    radius_b: f32,
) {
    let delta = b - a;
    let len = delta.length();
    parent.spawn((
        Mesh3d(assets.unit_sphere.clone()),
        MeshMaterial3d(material.clone()),
        Transform::from_translation(a).with_scale(Vec3::splat(radius_a)),
    ));
    parent.spawn((
        Mesh3d(assets.unit_sphere.clone()),
        MeshMaterial3d(material.clone()),
        Transform::from_translation(b).with_scale(Vec3::splat(radius_b)),
    ));
    if len > 1e-4 {
        let dir = delta / len;
        let rot = Quat::from_rotation_arc(Vec3::Y, dir);
        let mid_r = 0.5 * (radius_a + radius_b);
        parent.spawn((
            Mesh3d(assets.unit_cylinder.clone()),
            MeshMaterial3d(material.clone()),
            Transform::from_translation(0.5 * (a + b))
                .with_rotation(rot)
                .with_scale(Vec3::new(mid_r, len, mid_r)),
        ));
    }
}

/// Construit la main droite 3D de l'opérateur (mitaine tactique, phalanges peau, index sur détente, manchette et avant-bras).
fn spawn_operator_right_hand(
    parent: &mut ChildSpawnerCommands,
    assets: &OperatorHandAssets,
    grip: &ResolvedHandsGrip,
) {
    let hw = grip.grip_half_width;

    parent
        .spawn((
            Transform::from_translation(grip.right_pos).with_rotation(grip.right_rot),
            Visibility::default(),
            OperatorRightHand {
                rest_pos: grip.right_pos,
                rest_rot: grip.right_rot,
            },
        ))
        .with_children(|hand| {
            // 1. Paume & métacarpe ganté épousant le flanc droit et le dos de la poignée pistolet
            hand.spawn((
                Mesh3d(assets.unit_sphere.clone()),
                MeshMaterial3d(assets.glove_mat.clone()),
                Transform::from_xyz(hw + 0.013, 0.003, 0.006)
                    .with_rotation(Quat::from_rotation_z(-0.14))
                    .with_scale(Vec3::new(0.015, 0.036, 0.030)),
            ));
            // Éminence thénar (base charnue du pouce sur le haut du dosseret)
            hand.spawn((
                Mesh3d(assets.unit_sphere.clone()),
                MeshMaterial3d(assets.glove_mat.clone()),
                Transform::from_xyz(0.006, 0.023, 0.022).with_scale(Vec3::new(0.020, 0.016, 0.018)),
            ));
            // Coque carbone moulée de protection des 4 articulations dorsales
            for (i, ky) in [0.021f32, 0.007, -0.008, -0.022].into_iter().enumerate() {
                let kz = -0.012 + (i as f32) * 0.0025;
                hand.spawn((
                    Mesh3d(assets.unit_sphere.clone()),
                    MeshMaterial3d(assets.knuckle_mat.clone()),
                    Transform::from_xyz(hw + 0.023, ky, kz)
                        .with_scale(Vec3::new(0.0065, 0.0078, 0.0088)),
                ));
            }

            // 2. Pouce droit : contourne le dosseret et verrouille la face gauche (visible caméra !)
            let thumb_base = Vec3::new(0.008, 0.025, 0.024);
            let thumb_mid = Vec3::new(-hw - 0.007, 0.022, 0.011);
            let thumb_tip = Vec3::new(-hw - 0.009, 0.011, -0.014);
            spawn_capsule_segment(
                hand,
                assets,
                &assets.glove_mat,
                thumb_base,
                thumb_mid,
                0.0105,
                0.0092,
            );
            spawn_capsule_segment(
                hand,
                assets,
                &assets.skin_mat,
                thumb_mid,
                thumb_tip,
                0.0086,
                0.0074,
            );
            hand.spawn((
                Mesh3d(assets.unit_sphere.clone()),
                MeshMaterial3d(assets.nail_mat.clone()),
                Transform::from_translation(thumb_tip + Vec3::new(-0.003, 0.001, -0.002))
                    .with_scale(Vec3::new(0.0025, 0.0045, 0.0055)),
            ));

            // 3. Index droit articulé posé sur la queue de détente (s'anime au tir)
            let trig_pivot = Vec3::new(hw + 0.011, 0.021, -0.014);
            hand.spawn((
                Transform::from_translation(trig_pivot),
                Visibility::default(),
                OperatorTriggerFinger {
                    rest_pos: trig_pivot,
                    rest_rot: Quat::IDENTITY,
                },
            ))
            .with_children(|idx_finger| {
                let p1 = Vec3::new(-0.002, -0.001, -0.017);
                let p2 = Vec3::new(-hw - 0.006, -0.003, -0.032);
                spawn_capsule_segment(
                    idx_finger,
                    assets,
                    &assets.glove_mat,
                    Vec3::ZERO,
                    p1,
                    0.0085,
                    0.0078,
                );
                spawn_capsule_segment(
                    idx_finger,
                    assets,
                    &assets.skin_mat,
                    p1,
                    p2,
                    0.0074,
                    0.0062,
                );
            });

            // 4. Majeur, annulaire et auriculaire enroulés sur l'avant et revenant sur le flanc gauche
            for (ky, len_scale) in [(-0.001f32, 1.0f32), (-0.015, 0.96), (-0.029, 0.88)] {
                let k0 = Vec3::new(hw + 0.011, ky, -0.014);
                let k1 = Vec3::new(hw * 0.45, ky - 0.001, -0.025 * len_scale);
                let k2 = Vec3::new(-hw - 0.007, ky + 0.001, -0.019 * len_scale);
                let k3 = Vec3::new(-hw - 0.008, ky + 0.003, -0.002);
                spawn_capsule_segment(hand, assets, &assets.glove_mat, k0, k1, 0.0082, 0.0076);
                spawn_capsule_segment(hand, assets, &assets.skin_mat, k1, k2, 0.0073, 0.0068);
                spawn_capsule_segment(hand, assets, &assets.skin_mat, k2, k3, 0.0066, 0.0058);
            }

            // 5. Poignet (peau + sangle velcro tactique) & avant-bras droit (manchette + manche d'opérateur)
            let wrist_glove = Vec3::new(hw + 0.017, 0.004, 0.032);
            let wrist_skin = Vec3::new(hw + 0.029, 0.001, 0.056);
            let cuff_end = Vec3::new(hw + 0.044, -0.006, 0.084);
            let elbow_end = Vec3::new(hw + 0.210, -0.095, 0.340);

            spawn_capsule_segment(
                hand,
                assets,
                &assets.strap_mat,
                wrist_glove,
                wrist_glove.lerp(wrist_skin, 0.62),
                0.025,
                0.0255,
            );
            hand.spawn((
                Mesh3d(assets.unit_box.clone()),
                MeshMaterial3d(assets.knuckle_mat.clone()),
                Transform::from_translation(wrist_glove + Vec3::new(0.022, 0.010, 0.006))
                    .with_rotation(Quat::from_rotation_z(-0.35))
                    .with_scale(Vec3::new(0.006, 0.014, 0.012)),
            ));
            spawn_capsule_segment(
                hand,
                assets,
                &assets.skin_mat,
                wrist_glove.lerp(wrist_skin, 0.55),
                wrist_skin,
                0.0235,
                0.0245,
            );
            spawn_capsule_segment(hand, assets, &assets.cuff_mat, wrist_skin, cuff_end, 0.027, 0.031);
            spawn_capsule_segment(
                hand,
                assets,
                &assets.sleeve_mat,
                cuff_end,
                elbow_end,
                0.034,
                0.048,
            );
        });
}

/// Construit la main gauche 3D de soutien de l'opérateur (mitaine tactique sous le garde-main, pouce sur rail gauche, montre chrono et manche).
fn spawn_operator_left_hand(
    parent: &mut ChildSpawnerCommands,
    assets: &OperatorHandAssets,
    grip: &ResolvedHandsGrip,
) {
    let hw = grip.forend_half_width;

    parent
        .spawn((
            Transform::from_translation(grip.left_pos).with_rotation(grip.left_rot),
            Visibility::default(),
            OperatorLeftHand {
                rest_pos: grip.left_pos,
                rest_rot: grip.left_rot,
            },
        ))
        .with_children(|hand| {
            // 1. Paume & dos de mitaine tactique berçant le dessous-gauche du garde-main / fût
            hand.spawn((
                Mesh3d(assets.unit_sphere.clone()),
                MeshMaterial3d(assets.glove_mat.clone()),
                Transform::from_xyz(-hw - 0.008, -0.004, 0.006)
                    .with_rotation(Quat::from_rotation_z(0.55))
                    .with_scale(Vec3::new(0.017, 0.033, 0.034)),
            ));
            // Coussin palmaire sous le fût
            hand.spawn((
                Mesh3d(assets.unit_sphere.clone()),
                MeshMaterial3d(assets.knuckle_mat.clone()),
                Transform::from_xyz(-hw * 0.45, -0.015, 0.004)
                    .with_scale(Vec3::new(hw * 0.65 + 0.012, 0.010, 0.028)),
            ));
            // Renforts carbone des 4 métacarpes dorsaux côté gauche
            for (i, kz) in [-0.022f32, -0.008, 0.006, 0.020].into_iter().enumerate() {
                let ky = -0.010 - (i as f32) * 0.0015;
                hand.spawn((
                    Mesh3d(assets.unit_sphere.clone()),
                    MeshMaterial3d(assets.knuckle_mat.clone()),
                    Transform::from_xyz(-hw - 0.020, ky, kz)
                        .with_scale(Vec3::new(0.0068, 0.0076, 0.0082)),
                ));
            }

            // 2. Pouce gauche tactique : allongé vers l'avant le long du rail gauche (bien sous la ligne de visée Red Dot !)
            let thumb_base = Vec3::new(-hw - 0.013, 0.008, 0.020);
            let thumb_mid = Vec3::new(-hw - 0.010, 0.024, -0.006);
            let thumb_tip = Vec3::new(-hw - 0.008, 0.033, -0.034);
            spawn_capsule_segment(
                hand,
                assets,
                &assets.glove_mat,
                thumb_base,
                thumb_mid,
                0.0108,
                0.0094,
            );
            spawn_capsule_segment(
                hand,
                assets,
                &assets.skin_mat,
                thumb_mid,
                thumb_tip,
                0.0088,
                0.0075,
            );
            hand.spawn((
                Mesh3d(assets.unit_sphere.clone()),
                MeshMaterial3d(assets.nail_mat.clone()),
                Transform::from_translation(thumb_tip + Vec3::new(-0.003, 0.002, -0.002))
                    .with_scale(Vec3::new(0.0026, 0.0046, 0.0056)),
            ));

            // 3. Quatre doigts gauches passant sous le garde-main et remontant agripper le flanc droit
            for (kz, reach_y) in [
                (-0.026f32, 0.024f32),
                (-0.010, 0.026),
                (0.006, 0.023),
                (0.021, 0.018),
            ] {
                let f0 = Vec3::new(-hw - 0.010, -0.013, kz);
                let f1 = Vec3::new(hw * 0.55, -0.016, kz);
                let f2 = Vec3::new(hw + 0.009, 0.002, kz - 0.002);
                let f3 = Vec3::new(hw + 0.007, reach_y, kz - 0.003);
                spawn_capsule_segment(hand, assets, &assets.glove_mat, f0, f1, 0.0084, 0.0078);
                spawn_capsule_segment(hand, assets, &assets.skin_mat, f1, f2, 0.0075, 0.0069);
                spawn_capsule_segment(hand, assets, &assets.skin_mat, f2, f3, 0.0067, 0.0058);
            }

            // 4. Poignet gauche, montre tactique d'opérateur orientée vers la caméra & manche d'avant-bras
            let wrist_glove = Vec3::new(-hw - 0.020, -0.010, 0.036);
            let wrist_skin = Vec3::new(-hw - 0.038, -0.020, 0.064);
            let cuff_end = Vec3::new(-hw - 0.060, -0.034, 0.096);
            let elbow_end = Vec3::new(-hw - 0.235, -0.165, 0.320);

            spawn_capsule_segment(
                hand,
                assets,
                &assets.strap_mat,
                wrist_glove,
                wrist_glove.lerp(wrist_skin, 0.58),
                0.0255,
                0.026,
            );
            hand.spawn((
                Mesh3d(assets.unit_box.clone()),
                MeshMaterial3d(assets.knuckle_mat.clone()),
                Transform::from_translation(wrist_glove + Vec3::new(-0.022, 0.008, 0.006))
                    .with_rotation(Quat::from_rotation_z(0.35))
                    .with_scale(Vec3::new(0.006, 0.014, 0.012)),
            ));
            spawn_capsule_segment(
                hand,
                assets,
                &assets.skin_mat,
                wrist_glove.lerp(wrist_skin, 0.52),
                wrist_skin,
                0.024,
                0.025,
            );

            // Montre tactique sur le poignet gauche (bracelet + boîtier gunmetal + écran télémétrique lumineux)
            let watch_pos = wrist_skin.lerp(cuff_end, 0.28);
            let watch_dir = (cuff_end - wrist_glove).normalize_or_zero();
            let watch_strap_rot = Quat::from_rotation_arc(Vec3::Y, watch_dir);
            hand.spawn((
                Mesh3d(assets.unit_cylinder.clone()),
                MeshMaterial3d(assets.knuckle_mat.clone()),
                Transform::from_translation(watch_pos)
                    .with_rotation(watch_strap_rot)
                    .with_scale(Vec3::new(0.0275, 0.015, 0.0275)),
            ));
            let dial_normal = Vec3::new(0.42, 0.86, -0.28).normalize();
            let dial_rot = Quat::from_rotation_arc(Vec3::Y, dial_normal);
            let dial_center = watch_pos + dial_normal * 0.025;
            hand.spawn((
                Mesh3d(assets.unit_cylinder.clone()),
                MeshMaterial3d(assets.watch_case_mat.clone()),
                Transform::from_translation(dial_center)
                    .with_rotation(dial_rot)
                    .with_scale(Vec3::new(0.0145, 0.0055, 0.0145)),
            ));
            hand.spawn((
                Mesh3d(assets.watch_ring.clone()),
                MeshMaterial3d(assets.watch_case_mat.clone()),
                Transform::from_translation(dial_center + dial_normal * 0.0026)
                    .with_rotation(dial_rot),
            ));
            hand.spawn((
                Mesh3d(assets.unit_cylinder.clone()),
                MeshMaterial3d(assets.watch_screen_mat.clone()),
                Transform::from_translation(dial_center + dial_normal * 0.0029)
                    .with_rotation(dial_rot)
                    .with_scale(Vec3::new(0.0112, 0.0012, 0.0112)),
            ));

            spawn_capsule_segment(hand, assets, &assets.cuff_mat, wrist_skin, cuff_end, 0.0275, 0.0315);
            spawn_capsule_segment(
                hand,
                assets,
                &assets.sleeve_mat,
                cuff_end,
                elbow_end,
                0.0345,
                0.049,
            );
        });
}

fn spawn_weapon_viewmodel_hierarchy(
    commands: &mut Commands,
    cam_entity: Entity,
    asset_server: &AssetServer,
    meshes: &mut Assets<Mesh>,
    hand_assets: &OperatorHandAssets,
    def: &WeaponDefinition,
    prism_mat: Handle<StandardMaterial>,
    ring_mat: Handle<StandardMaterial>,
) {
    let skin = &def.skin;
    let rest_pos = Vec3::from_array(skin.viewmodel_offset);
    let local_offset = Vec3::from_array(skin.model_local_offset);
    let muzzle_pos = Vec3::from_array(skin.muzzle_offset);
    let hands_grip = skin.hands.resolve(skin, def.animation.reload_style);
    let scene_handle: Handle<Scene> =
        asset_server.load(GltfAssetLabel::Scene(0).from_asset(skin.model_path.clone()));

    commands.entity(cam_entity).with_children(|parent| {
        parent
            .spawn((
                Transform::from_translation(rest_pos),
                Visibility::default(),
                WeaponViewmodel { rest_pos },
            ))
            .with_children(|weapon| {
                // Pivot du corps 3D de l'arme (permet les rotations d'arme sans retourner les avant-bras)
                weapon
                    .spawn((
                        Transform::default(),
                        Visibility::default(),
                        WeaponBodyPivot,
                    ))
                    .with_children(|body| {
                        body.spawn((
                            SceneRoot(scene_handle),
                            Transform::from_translation(local_offset)
                                .with_rotation(Quat::from_rotation_y(
                                    skin.rotation_y_deg.to_radians(),
                                ))
                                .with_scale(Vec3::splat(skin.model_scale)),
                        ));

                        if skin.rainbow_prism {
                            body.spawn((
                                Mesh3d(meshes.add(Sphere::new(0.055).mesh().ico(0).unwrap())),
                                MeshMaterial3d(prism_mat),
                                Transform::from_xyz(0.0, 0.14, -0.02),
                                WeaponPrismCrystal,
                            ));
                        }

                        if skin.muzzle_ring {
                            body.spawn((
                                Mesh3d(meshes.add(Torus::new(0.024, 0.052))),
                                MeshMaterial3d(ring_mat),
                                Transform::from_xyz(0.0, 0.03, -0.34).with_rotation(
                                    Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                                ),
                                WeaponBarrelRing,
                            ));
                        }

                        body.spawn((
                            PointLight {
                                color: if skin.realistic_muzzle_flash {
                                    Color::srgb(1.0, 0.74, 0.34)
                                } else {
                                    CHROMA_PALETTE[0]
                                },
                                intensity: 0.0,
                                range: 6.5,
                                shadows_enabled: false,
                                ..default()
                            },
                            Transform::from_translation(muzzle_pos),
                            MuzzleFlashLight { timer: 0.0 },
                        ));
                    });

                // Mains 3D visibles de l'opérateur tenant son arme (poignée pistolet + garde-main avant)
                if hands_grip.enabled {
                    spawn_operator_right_hand(weapon, hand_assets, &hands_grip);
                    spawn_operator_left_hand(weapon, hand_assets, &hands_grip);
                }
            });
    });
}

fn is_descendant_of_viewmodel(
    mut current: Entity,
    parents: &Query<&ChildOf>,
    viewmodels: &Query<(), With<WeaponViewmodel>>,
) -> bool {
    for _ in 0..14 {
        if viewmodels.contains(current) {
            return true;
        }
        let Ok(child_of) = parents.get(current) else {
            return false;
        };
        current = child_of.parent();
    }
    false
}

/// Détecte automatiquement les sous-pièces articulées du modèle glTF de l'arme active
/// (`magazine`, `bolt_carrier`, `charging_handle`, `red_dot_reticle`) pour les animer en temps réel.
pub fn attach_weapon_articulated_parts(
    mut commands: Commands,
    blaster: Option<Res<BlasterState>>,
    parents: Query<&ChildOf>,
    children_q: Query<&Children>,
    viewmodels: Query<(), With<WeaponViewmodel>>,
    mesh_3d_q: Query<(), With<Mesh3d>>,
    candidates: Query<(Entity, &Name, &Transform), Without<WeaponPartInspected>>,
) {
    let Some(blaster) = blaster else {
        return;
    };

    for (entity, name, tf) in &candidates {
        if !is_descendant_of_viewmodel(entity, &parents, &viewmodels) {
            continue;
        }
        commands.entity(entity).insert(WeaponPartInspected);

        match name.as_str() {
            "magazine" => {
                commands.entity(entity).insert(WeaponPartMagazine {
                    rest_pos: tf.translation,
                    rest_rot: tf.rotation,
                });
            }
            "bolt_carrier" => {
                commands.entity(entity).insert(WeaponPartBolt {
                    rest_pos: tf.translation,
                });
            }
            "charging_handle" => {
                commands.entity(entity).insert(WeaponPartChargingHandle {
                    rest_pos: tf.translation,
                });
            }
            "red_dot_reticle" => {
                commands.entity(entity).insert(WeaponPartRedDotReticle {
                    rest_scale: tf.scale,
                });
                if mesh_3d_q.contains(entity) {
                    commands
                        .entity(entity)
                        .insert(MeshMaterial3d(blaster.red_dot_material.clone()));
                }
                if let Ok(kids) = children_q.get(entity) {
                    for child in kids.iter() {
                        if mesh_3d_q.contains(child) {
                            commands
                                .entity(child)
                                .insert(MeshMaterial3d(blaster.red_dot_material.clone()));
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn requested_weapon_slot_from_keys(
    physical_keys: &ButtonInput<KeyCode>,
    weapon_count: usize,
) -> Option<usize> {
    const DIGIT_KEYS: [(KeyCode, KeyCode, usize); 9] = [
        (KeyCode::Digit1, KeyCode::Numpad1, 0),
        (KeyCode::Digit2, KeyCode::Numpad2, 1),
        (KeyCode::Digit3, KeyCode::Numpad3, 2),
        (KeyCode::Digit4, KeyCode::Numpad4, 3),
        (KeyCode::Digit5, KeyCode::Numpad5, 4),
        (KeyCode::Digit6, KeyCode::Numpad6, 5),
        (KeyCode::Digit7, KeyCode::Numpad7, 6),
        (KeyCode::Digit8, KeyCode::Numpad8, 7),
        (KeyCode::Digit9, KeyCode::Numpad9, 8),
    ];
    for &(digit, numpad, slot) in &DIGIT_KEYS {
        if slot < weapon_count
            && (physical_keys.just_pressed(digit) || physical_keys.just_pressed(numpad))
        {
            return Some(slot);
        }
    }
    None
}

/// Gère la visée Red Dot (clic droit + zoom), le tir (cadence, puissance, dégradation de précision),
/// le chargeur (25 ou 30 coups), le rechargement manuel (`R`) / automatique et le changement d'arme.
pub fn handle_weapon_fire_and_reload(
    mut commands: Commands,
    state: Res<State<GameState>>,
    time: Res<Time>,
    (physical_keys, logical_keys, mouse_buttons, controls): (
        Res<ButtonInput<KeyCode>>,
        Res<LogicalKeyState>,
        Res<ButtonInput<MouseButton>>,
        Res<ResolvedControls>,
    ),
    mut wheel_events: EventReader<MouseWheel>,
    catalog: Res<WeaponCatalog>,
    mut blaster: Option<ResMut<BlasterState>>,
    (proj_assets, effect_assets, sound): (
        Option<Res<ProjectileAssets>>,
        Res<EffectAssets>,
        Res<SoundEngine>,
    ),
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut toast: ResMut<ToastMessage>,
    player_q: Query<&Player>,
    camera_q: Query<&GlobalTransform, With<PlayerCamera>>,
    mut muzzle_q: Query<(&mut PointLight, &mut MuzzleFlashLight)>,
) {
    let Some(ref mut blaster) = blaster else {
        return;
    };
    let Some(proj_assets) = proj_assets else {
        return;
    };

    let dt = time.delta_secs();
    let is_playing = *state.get() == GameState::Playing;
    let def = catalog.get(blaster.weapon_index).clone();

    // Progression de l'animation d'équipement
    let equip_dur = def.animation.equip_duration_secs.max(0.05);
    if blaster.equip_progress < 1.0 {
        blaster.equip_progress = (blaster.equip_progress + dt / equip_dur).min(1.0);
    }

    // Gestion de la visée Red Dot / ADS au clic droit
    let wants_aim = is_playing
        && def.ads.enabled
        && !blaster.is_reloading
        && blaster.equip_progress >= 0.60
        && mouse_buttons.pressed(controls.aim_button);

    if wants_aim != blaster.is_aiming {
        blaster.is_aiming = wants_aim;
        if is_playing && def.ads.enabled {
            sound.play_pitched(
                SoundEffect::AdsToggle,
                if wants_aim { 1.08 } else { 0.90 },
            );
        }
    }

    let ads_target = if blaster.is_aiming { 1.0 } else { 0.0 };
    let ads_speed = def.ads.transition_speed.max(1.0);
    if blaster.ads_blend < ads_target {
        blaster.ads_blend = (blaster.ads_blend + dt * ads_speed).min(ads_target);
    } else if blaster.ads_blend > ads_target {
        blaster.ads_blend = (blaster.ads_blend - dt * ads_speed).max(ads_target);
    }

    // Récupération progressive du recul, de l'inertie de visée et du cône de précision
    blaster.cooldown = (blaster.cooldown - dt).max(0.0);
    blaster.recoil = (blaster.recoil - dt * def.animation.recoil_recovery_speed).max(0.0);
    blaster.recoil_yaw_kick *= (1.0 - 14.0 * dt).max(0.0);
    blaster.crosshair_pulse = (blaster.crosshair_pulse - dt * 4.5).max(0.0);
    blaster.hit_feedback_timer = (blaster.hit_feedback_timer - dt).max(0.0);
    blaster.sway_target *= (1.0 - 14.0 * dt).max(0.0);
    blaster.sway_offset = blaster
        .sway_offset
        .lerp(blaster.sway_target, (12.0 * dt).min(1.0));

    // Calcul en temps réel de la dispersion effective selon le mouvement / saut,
    // la posture accroupie (+30 % de précision) et la visée Red Dot
    let movement_mult = player_q
        .single()
        .map(|p| {
            if !p.grounded {
                def.accuracy.air_penalty_multiplier
            } else {
                let move_mult = if p.horizontal_speed > 5.0 {
                    // La marche épaulée en visée Red Dot atténue légèrement la pénalité de déplacement
                    let raw_pen = def.accuracy.move_penalty_multiplier;
                    1.0 + (raw_pen - 1.0) * (1.0 - 0.35 * blaster.ads_blend)
                } else {
                    1.0
                };
                move_mult * crouch_spread_multiplier(p.crouch_blend)
            }
        })
        .unwrap_or(1.0);

    blaster.step_accuracy_recovery(&def, dt, movement_mult);

    // Extinction du flash canon
    for (mut light, mut flash) in &mut muzzle_q {
        if flash.timer > 0.0 {
            flash.timer = (flash.timer - dt).max(0.0);
            light.intensity = (flash.timer / 0.065) * 62_000.0;
        } else {
            light.intensity = 0.0;
        }
    }

    if !is_playing {
        wheel_events.clear();
        return;
    }

    // Changement d'arme à la molette ou via les touches numériques 1..9
    let mut wheel_delta = 0i32;
    for ev in wheel_events.read() {
        if ev.y > 0.1 {
            wheel_delta -= 1;
        } else if ev.y < -0.1 {
            wheel_delta += 1;
        }
    }

    let mut requested_weapon = requested_weapon_slot_from_keys(&physical_keys, catalog.weapons.len());
    if requested_weapon.is_none() && catalog.weapons.len() > 1 && wheel_delta != 0 {
        let len = catalog.weapons.len() as i32;
        requested_weapon =
            Some((blaster.weapon_index as i32 + wheel_delta).rem_euclid(len) as usize);
    }

    if let Some(next_idx) = requested_weapon {
        if next_idx != blaster.weapon_index {
            blaster.weapon_index = next_idx;
            let next_def = catalog.get(next_idx);
            blaster.reset_for_weapon(next_def);
            blaster.skin_dirty = true;
            let ads_hint = if next_def.ads.enabled {
                "  [Clic Droit : Visée Red Dot]"
            } else {
                ""
            };
            toast.show(format!("Arme équipée : {}{}", next_def.name, ads_hint), 2.2);
            return;
        }
    }

    // Avancement du rechargement actif
    if blaster.is_reloading {
        blaster.reload_elapsed += dt;
        let progress = blaster.reload_progress();

        if def.animation.reload_style == ReloadAnimationStyle::Tactical {
            // Effets sonores synchronisés aux 3 étapes mécaniques du HK416F
            if progress >= 0.18 && (blaster.reload_stage_mask & 1) == 0 {
                blaster.reload_stage_mask |= 1;
                sound.play(SoundEffect::TacticalMagOut);
            }
            if progress >= 0.66 && (blaster.reload_stage_mask & 2) == 0 {
                blaster.reload_stage_mask |= 2;
                sound.play(SoundEffect::TacticalMagIn);
            }
            if progress >= 0.84 && (blaster.reload_stage_mask & 4) == 0 {
                blaster.reload_stage_mask |= 4;
                sound.play(SoundEffect::TacticalBoltRack);
            }
        } else {
            // Fait défiler les couleurs arc-en-ciel sur le prisme pendant le rechargement
            let cycle_idx = ((blaster.reload_elapsed * 10.0) as usize) % CHROMA_PALETTE.len();
            apply_accent_color(&mut materials, blaster, CHROMA_PALETTE[cycle_idx]);
        }

        if blaster.reload_elapsed >= blaster.reload_duration {
            blaster.is_reloading = false;
            blaster.reload_elapsed = 0.0;
            blaster.reload_stage_mask = 0;
            blaster.ammo_in_mag = blaster.magazine_capacity;
            blaster.dynamic_bloom_deg = 0.0;
            blaster.fire_cadence_stress = 0.0;
            apply_accent_color(
                &mut materials,
                blaster,
                CHROMA_PALETTE[blaster.color_index % CHROMA_PALETTE.len()],
            );
            if def.animation.reload_style != ReloadAnimationStyle::Tactical {
                sound.play(SoundEffect::WeaponReloadReady);
            }
        }
        return;
    }

    // Rechargement manuel (touche R par défaut)
    if controls.just_pressed(&controls.reload_weapon, &physical_keys, &logical_keys)
        && blaster.start_reload(&def)
    {
        play_reload_start_sound(&sound, &def);
        return;
    }

    // Déclenchement du tir (automatique en maintien ou coup-par-coup selon l'arme)
    let wants_fire = if def.fire_rate.automatic {
        mouse_buttons.pressed(controls.fire_button)
    } else {
        mouse_buttons.just_pressed(controls.fire_button)
    };

    if !wants_fire || blaster.cooldown > 0.0 || blaster.equip_progress < 0.72 {
        return;
    }

    // Si le chargeur est vide -> lance automatiquement le rechargement !
    if blaster.ammo_in_mag == 0 {
        if blaster.start_reload(&def) {
            play_reload_start_sound(&sound, &def);
        }
        return;
    }

    let Ok(cam_gtf) = camera_q.single() else {
        return;
    };

    // Consommation d'une munition du chargeur
    blaster.ammo_in_mag -= 1;

    let color_index = blaster.color_index % CHROMA_PALETTE.len();
    let shot_color = CHROMA_PALETTE[color_index];

    let forward = cam_gtf.forward().as_vec3();
    let right = cam_gtf.right().as_vec3();
    let up = cam_gtf.up().as_vec3();

    // En visée Red Dot centrée (ads_blend -> 1.0), le départ de coup s'aligne sur le canon central
    // juste sous l'optique Red Dot afin d'éliminer toute parallaxe latérale.
    let mut rng = rand::thread_rng();
    let base_aim_target = cam_gtf.translation() + forward * 52.0;
    let right_off = 0.16 * (1.0 - blaster.ads_blend);
    let up_off = 0.12 * (1.0 - blaster.ads_blend) + 0.068 * blaster.ads_blend;
    let muzzle_world = cam_gtf.translation() + forward * 0.88 + right * right_off - up * up_off;
    let ideal_dir = (base_aim_target - muzzle_world).normalize();
    let shot_dir = sample_cone_direction(ideal_dir, blaster.effective_spread_deg, &mut rng);

    let proj_radius = def.firepower.projectile_radius.clamp(0.08, 0.60);
    let mat = effect_assets.palette_materials[color_index].clone();
    commands.spawn((
        Mesh3d(proj_assets.unit_sphere_mesh.clone()),
        MeshMaterial3d(mat),
        Transform::from_translation(muzzle_world).with_scale(Vec3::splat(proj_radius)),
        ChromaProjectile {
            prev_pos: muzzle_world,
            velocity: shot_dir * def.firepower.projectile_speed,
            age: 0.0,
            max_lifetime: 2.6,
            color_index,
            damage: def.firepower.damage,
            radius: proj_radius,
            pending_world_hit: None,
        },
    ));

    let flash_color = if def.skin.realistic_muzzle_flash {
        Color::srgb(1.0, 0.74, 0.34)
    } else {
        shot_color
    };
    for (mut light, mut flash) in &mut muzzle_q {
        light.color = flash_color;
        light.intensity = 62_000.0;
        flash.timer = 0.065;
    }

    match def.animation.sound_style {
        WeaponSoundStyle::ChromaBlaster => {
            let pitch = 0.92 + (color_index as f32 * 0.05);
            sound.play_pitched(SoundEffect::BlasterPew, pitch);
        }
        WeaponSoundStyle::TacticalRifle => {
            let pitch = rng.gen_range(0.96..1.05);
            sound.play_pitched(SoundEffect::RifleShot, pitch);
        }
    }

    // Cadence, recul mécanique et dégradation progressive de précision si le rythme est trop élevé
    let stress_before = blaster.fire_cadence_stress;
    blaster.color_index = (blaster.color_index + 1) % CHROMA_PALETTE.len();
    blaster.cooldown = def.fire_rate.shot_interval_secs();
    blaster.recoil = 1.0;
    blaster.recoil_yaw_kick = rng.gen_range(-1.0..1.0);
    blaster.crosshair_pulse = 1.0;
    blaster.register_shot_accuracy(&def);

    // Léger relèvement caméra réaliste qui s'accentue lors d'une rafale trop rapide
    if def.animation.camera_recoil_pitch_deg > 0.0 || def.animation.camera_recoil_yaw_deg > 0.0 {
        let ads_rec = 1.0 - blaster.ads_blend * (1.0 - def.ads.recoil_multiplier);
        let stress_climb = 0.55 + (stress_before * 0.55).min(1.35);
        let pitch_rad =
            (def.animation.camera_recoil_pitch_deg * ads_rec * stress_climb).to_radians();
        let yaw_rad = (def.animation.camera_recoil_yaw_deg
            * ads_rec
            * stress_climb
            * rng.gen_range(-1.0..1.0))
        .to_radians();
        blaster.pending_camera_pitch_kick += pitch_rad;
        blaster.pending_camera_yaw_kick += yaw_rad;
    }

    let next_color = CHROMA_PALETTE[blaster.color_index];
    apply_accent_color(&mut materials, blaster, next_color);

    // Déclenche immédiatement le rechargement si la dernière cartouche vient d'être tirée !
    if blaster.ammo_in_mag == 0 && blaster.start_reload(&def) {
        play_reload_start_sound(&sound, &def);
    }
}

fn play_reload_start_sound(sound: &SoundEngine, def: &WeaponDefinition) {
    if def.animation.reload_style == ReloadAnimationStyle::Tactical {
        sound.play_pitched(SoundEffect::AdsToggle, 0.85);
    } else {
        sound.play(SoundEffect::WeaponReloadStart);
    }
}

fn apply_accent_color(
    materials: &mut Assets<StandardMaterial>,
    blaster: &BlasterState,
    color: Color,
) {
    let lin = color.to_linear();
    if let Some(m) = materials.get_mut(&blaster.prism_material) {
        m.base_color = color;
        m.emissive = LinearRgba::new(lin.red * 2.8, lin.green * 2.8, lin.blue * 2.8, 1.0);
    }
    if let Some(m) = materials.get_mut(&blaster.ring_material) {
        m.base_color = color;
        m.emissive = LinearRgba::new(lin.red * 3.2, lin.green * 3.2, lin.blue * 3.2, 1.0);
    }
}

/// Échantillonne uniformément une direction à l'intérieur d'un cône de demi-angle `spread_deg`.
pub fn sample_cone_direction(forward: Vec3, spread_deg: f32, rng: &mut impl Rng) -> Vec3 {
    if spread_deg <= 0.001 {
        return forward.normalize_or_zero();
    }
    let max_rad = spread_deg.to_radians();
    // Rayon uniforme dans le disque angulaire (sqrt(u))
    let r = max_rad * rng.gen_range(0.0f32..1.0f32).sqrt();
    let theta = rng.gen_range(0.0..std::f32::consts::TAU);

    let helper = if forward.y.abs() < 0.95 {
        Vec3::Y
    } else {
        Vec3::X
    };
    let right = forward.cross(helper).normalize_or_zero();
    let up = right.cross(forward).normalize_or_zero();

    (forward + right * (r * theta.cos()) + up * (r * theta.sin())).normalize_or_zero()
}

fn smoothstep01(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Calcule la cinématique réaliste en 4 temps du HK416F pendant le rechargement :
/// - `rifle_pos`, `rifle_rot` : inclinaison tactique, secousse d'insertion du chargeur et d'armement
/// - `mag_offset`, `mag_rot` : éjection vers le bas du chargeur STANAG 30 coups puis remontée d'un neuf
/// - `bolt_pull`, `ch_pull` : recul et claquement en batterie de la culasse et du levier d'armement
fn compute_tactical_reload_pose(
    progress: f32,
    tilt_deg: f32,
    drop: f32,
) -> (Vec3, Quat, Vec3, Quat, f32, f32) {
    let p = progress.clamp(0.0, 1.0);

    // 1. Inclinaison d'inspection du puits de chargeur (entrée 0..0.16, maintien, sortie 0.88..1.0)
    let inspect_env = if p < 0.16 {
        smoothstep01(p / 0.16)
    } else if p < 0.76 {
        1.0
    } else if p < 0.90 {
        // Redresse légèrement pour tirer le levier d'armement
        1.0 - 0.35 * smoothstep01((p - 0.76) / 0.14)
    } else {
        0.65 * (1.0 - smoothstep01((p - 0.90) / 0.10))
    };

    // Petite impulsion verticale franche au verrouillage du chargeur neuf (p ~ 0.68)
    let mag_seat_bump = if (0.64..0.76).contains(&p) {
        let local = (p - 0.64) / 0.12;
        (local * std::f32::consts::PI).sin() * 0.018
    } else {
        0.0
    };

    // Légère traction arrière lors de l'armement de la culasse (p ~ 0.78..0.90)
    let rack_pull_env = if (0.76..0.86).contains(&p) {
        smoothstep01((p - 0.76) / 0.10)
    } else if (0.86..0.91).contains(&p) {
        1.0 - smoothstep01((p - 0.86) / 0.05)
    } else {
        0.0
    };

    let rifle_pos = Vec3::new(
        -0.035 * inspect_env,
        -drop * inspect_env + mag_seat_bump,
        0.025 * inspect_env + 0.022 * rack_pull_env,
    );
    let rifle_rot = Quat::from_euler(
        EulerRot::YXZ,
        (11.0 * inspect_env).to_radians(),
        (8.5 * inspect_env + 3.5 * rack_pull_env - mag_seat_bump * 140.0).to_radians(),
        (tilt_deg * inspect_env).to_radians(),
    );

    // 2. Trajectoire du chargeur courbe STANAG 30 coups (sortie 0.17..0.44, entrée 0.46..0.68)
    let mag_out_amount = if p < 0.17 {
        0.0
    } else if p < 0.43 {
        let t = (p - 0.17) / 0.26;
        t * t
    } else if p < 0.47 {
        1.0
    } else if p < 0.68 {
        1.0 - smoothstep01((p - 0.47) / 0.21)
    } else {
        0.0
    };

    let mag_offset = Vec3::new(
        -0.015 * mag_out_amount,
        -0.30 * mag_out_amount,
        -0.055 * mag_out_amount,
    );
    let mag_rot = Quat::from_rotation_x((-18.0 * mag_out_amount).to_radians());

    // 3. Course arrière de la culasse et du levier d'armement (0.062 m)
    let bolt_pull = 0.062 * rack_pull_env;
    let ch_pull = 0.060 * rack_pull_env;

    (rifle_pos, rifle_rot, mag_offset, mag_rot, bolt_pull, ch_pull)
}

/// Calcule la trajectoire 3D de la main gauche de l'opérateur pendant le rechargement tactique en 4 temps :
/// 1) Quitte le garde-main pour saisir le chargeur STANAG (`0.00..0.17`)
/// 2) Extrait le chargeur vide vers le bas puis insère et verrouille le chargeur neuf (`0.17..0.68`)
/// 3) Remonte saisir le levier d'armement en T et le tire vers l'arrière (`0.68..0.91`)
/// 4) Revient agripper le garde-main avant (`0.91..1.00`)
fn compute_tactical_reload_left_hand_pose(
    progress: f32,
    rest_pos: Vec3,
    rest_rot: Quat,
    mag_offset: Vec3,
    mag_rot: Quat,
    ch_pull: f32,
) -> (Vec3, Quat) {
    let p = progress.clamp(0.0, 1.0);

    let mag_hold_base_pos = Vec3::new(0.006, -0.128, -0.076);
    let mag_hold_base_rot = Quat::from_euler(EulerRot::YXZ, -0.22, -0.38, -0.28);
    let mag_pos = mag_hold_base_pos + mag_offset;
    let mag_pose_rot = mag_rot * mag_hold_base_rot;

    let ch_pos = Vec3::new(-0.016, 0.018, 0.078 + ch_pull);
    let ch_rot = Quat::from_euler(EulerRot::YXZ, -0.28, 0.44, -0.48);

    if p < 0.17 {
        let s = smoothstep01(p / 0.17);
        (
            rest_pos.lerp(mag_hold_base_pos, s),
            rest_rot.slerp(mag_hold_base_rot, s),
        )
    } else if p < 0.68 {
        (mag_pos, mag_pose_rot)
    } else if p < 0.76 {
        let s = smoothstep01((p - 0.68) / 0.08);
        (
            mag_hold_base_pos.lerp(ch_pos, s),
            mag_hold_base_rot.slerp(ch_rot, s),
        )
    } else if p < 0.91 {
        (ch_pos, ch_rot)
    } else {
        let s = smoothstep01((p - 0.91) / 0.09);
        let ch_release_pos = Vec3::new(-0.016, 0.018, 0.078);
        (
            ch_release_pos.lerp(rest_pos, s),
            ch_rot.slerp(rest_rot, s),
        )
    }
}

/// Anime le skin 3D de l'arme, les mains de l'opérateur, les pièces mobiles et le zoom Red Dot :
/// 1) Transition fluide entre tir au jugé et visée centrée Red Dot (clic droit + zoom FOV)
/// 2) Équipement, marche, sprint tactique (low-ready), respiration et inertie souris
/// 3) Recul mécanique du tir + pression de l'index droit sur la détente + recul de culasse
/// 4) Rechargement réaliste en 4 temps animé par la main gauche ou pirouette 360° lancée entre les mains
pub fn animate_weapon_viewmodel(
    state: Res<State<GameState>>,
    time: Res<Time>,
    video_cfg: Res<VideoAudioConfig>,
    catalog: Res<WeaponCatalog>,
    blaster: Option<Res<BlasterState>>,
    player_q: Query<&Player>,
    mut camera_proj_q: Query<&mut Projection, With<PlayerCamera>>,
    mut tf_set: ParamSet<(
        Query<(&mut Transform, &mut Visibility, &WeaponViewmodel)>,
        Query<&mut Transform, With<WeaponPrismCrystal>>,
        Query<&mut Transform, With<WeaponBarrelRing>>,
        Query<(&mut Transform, &WeaponPartMagazine)>,
        Query<(&mut Transform, &WeaponPartBolt)>,
        Query<(&mut Transform, &WeaponPartChargingHandle)>,
        Query<(&mut Transform, &WeaponPartRedDotReticle)>,
        Query<
            (
                &mut Transform,
                Option<&WeaponBodyPivot>,
                Option<&OperatorRightHand>,
                Option<&OperatorLeftHand>,
                Option<&OperatorTriggerFinger>,
            ),
            Or<(
                With<WeaponBodyPivot>,
                With<OperatorRightHand>,
                With<OperatorLeftHand>,
                With<OperatorTriggerFinger>,
            )>,
        >,
    )>,
) {
    let t = time.elapsed_secs();
    let dt = time.delta_secs();
    let current_state = *state.get();
    let show_weapon = current_state != GameState::MapSelect;

    let Some(blaster) = blaster else {
        return;
    };
    let def = catalog.get(blaster.weapon_index);
    let anim = &def.animation;

    // 1. Zoom fluide de la caméra FPS lors de la visée Red Dot (clic droit)
    let ads_smooth = smoothstep01(blaster.ads_blend);
    if let Ok(mut proj) = camera_proj_q.single_mut() {
        if let Projection::Perspective(ref mut persp) = *proj {
            let base_fov = video_cfg.video.fov_degrees;
            let zoom_mult = if current_state == GameState::Playing && def.ads.enabled {
                1.0 - ads_smooth * (1.0 - def.ads.zoom_fov_multiplier.clamp(0.45, 1.0))
            } else {
                1.0
            };
            let target_fov_rad = (base_fov * zoom_mult).to_radians();
            persp.fov += (target_fov_rad - persp.fov) * (18.0 * dt).min(1.0);
        }
    }

    let recoil = blaster.recoil;
    let equip_t = 1.0 - (1.0 - blaster.equip_progress).powi(3);
    let equip_offset_y = -(1.0 - equip_t) * 0.24;
    let equip_pitch = -(1.0 - equip_t) * 0.42;

    // 2. Cinématique de rechargement (Tactique réaliste HK416F vs Spin Chromatique lancé entre les mains)
    let (
        reload_pos,
        reload_rot,
        body_spin_pos,
        body_spin_rot,
        spin_hand_open,
        prism_lift,
        mag_offset,
        mag_rot,
        reload_bolt_pull,
        reload_ch_pull,
    ) = if blaster.is_reloading {
        let p = blaster.reload_progress();
        match anim.reload_style {
            ReloadAnimationStyle::Tactical => {
                let (r_pos, r_rot, m_off, m_rot, b_pull, ch_pull) =
                    compute_tactical_reload_pose(p, anim.reload_tilt_deg, anim.reload_drop);
                (
                    r_pos,
                    r_rot,
                    Vec3::ZERO,
                    Quat::IDENTITY,
                    0.0,
                    0.0,
                    m_off,
                    m_rot,
                    b_pull,
                    ch_pull,
                )
            }
            ReloadAnimationStyle::Spin => {
                let envelope = (p * std::f32::consts::PI).sin();
                let spin_phase = ((p - 0.18) / 0.64).clamp(0.0, 1.0);
                let smooth_spin = spin_phase * spin_phase * (3.0 - 2.0 * spin_phase);
                let pitch_spin = -smooth_spin * anim.reload_spin_turns * std::f32::consts::TAU;
                let spin_arc = (spin_phase * std::f32::consts::PI).sin();
                let roll_tilt = envelope * (anim.reload_tilt_deg * 0.55).to_radians();

                let pos_off = Vec3::new(
                    -0.03 * envelope,
                    -anim.reload_drop * 0.72 * envelope,
                    -0.02 * envelope,
                );
                // Le viewmodel (et donc les bras) s'incline légèrement, tandis que le corps de l'arme fait sa pirouette 360° au-dessus des mains !
                let vm_rot_off = Quat::from_rotation_z(roll_tilt);
                let body_pos = Vec3::new(0.0, 0.062 * spin_arc, -0.015 * spin_arc);
                let body_rot = Quat::from_rotation_x(pitch_spin);
                (
                    pos_off,
                    vm_rot_off,
                    body_pos,
                    body_rot,
                    spin_arc,
                    envelope * 0.055,
                    Vec3::ZERO,
                    Quat::IDENTITY,
                    0.0,
                    0.0,
                )
            }
        }
    } else {
        (
            Vec3::ZERO,
            Quat::IDENTITY,
            Vec3::ZERO,
            Quat::IDENTITY,
            0.0,
            0.0,
            Vec3::ZERO,
            Quat::IDENTITY,
            0.0,
            0.0,
        )
    };

    let (bob_phase, speed_factor, sprinting) = player_q
        .single()
        .map(|p| {
            let factor = if p.grounded {
                (p.horizontal_speed / 9.0).clamp(0.0, 1.3)
            } else {
                0.15
            };
            (p.walk_bob, factor, p.grounded && p.horizontal_speed > 10.2)
        })
        .unwrap_or((0.0, 0.0, false));

    // Posture réaliste de course "Low-Ready" (désactivée dès qu'on épaule en Red Dot ou qu'on tire)
    let (sprint_pos, sprint_rot) =
        if sprinting && !blaster.is_reloading && recoil < 0.15 && ads_smooth < 0.15 {
            match anim.reload_style {
                ReloadAnimationStyle::Tactical => (
                    Vec3::new(-0.045, -0.038, 0.025),
                    Quat::from_euler(EulerRot::YXZ, 0.36, -0.20, 0.18),
                ),
                ReloadAnimationStyle::Spin => (
                    Vec3::ZERO,
                    Quat::from_euler(EulerRot::YXZ, 0.12, -0.08, 0.08),
                ),
            }
        } else {
            (Vec3::ZERO, Quat::IDENTITY)
        };

    let ads_pos = Vec3::from_array(def.ads.viewmodel_offset);
    let ads_sway_scale = 1.0 - ads_smooth * (1.0 - def.ads.sway_multiplier.clamp(0.0, 1.0));
    // En visée Red Dot complète, l'oscillation parasite est fortement réduite pour centrer le réticule
    let ads_bob_scale = 1.0 - ads_smooth * 0.90;
    let ads_recoil_scale = 1.0 - ads_smooth * (1.0 - def.ads.recoil_multiplier.clamp(0.15, 1.0));

    for (mut tf, mut vis, vm) in &mut tf_set.p0() {
        *vis = if show_weapon {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };

        let base_pos = if def.ads.enabled {
            vm.rest_pos.lerp(ads_pos, ads_smooth)
        } else {
            vm.rest_pos
        };

        let sway_x = bob_phase.cos() * anim.walk_bob_x * speed_factor * ads_bob_scale;
        let sway_y = (bob_phase * 2.0).sin() * anim.walk_bob_y * speed_factor * ads_bob_scale;
        let idle_y = (t * 2.1).sin() * anim.idle_bob_y * ads_bob_scale;

        let look_sway_pos = Vec3::new(
            -blaster.sway_offset.x * 0.018 * ads_sway_scale,
            blaster.sway_offset.y * 0.014 * ads_sway_scale,
            0.0,
        );
        let look_sway_rot = Quat::from_euler(
            EulerRot::YXZ,
            -blaster.sway_offset.x * 0.045 * ads_sway_scale,
            -blaster.sway_offset.y * 0.038 * ads_sway_scale,
            -blaster.sway_offset.x * 0.055 * ads_sway_scale,
        );

        // Amplification subtile des vibrations de recul lorsque le rythme de tir est trop élevé
        let cadence_shake = 1.0 + (blaster.fire_cadence_stress * 0.25).min(0.65);
        let recoil_pos = Vec3::new(
            blaster.recoil_yaw_kick * recoil * 0.0035 * ads_recoil_scale * cadence_shake,
            recoil * anim.recoil_lift * ads_recoil_scale,
            recoil * anim.recoil_kickback * ads_recoil_scale,
        );
        let recoil_rot = Quat::from_euler(
            EulerRot::YXZ,
            (blaster.recoil_yaw_kick * recoil * 1.1 * ads_recoil_scale * cadence_shake)
                .to_radians(),
            (recoil * anim.recoil_pitch_deg * ads_recoil_scale).to_radians() + equip_pitch,
            (blaster.recoil_yaw_kick * recoil * 1.6 * ads_recoil_scale * cadence_shake)
                .to_radians(),
        );

        let target_pos = base_pos
            + Vec3::new(sway_x, sway_y + idle_y + equip_offset_y, 0.0)
            + look_sway_pos
            + recoil_pos
            + reload_pos
            + sprint_pos * (1.0 - ads_smooth);

        tf.translation = target_pos;
        let target_rot = recoil_rot * reload_rot * sprint_rot * look_sway_rot;
        tf.rotation = tf.rotation.slerp(target_rot, (22.0 * dt).min(1.0));
    }

    // 3. Animation des pièces articulées du HK416F (chargeur STANAG, culasse mobile, levier, réticule Red Dot)
    for (mut mag_tf, mag_part) in &mut tf_set.p3() {
        mag_tf.translation = mag_part.rest_pos + mag_offset;
        mag_tf.rotation = mag_part.rest_rot * mag_rot;
    }

    let fire_bolt_blowback = (recoil * 1.35).clamp(0.0, 1.0) * 0.064;
    let bolt_z_shift = fire_bolt_blowback.max(reload_bolt_pull);
    for (mut bolt_tf, bolt_part) in &mut tf_set.p4() {
        bolt_tf.translation = bolt_part.rest_pos + Vec3::Z * bolt_z_shift;
    }

    for (mut ch_tf, ch_part) in &mut tf_set.p5() {
        ch_tf.translation = ch_part.rest_pos + Vec3::Z * reload_ch_pull;
    }

    // Dilatation visuelle subtile du réticule Red Dot 3D quand la cadence trop élevée dégrade la précision
    let max_bloom =
        (def.accuracy.max_spread_at(ads_smooth) - def.accuracy.base_spread_at(ads_smooth)).max(0.25);
    let bloom_ratio = (blaster.dynamic_bloom_deg / max_bloom).clamp(0.0, 1.0);
    for (mut ret_tf, ret_part) in &mut tf_set.p6() {
        let reticle_bloom_scale = 1.0 + bloom_ratio * 0.42;
        ret_tf.scale = ret_part.rest_scale * reticle_bloom_scale;
    }

    // 4. Prisme et anneau du Fusil Chromatique
    let prism_spin = anim.prism_idle_spin_speed
        + recoil * anim.prism_fire_spin_boost
        + if blaster.is_reloading { 9.0 } else { 0.0 };

    for mut prism_tf in &mut tf_set.p1() {
        prism_tf.rotate_y(prism_spin * dt);
        prism_tf.rotate_x(1.3 * dt);
        prism_tf.translation.y = 0.145 + (t * 3.8).sin() * 0.011 + prism_lift;
    }

    for mut ring_tf in &mut tf_set.p2() {
        let pulse = 1.0 + recoil * 0.28;
        ring_tf.scale = Vec3::splat(pulse);
    }

    // 5. Animation du pivot d'arme et des mains de l'opérateur (détente, rechargement tactique 4 temps, lancer spin)
    let trigger_squeeze = (recoil * 1.45).clamp(0.0, 1.0);
    let reload_p = blaster.reload_progress();

    for (mut part_tf, body_pivot, right_hand, left_hand, trigger_finger) in &mut tf_set.p7() {
        if body_pivot.is_some() {
            part_tf.translation = body_spin_pos;
            part_tf.rotation = body_spin_rot;
        } else if let Some(rh) = right_hand {
            if blaster.is_reloading && anim.reload_style == ReloadAnimationStyle::Spin {
                // Coup de poignet droit pour lancer puis amortir la réception du Fusil Chromatique
                let flick = (reload_p * std::f32::consts::TAU).sin() * 0.22 * spin_hand_open;
                part_tf.translation = rh.rest_pos + Vec3::new(0.008, -0.022, 0.012) * spin_hand_open;
                part_tf.rotation = rh.rest_rot * Quat::from_rotation_x(flick);
            } else {
                part_tf.translation = rh.rest_pos;
                part_tf.rotation = rh.rest_rot;
            }
        } else if let Some(lh) = left_hand {
            if blaster.is_reloading {
                match anim.reload_style {
                    ReloadAnimationStyle::Tactical => {
                        let (lh_pos, lh_rot) = compute_tactical_reload_left_hand_pose(
                            reload_p,
                            lh.rest_pos,
                            lh.rest_rot,
                            mag_offset,
                            mag_rot,
                            reload_ch_pull,
                        );
                        part_tf.translation = lh_pos;
                        part_tf.rotation = lh_rot;
                    }
                    ReloadAnimationStyle::Spin => {
                        // La main gauche s'écarte légèrement sous le fût pendant la pirouette puis réceptionne l'arme
                        part_tf.translation =
                            lh.rest_pos + Vec3::new(-0.026, -0.046, 0.022) * spin_hand_open;
                        part_tf.rotation =
                            lh.rest_rot * Quat::from_rotation_z(-0.24 * spin_hand_open);
                    }
                }
            } else {
                part_tf.translation = lh.rest_pos;
                part_tf.rotation = lh.rest_rot;
            }
        } else if let Some(tf_finger) = trigger_finger {
            part_tf.translation =
                tf_finger.rest_pos + Vec3::new(-0.0018, 0.0, 0.0045) * trigger_squeeze;
            part_tf.rotation = tf_finger.rest_rot
                * Quat::from_euler(
                    EulerRot::YXZ,
                    (13.0 * trigger_squeeze).to_radians(),
                    (-8.0 * trigger_squeeze).to_radians(),
                    0.0,
                );
        }
    }
}

pub fn update_projectiles(
    mut commands: Commands,
    time: Res<Time>,
    arena: Res<ArenaMap>,
    mut projectiles: Query<(Entity, &mut Transform, &mut ChromaProjectile)>,
) {
    let dt = time.delta_secs().min(0.05);

    for (entity, mut tf, mut proj) in &mut projectiles {
        proj.age += dt;
        if proj.age >= proj.max_lifetime || proj.pending_world_hit.is_some() {
            commands.entity(entity).despawn();
            continue;
        }

        proj.prev_pos = tf.translation;

        let steps = 3;
        let step_delta = proj.velocity * (dt / steps as f32);
        for _ in 0..steps {
            let prev = tf.translation;
            let next = prev + step_delta;
            if let Some(hit) = arena.trace_world_hit(prev, next, proj.radius) {
                tf.translation = hit.position;
                proj.pending_world_hit = Some(hit);
                break;
            }
            tf.translation = next;
        }
    }
}

fn default_true() -> bool {
    true
}
fn default_one() -> f32 {
    1.0
}
fn default_cadence_stress_decay() -> f32 {
    1.35
}
fn default_ads_zoom_fov_mult() -> f32 {
    0.78
}
fn default_ads_viewmodel_offset() -> [f32; 3] {
    [0.0, -0.078, -0.19]
}
fn default_ads_transition_speed() -> f32 {
    11.5
}
fn default_ads_recoil_mult() -> f32 {
    0.45
}
fn default_ads_sway_mult() -> f32 {
    0.15
}
fn default_ads_move_speed_mult() -> f32 {
    0.82
}
fn default_proj_speed() -> f32 {
    50.0
}
fn default_proj_radius() -> f32 {
    0.20
}
fn default_reload_secs() -> f32 {
    1.45
}
fn default_move_penalty() -> f32 {
    1.25
}
fn default_air_penalty() -> f32 {
    1.60
}
fn default_model_scale() -> f32 {
    0.30
}
fn default_viewmodel_offset() -> [f32; 3] {
    [0.30, -0.30, -0.56]
}
fn default_model_local_offset() -> [f32; 3] {
    [0.0, -0.10, 0.0]
}
fn default_muzzle_offset() -> [f32; 3] {
    [0.0, 0.04, -0.45]
}
fn default_rot_y() -> f32 {
    180.0
}
fn default_equip_secs() -> f32 {
    0.38
}
fn default_recoil_kick() -> f32 {
    0.095
}
fn default_recoil_lift() -> f32 {
    0.020
}
fn default_recoil_pitch() -> f32 {
    9.5
}
fn default_recoil_recovery() -> f32 {
    7.2
}
fn default_walk_bob_x() -> f32 {
    0.014
}
fn default_walk_bob_y() -> f32 {
    0.011
}
fn default_idle_bob_y() -> f32 {
    0.004
}
fn default_reload_tilt() -> f32 {
    32.0
}
fn default_reload_drop() -> f32 {
    0.10
}
fn default_reload_spins() -> f32 {
    1.0
}
fn default_prism_spin() -> f32 {
    2.8
}
fn default_prism_boost() -> f32 {
    11.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_weapon_matches_requested_specs() {
        let w = WeaponDefinition::builtin_fusil_chromatique();
        assert_eq!(w.magazine.capacity, 25);
        assert_eq!(w.fire_rate.label, "Moyenne");
        assert!((w.fire_rate.rounds_per_second - 4.5).abs() < 0.01);
        assert_eq!(w.firepower.label, "Forte");
        assert!(w.firepower.damage >= 35.0);
        assert_eq!(w.accuracy.label, "Bonne");
        assert!(w.accuracy.rating >= 0.80);
        assert_eq!(w.skin.model_path, "models/whimsical_blaster.glb");
    }

    #[test]
    fn hk416f_matches_requested_specs_and_reddot_alignment() {
        let w = WeaponDefinition::builtin_hk416f();
        assert_eq!(w.id, "hk416f");
        assert_eq!(w.name, "HK416F");
        assert_eq!(w.magazine.capacity, 30);
        assert_eq!(w.fire_rate.label, "Moyenne");
        assert_eq!(w.firepower.label, "Forte");
        assert!(w.firepower.damage >= 38.0);
        assert_eq!(w.accuracy.label, "Bonne");
        assert_eq!(w.accuracy.ads_label.as_deref(), Some("Excellente"));
        assert!(w.ads.enabled);
        assert!(w.ads.red_dot_reticle);
        assert!(w.ads.zoom_fov_multiplier < 0.90 && w.ads.zoom_fov_multiplier >= 0.65);
        assert_eq!(w.animation.reload_style, ReloadAnimationStyle::Tactical);
        assert_eq!(w.skin.model_path, "models/hk416f.glb");
        assert!(Path::new("assets/models/hk416f.glb").exists());

        // Vérifie l'alignement optique : le réticule Red Dot 3D est à (0.0, +0.078, -0.022) dans le modèle,
        // donc avec ads.viewmodel_offset = [0.0, -0.078, -0.19], il tombe exactement sur (X=0, Y=0) de la caméra !
        let reticle_local = Vec3::new(0.0, 0.078, -0.022);
        let ads_cam_pos = Vec3::from_array(w.ads.viewmodel_offset) + reticle_local;
        assert!(ads_cam_pos.x.abs() < 1e-4, "réticule non centré en X: {}", ads_cam_pos.x);
        assert!(ads_cam_pos.y.abs() < 1e-4, "réticule non centré en Y: {}", ads_cam_pos.y);
        assert!(ads_cam_pos.z < -0.10, "réticule trop proche du plan near: {}", ads_cam_pos.z);

        // Au repos, la précision est "Bonne" en normal et "Excellente" en Red Dot
        assert_eq!(w.accuracy.effective_label(0.0, 0.0), "Bonne");
        assert_eq!(w.accuracy.effective_label(1.0, 0.0), "Excellente");
        assert!(w.accuracy.base_spread_at(1.0) < w.accuracy.base_spread_at(0.0) * 0.25);
    }

    #[test]
    fn hk416f_accuracy_degrades_when_fire_rate_is_too_high_and_recovers_when_paced() {
        let w = WeaponDefinition::builtin_hk416f();
        let dummy_handle = Handle::<StandardMaterial>::default();
        let mut rapid_state = BlasterState {
            weapon_index: 1,
            ammo_in_mag: 30,
            magazine_capacity: 30,
            is_reloading: false,
            reload_elapsed: 0.0,
            reload_duration: 2.05,
            reload_stage_mask: 0,
            equip_progress: 1.0,
            cooldown: 0.0,
            recoil: 0.0,
            recoil_yaw_kick: 0.0,
            is_aiming: true,
            ads_blend: 1.0,
            fire_cadence_stress: 0.0,
            time_since_last_shot: 10.0,
            dynamic_bloom_deg: 0.0,
            effective_spread_deg: 0.0,
            sway_offset: Vec2::ZERO,
            sway_target: Vec2::ZERO,
            pending_camera_pitch_kick: 0.0,
            pending_camera_yaw_kick: 0.0,
            color_index: 0,
            crosshair_pulse: 0.0,
            last_hit_zone: None,
            last_hit_damage: 0.0,
            hit_feedback_timer: 0.0,
            skin_dirty: false,
            prism_material: dummy_handle.clone(),
            ring_material: dummy_handle.clone(),
            red_dot_material: dummy_handle.clone(),
        };
        rapid_state.reset_for_weapon(&w);
        rapid_state.is_aiming = true;
        rapid_state.ads_blend = 1.0;
        rapid_state.step_accuracy_recovery(&w, 0.01, 1.0);

        let initial_reddot_spread = rapid_state.effective_spread_deg;
        assert_eq!(
            w.accuracy.effective_label(rapid_state.ads_blend, rapid_state.dynamic_bloom_deg),
            "Excellente"
        );

        // 1) Rafale soutenue à cadence maximale (intervalle ~0.172s) -> la précision se dégrade fortement
        let rapid_dt = w.fire_rate.shot_interval_secs();
        let mut prev_spread = initial_reddot_spread;
        for _ in 0..8 {
            rapid_state.register_shot_accuracy(&w);
            rapid_state.step_accuracy_recovery(&w, rapid_dt, 1.0);
            assert!(
                rapid_state.effective_spread_deg > prev_spread,
                "la dispersion doit croître à chaque tir rapide ({} <= {})",
                rapid_state.effective_spread_deg,
                prev_spread
            );
            prev_spread = rapid_state.effective_spread_deg;
        }
        assert!(
            rapid_state.effective_spread_deg > initial_reddot_spread * 12.0,
            "la précision doit nettement décroître en rafale rapide"
        );
        assert_ne!(
            w.accuracy
                .effective_label(rapid_state.ads_blend, rapid_state.dynamic_bloom_deg),
            "Excellente",
            "le label de précision doit refléter la dégradation sous cadence excessive"
        );

        // 2) Tir contrôlé à rythme posé (ex: 1 tir toutes les 0.55s) -> conserve une précision "Excellente"
        let mut paced_state = BlasterState {
            prism_material: dummy_handle.clone(),
            ring_material: dummy_handle.clone(),
            red_dot_material: dummy_handle,
            ..rapid_state
        };
        paced_state.reset_for_weapon(&w);
        paced_state.is_aiming = true;
        paced_state.ads_blend = 1.0;

        for _ in 0..8 {
            paced_state.register_shot_accuracy(&w);
            // Écoulement de 0.55s en petits pas entre deux tirs posés
            for _ in 0..11 {
                paced_state.step_accuracy_recovery(&w, 0.05, 1.0);
            }
        }
        assert!(
            paced_state.effective_spread_deg < rapid_state.effective_spread_deg * 0.15,
            "un tir posé doit rester beaucoup plus précis qu'une rafale rapide ({} vs {})",
            paced_state.effective_spread_deg,
            rapid_state.effective_spread_deg
        );
        assert_eq!(
            w.accuracy
                .effective_label(paced_state.ads_blend, paced_state.dynamic_bloom_deg),
            "Excellente"
        );
    }

    #[test]
    fn cone_sampling_stays_within_requested_spread_angle() {
        let mut rng = rand::thread_rng();
        let fwd = Vec3::NEG_Z;
        let max_deg = 1.5f32;
        for _ in 0..64 {
            let dir = sample_cone_direction(fwd, max_deg, &mut rng);
            let angle_deg = fwd.angle_between(dir).to_degrees();
            assert!(
                angle_deg <= max_deg + 0.02,
                "angle {} dépasse le cône {}",
                angle_deg,
                max_deg
            );
        }
    }

    #[test]
    fn hk416f_glb_loads_cleanly_in_bevy_with_articulated_parts_and_pbr_textures() {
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
            ImagePlugin::default(),
            bevy::gltf::GltfPlugin::default(),
        ))
        .init_asset::<Mesh>()
        .init_asset::<Shader>()
        .init_asset::<StandardMaterial>()
        .init_asset::<bevy::render::mesh::skinning::SkinnedMeshInverseBindposes>()
        .init_asset::<bevy::animation::AnimationClip>()
        .init_asset::<bevy::animation::graph::AnimationGraph>();

        app.finish();
        app.cleanup();

        let handle: Handle<bevy::gltf::Gltf> =
            app.world().resource::<AssetServer>().load("models/hk416f.glb");

        let mut loaded = false;
        for _ in 0..400 {
            app.update();
            if let Some(gltf) = app.world().resource::<Assets<bevy::gltf::Gltf>>().get(&handle) {
                assert_eq!(gltf.scenes.len(), 1);
                assert!(gltf.named_nodes.contains_key("magazine"), "noeud magazine manquant");
                assert!(
                    gltf.named_nodes.contains_key("bolt_carrier"),
                    "noeud bolt_carrier manquant"
                );
                assert!(
                    gltf.named_nodes.contains_key("charging_handle"),
                    "noeud charging_handle manquant"
                );
                assert!(
                    gltf.named_nodes.contains_key("red_dot_reticle"),
                    "noeud red_dot_reticle manquant"
                );
                assert!(gltf.materials.len() >= 4, "matériaux PBR & Red Dot attendus");
                loaded = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let state = app.world().resource::<AssetServer>().get_load_state(&handle);
        assert!(loaded, "assets/models/hk416f.glb doit se charger sans erreur dans Bevy (state: {:?})", state);
    }

    #[test]
    fn catalog_includes_hk416f_and_tactical_reload_animates_all_parts() {
        let catalog = WeaponCatalog::load_or_create();
        assert!(
            catalog.weapons.iter().any(|w| w.id == "hk416f" && w.magazine.capacity == 30),
            "WeaponCatalog doit contenir le HK416F à 30 coups"
        );

        let (_r_pos, _r_rot, mag_mid, _mag_rot, bolt_mid, _ch_mid) =
            compute_tactical_reload_pose(0.45, 24.0, 0.055);
        assert!(mag_mid.y < -0.20, "le chargeur doit descendre hors du puits à mi-rechargement");
        assert!(bolt_mid.abs() < 1e-4, "la culasse ne recule pas encore pendant la sortie du chargeur");

        let (_r_pos2, _r_rot2, mag_end, _mag_rot2, bolt_rack, ch_rack) =
            compute_tactical_reload_pose(0.85, 24.0, 0.055);
        assert!(mag_end.length() < 1e-4, "le chargeur neuf doit être verrouillé avant l'armement");
        assert!(bolt_rack > 0.04, "la culasse doit reculer lors de l'armement tactique");
        assert!(ch_rack > 0.04, "le levier d'armement doit reculer lors de l'armement tactique");
    }

    #[test]
    fn right_click_ads_zooms_camera_and_centers_viewmodel_on_red_dot() {
        let asset_dir = std::fs::canonicalize("assets")
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::state::app::StatesPlugin,
            AssetPlugin {
                file_path: asset_dir,
                ..default()
            },
            bevy::scene::ScenePlugin,
            TransformPlugin,
            ImagePlugin::default(),
            bevy::gltf::GltfPlugin::default(),
        ))
        .init_state::<GameState>()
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
        .init_asset::<Mesh>()
        .init_asset::<Shader>()
        .init_asset::<StandardMaterial>()
        .init_asset::<bevy::render::mesh::skinning::SkinnedMeshInverseBindposes>()
        .init_asset::<bevy::animation::AnimationClip>()
        .init_asset::<bevy::animation::graph::AnimationGraph>()
        .add_event::<MouseWheel>();

        let controls_cfg = crate::config::ControlsConfig::default();
        let resolved_controls = controls_cfg.resolve();
        let video_cfg = VideoAudioConfig::default();
        let base_fov_rad = video_cfg.video.fov_degrees.to_radians();
        let weapon_catalog = WeaponCatalog {
            weapons: vec![
                WeaponDefinition::builtin_fusil_chromatique(),
                WeaponDefinition::builtin_hk416f(),
            ],
        };
        let sound_engine = SoundEngine::start(&crate::config::video_audio::AudioSettings {
            enabled: false,
            ..default()
        });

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
                splatter_quad: cube,
                palette_materials: vec![m.clone(); 7],
                splatter_materials: vec![vec![m]; 7],
                splatter_seq: std::sync::atomic::AtomicU32::new(0),
            }
        };

        app.insert_resource(controls_cfg)
            .insert_resource(resolved_controls)
            .insert_resource(video_cfg)
            .insert_resource(weapon_catalog)
            .insert_resource(sound_engine)
            .insert_resource(effect_assets)
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<LogicalKeyState>()
            .init_resource::<ToastMessage>()
            .add_systems(
                Update,
                (
                    sync_equipped_weapon_skin,
                    attach_weapon_articulated_parts,
                    handle_weapon_fire_and_reload,
                    animate_weapon_viewmodel,
                )
                    .chain(),
            );

        app.world_mut()
            .resource_mut::<NextState<GameState>>()
            .set(GameState::Playing);

        app.world_mut().spawn((
            Camera3d::default(),
            Projection::Perspective(PerspectiveProjection {
                fov: base_fov_rad,
                near: 0.05,
                far: 220.0,
                ..default()
            }),
            Transform::default(),
            GlobalTransform::default(),
            PlayerCamera,
        ));

        app.finish();
        app.cleanup();
        app.update();

        // Équipe le HK416F (arme n°2 -> index 1) et termine l'équipement
        {
            let def = WeaponDefinition::builtin_hk416f();
            let mut b = app.world_mut().resource_mut::<BlasterState>();
            b.weapon_index = 1;
            b.reset_for_weapon(&def);
            b.equip_progress = 1.0;
            b.skin_dirty = true;
        }
        app.update();

        // Maintient le clic droit (visée Red Dot) pendant ~0.35s simulées
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Right);

        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(12));
            app.update();
        }

        let b = app.world().resource::<BlasterState>();
        assert!(b.is_aiming, "le clic droit doit activer la visée Red Dot");
        assert!(b.ads_blend > 0.98, "ads_blend doit atteindre ~1.0 (obtenu {})", b.ads_blend);

        // Vérifie que la caméra a bien zoomé légèrement
        let mut proj_q = app.world_mut().query_filtered::<&Projection, With<PlayerCamera>>();
        let proj = proj_q.single(app.world()).unwrap();
        if let Projection::Perspective(persp) = proj {
            assert!(
                persp.fov < base_fov_rad * 0.85 && persp.fov > base_fov_rad * 0.70,
                "le FOV doit zoomer légèrement en Red Dot (base={}, actuel={})",
                base_fov_rad,
                persp.fov
            );
        } else {
            panic!("Projection perspective attendue");
        }

        // Vérifie que le viewmodel s'est centré exactement sur l'axe optique Red Dot
        let mut vm_q = app.world_mut().query_filtered::<&Transform, With<WeaponViewmodel>>();
        let vm_tf = vm_q.single(app.world()).unwrap();
        let reticle_cam_pos = vm_tf.translation + Vec3::new(0.0, 0.078, -0.022);
        assert!(
            reticle_cam_pos.x.abs() < 1e-3 && reticle_cam_pos.y.abs() < 1e-3,
            "le réticule Red Dot doit être centré sur la caméra (obtenu {:?})",
            reticle_cam_pos
        );

        // Vérifie que les pièces articulées du HK416F ont bien été détectées et attachées sur le viewmodel
        assert_eq!(
            app.world_mut().query::<&WeaponPartMagazine>().iter(app.world()).count(),
            1,
            "WeaponPartMagazine doit être attaché au chargeur 30 coups"
        );
        assert_eq!(
            app.world_mut().query::<&WeaponPartBolt>().iter(app.world()).count(),
            1,
            "WeaponPartBolt doit être attaché à la culasse mobile"
        );
        assert_eq!(
            app.world_mut().query::<&WeaponPartChargingHandle>().iter(app.world()).count(),
            1,
            "WeaponPartChargingHandle doit être attaché au levier d'armement"
        );
        assert_eq!(
            app.world_mut().query::<&WeaponPartRedDotReticle>().iter(app.world()).count(),
            1,
            "WeaponPartRedDotReticle doit être attaché au réticule Red Dot 3D"
        );
        assert_eq!(
            app.world_mut().query::<&OperatorRightHand>().iter(app.world()).count(),
            1,
            "OperatorRightHand doit être visible sur la poignée pistolet"
        );
        assert_eq!(
            app.world_mut().query::<&OperatorLeftHand>().iter(app.world()).count(),
            1,
            "OperatorLeftHand doit être visible sur le garde-main"
        );
        assert_eq!(
            app.world_mut().query::<&OperatorTriggerFinger>().iter(app.world()).count(),
            1,
            "OperatorTriggerFinger doit être attaché sur la détente"
        );
    }

    #[test]
    fn operator_hands_stay_in_fps_frustum_clear_red_dot_and_animate_on_reload() {
        let blaster_def = WeaponDefinition::builtin_fusil_chromatique();
        let hk_def = WeaponDefinition::builtin_hk416f();

        let blaster_grip = blaster_def
            .skin
            .hands
            .resolve(&blaster_def.skin, blaster_def.animation.reload_style);
        let hk_grip = hk_def
            .skin
            .hands
            .resolve(&hk_def.skin, hk_def.animation.reload_style);

        assert!(blaster_grip.enabled && hk_grip.enabled);

        // 1) Vérifie que les deux mains sont bien dans le champ de vision FPS (FOV 75°, 16:9) au tir au jugé
        let tan_half_fov_y = (75.0f32 * 0.5).to_radians().tan();
        let tan_half_fov_x = tan_half_fov_y * (16.0 / 9.0);
        for (name, vm_off, grip) in [
            ("Fusil Chromatique", Vec3::from_array(blaster_def.skin.viewmodel_offset), blaster_grip),
            ("HK416F", Vec3::from_array(hk_def.skin.viewmodel_offset), hk_grip),
        ] {
            for (hand_label, local_anchor) in [
                ("main gauche (garde-main)", grip.left_pos),
                ("main droite (sommet poignée/pouce)", grip.right_pos + Vec3::new(0.0, 0.024, 0.0)),
            ] {
                let cam_pos = vm_off + local_anchor;
                assert!(cam_pos.z < -0.10, "{name} {hand_label} devant le plan near: {cam_pos:?}");
                let ndc_x = cam_pos.x / (-cam_pos.z * tan_half_fov_x);
                let ndc_y = cam_pos.y / (-cam_pos.z * tan_half_fov_y);
                assert!(
                    ndc_x.abs() < 0.92 && ndc_y > -0.96 && ndc_y < 0.10,
                    "{name} {hand_label} doit être visible à l'écran (NDC=({ndc_x:.3}, {ndc_y:.3}))"
                );
            }
        }

        // 2) En visée Red Dot sur HK416F, le sommet du pouce gauche reste nettement sous la lentille optique (Y >= 0.0612)
        let left_thumb_top_y = hk_grip.left_pos.y + 0.038;
        assert!(
            left_thumb_top_y < 0.045,
            "le pouce gauche ne doit jamais masquer l'optique Red Dot (y={left_thumb_top_y})"
        );

        // 3) Cinématique de rechargement tactique : la main gauche saisit le chargeur puis tire le levier d'armement
        let (_, _, mag_mid, mag_rot_mid, _, _) = compute_tactical_reload_pose(0.45, 24.0, 0.055);
        let (lh_mag_pos, _) = compute_tactical_reload_left_hand_pose(
            0.45,
            hk_grip.left_pos,
            hk_grip.left_rot,
            mag_mid,
            mag_rot_mid,
            0.0,
        );
        assert!(
            lh_mag_pos.y < hk_grip.left_pos.y - 0.20,
            "la main gauche doit accompagner l'extraction du chargeur vers le bas ({lh_mag_pos:?})"
        );

        let (_, _, mag_rack, mag_rot_rack, _, ch_rack) =
            compute_tactical_reload_pose(0.85, 24.0, 0.055);
        let (lh_rack_pos, _) = compute_tactical_reload_left_hand_pose(
            0.85,
            hk_grip.left_pos,
            hk_grip.left_rot,
            mag_rack,
            mag_rot_rack,
            ch_rack,
        );
        assert!(
            lh_rack_pos.z > 0.10 && lh_rack_pos.y > 0.0,
            "la main gauche doit remonter tirer le levier d'armement arrière ({lh_rack_pos:?})"
        );
    }

    #[test]
    fn crouching_reduces_weapon_spread_by_thirty_percent() {
        let w = WeaponDefinition::builtin_fusil_chromatique();
        let dummy_handle = Handle::<StandardMaterial>::default();
        let make_state = || {
            let mut s = BlasterState {
                weapon_index: 0,
                ammo_in_mag: 25,
                magazine_capacity: 25,
                is_reloading: false,
                reload_elapsed: 0.0,
                reload_duration: 1.45,
                reload_stage_mask: 0,
                equip_progress: 1.0,
                cooldown: 0.0,
                recoil: 0.0,
                recoil_yaw_kick: 0.0,
                is_aiming: false,
                ads_blend: 0.0,
                fire_cadence_stress: 0.0,
                time_since_last_shot: 10.0,
                dynamic_bloom_deg: 0.0,
                effective_spread_deg: 0.0,
                sway_offset: Vec2::ZERO,
                sway_target: Vec2::ZERO,
                pending_camera_pitch_kick: 0.0,
                pending_camera_yaw_kick: 0.0,
                color_index: 0,
                crosshair_pulse: 0.0,
                last_hit_zone: None,
                last_hit_damage: 0.0,
                hit_feedback_timer: 0.0,
                skin_dirty: false,
                prism_material: dummy_handle.clone(),
                ring_material: dummy_handle.clone(),
                red_dot_material: dummy_handle.clone(),
            };
            s.reset_for_weapon(&w);
            s
        };

        let mut standing = make_state();
        let mut crouched = make_state();

        // Au repos : dispersion accroupie = 70 % de la dispersion debout (+30 % de précision)
        standing.step_accuracy_recovery(&w, 0.01, crouch_spread_multiplier(0.0));
        crouched.step_accuracy_recovery(&w, 0.01, crouch_spread_multiplier(1.0));
        let expected_idle = standing.effective_spread_deg * 0.70;
        assert!(
            (crouched.effective_spread_deg - expected_idle).abs() < 1e-4,
            "accroupi au repos : attendu {}, obtenu {}",
            expected_idle,
            crouched.effective_spread_deg
        );

        // Pendant une rafale : l'amélioration de +30 % reste active
        for _ in 0..4 {
            standing.register_shot_accuracy(&w);
            crouched.register_shot_accuracy(&w);
            standing.step_accuracy_recovery(&w, 0.12, crouch_spread_multiplier(0.0));
            crouched.step_accuracy_recovery(&w, 0.12, crouch_spread_multiplier(1.0));
        }
        let expected_burst = standing.effective_spread_deg * 0.70;
        assert!(
            (crouched.effective_spread_deg - expected_burst).abs() < 1e-4,
            "accroupi en rafale : attendu {}, obtenu {}",
            expected_burst,
            crouched.effective_spread_deg
        );
    }
}
