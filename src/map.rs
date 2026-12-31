use std::collections::HashMap;
use std::fs;
use std::path::Path;

use bevy::asset::RenderAssetUsages;
use bevy::image::{
    ImageAddressMode, ImageFilterMode, ImageLoaderSettings, ImageSampler, ImageSamplerDescriptor,
};
use bevy::prelude::*;
use bevy::render::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use rand::Rng;
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};

use crate::alpine_scenery::{
    GroundScatterConfig, ProceduralSceneryCache, SkyConfig, SwayingFoliage,
    apply_map_sky_and_atmosphere, build_alpine_peak_mesh, build_alpine_peak_snow_cap_mesh,
    build_boulder_snow_cap_mesh, build_pine_bough_mesh, build_rock_boulder_mesh,
    build_snow_drift_mesh, spawn_random_ground_scatter,
};
use crate::config::VideoAudioConfig;
use crate::facade::{FacadeConfig, spawn_facade};
use crate::garden_scenery::{GardenConfig, GardenSite, spawn_garden};

pub const MAPS_DIR: &str = "maps";
pub const DEFAULT_MAP_FILE: &str = "maps/01_cour_chromatique.toml";
const BUILTIN_FIRST_MAP_TOML: &str = include_str!("../maps/01_cour_chromatique.toml");

/// Marqueur posé sur toutes les entités 3D appartenant à l'environnement de la carte chargée.
#[derive(Component)]
pub struct MapEntity;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamSpawnConfig {
    pub position: [f32; 3],
    #[serde(default)]
    pub yaw_degrees: f32,
    #[serde(default = "default_pad_radius")]
    pub pad_radius: f32,
}

impl Default for TeamSpawnConfig {
    fn default() -> Self {
        Self {
            position: [0.0, 0.0, 26.0],
            yaw_degrees: 0.0,
            pad_radius: default_pad_radius(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterialConfig {
    #[serde(default = "default_white")]
    pub color: [f32; 3],
    #[serde(default)]
    pub emissive: Option<[f32; 3]>,
    #[serde(default)]
    pub base_color_texture: Option<String>,
    #[serde(default)]
    pub normal_map_texture: Option<String>,
    #[serde(default)]
    pub arm_texture: Option<String>,
    #[serde(default = "default_roughness")]
    pub perceptual_roughness: f32,
    #[serde(default)]
    pub metallic: f32,
    #[serde(default = "default_uv_tile_meters")]
    pub uv_tile_meters: f32,
    /// Multiplie la texture par la couleur propre à chaque bloc / mur (`color`, `trim_color`).
    #[serde(default)]
    pub tint_by_block: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ObstacleShape {
    #[default]
    Cuboid,
    Cylinder,
    Cone,
    PitchedRoof,
    AlpinePeak,
    RockBoulder,
    SnowDrift,
    PineBough,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObstacleConfig {
    pub center: [f32; 3],
    pub size: [f32; 3],
    #[serde(default = "default_white")]
    pub color: [f32; 3],
    #[serde(default)]
    pub trim_color: Option<[f32; 3]>,
    #[serde(default)]
    pub material: Option<String>,
    #[serde(default)]
    pub trim_material: Option<String>,
    #[serde(default)]
    pub shape: ObstacleShape,
    #[serde(default)]
    pub yaw_degrees: f32,
    #[serde(default = "default_true")]
    pub collidable: bool,
    /// Habillage de maison : fenêtres, porte et colombages éventuels.
    #[serde(default)]
    pub facade: Option<FacadeConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PropConfig {
    pub model: String,
    pub position: [f32; 3],
    #[serde(default)]
    pub rotation_degrees: f32,
    #[serde(default = "default_one")]
    pub scale: f32,
    #[serde(default)]
    pub collider_size: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PointLightConfig {
    pub position: [f32; 3],
    #[serde(default = "default_torch_color")]
    pub color: [f32; 3],
    #[serde(default = "default_torch_intensity")]
    pub intensity: f32,
    #[serde(default = "default_torch_range")]
    pub range: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapEnvironmentConfig {
    #[serde(default = "default_half_size")]
    pub half_size: f32,
    #[serde(default = "default_tile_size")]
    pub tile_size: f32,
    #[serde(default = "default_sky_color")]
    pub sky_color: [f32; 3],
    #[serde(default = "default_floor_a")]
    pub floor_color_a: [f32; 3],
    #[serde(default = "default_floor_b")]
    pub floor_color_b: [f32; 3],
    #[serde(default = "default_floor_center")]
    pub floor_center_color: [f32; 3],
    #[serde(default = "default_floor_center_radius")]
    pub floor_center_radius: f32,
    #[serde(default)]
    pub floor_material_a: Option<String>,
    #[serde(default)]
    pub floor_material_b: Option<String>,
    #[serde(default)]
    pub floor_material_center: Option<String>,
    #[serde(default)]
    pub floor_road_material: Option<String>,
    #[serde(default)]
    pub floor_road_half_width: f32,
    #[serde(default = "default_wall_height")]
    pub wall_height: f32,
    #[serde(default = "default_wall_thickness")]
    pub wall_thickness: f32,
    #[serde(default)]
    pub wall_material: Option<String>,
    #[serde(default)]
    pub wall_trim_material: Option<String>,
    #[serde(default)]
    pub ambient_color: Option<[f32; 3]>,
    #[serde(default)]
    pub ambient_brightness: Option<f32>,
    #[serde(default)]
    pub spawn_pad_medieval: bool,
    #[serde(default)]
    pub central_crystal_pos: Option<[f32; 3]>,
    #[serde(default)]
    pub snowfall_count: usize,
    #[serde(default)]
    pub clouds: Vec<[f32; 5]>,
    #[serde(default)]
    pub sky: Option<SkyConfig>,
    #[serde(default)]
    pub ground_scatter: GroundScatterConfig,
    #[serde(default)]
    pub garden: GardenConfig,
    #[serde(default)]
    pub materials: HashMap<String, MaterialConfig>,
    #[serde(default)]
    pub obstacles: Vec<ObstacleConfig>,
    #[serde(default)]
    pub props: Vec<PropConfig>,
    #[serde(default)]
    pub lights: Vec<PointLightConfig>,
}

/// Définition complète d'une carte jouable ("map") :
/// - ennemis répartis sur des points définis de respawn
/// - durée de jeu
/// - point de respawn du joueur et de son équipe
/// - environnement 3D
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapDefinition {
    pub id: String,
    pub name: String,
    pub description: String,
    pub duration_secs: f32,
    pub enemy_count: usize,
    pub team_spawn: TeamSpawnConfig,
    pub enemy_spawn_points: Vec<[f32; 3]>,
    pub environment: MapEnvironmentConfig,
}

impl MapDefinition {
    /// Nom de la carte traduit (`locales/*.toml`, clé `map.<id>.name`), sinon celui du TOML.
    pub fn display_name(&self) -> String {
        crate::i18n::t_or(&format!("map.{}.name", self.id), &self.name)
    }

    /// Description traduite (`map.<id>.description`), sinon celle du TOML.
    pub fn display_description(&self) -> String {
        crate::i18n::t_or(&format!("map.{}.description", self.id), &self.description)
    }

    pub fn builtin_cour_chromatique() -> Self {
        toml::from_str(BUILTIN_FIRST_MAP_TOML)
            .expect("maps/01_cour_chromatique.toml intégré doit être valide")
    }

    pub fn formatted_duration(&self) -> String {
        let total = self.duration_secs.round().max(0.0) as u32;
        format!("{:02}:{:02}", total / 60, total % 60)
    }

    /// Sélectionne aléatoirement `enemy_count` positions parmi les points de respawn définis.
    pub fn choose_random_enemy_spawns(&self, rng: &mut impl Rng) -> Vec<Vec3> {
        if self.enemy_spawn_points.is_empty() {
            return vec![Vec3::new(0.0, 0.0, -20.0); self.enemy_count];
        }
        let mut pool: Vec<Vec3> = self
            .enemy_spawn_points
            .iter()
            .map(|p| Vec3::from_array(*p))
            .collect();
        pool.shuffle(rng);

        let mut chosen = Vec::with_capacity(self.enemy_count);
        for i in 0..self.enemy_count {
            let base = pool[i % pool.len()];
            if i < pool.len() {
                chosen.push(base);
            } else {
                // Si une carte personnalisée demande plus d'ennemis que de points définis, léger décalage
                let angle = (i as f32) * 1.7;
                chosen.push(base + Vec3::new(angle.cos() * 1.8, 0.0, angle.sin() * 1.8));
            }
        }
        chosen
    }
}

/// Catalogue des cartes disponibles au lancement du jeu (chargées depuis `maps/*.toml`).
#[derive(Resource, Debug, Clone)]
pub struct MapCatalog {
    pub maps: Vec<MapDefinition>,
    pub selected_index: usize,
}

impl MapCatalog {
    pub fn load_or_create() -> Self {
        let dir = Path::new(MAPS_DIR);
        if !dir.exists() {
            let _ = fs::create_dir_all(dir);
            let _ = fs::write(DEFAULT_MAP_FILE, BUILTIN_FIRST_MAP_TOML);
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

        let mut maps = Vec::new();
        for path in paths {
            match fs::read_to_string(&path) {
                Ok(raw) => match toml::from_str::<MapDefinition>(&raw) {
                    Ok(map_def) => maps.push(map_def),
                    Err(err) => eprintln!(
                        "[Maps] Erreur de syntaxe dans {}: {}",
                        path.display(),
                        err
                    ),
                },
                Err(err) => eprintln!("[Maps] Impossible de lire {}: {}", path.display(), err),
            }
        }

        if maps.is_empty() {
            let _ = fs::create_dir_all(dir);
            let _ = fs::write(DEFAULT_MAP_FILE, BUILTIN_FIRST_MAP_TOML);
            maps.push(MapDefinition::builtin_cour_chromatique());
        }

        Self {
            maps,
            selected_index: 0,
        }
    }

    pub fn current(&self) -> &MapDefinition {
        &self.maps[self.selected_index.min(self.maps.len() - 1)]
    }
}

#[derive(Debug, Clone)]
pub struct AabbObstacle {
    pub min: Vec3,
    pub max: Vec3,
}

impl AabbObstacle {
    pub fn from_center_size(center: Vec3, size: Vec3) -> Self {
        let half = size * 0.5;
        Self {
            min: center - half,
            max: center + half,
        }
    }

    pub fn contains_sphere(&self, point: Vec3, radius: f32) -> bool {
        let clamped = point.clamp(self.min, self.max);
        point.distance_squared(clamped) < radius * radius
    }

    /// Test d'intersection segment [from, to] contre l'AABB (algorithme des slabs)
    /// retournant `(t, hit_pos, normal, max_splat_radius)` sur la face touchée.
    pub fn raycast_segment(&self, from: Vec3, to: Vec3) -> Option<(f32, Vec3, Vec3, f32)> {
        let dir = to - from;
        let mut t_min = 0.0f32;
        let mut t_max = 1.0f32;
        let mut hit_axis: Option<usize> = None;
        let mut hit_sign = 0.0f32;

        for axis in 0..3 {
            let origin = from[axis];
            let d = dir[axis];
            let b_min = self.min[axis];
            let b_max = self.max[axis];

            if d.abs() < 1e-6 {
                if origin < b_min || origin > b_max {
                    return None;
                }
            } else {
                let inv_d = 1.0 / d;
                let t1 = (b_min - origin) * inv_d;
                let t2 = (b_max - origin) * inv_d;
                let (near, far, sign) = if t1 <= t2 {
                    (t1, t2, -1.0)
                } else {
                    (t2, t1, 1.0)
                };
                if near > t_min {
                    t_min = near;
                    hit_axis = Some(axis);
                    hit_sign = sign;
                }
                t_max = t_max.min(far);
                if t_min > t_max {
                    return None;
                }
            }
        }

        let (axis, sign) = match hit_axis {
            Some(a) => (a, hit_sign),
            None => {
                // `from` est déjà à l'intérieur : projette sur la face la plus proche.
                let mut best_axis = 0;
                let mut best_sign = 1.0;
                let mut best_dist = f32::INFINITY;
                for a in 0..3 {
                    let d_min = (from[a] - self.min[a]).abs();
                    if d_min < best_dist {
                        best_dist = d_min;
                        best_axis = a;
                        best_sign = -1.0;
                    }
                    let d_max = (self.max[a] - from[a]).abs();
                    if d_max < best_dist {
                        best_dist = d_max;
                        best_axis = a;
                        best_sign = 1.0;
                    }
                }
                (best_axis, best_sign)
            }
        };

        let mut hit_pos = from + dir * t_min;
        hit_pos[axis] = if sign < 0.0 {
            self.min[axis]
        } else {
            self.max[axis]
        };

        let mut normal = Vec3::ZERO;
        normal[axis] = sign;

        let (a1, a2) = match axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let span1 = (self.max[a1] - self.min[a1]).max(0.1);
        let span2 = (self.max[a2] - self.min[a2]).max(0.1);
        let max_splat_radius = (span1.min(span2) * 0.46).clamp(0.18, 0.95);

        // Ramène légèrement le centre si l'impact frôle le bord d'un obstacle
        let margin1 = (max_splat_radius * 0.45).min(span1 * 0.45);
        let margin2 = (max_splat_radius * 0.45).min(span2 * 0.45);
        hit_pos[a1] = hit_pos[a1].clamp(self.min[a1] + margin1, self.max[a1] - margin1);
        hit_pos[a2] = hit_pos[a2].clamp(self.min[a2] + margin2, self.max[a2] - margin2);

        Some((t_min, hit_pos, normal, max_splat_radius))
    }

    /// Test d'intersection segment [from, to] contre l'AABB (algorithme des slabs).
    pub fn intersects_segment(&self, from: Vec3, to: Vec3) -> bool {
        self.raycast_segment(from, to).is_some()
    }
}

/// Résultat précis d'un impact de projectile contre un mur, un obstacle ou le sol.
#[derive(Debug, Clone, Copy)]
pub struct WorldHit {
    pub position: Vec3,
    pub normal: Vec3,
    pub can_splat: bool,
    pub max_splat_radius: f32,
}

/// État physique et géométrique de la carte actuellement chargée.
#[derive(Resource)]
pub struct ArenaMap {
    pub half_size: f32,
    pub wall_height: f32,
    pub wall_thickness: f32,
    pub obstacles: Vec<AabbObstacle>,
    pub team_spawn_pos: Vec3,
    pub team_spawn_yaw: f32,
    pub team_spawn_radius: f32,
    /// Handles d'assets externes (textures, modèles 3D glTF) chargés pour cette carte.
    pub tracked_assets: Vec<UntypedHandle>,
    /// Identifiants d'images photographiques nécessitant la génération de mipmaps.
    pub mipmap_images: Vec<AssetId<Image>>,
}

impl ArenaMap {
    /// Calcule la hauteur du sol/plateforme sur lequel l'entité peut marcher.
    pub fn ground_height_under(&self, x: f32, z: f32, radius: f32, current_feet_y: f32) -> f32 {
        let mut best_y = 0.0f32;
        for obs in &self.obstacles {
            if x + radius > obs.min.x
                && x - radius < obs.max.x
                && z + radius > obs.min.z
                && z - radius < obs.max.z
            {
                if obs.max.y <= current_feet_y + 0.58 && obs.max.y > best_y {
                    best_y = obs.max.y;
                }
            }
        }
        best_y
    }

    /// Résout les collisions horizontales (cercle vs AABB) avec glissement fluide le long des murs.
    pub fn resolve_horizontal_circle(
        &self,
        mut pos: Vec3,
        radius: f32,
        feet_y: f32,
        height: f32,
    ) -> Vec3 {
        let limit = self.half_size - radius - 0.6;
        pos.x = pos.x.clamp(-limit, limit);
        pos.z = pos.z.clamp(-limit, limit);

        let top_y = feet_y + height;

        for _ in 0..2 {
            for obs in &self.obstacles {
                if feet_y + 0.52 >= obs.max.y || top_y <= obs.min.y {
                    continue;
                }

                let closest_x = pos.x.clamp(obs.min.x, obs.max.x);
                let closest_z = pos.z.clamp(obs.min.z, obs.max.z);
                let dx = pos.x - closest_x;
                let dz = pos.z - closest_z;
                let dist_sq = dx * dx + dz * dz;

                if dist_sq < radius * radius {
                    if dist_sq > 1e-6 {
                        let dist = dist_sq.sqrt();
                        let push = radius - dist;
                        pos.x += (dx / dist) * push;
                        pos.z += (dz / dist) * push;
                    } else {
                        let to_min_x = (pos.x - obs.min.x).abs();
                        let to_max_x = (obs.max.x - pos.x).abs();
                        let to_min_z = (pos.z - obs.min.z).abs();
                        let to_max_z = (obs.max.z - pos.z).abs();
                        let min_d = to_min_x.min(to_max_x).min(to_min_z).min(to_max_z);
                        if min_d == to_min_x {
                            pos.x = obs.min.x - radius;
                        } else if min_d == to_max_x {
                            pos.x = obs.max.x + radius;
                        } else if min_d == to_min_z {
                            pos.z = obs.min.z - radius;
                        } else {
                            pos.z = obs.max.z + radius;
                        }
                    }
                }
            }
        }

        pos.x = pos.x.clamp(-limit, limit);
        pos.z = pos.z.clamp(-limit, limit);
        pos
    }

    pub fn inner_wall_limit(&self) -> f32 {
        (self.half_size - self.wall_thickness * 0.5).max(1.0)
    }

    /// Trace le déplacement d'un projectile `[from -> to]` (avec rayon `radius`) contre le sol,
    /// les murs périphériques et tous les obstacles AABB, en retournant la surface exacte touchée.
    pub fn trace_world_hit(&self, from: Vec3, to: Vec3, radius: f32) -> Option<WorldHit> {
        let delta = to - from;
        let len = delta.length();
        let probe_to = if len > 1e-6 {
            to + (delta / len) * radius
        } else {
            to
        };
        let probe_dir = probe_to - from;

        let mut best_t = f32::INFINITY;
        let mut best_hit: Option<WorldHit> = None;

        // 1. Sol (y = 0)
        if from.y <= 0.0 {
            best_t = 0.0;
            best_hit = Some(WorldHit {
                position: Vec3::new(from.x, 0.0, from.z),
                normal: Vec3::Y,
                can_splat: true,
                max_splat_radius: 0.95,
            });
        } else if probe_to.y <= 0.0 && probe_dir.y < -1e-6 {
            let t = (0.0 - from.y) / probe_dir.y;
            if (0.0..=1.0).contains(&t) && t < best_t {
                let mut pos = from + probe_dir * t;
                pos.y = 0.0;
                best_t = t;
                best_hit = Some(WorldHit {
                    position: pos,
                    normal: Vec3::Y,
                    can_splat: true,
                    max_splat_radius: 0.95,
                });
            }
        }

        // 2. Murs périphériques (faces intérieures à ±inner_wall_limit)
        let inner = self.inner_wall_limit();
        let wall_max_r = (self.wall_height * 0.45).clamp(0.25, 0.95);
        let wall_planes = [
            (0usize, inner, Vec3::NEG_X, true),
            (0usize, -inner, Vec3::X, false),
            (2usize, inner, Vec3::NEG_Z, true),
            (2usize, -inner, Vec3::Z, false),
        ];
        for (axis, plane, normal, is_pos_side) in wall_planes {
            let crossed = if is_pos_side {
                probe_to[axis] >= plane
            } else {
                probe_to[axis] <= plane
            };
            if !crossed {
                continue;
            }
            let already_past = if is_pos_side {
                from[axis] >= plane
            } else {
                from[axis] <= plane
            };
            let t = if already_past {
                0.0
            } else {
                let denom = probe_dir[axis];
                if denom.abs() < 1e-6 {
                    continue;
                }
                (plane - from[axis]) / denom
            };
            if (0.0..=1.0).contains(&t) && t < best_t {
                let mut pos = from + probe_dir * t;
                pos[axis] = plane;
                let can_splat = pos.y >= 0.0 && pos.y <= self.wall_height + 0.15;
                if can_splat {
                    let y_margin = (wall_max_r * 0.45).min(self.wall_height * 0.45);
                    pos.y = pos.y.clamp(y_margin, (self.wall_height - y_margin).max(y_margin));
                }
                best_t = t;
                best_hit = Some(WorldHit {
                    position: pos,
                    normal,
                    can_splat,
                    max_splat_radius: wall_max_r,
                });
            }
        }

        // 3. Obstacles AABB (bâtiments, murets, piliers, caisses)
        for obs in &self.obstacles {
            if let Some((t, pos, normal, max_r)) = obs.raycast_segment(from, probe_to) {
                if t < best_t {
                    best_t = t;
                    best_hit = Some(WorldHit {
                        position: pos,
                        normal,
                        can_splat: true,
                        max_splat_radius: max_r,
                    });
                }
            }
        }

        if best_hit.is_some() {
            return best_hit;
        }

        // 4. Fallback si la sphère du projectile effleure un coin d'obstacle hors axe du rayon
        for obs in &self.obstacles {
            if obs.contains_sphere(to, radius) {
                let closest = to.clamp(obs.min, obs.max);
                let diff = to - closest;
                let ax = diff.x.abs();
                let ay = diff.y.abs();
                let az = diff.z.abs();
                let normal = if ax >= ay && ax >= az {
                    Vec3::new(if diff.x >= 0.0 { 1.0 } else { -1.0 }, 0.0, 0.0)
                } else if ay >= ax && ay >= az {
                    Vec3::new(0.0, if diff.y >= 0.0 { 1.0 } else { -1.0 }, 0.0)
                } else {
                    Vec3::new(0.0, 0.0, if diff.z >= 0.0 { 1.0 } else { -1.0 })
                };
                let size = obs.max - obs.min;
                let max_r = (size.min_element() * 0.46).clamp(0.18, 0.95);
                return Some(WorldHit {
                    position: closest,
                    normal,
                    can_splat: true,
                    max_splat_radius: max_r,
                });
            }
        }

        None
    }

    /// Vérifie si aucun obstacle ne bloque la ligne de vue directe entre deux points.
    pub fn has_line_of_sight(&self, from: Vec3, to: Vec3) -> bool {
        !self
            .obstacles
            .iter()
            .any(|obs| obs.intersects_segment(from, to))
    }
}

#[derive(Component)]
pub struct FloatingCloud {
    pub speed: f32,
    pub base_y: f32,
    pub phase: f32,
    pub half_span: f32,
}

#[derive(Component)]
pub struct SpinningMonumentCrystal {
    pub base_y: f32,
}

#[derive(Component)]
pub struct FallingSnowflake {
    pub fall_speed: f32,
    pub sway_amp: f32,
    pub sway_freq: f32,
    pub phase: f32,
    pub base_x: f32,
    pub base_z: f32,
    pub top_y: f32,
    /// Vitesse de rotation en vol (0 pour les flocons, > 0 pour les pétales).
    pub tumble: f32,
}

#[derive(Component)]
pub struct SunLight;

/// Initialise l'éclairage global et charge l'aperçu 3D de la première carte au démarrage.
pub fn setup_initial_map_preview(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut scenery_cache: ResMut<ProceduralSceneryCache>,
    asset_server: Res<AssetServer>,
    video_cfg: Res<VideoAudioConfig>,
    catalog: Res<MapCatalog>,
) {
    let current = catalog.current();
    let (sun_color, sun_illum, sun_tf) = if let Some(ref sky) = current.environment.sky.as_ref().filter(|s| s.enabled) {
        let dir = sky.sun_direction();
        (
            Color::srgb(sky.sun_color[0], sky.sun_color[1], sky.sun_color[2]),
            sky.sun_illuminance,
            Transform::from_translation(dir * 60.0).looking_at(Vec3::ZERO, Vec3::Y),
        )
    } else {
        (
            Color::srgb(1.0, 0.97, 0.90),
            13_500.0,
            Transform::from_xyz(24.0, 38.0, 18.0).looking_at(Vec3::ZERO, Vec3::Y),
        )
    };

    commands.insert_resource(AmbientLight {
        color: Color::srgb(0.92, 0.96, 1.0),
        brightness: 620.0,
        ..default()
    });

    commands.spawn((
        DirectionalLight {
            color: sun_color,
            illuminance: sun_illum,
            shadows_enabled: video_cfg.video.shadows,
            ..default()
        },
        sun_tf,
        SunLight,
    ));

    let arena = spawn_map_environment(
        &mut commands,
        &mut meshes,
        &mut materials,
        &mut images,
        &mut scenery_cache,
        &asset_server,
        current,
    );
    commands.insert_resource(arena);
}

#[derive(Clone)]
struct ResolvedMaterial {
    handle: Handle<StandardMaterial>,
    uv_tile_meters: f32,
    tint_by_block: bool,
}

type TintCache = HashMap<(AssetId<StandardMaterial>, [u32; 3]), Handle<StandardMaterial>>;

impl ResolvedMaterial {
    /// Matériau partagé, ou copie teintée dédupliquée par couleur si `tint_by_block` est actif.
    fn handle_for(
        &self,
        tint: Color,
        materials: &mut Assets<StandardMaterial>,
        tint_cache: &mut TintCache,
    ) -> Handle<StandardMaterial> {
        if !self.tint_by_block {
            return self.handle.clone();
        }
        let srgb = tint.to_srgba();
        let key = (
            self.handle.id(),
            [srgb.red.to_bits(), srgb.green.to_bits(), srgb.blue.to_bits()],
        );
        if let Some(cached) = tint_cache.get(&key) {
            return cached.clone();
        }
        match materials.get(&self.handle) {
            Some(base) => {
                let tinted = StandardMaterial {
                    base_color: tint,
                    ..base.clone()
                };
                let handle = materials.add(tinted);
                tint_cache.insert(key, handle.clone());
                handle
            }
            None => self.handle.clone(),
        }
    }
}

fn load_repeating_texture(
    asset_server: &AssetServer,
    path: &str,
    is_srgb: bool,
) -> Handle<Image> {
    asset_server.load_with_settings(path.to_string(), move |settings: &mut ImageLoaderSettings| {
        settings.is_srgb = is_srgb;
        settings.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            address_mode_w: ImageAddressMode::Repeat,
            mag_filter: ImageFilterMode::Linear,
            min_filter: ImageFilterMode::Linear,
            mipmap_filter: ImageFilterMode::Linear,
            anisotropy_clamp: 16,
            ..default()
        });
    })
}

fn resolve_material_texture(
    path: &str,
    is_srgb: bool,
    asset_server: &AssetServer,
    images: &mut Assets<Image>,
    scenery_cache: &mut ProceduralSceneryCache,
    tracked_assets: &mut Vec<UntypedHandle>,
    mipmap_images: &mut Vec<AssetId<Image>>,
) -> Handle<Image> {
    if let Some(proc_tex) = scenery_cache.resolve_texture(path, images) {
        proc_tex
    } else {
        let handle = load_repeating_texture(asset_server, path, is_srgb);
        let untyped = handle.clone().untyped();
        if !tracked_assets.iter().any(|h| h.id() == untyped.id()) {
            tracked_assets.push(untyped);
        }
        if path.starts_with("textures/medieval/") && !mipmap_images.contains(&handle.id()) {
            mipmap_images.push(handle.id());
        }
        handle
    }
}

fn build_material_library(
    env: &MapEnvironmentConfig,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    scenery_cache: &mut ProceduralSceneryCache,
    asset_server: &AssetServer,
    tracked_assets: &mut Vec<UntypedHandle>,
    mipmap_images: &mut Vec<AssetId<Image>>,
) -> HashMap<String, ResolvedMaterial> {
    let mut library = HashMap::with_capacity(env.materials.len());
    for (name, cfg) in &env.materials {
        let base_color_texture = cfg.base_color_texture.as_deref().map(|p| {
            resolve_material_texture(
                p,
                true,
                asset_server,
                images,
                scenery_cache,
                tracked_assets,
                mipmap_images,
            )
        });
        let normal_map_texture = cfg.normal_map_texture.as_deref().map(|p| {
            resolve_material_texture(
                p,
                false,
                asset_server,
                images,
                scenery_cache,
                tracked_assets,
                mipmap_images,
            )
        });
        let arm_texture = cfg.arm_texture.as_deref().map(|p| {
            resolve_material_texture(
                p,
                false,
                asset_server,
                images,
                scenery_cache,
                tracked_assets,
                mipmap_images,
            )
        });

        let roughness = if arm_texture.is_some() {
            1.0
        } else {
            cfg.perceptual_roughness
        };
        let emissive = cfg
            .emissive
            .map(|e| LinearRgba::new(e[0], e[1], e[2], 1.0))
            .unwrap_or(LinearRgba::BLACK);

        let mat = materials.add(StandardMaterial {
            base_color: rgb(cfg.color),
            emissive,
            base_color_texture,
            normal_map_texture,
            metallic_roughness_texture: arm_texture.clone(),
            occlusion_texture: arm_texture,
            perceptual_roughness: roughness,
            metallic: cfg.metallic,
            ..default()
        });

        library.insert(
            name.clone(),
            ResolvedMaterial {
                handle: mat,
                uv_tile_meters: cfg.uv_tile_meters.max(0.5),
                tint_by_block: cfg.tint_by_block,
            },
        );
    }
    library
}

/// Génère un pavé (`Cuboid`) dont les coordonnées UV sont projetées en mètres monde (box mapping)
/// avec calcul des tangentes pour un rendu optimal des normal maps PBR.
pub(crate) fn build_box_mapped_cuboid(size: Vec3, uv_tile_meters: f32) -> Mesh {
    let mut mesh = Mesh::from(Cuboid::from_size(size));
    let tile = uv_tile_meters.max(0.25);

    let positions = mesh
        .attribute(Mesh::ATTRIBUTE_POSITION)
        .and_then(|v| match v {
            VertexAttributeValues::Float32x3(pts) => Some(pts.clone()),
            _ => None,
        });
    let normals = mesh
        .attribute(Mesh::ATTRIBUTE_NORMAL)
        .and_then(|v| match v {
            VertexAttributeValues::Float32x3(ns) => Some(ns.clone()),
            _ => None,
        });

    if let (Some(positions), Some(normals)) = (positions, normals) {
        let mut uvs = Vec::with_capacity(positions.len());
        for (p, n) in positions.iter().zip(normals.iter()) {
            let uv = if n[1].abs() > 0.5 {
                [p[0] / tile, p[2] / tile]
            } else if n[0].abs() > 0.5 {
                [p[2] / tile, -p[1] / tile]
            } else {
                [p[0] / tile, -p[1] / tile]
            };
            uvs.push(uv);
        }
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    }
    let _ = mesh.generate_tangents();
    mesh
}

fn build_tiled_cylinder(radius: f32, height: f32, uv_tile_meters: f32) -> Mesh {
    let mut mesh = Mesh::from(Cylinder::new(radius, height));
    let tile = uv_tile_meters.max(0.25);
    let u_scale = (std::f32::consts::TAU * radius / tile).max(1.0);
    let v_scale = (height / tile).max(1.0);

    if let Some(VertexAttributeValues::Float32x2(uvs)) = mesh.attribute_mut(Mesh::ATTRIBUTE_UV_0) {
        for uv in uvs.iter_mut() {
            uv[0] *= u_scale;
            uv[1] *= v_scale;
        }
    }
    let _ = mesh.generate_tangents();
    mesh
}

fn build_tiled_cone(radius: f32, height: f32, uv_tile_meters: f32) -> Mesh {
    let mut mesh = Mesh::from(Cone::new(radius, height));
    let tile = uv_tile_meters.max(0.25);
    let slant = (radius * radius + height * height).sqrt();
    let u_scale = (std::f32::consts::TAU * radius / tile).max(1.0);
    let v_scale = (slant / tile).max(1.0);

    if let Some(VertexAttributeValues::Float32x2(uvs)) = mesh.attribute_mut(Mesh::ATTRIBUTE_UV_0) {
        for uv in uvs.iter_mut() {
            uv[0] *= u_scale;
            uv[1] *= v_scale;
        }
    }
    let _ = mesh.generate_tangents();
    mesh
}

/// Génère un toit médiéval à deux pans (prisme triangulaire) centré à l'origine,
/// avec faîtage orienté selon l'axe X (tourner via `yaw_degrees = 90` pour l'axe Z).
fn build_pitched_roof_mesh(size: Vec3, uv_tile_meters: f32) -> Mesh {
    let hx = size.x * 0.5;
    let hy = size.y * 0.5;
    let hz = size.z * 0.5;
    let tile = uv_tile_meters.max(0.25);

    let slope_len = (hz * hz + size.y * size.y).sqrt();
    let n_pos_z = Vec3::new(0.0, hz, size.y).normalize();
    let n_neg_z = Vec3::new(0.0, hz, -size.y).normalize();

    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut uvs: Vec<[f32; 2]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();

    {
        let mut push_quad = |v0: Vec3, v1: Vec3, v2: Vec3, v3: Vec3, n: Vec3, u_len: f32, v_len: f32| {
            let base = positions.len() as u32;
            positions.extend([v0.to_array(), v1.to_array(), v2.to_array(), v3.to_array()]);
            normals.extend([n.to_array(); 4]);
            uvs.extend([
                [0.0, 0.0],
                [u_len / tile, 0.0],
                [u_len / tile, v_len / tile],
                [0.0, v_len / tile],
            ]);
            indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        };

        // Pan +Z
        push_quad(
            Vec3::new(-hx, -hy, hz),
            Vec3::new(hx, -hy, hz),
            Vec3::new(hx, hy, 0.0),
            Vec3::new(-hx, hy, 0.0),
            n_pos_z,
            size.x,
            slope_len,
        );
        // Pan -Z
        push_quad(
            Vec3::new(hx, -hy, -hz),
            Vec3::new(-hx, -hy, -hz),
            Vec3::new(-hx, hy, 0.0),
            Vec3::new(hx, hy, 0.0),
            n_neg_z,
            size.x,
            slope_len,
        );
        // Dessous (-Y)
        push_quad(
            Vec3::new(-hx, -hy, -hz),
            Vec3::new(hx, -hy, -hz),
            Vec3::new(hx, -hy, hz),
            Vec3::new(-hx, -hy, hz),
            Vec3::NEG_Y,
            size.x,
            size.z,
        );
    }

    {
        let mut push_tri = |v0: Vec3, v1: Vec3, v2: Vec3, n: Vec3, w: f32, h: f32| {
            let base = positions.len() as u32;
            positions.extend([v0.to_array(), v1.to_array(), v2.to_array()]);
            normals.extend([n.to_array(); 3]);
            uvs.extend([[0.0, 0.0], [w / tile, 0.0], [w * 0.5 / tile, h / tile]]);
            indices.extend([base, base + 1, base + 2]);
        };

        // Pignon +X
        push_tri(
            Vec3::new(hx, -hy, hz),
            Vec3::new(hx, -hy, -hz),
            Vec3::new(hx, hy, 0.0),
            Vec3::X,
            size.z,
            size.y,
        );
        // Pignon -X
        push_tri(
            Vec3::new(-hx, -hy, -hz),
            Vec3::new(-hx, -hy, hz),
            Vec3::new(-hx, hy, 0.0),
            Vec3::NEG_X,
            size.z,
            size.y,
        );
    }

    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_indices(Indices::U32(indices));
    let _ = mesh.generate_tangents();
    mesh
}

/// Construit dynamiquement tout l'environnement 3D d'une `MapDefinition` et retourne son `ArenaMap`.
pub fn spawn_map_environment(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    scenery_cache: &mut ProceduralSceneryCache,
    asset_server: &AssetServer,
    map_def: &MapDefinition,
) -> ArenaMap {
    let env = &map_def.environment;
    let half_size = env.half_size.max(16.0);

    commands.insert_resource(ClearColor(rgb(env.sky_color)));
    commands.insert_resource(AmbientLight {
        color: rgb(env.ambient_color.unwrap_or([0.92, 0.96, 1.0])),
        brightness: env.ambient_brightness.unwrap_or(620.0),
        ..default()
    });

    let mut tracked_assets: Vec<UntypedHandle> = Vec::new();
    let mut mipmap_images: Vec<AssetId<Image>> = Vec::new();
    let mut tint_cache: TintCache = HashMap::new();
    let mat_lib = build_material_library(
        env,
        materials,
        images,
        scenery_cache,
        asset_server,
        &mut tracked_assets,
        &mut mipmap_images,
    );

    // 1. Sol (damier pastel ou dallage / pavés PBR médiévaux + avenues pavées)
    let tile_size = env.tile_size.max(2.0);
    let tiles_per_side = ((half_size * 2.0) / tile_size).round().max(1.0) as i32;
    let actual_tile = (half_size * 2.0) / tiles_per_side as f32;

    let floor_a = env
        .floor_material_a
        .as_deref()
        .and_then(|k| mat_lib.get(k).cloned())
        .unwrap_or_else(|| ResolvedMaterial {
            handle: materials.add(StandardMaterial {
                base_color: rgb(env.floor_color_a),
                perceptual_roughness: 0.78,
                ..default()
            }),
            uv_tile_meters: actual_tile,
            tint_by_block: false,
        });
    let floor_b = env
        .floor_material_b
        .as_deref()
        .and_then(|k| mat_lib.get(k).cloned())
        .unwrap_or_else(|| ResolvedMaterial {
            handle: materials.add(StandardMaterial {
                base_color: rgb(env.floor_color_b),
                perceptual_roughness: 0.78,
                ..default()
            }),
            uv_tile_meters: actual_tile,
            tint_by_block: false,
        });
    let floor_center = env
        .floor_material_center
        .as_deref()
        .and_then(|k| mat_lib.get(k).cloned())
        .unwrap_or_else(|| ResolvedMaterial {
            handle: materials.add(StandardMaterial {
                base_color: rgb(env.floor_center_color),
                perceptual_roughness: 0.65,
                ..default()
            }),
            uv_tile_meters: actual_tile,
            tint_by_block: false,
        });
    let floor_road = env
        .floor_road_material
        .as_deref()
        .and_then(|k| mat_lib.get(k).cloned());

    struct FloorBatch {
        positions: Vec<[f32; 3]>,
        normals: Vec<[f32; 3]>,
        uvs: Vec<[f32; 2]>,
        indices: Vec<u32>,
        uv_tile: f32,
        material: Handle<StandardMaterial>,
    }

    impl FloorBatch {
        fn new(uv_tile: f32, material: Handle<StandardMaterial>) -> Self {
            Self {
                positions: Vec::new(),
                normals: Vec::new(),
                uvs: Vec::new(),
                indices: Vec::new(),
                uv_tile: uv_tile.max(0.25),
                material,
            }
        }

        fn push_tile(&mut self, cx: f32, cz: f32, tile_size: f32) {
            let hx = tile_size * 0.5;
            let hz = tile_size * 0.5;
            let hy = 0.1;
            let cy = -0.1;
            let uv_tile = self.uv_tile;
            // Face supérieure (+Y) + 4 côtés pour garder exactement l'épaisseur du sol
            let faces: [(Vec3, [Vec3; 4]); 5] = [
                (
                    Vec3::Y,
                    [
                        Vec3::new(-hx, hy, hz),
                        Vec3::new(hx, hy, hz),
                        Vec3::new(hx, hy, -hz),
                        Vec3::new(-hx, hy, -hz),
                    ],
                ),
                (
                    Vec3::Z,
                    [
                        Vec3::new(-hx, -hy, hz),
                        Vec3::new(hx, -hy, hz),
                        Vec3::new(hx, hy, hz),
                        Vec3::new(-hx, hy, hz),
                    ],
                ),
                (
                    Vec3::NEG_Z,
                    [
                        Vec3::new(hx, -hy, -hz),
                        Vec3::new(-hx, -hy, -hz),
                        Vec3::new(-hx, hy, -hz),
                        Vec3::new(hx, hy, -hz),
                    ],
                ),
                (
                    Vec3::X,
                    [
                        Vec3::new(hx, -hy, hz),
                        Vec3::new(hx, -hy, -hz),
                        Vec3::new(hx, hy, -hz),
                        Vec3::new(hx, hy, hz),
                    ],
                ),
                (
                    Vec3::NEG_X,
                    [
                        Vec3::new(-hx, -hy, -hz),
                        Vec3::new(-hx, -hy, hz),
                        Vec3::new(-hx, hy, hz),
                        Vec3::new(-hx, hy, -hz),
                    ],
                ),
            ];
            let offset = Vec3::new(cx, cy, cz);
            for (n, verts) in faces {
                let base = self.positions.len() as u32;
                let n_arr = n.to_array();
                for p in verts {
                    let uv = if n.y.abs() > 0.5 {
                        [p.x / uv_tile, p.z / uv_tile]
                    } else if n.x.abs() > 0.5 {
                        [p.z / uv_tile, -p.y / uv_tile]
                    } else {
                        [p.x / uv_tile, -p.y / uv_tile]
                    };
                    self.positions.push((p + offset).to_array());
                    self.normals.push(n_arr);
                    self.uvs.push(uv);
                }
                self.indices
                    .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
            }
        }

        fn spawn(self, commands: &mut Commands, meshes: &mut Assets<Mesh>) {
            if self.positions.is_empty() {
                return;
            }
            let mut mesh = Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::default(),
            );
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, self.positions);
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals);
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs);
            mesh.insert_indices(Indices::U32(self.indices));
            let _ = mesh.generate_tangents();
            commands.spawn((
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(self.material),
                Transform::IDENTITY,
                MapEntity,
            ));
        }
    }

    let mut batch_a = FloorBatch::new(floor_a.uv_tile_meters, floor_a.handle.clone());
    let mut batch_b = FloorBatch::new(floor_b.uv_tile_meters, floor_b.handle.clone());
    let mut batch_center =
        FloorBatch::new(floor_center.uv_tile_meters, floor_center.handle.clone());
    let mut batch_road = floor_road
        .as_ref()
        .map(|r| FloorBatch::new(r.uv_tile_meters, r.handle.clone()));

    let center_r = env.floor_center_radius.max(0.0);
    let road_hw = env.floor_road_half_width.max(0.0);

    for gx in 0..tiles_per_side {
        for gz in 0..tiles_per_side {
            let x = -half_size + (gx as f32 + 0.5) * actual_tile;
            let z = -half_size + (gz as f32 + 0.5) * actual_tile;
            let is_center = x.abs() <= center_r && z.abs() <= center_r;
            let is_road = road_hw > 0.0 && (x.abs() <= road_hw || z.abs() <= road_hw);

            if is_center {
                batch_center.push_tile(x, z, actual_tile);
            } else if is_road {
                if let Some(ref mut br) = batch_road {
                    br.push_tile(x, z, actual_tile);
                } else if (gx + gz) % 2 == 0 {
                    batch_a.push_tile(x, z, actual_tile);
                } else {
                    batch_b.push_tile(x, z, actual_tile);
                }
            } else if (gx + gz) % 2 == 0 {
                batch_a.push_tile(x, z, actual_tile);
            } else {
                batch_b.push_tile(x, z, actual_tile);
            }
        }
    }

    batch_a.spawn(commands, meshes);
    batch_b.spawn(commands, meshes);
    batch_center.spawn(commands, meshes);
    if let Some(br) = batch_road {
        br.spawn(commands, meshes);
    }

    // 2. Zone visuelle du point de respawn du joueur et de son équipe
    let team_pos = Vec3::from_array(map_def.team_spawn.position);
    let pad_r = map_def.team_spawn.pad_radius.max(1.4);
    if env.spawn_pad_medieval {
        let stone_mat = env
            .floor_material_center
            .as_deref()
            .and_then(|k| mat_lib.get(k))
            .map(|m| m.handle.clone())
            .unwrap_or_else(|| {
                materials.add(StandardMaterial {
                    base_color: Color::srgb(0.55, 0.52, 0.48),
                    perceptual_roughness: 0.85,
                    ..default()
                })
            });
        commands.spawn((
            Mesh3d(meshes.add(Cylinder::new(pad_r, 0.14))),
            MeshMaterial3d(stone_mat),
            Transform::from_xyz(team_pos.x, 0.07, team_pos.z),
            MapEntity,
        ));
        commands.spawn((
            Mesh3d(meshes.add(Cylinder::new(pad_r * 0.84, 0.16))),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: Color::srgb(0.76, 0.58, 0.24),
                metallic: 0.45,
                perceptual_roughness: 0.42,
                ..default()
            })),
            Transform::from_xyz(team_pos.x, 0.08, team_pos.z),
            MapEntity,
        ));
    } else {
        commands.spawn((
            Mesh3d(meshes.add(Cylinder::new(pad_r, 0.08))),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: Color::srgb(0.22, 0.90, 0.98),
                emissive: LinearRgba::new(0.25, 1.35, 1.65, 1.0),
                perceptual_roughness: 0.25,
                ..default()
            })),
            Transform::from_xyz(team_pos.x, 0.04, team_pos.z),
            MapEntity,
        ));
        commands.spawn((
            Mesh3d(meshes.add(Cylinder::new(pad_r * 0.78, 0.10))),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: Color::srgb(0.95, 0.99, 1.0),
                perceptual_roughness: 0.4,
                ..default()
            })),
            Transform::from_xyz(team_pos.x, 0.05, team_pos.z),
            MapEntity,
        ));
    }

    // 3. Murs périphériques (remparts texturés PBR ou murs pastel)
    let wall_height = env.wall_height.max(2.5);
    let wall_thickness = env.wall_thickness.max(0.8);
    let arena_span = half_size * 2.0 + wall_thickness;
    let custom_wall_mat = env
        .wall_material
        .as_deref()
        .and_then(|k| mat_lib.get(k).cloned());
    let custom_wall_trim = env
        .wall_trim_material
        .as_deref()
        .and_then(|k| mat_lib.get(k).cloned());

    let perimeter_specs = [
        (
            Vec3::new(0.0, wall_height * 0.5, -half_size),
            Vec3::new(arena_span, wall_height, wall_thickness),
            Color::srgb(0.98, 0.56, 0.66),
            Color::srgb(1.00, 0.90, 0.45),
        ),
        (
            Vec3::new(0.0, wall_height * 0.5, half_size),
            Vec3::new(arena_span, wall_height, wall_thickness),
            Color::srgb(0.44, 0.76, 0.98),
            Color::srgb(1.00, 0.90, 0.45),
        ),
        (
            Vec3::new(-half_size, wall_height * 0.5, 0.0),
            Vec3::new(wall_thickness, wall_height, arena_span),
            Color::srgb(0.73, 0.57, 0.98),
            Color::srgb(0.55, 0.95, 0.78),
        ),
        (
            Vec3::new(half_size, wall_height * 0.5, 0.0),
            Vec3::new(wall_thickness, wall_height, arena_span),
            Color::srgb(1.00, 0.70, 0.40),
            Color::srgb(0.55, 0.95, 0.78),
        ),
    ];

    for (center, size, wall_color, trim_color) in perimeter_specs {
        let (wall_mesh, wall_mat_handle) = if let Some(ref wm) = custom_wall_mat {
            (
                meshes.add(build_box_mapped_cuboid(size, wm.uv_tile_meters)),
                wm.handle_for(wall_color, materials, &mut tint_cache),
            )
        } else {
            (
                meshes.add(Cuboid::from_size(size)),
                materials.add(StandardMaterial {
                    base_color: wall_color,
                    perceptual_roughness: 0.62,
                    ..default()
                }),
            )
        };
        commands.spawn((
            Mesh3d(wall_mesh),
            MeshMaterial3d(wall_mat_handle),
            Transform::from_translation(center),
            MapEntity,
        ));

        let trim_size = Vec3::new(size.x + 0.16, 0.45, size.z + 0.16);
        let (trim_mesh, trim_mat_handle) = if let Some(ref tm) = custom_wall_trim {
            (
                meshes.add(build_box_mapped_cuboid(trim_size, tm.uv_tile_meters)),
                tm.handle_for(trim_color, materials, &mut tint_cache),
            )
        } else {
            (
                meshes.add(Cuboid::from_size(trim_size)),
                materials.add(StandardMaterial {
                    base_color: trim_color,
                    perceptual_roughness: 0.4,
                    ..default()
                }),
            )
        };
        commands.spawn((
            Mesh3d(trim_mesh),
            MeshMaterial3d(trim_mat_handle),
            Transform::from_xyz(center.x, wall_height + 0.22, center.z),
            MapEntity,
        ));
    }

    // 4. Obstacles 3D (architecture, remparts, tours, toits, rochers, sommets) & boîtes de collision AABB
    let mut obstacles = Vec::with_capacity(env.obstacles.len() + env.props.len());
    let mut scatter_anchors: Vec<Vec2> = Vec::new();
    for block in &env.obstacles {
        let center = Vec3::from_array(block.center);
        let size = Vec3::from_array(block.size);
        let yaw = block.yaw_degrees.to_radians();
        if block.collidable {
            let aabb_size = if (block.yaw_degrees.abs() % 180.0 - 90.0).abs() < 15.0 {
                Vec3::new(size.z, size.y, size.x)
            } else {
                size
            };
            obstacles.push(AabbObstacle::from_center_size(center, aabb_size));
        }

        if center.x.abs() < half_size - 2.0
            && center.z.abs() < half_size - 2.0
            && matches!(
                block.shape,
                ObstacleShape::Cylinder
                    | ObstacleShape::RockBoulder
                    | ObstacleShape::SnowDrift
                    | ObstacleShape::PineBough
            )
        {
            scatter_anchors.push(Vec2::new(center.x, center.z));
        }

        let resolved_mat = block
            .material
            .as_deref()
            .and_then(|k| mat_lib.get(k).cloned());
        let uv_tile = resolved_mat
            .as_ref()
            .map(|m| m.uv_tile_meters)
            .unwrap_or(3.0);

        let mesh_handle = match block.shape {
            ObstacleShape::Cuboid => {
                if resolved_mat.is_some() {
                    meshes.add(build_box_mapped_cuboid(size, uv_tile))
                } else {
                    meshes.add(Cuboid::from_size(size))
                }
            }
            ObstacleShape::Cylinder => {
                let radius = size.x.max(size.z) * 0.5;
                meshes.add(build_tiled_cylinder(radius, size.y, uv_tile))
            }
            ObstacleShape::Cone => {
                let radius = size.x.max(size.z) * 0.5;
                meshes.add(build_tiled_cone(radius, size.y, uv_tile))
            }
            ObstacleShape::PitchedRoof => meshes.add(build_pitched_roof_mesh(size, uv_tile)),
            ObstacleShape::AlpinePeak => meshes.add(build_alpine_peak_mesh(size, uv_tile, center)),
            ObstacleShape::RockBoulder => meshes.add(build_rock_boulder_mesh(size, uv_tile, center)),
            ObstacleShape::SnowDrift => meshes.add(build_snow_drift_mesh(size, uv_tile, center)),
            ObstacleShape::PineBough => {
                let radius = size.x.max(size.z) * 0.5;
                meshes.add(build_pine_bough_mesh(radius, size.y, uv_tile, center))
            }
        };

        let mat_handle = resolved_mat
            .as_ref()
            .map(|m| m.handle_for(rgb(block.color), materials, &mut tint_cache))
            .unwrap_or_else(|| {
                materials.add(StandardMaterial {
                    base_color: rgb(block.color),
                    perceptual_roughness: 0.55,
                    ..default()
                })
            });

        commands.spawn((
            Mesh3d(mesh_handle),
            MeshMaterial3d(mat_handle),
            Transform::from_translation(center).with_rotation(Quat::from_rotation_y(yaw)),
            MapEntity,
        ));

        if let Some(facade) = &block.facade
            && let Some(beam) = mat_lib.get(&facade.material)
        {
            spawn_facade(
                commands,
                meshes,
                materials,
                images,
                scenery_cache,
                facade,
                (beam.handle.clone(), beam.uv_tile_meters),
                center,
                size,
            );
        }

        let trim_mat = block
            .trim_material
            .as_deref()
            .and_then(|k| mat_lib.get(k).cloned());
        if trim_mat.is_some() || block.trim_color.is_some() {
            let mut resolve_trim_mat = |tm: &Option<ResolvedMaterial>| -> (Handle<StandardMaterial>, f32) {
                if let Some(m) = tm {
                    (m.handle.clone(), m.uv_tile_meters)
                } else {
                    (
                        materials.add(StandardMaterial {
                            base_color: rgb(block.trim_color.unwrap()),
                            perceptual_roughness: 0.38,
                            ..default()
                        }),
                        2.5,
                    )
                }
            };

            match block.shape {
                ObstacleShape::AlpinePeak => {
                    let (t_mat, t_uv) = resolve_trim_mat(&trim_mat);
                    let cap_mesh = meshes.add(build_alpine_peak_snow_cap_mesh(size, t_uv, center));
                    commands.spawn((
                        Mesh3d(cap_mesh),
                        MeshMaterial3d(t_mat),
                        Transform::from_translation(center).with_rotation(Quat::from_rotation_y(yaw)),
                        MapEntity,
                    ));
                }
                ObstacleShape::RockBoulder => {
                    let (t_mat, t_uv) = resolve_trim_mat(&trim_mat);
                    let cap_mesh = meshes.add(build_boulder_snow_cap_mesh(size, t_uv, center));
                    commands.spawn((
                        Mesh3d(cap_mesh),
                        MeshMaterial3d(t_mat),
                        Transform::from_translation(center).with_rotation(Quat::from_rotation_y(yaw)),
                        MapEntity,
                    ));
                }
                ObstacleShape::SnowDrift | ObstacleShape::PineBough => {}
                _ => {
                    let trim_height = 0.24;
                    let trim_size = Vec3::new(size.x + 0.18, trim_height, size.z + 0.18);
                    let (t_mesh, t_mat) = if let Some(ref tm) = trim_mat {
                        (
                            meshes.add(build_box_mapped_cuboid(trim_size, tm.uv_tile_meters)),
                            tm.handle_for(
                                rgb(block.trim_color.unwrap_or(block.color)),
                                materials,
                                &mut tint_cache,
                            ),
                        )
                    } else {
                        (
                            meshes.add(Cuboid::from_size(trim_size)),
                            materials.add(StandardMaterial {
                                base_color: rgb(block.trim_color.unwrap()),
                                perceptual_roughness: 0.38,
                                ..default()
                            }),
                        )
                    };
                    commands.spawn((
                        Mesh3d(t_mesh),
                        MeshMaterial3d(t_mat),
                        Transform::from_xyz(
                            center.x,
                            center.y + size.y * 0.5 - trim_height * 0.45,
                            center.z,
                        )
                        .with_rotation(Quat::from_rotation_y(yaw)),
                        MapEntity,
                    ));
                }
            }
        }
    }

    // 4b. Modèles 3D open-source (tonneaux, caisses, tables, lanternes, statues...)
    if !env.props.is_empty() {
        let mut scene_cache: HashMap<String, Handle<Scene>> = HashMap::new();
        for prop in &env.props {
            let scene = scene_cache
                .entry(prop.model.clone())
                .or_insert_with(|| {
                    let h: Handle<Scene> =
                        asset_server.load(GltfAssetLabel::Scene(0).from_asset(prop.model.clone()));
                    let untyped = h.clone().untyped();
                    if !tracked_assets.iter().any(|x| x.id() == untyped.id()) {
                        tracked_assets.push(untyped);
                    }
                    h
                })
                .clone();
            let pos = Vec3::from_array(prop.position);
            commands.spawn((
                SceneRoot(scene),
                Transform::from_translation(pos)
                    .with_rotation(Quat::from_rotation_y(prop.rotation_degrees.to_radians()))
                    .with_scale(Vec3::splat(prop.scale)),
                MapEntity,
            ));
            if let Some(csize) = prop.collider_size {
                let sz = Vec3::from_array(csize);
                obstacles.push(AabbObstacle::from_center_size(
                    Vec3::new(pos.x, pos.y + sz.y * 0.5, pos.z),
                    sz,
                ));
            }
        }
    }

    // 4c. Éclairages locaux (lanternes & torches médiévales)
    for light in &env.lights {
        commands.spawn((
            PointLight {
                color: rgb(light.color),
                intensity: light.intensity,
                range: light.range,
                shadows_enabled: false,
                ..default()
            },
            Transform::from_translation(Vec3::from_array(light.position)),
            MapEntity,
        ));
    }

    // 5. Cristal décoratif central
    if let Some(cpos) = env.central_crystal_pos {
        let pos = Vec3::from_array(cpos);
        commands.spawn((
            Mesh3d(meshes.add(Sphere::new(0.85).mesh().ico(0).unwrap())),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: Color::srgb(0.28, 0.92, 1.0),
                emissive: LinearRgba::new(0.4, 1.6, 2.0, 1.0),
                perceptual_roughness: 0.12,
                metallic: 0.2,
                ..default()
            })),
            Transform::from_translation(pos),
            SpinningMonumentCrystal { base_y: pos.y },
            MapEntity,
        ));
    }

    // 6. Nuages open-source flottant dans le ciel (avec étirement lenticulaire alpin si sky actif)
    if !env.clouds.is_empty() {
        let cloud_scene: Handle<Scene> =
            asset_server.load(GltfAssetLabel::Scene(0).from_asset("models/cloud.glb"));
        let cloud_untyped = cloud_scene.clone().untyped();
        if !tracked_assets.iter().any(|x| x.id() == cloud_untyped.id()) {
            tracked_assets.push(cloud_untyped);
        }
        let has_alpine_sky = env.sky.as_ref().is_some_and(|s| s.enabled);
        for (idx, c) in env.clouds.iter().enumerate() {
            let pos = Vec3::new(c[0], c[1], c[2]);
            let scale = c[3];
            let speed = c[4];
            let cloud_scale = if has_alpine_sky {
                let stretch = 1.24 + (idx % 3) as f32 * 0.14;
                let flatten = 0.72 + (idx % 2) as f32 * 0.10;
                Vec3::new(scale * stretch, scale * flatten, scale * 1.08)
            } else {
                Vec3::splat(scale)
            };
            let span_margin = if has_alpine_sky { 85.0 } else { 14.0 };
            commands.spawn((
                SceneRoot(cloud_scene.clone()),
                Transform::from_translation(pos)
                    .with_rotation(Quat::from_rotation_y((idx as f32 * 0.67).sin() * 0.35))
                    .with_scale(cloud_scale),
                FloatingCloud {
                    speed,
                    base_y: pos.y,
                    phase: idx as f32 * 1.35,
                    half_span: half_size + span_margin,
                },
                MapEntity,
            ));
        }
    }

    // 6b. Végétation et détails naturels HD aléatoires au sol (taillis, herbes enneigées, plaques de neige...)
    spawn_random_ground_scatter(
        commands,
        meshes,
        materials,
        images,
        scenery_cache,
        &env.ground_scatter,
        half_size,
        wall_thickness,
        center_r,
        road_hw,
        team_pos,
        pad_r,
        &obstacles,
        &scatter_anchors,
    );

    // 6c. Jardin aléatoire (arbres, lierre, fleurs, collines, pétales, papillons)
    spawn_garden(
        commands,
        meshes,
        materials,
        images,
        scenery_cache,
        &env.garden,
        &GardenSite {
            half_size,
            wall_height,
            wall_thickness,
            center_radius: center_r,
            // Les dalles d'allée débordent d'une demi-tuile de part et d'autre
            road_half_width: if road_hw > 0.0 { road_hw + actual_tile * 0.5 } else { 0.0 },
            team_spawn: team_pos,
            team_pad_radius: pad_r,
            obstacles: &obstacles,
        },
    );

    // 7. Flocons de neige animés (pour les cartes hivernales / montagneuses)
    if env.snowfall_count > 0 {
        let count = env.snowfall_count.min(450);
        let flake_mesh = meshes.add(Sphere::new(0.085).mesh().ico(0).unwrap());
        let flake_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.96, 0.99, 1.0),
            emissive: LinearRgba::new(0.35, 0.42, 0.52, 1.0),
            unlit: true,
            ..default()
        });
        let mut rng = rand::thread_rng();
        let span = half_size * 0.96;
        let top_y = 24.0f32;
        for _ in 0..count {
            let bx = rng.gen_range(-span..span);
            let bz = rng.gen_range(-span..span);
            let y = rng.gen_range(0.4..top_y);
            let scale = rng.gen_range(0.65..1.45);
            commands.spawn((
                Mesh3d(flake_mesh.clone()),
                MeshMaterial3d(flake_mat.clone()),
                Transform::from_xyz(bx, y, bz).with_scale(Vec3::splat(scale)),
                FallingSnowflake {
                    fall_speed: rng.gen_range(1.6..3.4),
                    sway_amp: rng.gen_range(0.4..1.4),
                    sway_freq: rng.gen_range(0.6..1.5),
                    phase: rng.gen_range(0.0..std::f32::consts::TAU),
                    base_x: bx,
                    base_z: bz,
                    top_y,
                    tumble: 0.0,
                },
                // Sinon chaque flocon projette une tache sombre sur la neige
                bevy::pbr::NotShadowCaster,
                MapEntity,
            ));
        }
    }

    ArenaMap {
        half_size,
        wall_height,
        wall_thickness,
        obstacles,
        team_spawn_pos: team_pos,
        team_spawn_yaw: map_def.team_spawn.yaw_degrees.to_radians(),
        team_spawn_radius: pad_r,
        tracked_assets,
        mipmap_images,
    }
}

pub fn sync_initial_sky_and_fog(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut scenery_cache: ResMut<ProceduralSceneryCache>,
    catalog: Res<MapCatalog>,
    mut suns: Query<(&mut DirectionalLight, &mut Transform), With<SunLight>>,
    mut cameras: Query<Entity, With<crate::player::PlayerCamera>>,
) {
    apply_map_sky_and_atmosphere(
        &mut commands,
        &mut meshes,
        &mut materials,
        &mut images,
        &mut scenery_cache,
        catalog.current().environment.sky.as_ref(),
        &mut suns,
        &mut cameras,
    );
}

pub fn animate_arena_scenery(
    time: Res<Time>,
    mut clouds: Query<
        (&mut Transform, &FloatingCloud),
        (
            Without<SpinningMonumentCrystal>,
            Without<FallingSnowflake>,
            Without<SwayingFoliage>,
        ),
    >,
    mut crystal: Query<
        (&mut Transform, &SpinningMonumentCrystal),
        (
            Without<FloatingCloud>,
            Without<FallingSnowflake>,
            Without<SwayingFoliage>,
        ),
    >,
    mut snowflakes: Query<
        (&mut Transform, &FallingSnowflake),
        (
            Without<FloatingCloud>,
            Without<SpinningMonumentCrystal>,
            Without<SwayingFoliage>,
        ),
    >,
    mut foliage: Query<
        (&mut Transform, &SwayingFoliage),
        (
            Without<FloatingCloud>,
            Without<SpinningMonumentCrystal>,
            Without<FallingSnowflake>,
        ),
    >,
) {
    let t = time.elapsed_secs();
    let dt = time.delta_secs();

    for (mut transform, cloud) in &mut clouds {
        transform.translation.x += cloud.speed * dt;
        if transform.translation.x > cloud.half_span {
            transform.translation.x = -cloud.half_span;
        }
        transform.translation.y = cloud.base_y + (t * 0.7 + cloud.phase).sin() * 0.55;
    }

    for (mut transform, c) in &mut crystal {
        transform.rotate_y(1.3 * dt);
        transform.translation.y = c.base_y + (t * 2.2).sin() * 0.25;
    }

    for (mut transform, flake) in &mut snowflakes {
        transform.translation.y -= flake.fall_speed * dt;
        if transform.translation.y < 0.15 {
            transform.translation.y = flake.top_y;
        }
        let angle = t * flake.sway_freq + flake.phase;
        transform.translation.x = flake.base_x + angle.sin() * flake.sway_amp;
        transform.translation.z = flake.base_z + (angle * 0.73).cos() * (flake.sway_amp * 0.7);
        if flake.tumble > 0.0 {
            let spin = t * flake.tumble + flake.phase;
            transform.rotation = Quat::from_euler(EulerRot::YXZ, spin * 0.6, spin, angle.sin());
        }
    }

    for (mut transform, sway) in &mut foliage {
        let gust = (t * sway.sway_freq + sway.phase).sin() * sway.sway_amp;
        let cross = (t * (sway.sway_freq * 0.73) + sway.phase * 1.3).cos() * (sway.sway_amp * 0.65);
        transform.rotation = Quat::from_euler(EulerRot::YXZ, sway.base_yaw, gust, cross);
    }
}

fn rgb(arr: [f32; 3]) -> Color {
    Color::srgb(arr[0], arr[1], arr[2])
}

fn default_true() -> bool {
    true
}
fn default_one() -> f32 {
    1.0
}
fn default_white() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}
fn default_roughness() -> f32 {
    0.72
}
fn default_uv_tile_meters() -> f32 {
    3.0
}
fn default_torch_color() -> [f32; 3] {
    [1.0, 0.72, 0.36]
}
fn default_torch_intensity() -> f32 {
    320_000.0
}
fn default_torch_range() -> f32 {
    18.0
}
fn default_pad_radius() -> f32 {
    2.6
}
fn default_half_size() -> f32 {
    32.0
}
fn default_tile_size() -> f32 {
    8.0
}
fn default_sky_color() -> [f32; 3] {
    [0.46, 0.80, 0.98]
}
fn default_floor_a() -> [f32; 3] {
    [0.56, 0.90, 0.74]
}
fn default_floor_b() -> [f32; 3] {
    [0.47, 0.84, 0.70]
}
fn default_floor_center() -> [f32; 3] {
    [0.99, 0.94, 0.74]
}
fn default_floor_center_radius() -> f32 {
    9.0
}
fn default_wall_height() -> f32 {
    4.2
}
fn default_wall_thickness() -> f32 {
    1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_first_map_has_10_enemies_and_3_minutes() {
        let map = MapDefinition::builtin_cour_chromatique();
        assert_eq!(map.enemy_count, 10);
        assert!((map.duration_secs - 180.0).abs() < 0.01);
        assert_eq!(map.formatted_duration(), "03:00");
        assert!(map.enemy_spawn_points.len() >= 10);
        assert!(!map.environment.obstacles.is_empty());

        let mut rng = rand::thread_rng();
        let chosen = map.choose_random_enemy_spawns(&mut rng);
        assert_eq!(chosen.len(), 10);
    }

    #[test]
    fn rustik_medieval_map_128x128_loads_with_pbr_materials_and_props() {
        let raw = fs::read_to_string("maps/02_rustik.toml")
            .expect("maps/02_rustik.toml doit exister");
        let map: MapDefinition =
            toml::from_str(&raw).expect("maps/02_rustik.toml doit être un TOML valide");
        assert_eq!(map.id, "rustik");
        assert_eq!(map.name, "Rustik");
        assert!((map.environment.half_size - 64.0).abs() < 0.01);
        assert_eq!(map.enemy_count, 16);
        assert!(map.enemy_spawn_points.len() >= 16);
        assert!(map.environment.materials.len() >= 9);
        assert!(!map.environment.obstacles.is_empty());
        assert!(!map.environment.props.is_empty());
        assert!(!map.environment.lights.is_empty());
        assert!(map.environment.sky.is_some());

        // Raccords de sol : l'échelle des textures divise la taille des dalles
        for name in ["cobblestone", "grass_cobble", "plaza_stone"] {
            let repeats = map.environment.tile_size / map.environment.materials[name].uv_tile_meters;
            assert!((repeats - repeats.round()).abs() < 1e-3, "{name}: {repeats}");
        }
        let facades: Vec<_> = map
            .environment
            .obstacles
            .iter()
            .filter_map(|o| o.facade.as_ref())
            .collect();
        assert_eq!(facades.len(), 9);
        assert!(facades.iter().all(|f| map.environment.materials.contains_key(&f.material)));
    }

    #[test]
    fn pic_du_givre_snowy_mountain_map_loads_and_spawns_are_clear() {
        let raw = fs::read_to_string("maps/03_pic_du_givre.toml")
            .expect("maps/03_pic_du_givre.toml doit exister");
        let map: MapDefinition =
            toml::from_str(&raw).expect("maps/03_pic_du_givre.toml doit être un TOML valide");
        assert_eq!(map.id, "pic_du_givre");
        assert_eq!(map.name, "Pic du Givre");
        assert!((map.environment.half_size - 72.0).abs() < 0.01);
        assert_eq!(map.enemy_count, 19);
        assert!(map.enemy_spawn_points.len() >= 24);
        assert!(map.environment.snowfall_count > 0);
        assert!(!map.environment.materials.is_empty());
        assert!(!map.environment.obstacles.is_empty());
        assert!(!map.environment.props.is_empty());
        assert!(!map.environment.lights.is_empty());

        // Vérifie la présence du ciel atmosphérique HD et des éléments aléatoires HD
        let sky = map
            .environment
            .sky
            .as_ref()
            .expect("pic_du_givre doit définir [environment.sky]");
        assert!(sky.enabled);
        assert!(sky.fog_enabled);
        assert!(sky.sun_direction().y > 0.1);

        let scatter = &map.environment.ground_scatter;
        assert!(scatter.snow_patches >= 50);
        assert!(scatter.ice_patches >= 20);
        assert!(scatter.frosted_thickets >= 40);
        assert!(scatter.snowy_grasses >= 80);
        assert!(scatter.rocky_outcrops >= 25);

        // Vérifie la génération des textures PBR procédurales fines et maillages sculptés
        let mut images = Assets::<Image>::default();
        let mut cache = ProceduralSceneryCache::default();
        assert!(cache.resolve_texture("procedural:fine_snow_diff", &mut images).is_some());
        assert!(cache.resolve_texture("procedural:glacial_ice_nor", &mut images).is_some());
        assert!(cache.resolve_texture("procedural:alpine_granite_arm", &mut images).is_some());
        assert!(cache.resolve_texture("procedural:frosted_thicket_diff", &mut images).is_some());
        assert!(cache.resolve_texture("procedural:snowy_grass_diff", &mut images).is_some());
        let sky_handle = cache.get_or_build_sky_texture(sky, &mut images);
        let sky_img = images.get(&sky_handle).expect("texture ciel générée");
        let mut expected_bytes = 0usize;
        let mut mw = sky_img.texture_descriptor.size.width;
        let mut mh = sky_img.texture_descriptor.size.height;
        for _ in 0..sky_img.texture_descriptor.mip_level_count {
            expected_bytes += (mw * mh * 4) as usize;
            mw = (mw / 2).max(1);
            mh = (mh / 2).max(1);
        }
        assert_eq!(sky_img.data.as_ref().unwrap().len(), expected_bytes);

        let peak_mesh = build_alpine_peak_mesh(Vec3::new(60.0, 50.0, 60.0), 10.0, Vec3::ZERO);
        assert!(peak_mesh.count_vertices() > 100);

        let mut colliders = Vec::new();
        for block in &map.environment.obstacles {
            if block.collidable {
                colliders.push(AabbObstacle::from_center_size(
                    Vec3::from_array(block.center),
                    Vec3::from_array(block.size),
                ));
            }
        }
        for prop in &map.environment.props {
            if let Some(csize) = prop.collider_size {
                let pos = Vec3::from_array(prop.position);
                let sz = Vec3::from_array(csize);
                colliders.push(AabbObstacle::from_center_size(
                    Vec3::new(pos.x, pos.y + sz.y * 0.5, pos.z),
                    sz,
                ));
            }
        }

        let inner = map.environment.half_size - map.environment.wall_thickness * 0.5 - 1.0;
        let check_clear = |label: &str, p: [f32; 3]| {
            let pt = Vec3::new(p[0], 1.0, p[2]);
            assert!(
                pt.x.abs() <= inner && pt.z.abs() <= inner,
                "{label} ({p:?}) hors limites jouables (±{inner})"
            );
            for c in &colliders {
                assert!(
                    !c.contains_sphere(pt, 0.8),
                    "{label} ({p:?}) chevauche un obstacle ({:?}..{:?})",
                    c.min,
                    c.max
                );
            }
        };

        check_clear("team_spawn", map.team_spawn.position);
        for (i, sp) in map.enemy_spawn_points.iter().enumerate() {
            check_clear(&format!("enemy_spawn[{i}]"), *sp);
        }
    }

    #[test]
    fn horizontal_collision_pushes_out_of_obstacle() {
        let arena = ArenaMap {
            half_size: 32.0,
            wall_height: 4.2,
            wall_thickness: 1.0,
            obstacles: vec![AabbObstacle::from_center_size(
                Vec3::new(0.0, 1.5, 0.0),
                Vec3::new(4.0, 3.0, 4.0),
            )],
            team_spawn_pos: Vec3::new(0.0, 0.0, 26.0),
            team_spawn_yaw: 0.0,
            team_spawn_radius: 2.6,
            tracked_assets: Vec::new(),
            mipmap_images: Vec::new(),
        };
        let resolved =
            arena.resolve_horizontal_circle(Vec3::new(2.2, 0.0, 0.0), 0.55, 0.0, 1.85);
        assert!(
            resolved.x >= 2.54,
            "doit glisser hors du bloc, x={}",
            resolved.x
        );
    }

    #[test]
    fn can_stand_on_low_platform() {
        let arena = ArenaMap {
            half_size: 32.0,
            wall_height: 4.2,
            wall_thickness: 1.0,
            obstacles: vec![AabbObstacle::from_center_size(
                Vec3::new(0.0, 0.8, 0.0),
                Vec3::new(4.0, 1.6, 4.0),
            )],
            team_spawn_pos: Vec3::new(0.0, 0.0, 26.0),
            team_spawn_yaw: 0.0,
            team_spawn_radius: 2.6,
            tracked_assets: Vec::new(),
            mipmap_images: Vec::new(),
        };
        let ground = arena.ground_height_under(0.0, 0.0, 0.55, 1.7);
        assert!((ground - 1.6).abs() < 0.01);
    }

    #[test]
    fn line_of_sight_detects_blocking_obstacle() {
        let arena = ArenaMap {
            half_size: 32.0,
            wall_height: 4.2,
            wall_thickness: 1.0,
            obstacles: vec![AabbObstacle::from_center_size(
                Vec3::new(0.0, 1.5, 0.0),
                Vec3::new(4.0, 3.0, 4.0),
            )],
            team_spawn_pos: Vec3::new(0.0, 0.0, 26.0),
            team_spawn_yaw: 0.0,
            team_spawn_radius: 2.6,
            tracked_assets: Vec::new(),
            mipmap_images: Vec::new(),
        };
        assert!(!arena.has_line_of_sight(Vec3::new(0.0, 1.2, -6.0), Vec3::new(0.0, 1.2, 6.0)));
        assert!(arena.has_line_of_sight(Vec3::new(5.0, 1.2, -6.0), Vec3::new(5.0, 1.2, 6.0)));
    }

    #[test]
    fn trace_world_hit_finds_wall_and_obstacle_normals() {
        let arena = ArenaMap {
            half_size: 32.0,
            wall_height: 4.2,
            wall_thickness: 2.0,
            obstacles: vec![AabbObstacle::from_center_size(
                Vec3::new(0.0, 2.0, 0.0),
                Vec3::new(4.0, 4.0, 4.0),
            )],
            team_spawn_pos: Vec3::new(0.0, 0.0, 26.0),
            team_spawn_yaw: 0.0,
            team_spawn_radius: 2.6,
            tracked_assets: Vec::new(),
            mipmap_images: Vec::new(),
        };

        // Impact sur la face +Z de l'obstacle (z = 2.0)
        let obs_hit = arena
            .trace_world_hit(Vec3::new(0.0, 2.0, 4.0), Vec3::new(0.0, 2.0, 1.9), 0.2)
            .expect("doit toucher l'obstacle");
        assert!(obs_hit.can_splat);
        assert!((obs_hit.position.z - 2.0).abs() < 0.01);
        assert!((obs_hit.normal - Vec3::Z).length() < 0.01);

        // Impact sur le mur périphérique +X (face intérieure à 32.0 - 1.0 = 31.0)
        let wall_hit = arena
            .trace_world_hit(Vec3::new(29.0, 2.0, 0.0), Vec3::new(31.2, 2.0, 0.0), 0.2)
            .expect("doit toucher le mur périphérique");
        assert!(wall_hit.can_splat);
        assert!((wall_hit.position.x - 31.0).abs() < 0.01);
        assert!((wall_hit.normal - Vec3::NEG_X).length() < 0.01);
    }

    #[test]
    fn pic_du_givre_spawns_skydome_fog_and_random_hd_scatter_in_bevy_world() {
        let raw = fs::read_to_string("maps/03_pic_du_givre.toml")
            .expect("maps/03_pic_du_givre.toml doit exister");
        let map: MapDefinition = toml::from_str(&raw).expect("TOML valide");

        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            bevy::state::app::StatesPlugin,
        ))
            .init_state::<crate::player::GameState>()
            .add_event::<crate::player::StartMapMatchEvent>()
            .add_event::<crate::loader::BuildMapMatchEvent>()
            .init_resource::<crate::loader::LoadingTracker>()
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .init_asset::<Image>()
            .init_asset::<Scene>()
            .init_resource::<ProceduralSceneryCache>()
            .add_systems(
                Update,
                (
                    crate::enemy::handle_start_map_match,
                    sync_initial_sky_and_fog,
                    animate_arena_scenery,
                )
                    .chain(),
            );

        app.world_mut().spawn((
            DirectionalLight::default(),
            Transform::default(),
            SunLight,
        ));
        app.world_mut().spawn((
            Camera3d::default(),
            Transform::default(),
            crate::player::PlayerCamera,
        ));

        app.world_mut().resource_scope(|world, mut meshes: Mut<Assets<Mesh>>| {
            world.resource_scope(|world, mut materials: Mut<Assets<StandardMaterial>>| {
                world.resource_scope(|world, mut images: Mut<Assets<Image>>| {
                    world.resource_scope(|world, mut cache: Mut<ProceduralSceneryCache>| {
                        let asset_server = world.resource::<AssetServer>().clone();
                        let mut commands = world.commands();
                        let _arena = spawn_map_environment(
                            &mut commands,
                            &mut meshes,
                            &mut materials,
                            &mut images,
                            &mut cache,
                            &asset_server,
                            &map,
                        );
                    });
                });
            });
        });
        app.world_mut().flush();

        let catalog = MapCatalog {
            maps: vec![map],
            selected_index: 0,
        };
        app.insert_resource(catalog);
        app.insert_resource(crate::player::MatchSession::default());
        app.insert_resource(crate::player::ToastMessage::default());
        app.insert_resource(crate::weapon::WeaponCatalog::load_or_create());
        app.insert_resource(crate::audio::SoundEngine::start(
            &crate::config::video_audio::AudioSettings {
                enabled: false,
                master_volume: 0.0,
                sfx_volume: 0.0,
                music_volume: 0.0,
            },
        ));
        let eff = app.world_mut().resource_scope(|world, mut meshes: Mut<Assets<Mesh>>| {
            world.resource_scope(|world, mut materials: Mut<Assets<StandardMaterial>>| {
                world.resource_scope(|_world, mut images: Mut<Assets<Image>>| {
                    crate::effects::EffectAssets::new(&mut meshes, &mut materials, &mut images)
                })
            })
        });
        app.insert_resource(eff);

        app.update();

        let sky_count = app
            .world_mut()
            .query::<&crate::alpine_scenery::SkyDome>()
            .iter(app.world())
            .count();
        assert_eq!(sky_count, 1, "le dôme céleste HD doit être présent");

        let fog_count = app
            .world_mut()
            .query::<&DistanceFog>()
            .iter(app.world())
            .count();
        assert_eq!(fog_count, 1, "la brume atmosphérique doit être attachée à la caméra");

        let swaying_count = app
            .world_mut()
            .query::<&SwayingFoliage>()
            .iter(app.world())
            .count();
        assert!(
            swaying_count > 120,
            "les taillis et herbes enneigées HD aléatoires doivent être générés (obtenu: {swaying_count})"
        );
    }
}
