use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::image::{
    ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor,
};
use bevy::pbr::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;
use bevy::render::mesh::{Indices, PrimitiveTopology};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use rand::Rng;
use serde::{Deserialize, Serialize};

use crate::garden_scenery;
use crate::map::{AabbObstacle, MapEntity};

/// Configuration optionnelle d'un dôme de ciel atmosphérique HD et de la brume de perspective.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkyConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_zenith_color")]
    pub zenith_color: [f32; 3],
    #[serde(default = "default_mid_sky_color")]
    pub mid_sky_color: [f32; 3],
    #[serde(default = "default_horizon_color")]
    pub horizon_color: [f32; 3],
    #[serde(default = "default_alpenglow_color")]
    pub alpenglow_color: [f32; 3],
    #[serde(default = "default_sun_azimuth")]
    pub sun_azimuth_deg: f32,
    #[serde(default = "default_sun_elevation")]
    pub sun_elevation_deg: f32,
    #[serde(default = "default_sun_color")]
    pub sun_color: [f32; 3],
    #[serde(default = "default_sun_illuminance")]
    pub sun_illuminance: f32,
    #[serde(default = "default_cirrus_intensity")]
    pub cirrus_intensity: f32,
    /// Couverture de cumulus volumétriques (0 = aucun, 1 = ciel très chargé).
    #[serde(default)]
    pub cumulus_coverage: f32,
    /// Choisit une autre formation nuageuse.
    #[serde(default)]
    pub cloud_seed: u32,
    /// Gain de luminosité du ciel, compensant l'assombrissement du tonemapping.
    #[serde(default = "default_sky_gain")]
    pub sky_gain: f32,
    #[serde(default = "default_true")]
    pub sun_halo: bool,
    #[serde(default)]
    pub fog_enabled: bool,
    #[serde(default = "default_fog_color")]
    pub fog_color: [f32; 4],
    #[serde(default = "default_fog_sun_color")]
    pub fog_sun_color: [f32; 4],
    #[serde(default = "default_fog_start")]
    pub fog_start: f32,
    #[serde(default = "default_fog_end")]
    pub fog_end: f32,
}

impl SkyConfig {
    /// Vecteur unitaire pointant de l'origine vers le disque solaire dans le ciel.
    pub fn sun_direction(&self) -> Vec3 {
        let az = self.sun_azimuth_deg.to_radians();
        let el = self.sun_elevation_deg.clamp(4.0, 86.0).to_radians();
        Vec3::new(el.cos() * az.sin(), el.sin(), -el.cos() * az.cos()).normalize()
    }
}

/// Configuration de la génération aléatoire d'éléments naturels HD au sol
/// (taillis givrés, touffes d'herbes enneigées, plaques de neige, verglas, rocailles).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GroundScatterConfig {
    #[serde(default)]
    pub snow_patches: usize,
    #[serde(default)]
    pub ice_patches: usize,
    #[serde(default)]
    pub frosted_thickets: usize,
    #[serde(default)]
    pub snowy_grasses: usize,
    #[serde(default)]
    pub rocky_outcrops: usize,
}

impl GroundScatterConfig {
    pub fn is_empty(&self) -> bool {
        self.snow_patches == 0
            && self.ice_patches == 0
            && self.frosted_thickets == 0
            && self.snowy_grasses == 0
            && self.rocky_outcrops == 0
    }
}

/// Marqueur du dôme céleste panoramique HD.
#[derive(Component)]
pub struct SkyDome;

/// Animation légère de balancement dans la brise alpine pour les taillis et herbes enneigées.
#[derive(Component)]
pub struct SwayingFoliage {
    pub base_yaw: f32,
    pub phase: f32,
    pub sway_amp: f32,
    pub sway_freq: f32,
}

/// Cache persistant des textures procédurales HD (avec pyramide complète de mipmaps)
/// afin de ne les synthétiser qu'une seule fois par session.
#[derive(Resource, Default)]
pub struct ProceduralSceneryCache {
    textures: HashMap<String, Handle<Image>>,
}

impl ProceduralSceneryCache {
    /// Résout un identifiant `procedural:<nom>` vers un `Handle<Image>` avec mipmaps et filtrage anisotrope 16x.
    pub fn resolve_texture(
        &mut self,
        key: &str,
        images: &mut Assets<Image>,
    ) -> Option<Handle<Image>> {
        let name = key.strip_prefix("procedural:")?;
        if let Some(existing) = self.textures.get(name) {
            return Some(existing.clone());
        }

        // Génère le triplet PBR complet d'un coup pour partager les calculs de bruit
        if name.starts_with("fine_snow_") {
            let (diff, nor, arm) = generate_fine_snow_pbr_set(512);
            self.insert_pbr_triplet("fine_snow", diff, nor, arm, images);
        } else if name.starts_with("glacial_ice_") {
            let (diff, nor, arm) = generate_glacial_ice_pbr_set(512);
            self.insert_pbr_triplet("glacial_ice", diff, nor, arm, images);
        } else if name.starts_with("alpine_granite_") {
            let (diff, nor, arm) = generate_alpine_granite_pbr_set(512);
            self.insert_pbr_triplet("alpine_granite", diff, nor, arm, images);
        } else if name.starts_with("pine_bark_") {
            let (diff, nor, arm) = generate_pine_bark_pbr_set(512);
            self.insert_pbr_triplet("pine_bark", diff, nor, arm, images);
        } else if name.starts_with("pine_needles_") {
            let (diff, nor, arm) = generate_pine_needles_pbr_set(512);
            self.insert_pbr_triplet("pine_needles", diff, nor, arm, images);
        } else if name.starts_with("frosted_thicket_") {
            let (diff, nor) = generate_frosted_thicket_textures(512);
            self.textures
                .insert("frosted_thicket_diff".to_string(), images.add(diff));
            self.textures
                .insert("frosted_thicket_nor".to_string(), images.add(nor));
        } else if name.starts_with("snowy_grass_") {
            let (diff, nor) = generate_snowy_grass_textures(512);
            self.textures
                .insert("snowy_grass_diff".to_string(), images.add(diff));
            self.textures
                .insert("snowy_grass_nor".to_string(), images.add(nor));
        } else if name.starts_with("ice_glaze_") {
            let (diff, nor) = generate_ice_glaze_patch_textures(256);
            self.textures
                .insert("ice_glaze_diff".to_string(), images.add(diff));
            self.textures
                .insert("ice_glaze_nor".to_string(), images.add(nor));
        } else if let Some((prefix, (diff, nor, arm))) = garden_scenery::generate_pbr_set(name) {
            self.insert_pbr_triplet(prefix, diff, nor, arm, images);
        } else if let Some((prefix, (diff, nor))) = garden_scenery::generate_cutout_set(name) {
            self.textures
                .insert(format!("{prefix}_diff"), images.add(diff));
            self.textures
                .insert(format!("{prefix}_nor"), images.add(nor));
        }

        self.textures.get(name).cloned()
    }

    pub fn get_or_build_sky_texture(
        &mut self,
        sky: &SkyConfig,
        images: &mut Assets<Image>,
    ) -> Handle<Image> {
        let key = format!(
            "sky_{:.0}_{:.0}_{:.2}_{}_{:?}",
            sky.sun_azimuth_deg,
            sky.sun_elevation_deg,
            sky.cirrus_intensity,
            sky.sun_halo as u8,
            [
                sky.zenith_color,
                sky.mid_sky_color,
                sky.horizon_color,
                sky.alpenglow_color,
                sky.sun_color,
            ]
        );
        if let Some(h) = self.textures.get(&key) {
            return h.clone();
        }
        let img = generate_atmospheric_sky_texture(sky, 1280, 640);
        let handle = images.add(img);
        self.textures.insert(key, handle.clone());
        handle
    }

    pub fn get_or_build_cumulus_texture(
        &mut self,
        sky: &SkyConfig,
        images: &mut Assets<Image>,
    ) -> Handle<Image> {
        let key = format!(
            "cumulus_{}_{:.0}_{:.0}_{:.2}_{:?}",
            sky.cloud_seed,
            sky.sun_azimuth_deg,
            sky.sun_elevation_deg,
            sky.cumulus_coverage,
            [sky.horizon_color, sky.sun_color]
        );
        self.textures
            .entry(key)
            .or_insert_with(|| images.add(garden_scenery::generate_cumulus_texture(sky)))
            .clone()
    }

    fn insert_pbr_triplet(
        &mut self,
        prefix: &str,
        diff: Image,
        nor: Image,
        arm: Image,
        images: &mut Assets<Image>,
    ) {
        self.textures
            .insert(format!("{prefix}_diff"), images.add(diff));
        self.textures
            .insert(format!("{prefix}_nor"), images.add(nor));
        self.textures
            .insert(format!("{prefix}_arm"), images.add(arm));
    }
}

// ============================================================================
// Utilitaires de bruit périodique sans couture (100 % seamless) & mipmaps GPU
// ============================================================================

#[inline]
fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

#[inline]
fn hash2_periodic(ix: i32, iy: i32, px: i32, py: i32, seed: u32) -> f32 {
    let wx = ix.rem_euclid(px) as u32;
    let wy = iy.rem_euclid(py) as u32;
    let h = hash_u32(
        wx.wrapping_mul(374_761_393)
            .wrapping_add(wy.wrapping_mul(668_265_263))
            .wrapping_add(seed.wrapping_mul(1_442_695_041)),
    );
    (h & 0x00ff_ffff) as f32 / 16_777_215.0
}

#[inline]
pub(crate) fn hash3(ix: i32, iy: i32, iz: i32, seed: u32) -> f32 {
    let h = hash_u32(
        (ix as u32)
            .wrapping_mul(374_761_393)
            .wrapping_add((iy as u32).wrapping_mul(668_265_263))
            .wrapping_add((iz as u32).wrapping_mul(2_246_822_519))
            .wrapping_add(seed.wrapping_mul(3_266_489_917)),
    );
    (h & 0x00ff_ffff) as f32 / 16_777_215.0
}

#[inline]
pub(crate) fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn quintic(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Bruit de valeur 2D périodique sur `[0, 1) x [0, 1)` avec fréquences entières `(freq_x, freq_y)`.
pub(crate) fn periodic_value_noise(u: f32, v: f32, freq_x: i32, freq_y: i32, seed: u32) -> f32 {
    let x = u * freq_x as f32;
    let y = v * freq_y as f32;
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = quintic(x - ix as f32);
    let fy = quintic(y - iy as f32);

    let v00 = hash2_periodic(ix, iy, freq_x, freq_y, seed);
    let v10 = hash2_periodic(ix + 1, iy, freq_x, freq_y, seed);
    let v01 = hash2_periodic(ix, iy + 1, freq_x, freq_y, seed);
    let v11 = hash2_periodic(ix + 1, iy + 1, freq_x, freq_y, seed);

    let a = v00 + (v10 - v00) * fx;
    let b = v01 + (v11 - v01) * fx;
    a + (b - a) * fy
}

pub(crate) fn periodic_fbm(u: f32, v: f32, base_freq: i32, octaves: u32, seed: u32) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut norm = 0.0;
    let mut freq = base_freq.max(1);
    for oct in 0..octaves {
        sum += amp * periodic_value_noise(u, v, freq, freq, seed.wrapping_add(oct * 97));
        norm += amp;
        amp *= 0.5;
        freq *= 2;
    }
    sum / norm.max(1e-5)
}

pub(crate) fn periodic_ridged_fbm(u: f32, v: f32, base_freq: i32, octaves: u32, seed: u32) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut norm = 0.0;
    let mut freq = base_freq.max(1);
    for oct in 0..octaves {
        let n = periodic_value_noise(u, v, freq, freq, seed.wrapping_add(oct * 131));
        let ridge = 1.0 - (n * 2.0 - 1.0).abs();
        sum += amp * ridge * ridge;
        norm += amp;
        amp *= 0.52;
        freq *= 2;
    }
    sum / norm.max(1e-5)
}

/// Distance cellulaire de Voronoï périodique retournant `(f1, f2 - f1, cell_id_random)`.
pub(crate) fn periodic_voronoi(u: f32, v: f32, cells: i32, seed: u32) -> (f32, f32, f32) {
    let x = u * cells as f32;
    let y = v * cells as f32;
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;

    let mut d1 = 1e9f32;
    let mut d2 = 1e9f32;
    let mut best_id = 0.0f32;

    for dy in -1..=1 {
        for dx in -1..=1 {
            let cx = ix + dx;
            let cy = iy + dy;
            let jx = hash2_periodic(cx, cy, cells, cells, seed);
            let jy = hash2_periodic(cx, cy, cells, cells, seed.wrapping_add(7919));
            let px = cx as f32 + 0.12 + jx * 0.76;
            let py = cy as f32 + 0.12 + jy * 0.76;
            let dist = ((px - x) * (px - x) + (py - y) * (py - y)).sqrt();
            if dist < d1 {
                d2 = d1;
                d1 = dist;
                best_id = hash2_periodic(cx, cy, cells, cells, seed.wrapping_add(31337));
            } else if dist < d2 {
                d2 = dist;
            }
        }
    }
    (d1, (d2 - d1).max(0.0), best_id)
}

/// Bruit 3D continu pour sculpter sommets alpins, rochers et nuages.
fn value_noise_3d(p: Vec3, seed: u32) -> f32 {
    let ix = p.x.floor() as i32;
    let iy = p.y.floor() as i32;
    let iz = p.z.floor() as i32;
    let fx = smoothstep(p.x - ix as f32);
    let fy = smoothstep(p.y - iy as f32);
    let fz = smoothstep(p.z - iz as f32);

    let c000 = hash3(ix, iy, iz, seed);
    let c100 = hash3(ix + 1, iy, iz, seed);
    let c010 = hash3(ix, iy + 1, iz, seed);
    let c110 = hash3(ix + 1, iy + 1, iz, seed);
    let c001 = hash3(ix, iy, iz + 1, seed);
    let c101 = hash3(ix + 1, iy, iz + 1, seed);
    let c011 = hash3(ix, iy + 1, iz + 1, seed);
    let c111 = hash3(ix + 1, iy + 1, iz + 1, seed);

    let x00 = c000 + (c100 - c000) * fx;
    let x10 = c010 + (c110 - c010) * fx;
    let x01 = c001 + (c101 - c001) * fx;
    let x11 = c011 + (c111 - c011) * fx;
    let y0 = x00 + (x10 - x00) * fy;
    let y1 = x01 + (x11 - x01) * fy;
    y0 + (y1 - y0) * fz
}

pub(crate) fn fbm_3d(mut p: Vec3, octaves: u32, seed: u32) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut norm = 0.0;
    for oct in 0..octaves {
        sum += amp * value_noise_3d(p, seed.wrapping_add(oct * 193));
        norm += amp;
        amp *= 0.5;
        p *= 2.03;
    }
    sum / norm.max(1e-5)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MipKind {
    Color,
    FoliageAlpha,
    NormalMap,
}

/// Construit une `Image` Bevy dotée d'une chaîne complète de mipmaps (jusqu'à 1x1)
/// et d'un filtrage trilinéaire + anisotrope 16x pour des textures ultra-fines sans scintillement.
pub(crate) fn build_mipmapped_rgba_image(
    width: u32,
    height: u32,
    base_pixels: Vec<u8>,
    is_srgb: bool,
    repeat_u: bool,
    repeat_v: bool,
    mip_kind: MipKind,
) -> Image {
    let mut all_data = Vec::with_capacity(base_pixels.len() * 4 / 3 + 64);
    all_data.extend_from_slice(&base_pixels);

    let mut cur_w = width;
    let mut cur_h = height;
    let mut cur_buf = base_pixels;
    let mut mip_levels = 1u32;

    while cur_w > 1 || cur_h > 1 {
        let next_w = (cur_w / 2).max(1);
        let next_h = (cur_h / 2).max(1);
        let mut next_buf = vec![0u8; (next_w * next_h * 4) as usize];

        for ny in 0..next_h {
            for nx in 0..next_w {
                let x0 = (nx * 2).min(cur_w - 1);
                let x1 = (nx * 2 + 1).min(cur_w - 1);
                let y0 = (ny * 2).min(cur_h - 1);
                let y1 = (ny * 2 + 1).min(cur_h - 1);

                let samples = [
                    ((y0 * cur_w + x0) * 4) as usize,
                    ((y0 * cur_w + x1) * 4) as usize,
                    ((y1 * cur_w + x0) * 4) as usize,
                    ((y1 * cur_w + x1) * 4) as usize,
                ];
                let dst = ((ny * next_w + nx) * 4) as usize;

                match mip_kind {
                    MipKind::NormalMap => {
                        let mut vx = 0.0f32;
                        let mut vy = 0.0f32;
                        let mut vz = 0.0f32;
                        for &si in &samples {
                            vx += (cur_buf[si] as f32 / 255.0) * 2.0 - 1.0;
                            vy += (cur_buf[si + 1] as f32 / 255.0) * 2.0 - 1.0;
                            vz += (cur_buf[si + 2] as f32 / 255.0) * 2.0 - 1.0;
                        }
                        let n = Vec3::new(vx, vy, vz).normalize_or_zero();
                        let n = if n.length_squared() < 1e-4 {
                            Vec3::Z
                        } else {
                            n
                        };
                        next_buf[dst] = ((n.x * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
                        next_buf[dst + 1] = ((n.y * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
                        next_buf[dst + 2] = ((n.z * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
                        next_buf[dst + 3] = 255;
                    }
                    MipKind::FoliageAlpha => {
                        // Préservation de la couverture alpha (alpha-weighted RGB + boost léger)
                        // pour que les brindilles fines et brins d'herbe restent denses à distance.
                        let mut wr = 0.0f32;
                        let mut wg = 0.0f32;
                        let mut wb = 0.0f32;
                        let mut wsum = 0.0f32;
                        let mut asum = 0.0f32;
                        let mut amax = 0.0f32;
                        for &si in &samples {
                            let a = cur_buf[si + 3] as f32 / 255.0;
                            let w = a.max(0.02);
                            wr += cur_buf[si] as f32 * w;
                            wg += cur_buf[si + 1] as f32 * w;
                            wb += cur_buf[si + 2] as f32 * w;
                            wsum += w;
                            asum += a;
                            amax = amax.max(a);
                        }
                        let avg_a = asum * 0.25;
                        let preserved_a = (avg_a * 0.65 + amax * 0.42).clamp(0.0, 1.0);
                        next_buf[dst] = (wr / wsum).clamp(0.0, 255.0) as u8;
                        next_buf[dst + 1] = (wg / wsum).clamp(0.0, 255.0) as u8;
                        next_buf[dst + 2] = (wb / wsum).clamp(0.0, 255.0) as u8;
                        next_buf[dst + 3] = (preserved_a * 255.0) as u8;
                    }
                    MipKind::Color => {
                        for c in 0..4 {
                            let sum: u32 = samples.iter().map(|&si| cur_buf[si + c] as u32).sum();
                            next_buf[dst + c] = ((sum + 2) / 4) as u8;
                        }
                    }
                }
            }
        }

        all_data.extend_from_slice(&next_buf);
        cur_w = next_w;
        cur_h = next_h;
        cur_buf = next_buf;
        mip_levels += 1;
    }

    let format = if is_srgb {
        TextureFormat::Rgba8UnormSrgb
    } else {
        TextureFormat::Rgba8Unorm
    };
    let mut image = Image::new_uninit(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = mip_levels;
    image.data = Some(all_data);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: if repeat_u {
            ImageAddressMode::Repeat
        } else {
            ImageAddressMode::ClampToEdge
        },
        address_mode_v: if repeat_v {
            ImageAddressMode::Repeat
        } else {
            ImageAddressMode::ClampToEdge
        },
        address_mode_w: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 16,
        ..default()
    });
    image
}

/// Convertit une carte de hauteur périodique `heights[y * size + x]` en normal map OpenGL `Rgba8Unorm`.
pub(crate) fn heightfield_to_normal_image(heights: &[f32], size: usize, strength: f32, repeat: bool) -> Image {
    let mut pixels = vec![0u8; size * size * 4];
    for y in 0..size {
        let ym = if repeat {
            (y + size - 1) % size
        } else {
            y.saturating_sub(1)
        };
        let yp = if repeat {
            (y + 1) % size
        } else {
            (y + 1).min(size - 1)
        };
        for x in 0..size {
            let xm = if repeat {
                (x + size - 1) % size
            } else {
                x.saturating_sub(1)
            };
            let xp = if repeat {
                (x + 1) % size
            } else {
                (x + 1).min(size - 1)
            };
            let dx = (heights[y * size + xp] - heights[y * size + xm]) * strength;
            let dy = (heights[yp * size + x] - heights[ym * size + x]) * strength;
            // Convention OpenGL (Y vers le haut -> -dy quand v descend)
            let n = Vec3::new(-dx, dy, 1.0).normalize();
            let idx = (y * size + x) * 4;
            pixels[idx] = ((n.x * 0.5 + 0.5) * 255.0) as u8;
            pixels[idx + 1] = ((n.y * 0.5 + 0.5) * 255.0) as u8;
            pixels[idx + 2] = ((n.z * 0.5 + 0.5) * 255.0) as u8;
            pixels[idx + 3] = 255;
        }
    }
    build_mipmapped_rgba_image(
        size as u32,
        size as u32,
        pixels,
        false,
        repeat,
        repeat,
        MipKind::NormalMap,
    )
}

// ============================================================================
// 1. Textures PBR fines sans couture (Neige, Glace, Granit, Écorce, Aiguilles)
// ============================================================================

/// Neige alpine fine : micro-ondulations éoliennes (sastrugi), grain poudreux cristallin
/// et micro-paillettes de givre spéculaires.
fn generate_fine_snow_pbr_set(size: usize) -> (Image, Image, Image) {
    let mut diff = vec![0u8; size * size * 4];
    let mut arm = vec![0u8; size * size * 4];
    let mut heights = vec![0.0f32; size * size];

    for y in 0..size {
        let v = y as f32 / size as f32;
        for x in 0..size {
            let u = x as f32 / size as f32;

            // Ondulations éoliennes douces + micro-grain de poudreuse
            let warp = periodic_fbm(u, v, 4, 3, 101) * 0.14;
            let wind_wave =
                ((u * 3.0 + v * 7.0 + warp * 4.2) * TAU).sin() * 0.5 + 0.5;
            let wind_ridge = periodic_ridged_fbm(u + warp * 0.4, v * 1.0, 6, 4, 211);
            let fine_grain = periodic_fbm(u, v, 32, 4, 307);
            let micro_crystal = periodic_value_noise(u, v, 128, 128, 409);

            let h = wind_wave * 0.28 + wind_ridge * 0.44 + fine_grain * 0.22 + micro_crystal * 0.06;
            heights[y * size + x] = h;

            // Nuances subtiles : creux légèrement bleutés, crêtes blanc pur givré
            let shade = (h - 0.35).clamp(0.0, 0.65) / 0.65;
            let r = 0.885 + shade * 0.110;
            let g = 0.932 + shade * 0.064;
            let b = 0.985 + shade * 0.015;

            // Paillettes de cristal de glace reflétant le soleil
            let sparkle = if micro_crystal > 0.915 { 1.0 } else { 0.0 };
            let ao = (0.84 + h * 0.18).clamp(0.76, 1.0);
            let roughness = (0.84 - shade * 0.14 - sparkle * 0.52).clamp(0.18, 0.92);

            let idx = (y * size + x) * 4;
            diff[idx] = (r.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 1] = (g.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 2] = (b.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 3] = 255;

            arm[idx] = (ao * 255.0) as u8;
            arm[idx + 1] = (roughness * 255.0) as u8;
            arm[idx + 2] = (sparkle * 18.0) as u8;
            arm[idx + 3] = 255;
        }
    }

    let diff_img = build_mipmapped_rgba_image(
        size as u32,
        size as u32,
        diff,
        true,
        true,
        true,
        MipKind::Color,
    );
    let nor_img = heightfield_to_normal_image(&heights, size, 3.4, true);
    let arm_img = build_mipmapped_rgba_image(
        size as u32,
        size as u32,
        arm,
        false,
        true,
        true,
        MipKind::Color,
    );
    (diff_img, nor_img, arm_img)
}

/// Glace glaciaire translucide d'aspect cristallin : facettes Voronoï, fissures blanches internes,
/// micro-rayures et brillance spéculaire élevée.
fn generate_glacial_ice_pbr_set(size: usize) -> (Image, Image, Image) {
    let mut diff = vec![0u8; size * size * 4];
    let mut arm = vec![0u8; size * size * 4];
    let mut heights = vec![0.0f32; size * size];

    for y in 0..size {
        let v = y as f32 / size as f32;
        for x in 0..size {
            let u = x as f32 / size as f32;

            let warp_u = u + (periodic_fbm(u, v, 5, 3, 501) - 0.5) * 0.08;
            let warp_v = v + (periodic_fbm(u, v, 5, 3, 577) - 0.5) * 0.08;
            let (_f1, edge_macro, cell_id) = periodic_voronoi(warp_u, warp_v, 7, 613);
            let (_f1_fine, edge_fine, _) = periodic_voronoi(warp_u, warp_v, 18, 677);
            let depth_cloud = periodic_fbm(u, v, 10, 4, 733);
            let scratches = periodic_ridged_fbm(u * 1.0, v * 1.0, 24, 3, 787);

            // Veines de fracture blanches givrées
            let crack_macro = (1.0 - (edge_macro / 0.065).clamp(0.0, 1.0)).powi(2);
            let crack_fine = (1.0 - (edge_fine / 0.045).clamp(0.0, 1.0)).powi(3) * 0.65;
            let frost_vein = (crack_macro + crack_fine).clamp(0.0, 1.0);

            let h = cell_id * 0.22 + depth_cloud * 0.18 + scratches * 0.12 - frost_vein * 0.26;
            heights[y * size + x] = h;

            let deep_r = 0.44 + depth_cloud * 0.22 + cell_id * 0.08;
            let deep_g = 0.76 + depth_cloud * 0.14 + cell_id * 0.05;
            let deep_b = 0.94 + depth_cloud * 0.05;

            let r = deep_r + (0.95 - deep_r) * frost_vein;
            let g = deep_g + (0.98 - deep_g) * frost_vein;
            let b = deep_b + (1.00 - deep_b) * frost_vein;

            let ao = (0.86 - crack_macro * 0.18 + depth_cloud * 0.10).clamp(0.65, 1.0);
            let roughness = (0.11 + scratches * 0.09 + frost_vein * 0.42).clamp(0.08, 0.68);
            let metallic = (0.10 * (1.0 - frost_vein)).clamp(0.0, 0.14);

            let idx = (y * size + x) * 4;
            diff[idx] = (r.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 1] = (g.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 2] = (b.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 3] = 255;

            arm[idx] = (ao * 255.0) as u8;
            arm[idx + 1] = (roughness * 255.0) as u8;
            arm[idx + 2] = (metallic * 255.0) as u8;
            arm[idx + 3] = 255;
        }
    }

    (
        build_mipmapped_rgba_image(
            size as u32,
            size as u32,
            diff,
            true,
            true,
            true,
            MipKind::Color,
        ),
        heightfield_to_normal_image(&heights, size, 4.8, true),
        build_mipmapped_rgba_image(
            size as u32,
            size as u32,
            arm,
            false,
            true,
            true,
            MipKind::Color,
        ),
    )
}

/// Granit / gneiss alpin haute définition : strates rocheuses clivées, grain minéral fin
/// (quartz, feldspath, biotite) et givre accumulé dans les micro-reliefs.
fn generate_alpine_granite_pbr_set(size: usize) -> (Image, Image, Image) {
    let mut diff = vec![0u8; size * size * 4];
    let mut arm = vec![0u8; size * size * 4];
    let mut heights = vec![0.0f32; size * size];

    for y in 0..size {
        let v = y as f32 / size as f32;
        for x in 0..size {
            let u = x as f32 / size as f32;

            let strata_warp = periodic_fbm(u, v, 4, 3, 901) * 0.16;
            let (_f1, cleave_edge, block_tone) =
                periodic_voronoi(u + strata_warp * 0.5, v + strata_warp, 9, 953);
            let crags = periodic_ridged_fbm(u, v + strata_warp * 0.6, 8, 4, 1013);
            let mineral_grain = periodic_fbm(u, v, 48, 3, 1087);
            let mica_speck = periodic_value_noise(u, v, 128, 128, 1151);

            let crevice = (1.0 - (cleave_edge / 0.075).clamp(0.0, 1.0)).powi(2);
            let h = crags * 0.55 + block_tone * 0.22 + mineral_grain * 0.23 - crevice * 0.42;
            heights[y * size + x] = h;

            // Teinte granit gris-bleuté alpin + mouchetures minérales
            let base = 0.36 + crags * 0.20 + (block_tone - 0.5) * 0.09 + (mineral_grain - 0.5) * 0.16;
            let speck_shift = if mica_speck > 0.82 {
                0.10
            } else if mica_speck < 0.16 {
                -0.11
            } else {
                0.0
            };
            let rock_lum = (base + speck_shift) * (1.0 - crevice * 0.52);

            // Givre blanc accroché sur les crêtes rocheuses saillantes
            let frost_mask = ((h - 0.54) / 0.22).clamp(0.0, 1.0);
            let frost = frost_mask * frost_mask * 0.72;

            let r = rock_lum * 0.93 + (0.93 - rock_lum * 0.93) * frost;
            let g = rock_lum * 0.97 + (0.96 - rock_lum * 0.97) * frost;
            let b = (rock_lum * 1.06).min(0.95) + (1.00 - (rock_lum * 1.06).min(0.95)) * frost;

            let ao = (0.92 - crevice * 0.55 + crags * 0.08).clamp(0.28, 1.0);
            let roughness = (0.86 - (mica_speck - 0.5).max(0.0) * 0.22 - frost * 0.12).clamp(0.52, 0.95);

            let idx = (y * size + x) * 4;
            diff[idx] = (r.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 1] = (g.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 2] = (b.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 3] = 255;

            arm[idx] = (ao * 255.0) as u8;
            arm[idx + 1] = (roughness * 255.0) as u8;
            arm[idx + 2] = 0;
            arm[idx + 3] = 255;
        }
    }

    (
        build_mipmapped_rgba_image(
            size as u32,
            size as u32,
            diff,
            true,
            true,
            true,
            MipKind::Color,
        ),
        heightfield_to_normal_image(&heights, size, 6.2, true),
        build_mipmapped_rgba_image(
            size as u32,
            size as u32,
            arm,
            false,
            true,
            true,
            MipKind::Color,
        ),
    )
}

/// Écorce d'épicéa / sapin alpin : écailles verticales fissurées brun-roux sombre et givre fin.
fn generate_pine_bark_pbr_set(size: usize) -> (Image, Image, Image) {
    let mut diff = vec![0u8; size * size * 4];
    let mut arm = vec![0u8; size * size * 4];
    let mut heights = vec![0.0f32; size * size];

    for y in 0..size {
        let v = y as f32 / size as f32;
        for x in 0..size {
            let u = x as f32 / size as f32;

            // Étirement vertical fort pour imiter les sillons d'écorce de conifère
            let furrow = periodic_ridged_fbm(u * 1.0, v * 0.25, 16, 4, 1301);
            let (_f1, scale_edge, plate_id) = periodic_voronoi(u, (v * 0.35).fract(), 14, 1361);
            let fibers = periodic_value_noise(u, v, 96, 24, 1423);

            let fissure = (1.0 - (scale_edge / 0.08).clamp(0.0, 1.0)).powi(2);
            let h = furrow * 0.55 + plate_id * 0.20 + fibers * 0.15 - fissure * 0.45;
            heights[y * size + x] = h;

            let bark = (0.24 + furrow * 0.20 + plate_id * 0.08) * (1.0 - fissure * 0.55);
            let frost = ((fibers - 0.72) / 0.28).clamp(0.0, 1.0) * fissure * 0.65;

            let r = bark * 1.25 + (0.90 - bark * 1.25) * frost;
            let g = bark * 0.86 + (0.94 - bark * 0.86) * frost;
            let b = bark * 0.64 + (0.98 - bark * 0.64) * frost;

            let ao = (0.90 - fissure * 0.56).clamp(0.28, 1.0);
            let roughness = (0.90 - frost * 0.18).clamp(0.68, 0.96);

            let idx = (y * size + x) * 4;
            diff[idx] = (r.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 1] = (g.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 2] = (b.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 3] = 255;

            arm[idx] = (ao * 255.0) as u8;
            arm[idx + 1] = (roughness * 255.0) as u8;
            arm[idx + 2] = 0;
            arm[idx + 3] = 255;
        }
    }

    (
        build_mipmapped_rgba_image(
            size as u32,
            size as u32,
            diff,
            true,
            true,
            true,
            MipKind::Color,
        ),
        heightfield_to_normal_image(&heights, size, 5.5, true),
        build_mipmapped_rgba_image(
            size as u32,
            size as u32,
            arm,
            false,
            true,
            true,
            MipKind::Color,
        ),
    )
}

/// Ramure dense d'aiguilles de sapin alpin saupoudrées de givre fin.
fn generate_pine_needles_pbr_set(size: usize) -> (Image, Image, Image) {
    let mut diff = vec![0u8; size * size * 4];
    let mut arm = vec![0u8; size * size * 4];
    let mut heights = vec![0.0f32; size * size];

    for y in 0..size {
        let v = y as f32 / size as f32;
        for x in 0..size {
            let u = x as f32 / size as f32;

            // Motifs d'aiguilles fines entrecroisées en chevrons + bouquets de rameaux
            let sprig_cluster = periodic_fbm(u, v, 8, 3, 1511);
            let needle_a = periodic_ridged_fbm(u, v, 36, 3, 1559);
            let needle_b = periodic_value_noise(u, v, 96, 48, 1607);
            let frost_clump = periodic_fbm(u, v, 14, 3, 1663);

            let h = sprig_cluster * 0.36 + needle_a * 0.42 + needle_b * 0.22;
            heights[y * size + x] = h;

            let needle_shade = (0.35 + needle_a * 0.45 + needle_b * 0.25) * (0.65 + sprig_cluster * 0.45);
            let rime = ((frost_clump * 0.65 + needle_b * 0.35 - 0.62) / 0.26).clamp(0.0, 1.0);
            let rime = rime * rime * 0.68;

            let base_r = 0.10 + needle_shade * 0.11;
            let base_g = 0.26 + needle_shade * 0.25;
            let base_b = 0.19 + needle_shade * 0.18;

            let r = base_r + (0.91 - base_r) * rime;
            let g = base_g + (0.96 - base_g) * rime;
            let b = base_b + (0.99 - base_b) * rime;

            let ao = (0.48 + h * 0.56).clamp(0.36, 1.0);
            let roughness = (0.82 - rime * 0.16 - needle_b * 0.08).clamp(0.54, 0.92);

            let idx = (y * size + x) * 4;
            diff[idx] = (r.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 1] = (g.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 2] = (b.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 3] = 255;

            arm[idx] = (ao * 255.0) as u8;
            arm[idx + 1] = (roughness * 255.0) as u8;
            arm[idx + 2] = 0;
            arm[idx + 3] = 255;
        }
    }

    (
        build_mipmapped_rgba_image(
            size as u32,
            size as u32,
            diff,
            true,
            true,
            true,
            MipKind::Color,
        ),
        heightfield_to_normal_image(&heights, size, 5.2, true),
        build_mipmapped_rgba_image(
            size as u32,
            size as u32,
            arm,
            false,
            true,
            true,
            MipKind::Color,
        ),
    )
}

// ============================================================================
// 2. Textures HD détourées (Alpha Cutout / Blend) pour taillis, herbes & verglas
// ============================================================================

#[derive(Clone, Copy)]
struct BranchSeg {
    a: Vec2,
    b: Vec2,
    r0: f32,
    r1: f32,
    frost_bias: f32,
}

#[inline]
fn next_rand_f32(state: &mut u32) -> f32 {
    *state = hash_u32(state.wrapping_add(0x9e37_79b9));
    (*state & 0x00ff_ffff) as f32 / 16_777_215.0
}

fn grow_thicket_branches(
    out: &mut Vec<BranchSeg>,
    berries: &mut Vec<(Vec2, f32)>,
    start: Vec2,
    angle: f32,
    len: f32,
    radius: f32,
    depth: u32,
    state: &mut u32,
) {
    let mid_bend = (next_rand_f32(state) - 0.5) * 0.24;
    let mid = start + Vec2::new((angle + mid_bend).sin(), -(angle + mid_bend).cos()) * (len * 0.52);
    let end = mid + Vec2::new((angle - mid_bend * 0.4).sin(), -(angle - mid_bend * 0.4).cos()) * (len * 0.48);
    let r_mid = radius * 0.78;
    let r_end = (radius * 0.56).max(0.0042);

    out.push(BranchSeg {
        a: start,
        b: mid,
        r0: radius,
        r1: r_mid,
        frost_bias: if depth >= 2 { 0.85 } else { 0.35 },
    });
    out.push(BranchSeg {
        a: mid,
        b: end,
        r0: r_mid,
        r1: r_end,
        frost_bias: if depth >= 1 { 0.95 } else { 0.50 },
    });

    if depth == 0 {
        if next_rand_f32(state) > 0.52 {
            berries.push((end, 0.009 + next_rand_f32(state) * 0.006));
        }
        return;
    }

    let child_count = if depth >= 2 { 3 } else { 2 };
    for i in 0..child_count {
        let spread = if child_count == 3 {
            (i as f32 - 1.0) * (0.36 + next_rand_f32(state) * 0.16)
        } else {
            (if i == 0 { -1.0 } else { 1.0 }) * (0.28 + next_rand_f32(state) * 0.20)
        };
        let spawn_t = if i == 1 && child_count == 3 {
            0.96
        } else {
            0.65 + next_rand_f32(state) * 0.35
        };
        let origin = start.lerp(end, spawn_t);
        let child_len = len * (0.62 + next_rand_f32(state) * 0.16);
        grow_thicket_branches(
            out,
            berries,
            origin,
            angle + spread,
            child_len,
            r_end * 0.92,
            depth - 1,
            state,
        );
    }
}

/// Texture RGBA 512x512 + normal map d'un taillis alpin ramifié couvert de givre blanc
/// et de quelques baies d'églantier hivernales.
fn generate_frosted_thicket_textures(size: usize) -> (Image, Image) {
    let mut segments = Vec::with_capacity(180);
    let mut berries = Vec::with_capacity(32);
    let mut rng_state = 0x51a7_c0de_u32;

    // 5 tiges ligneuses principales jaillissant de la souche enneigée (bas de la texture : v = 0.97)
    let stems = [-0.46f32, -0.22, 0.02, 0.24, 0.48];
    for (i, &ang) in stems.iter().enumerate() {
        let base_x = 0.50 + (i as f32 - 2.0) * 0.045;
        grow_thicket_branches(
            &mut segments,
            &mut berries,
            Vec2::new(base_x, 0.97),
            ang,
            0.29,
            0.014,
            3,
            &mut rng_state,
        );
    }

    let mut diff = vec![0u8; size * size * 4];
    let mut heights = vec![0.0f32; size * size];

    for y in 0..size {
        let v = (y as f32 + 0.5) / size as f32;
        for x in 0..size {
            let u = (x as f32 + 0.5) / size as f32;
            let p = Vec2::new(u, v);

            let mut best_sdf = 1e9f32;
            let mut best_up_rim = 0.0f32;
            let mut best_frost_bias = 0.0f32;
            let mut best_profile = 0.0f32;

            for seg in &segments {
                let ab = seg.b - seg.a;
                let len_sq = ab.length_squared().max(1e-7);
                let t = ((p - seg.a).dot(ab) / len_sq).clamp(0.0, 1.0);
                let closest = seg.a + ab * t;
                let r = seg.r0 + (seg.r1 - seg.r0) * t;
                let delta = p - closest;
                let dist = delta.length();
                let sdf = dist - r;
                if sdf < best_sdf {
                    best_sdf = sdf;
                    // Bord supérieur (delta.y < 0 en coordonnées image) couvert de neige/givre
                    best_up_rim = ((-delta.y) / r.max(1e-4)).clamp(-1.0, 1.0);
                    best_frost_bias = seg.frost_bias;
                    best_profile = (1.0 - (dist / r.max(1e-4)).clamp(0.0, 1.0)).sqrt();
                }
            }

            // Bourgeons / baies hivernales givrées
            let mut berry_hit = 0.0f32;
            for &(bc, br) in &berries {
                let d = (p - bc).length() - br;
                if d < best_sdf {
                    best_sdf = d;
                    best_up_rim = ((bc.y - p.y) / br).clamp(-1.0, 1.0);
                    best_profile = (1.0 - ((p - bc).length() / br).clamp(0.0, 1.0)).sqrt();
                    berry_hit = 1.0;
                }
            }

            // Amas de givre cristallin le long des brindilles
            let rime_noise = periodic_fbm(u, v, 28, 3, 2203);
            let effective_sdf = best_sdf - (rime_noise - 0.45) * 0.0045 * best_frost_bias;
            let alpha = ((0.0025 - effective_sdf) / 0.005).clamp(0.0, 1.0);

            let idx = (y * size + x) * 4;
            if alpha > 0.01 {
                heights[y * size + x] = best_profile * 0.8 + rime_noise * 0.2;

                // Collier de neige à la base + givre sur le dessus des rameaux
                let base_snow = ((v - 0.82) / 0.14).clamp(0.0, 1.0);
                let frost_coat = ((best_up_rim * 0.65 + 0.38) * best_frost_bias + rime_noise * 0.32 - 0.36)
                    .clamp(0.0, 1.0);
                let snow_mix = frost_coat.max(base_snow * 0.85).clamp(0.0, 1.0);

                let (wood_r, wood_g, wood_b) = if berry_hit > 0.5 {
                    (0.68, 0.18, 0.16)
                } else {
                    let bark_var = 0.75 + rime_noise * 0.45;
                    (0.28 * bark_var, 0.20 * bark_var, 0.15 * bark_var)
                };

                let r = wood_r + (0.95 - wood_r) * snow_mix;
                let g = wood_g + (0.98 - wood_g) * snow_mix;
                let b = wood_b + (1.00 - wood_b) * snow_mix;

                diff[idx] = (r.clamp(0.0, 1.0) * 255.0) as u8;
                diff[idx + 1] = (g.clamp(0.0, 1.0) * 255.0) as u8;
                diff[idx + 2] = (b.clamp(0.0, 1.0) * 255.0) as u8;
                diff[idx + 3] = (alpha * 255.0) as u8;
            }
        }
    }

    (
        build_mipmapped_rgba_image(
            size as u32,
            size as u32,
            diff,
            true,
            false,
            false,
            MipKind::FoliageAlpha,
        ),
        heightfield_to_normal_image(&heights, size, 4.2, false),
    )
}

/// Texture RGBA 512x512 + normal map d'une touffe dense d'herbes alpines enneigées
/// (laîches dorées et fétuques d'hiver courbées sous le givre).
fn generate_snowy_grass_textures(size: usize) -> (Image, Image) {
    struct Blade {
        x0: f32,
        lean: f32,
        curve: f32,
        height: f32,
        width: f32,
        hue: f32,
        frost_tip: f32,
    }

    let mut state = 0x77aa_3911_u32;
    let mut next_rand = || -> f32 {
        state = hash_u32(state.wrapping_add(0x85eb_ca6b));
        (state & 0x00ff_ffff) as f32 / 16_777_215.0
    };

    let mut blades = Vec::with_capacity(26);
    for i in 0..26 {
        let frac = i as f32 / 25.0;
        let x0 = 0.20 + frac * 0.60 + (next_rand() - 0.5) * 0.03;
        let outward = (frac - 0.5) * 2.0;
        blades.push(Blade {
            x0,
            lean: outward * (0.14 + next_rand() * 0.16) + (next_rand() - 0.5) * 0.08,
            curve: outward * (0.10 + next_rand() * 0.14),
            height: 0.52 + (1.0 - outward.abs() * 0.45) * (0.22 + next_rand() * 0.22),
            width: 0.014 + next_rand() * 0.010,
            hue: next_rand(),
            frost_tip: 0.35 + next_rand() * 0.45,
        });
    }

    let mut diff = vec![0u8; size * size * 4];
    let mut heights = vec![0.0f32; size * size];

    for y in 0..size {
        let v = (y as f32 + 0.5) / size as f32;
        let h_from_base = (0.98 - v).max(0.0);
        for x in 0..size {
            let u = (x as f32 + 0.5) / size as f32;

            let mut best_alpha = 0.0f32;
            let mut best_t = 0.0f32;
            let mut best_hue = 0.5f32;
            let mut best_frost = 0.5f32;
            let mut best_ridge = 0.0f32;

            for b in &blades {
                if h_from_base > b.height {
                    continue;
                }
                let t = (h_from_base / b.height).clamp(0.0, 1.0);
                let center_x = b.x0 + b.lean * t + b.curve * t * t;
                let half_w = b.width * (1.0 - t * 0.84).max(0.08);
                let dist = (u - center_x).abs();
                if dist < half_w + 0.004 {
                    let a = ((half_w + 0.0025 - dist) / 0.0045).clamp(0.0, 1.0);
                    if a > best_alpha {
                        best_alpha = a;
                        best_t = t;
                        best_hue = b.hue;
                        best_frost = b.frost_tip;
                        best_ridge = 1.0 - (dist / half_w.max(1e-4)).clamp(0.0, 1.0);
                    }
                }
            }

            let idx = (y * size + x) * 4;
            if best_alpha > 0.01 {
                let frost_noise = periodic_fbm(u, v, 32, 3, 2707);
                heights[y * size + x] = best_ridge * 0.75 + frost_noise * 0.25;

                // Mélange paille dorée / vert sauge hivernal
                let straw_r = 0.48 + best_hue * 0.16;
                let straw_g = 0.44 + (1.0 - best_hue) * 0.12;
                let straw_b = 0.24 + (1.0 - best_hue) * 0.08;

                // Neige poudreuse au pied + givre cristallin vers les pointes et sur les bords
                let base_snow = ((0.18 - best_t) / 0.18).clamp(0.0, 1.0);
                let tip_snow = ((best_t - (1.0 - best_frost)) / best_frost.max(0.1)).clamp(0.0, 1.0);
                let edge_rime = (1.0 - best_ridge) * 0.45 + frost_noise * 0.35;
                let snow_mix = (tip_snow * 0.88 + edge_rime * 0.45)
                    .max(base_snow * 0.92)
                    .clamp(0.0, 1.0);

                let r = straw_r + (0.95 - straw_r) * snow_mix;
                let g = straw_g + (0.98 - straw_g) * snow_mix;
                let b = straw_b + (1.00 - straw_b) * snow_mix;

                diff[idx] = (r.clamp(0.0, 1.0) * 255.0) as u8;
                diff[idx + 1] = (g.clamp(0.0, 1.0) * 255.0) as u8;
                diff[idx + 2] = (b.clamp(0.0, 1.0) * 255.0) as u8;
                diff[idx + 3] = (best_alpha * 255.0) as u8;
            }
        }
    }

    (
        build_mipmapped_rgba_image(
            size as u32,
            size as u32,
            diff,
            true,
            false,
            false,
            MipKind::FoliageAlpha,
        ),
        heightfield_to_normal_image(&heights, size, 4.0, false),
    )
}

/// Texture RGBA 256x256 + normal map d'une plaque organique de verglas / givre cristallin.
fn generate_ice_glaze_patch_textures(size: usize) -> (Image, Image) {
    let mut diff = vec![0u8; size * size * 4];
    let mut heights = vec![0.0f32; size * size];

    for y in 0..size {
        let v = (y as f32 + 0.5) / size as f32;
        let dy = v * 2.0 - 1.0;
        for x in 0..size {
            let u = (x as f32 + 0.5) / size as f32;
            let dx = u * 2.0 - 1.0;
            let r = (dx * dx + dy * dy).sqrt();
            let theta = dy.atan2(dx);

            let lobe = 0.76
                + 0.10 * (theta * 3.0 + 0.7).sin()
                + 0.06 * (theta * 5.0 + 1.9).cos()
                + (periodic_fbm(u, v, 6, 3, 3109) - 0.5) * 0.22;
            let mask = ((lobe - r) / 0.24).clamp(0.0, 1.0);
            let alpha = smoothstep(mask);

            let (_f1, crack_edge, cell_id) = periodic_voronoi(u, v, 9, 3203);
            let frost_fern = periodic_ridged_fbm(u, v, 18, 3, 3259);
            let crack = (1.0 - (crack_edge / 0.06).clamp(0.0, 1.0)).powi(2);

            heights[y * size + x] = (cell_id * 0.3 + frost_fern * 0.4 - crack * 0.35) * alpha;

            let rim_frost = ((1.0 - mask) * 0.8 + frost_fern * 0.45 + crack * 0.75).clamp(0.0, 1.0);
            let cr = 0.62 + rim_frost * 0.35;
            let cg = 0.86 + rim_frost * 0.12;
            let cb = 0.98 + rim_frost * 0.02;

            let idx = (y * size + x) * 4;
            diff[idx] = (cr.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 1] = (cg.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 2] = (cb.clamp(0.0, 1.0) * 255.0) as u8;
            diff[idx + 3] = ((alpha * (0.62 + rim_frost * 0.26)).clamp(0.0, 0.92) * 255.0) as u8;
        }
    }

    (
        build_mipmapped_rgba_image(
            size as u32,
            size as u32,
            diff,
            true,
            false,
            false,
            MipKind::Color,
        ),
        heightfield_to_normal_image(&heights, size, 3.8, false),
    )
}

// ============================================================================
// 3. Ciel atmosphérique panoramique HD (Diffusion Rayleigh/Mie, Soleil, Halo 22°, Cirrus)
// ============================================================================

fn generate_atmospheric_sky_texture(sky: &SkyConfig, width: u32, height: u32) -> Image {
    let sun_dir = sky.sun_direction();
    let zenith = Vec3::from_array(sky.zenith_color);
    let mid_sky = Vec3::from_array(sky.mid_sky_color);
    let horizon = Vec3::from_array(sky.horizon_color);
    let alpenglow = Vec3::from_array(sky.alpenglow_color);
    let sun_col = Vec3::from_array(sky.sun_color);

    let mut pixels = vec![0u8; (width * height * 4) as usize];

    for py in 0..height {
        // Bevy Sphere::uv : v = 0 au pôle Nord (+Y, zénith), v = 1 au pôle Sud (-Y)
        let v = (py as f32 + 0.5) / height as f32;
        let phi = PI * (0.5 - v); // +PI/2 au zénith, 0 à l'horizon, -PI/2 au nadir
        let cos_phi = phi.cos();
        let sin_phi = phi.sin();

        for px in 0..width {
            let u = (px as f32 + 0.5) / width as f32;
            let theta = u * TAU;
            // Correspond exactement à la sphère Y-up de `build_inverted_skydome_mesh`
            let dir = Vec3::new(
                cos_phi * theta.sin(),
                sin_phi,
                -cos_phi * theta.cos(),
            )
            .normalize();

            let elev = dir.y.max(0.0);
            let sun_dot = dir.dot(sun_dir).clamp(-1.0, 1.0);
            let sun_angle = sun_dot.acos();

            // 1. Gradient atmosphérique Rayleigh (zénith cobalt -> azur alpin -> brume d'horizon)
            let upper_t = elev.powf(0.52);
            let mut col = if upper_t < 0.45 {
                horizon.lerp(mid_sky, upper_t / 0.45)
            } else {
                mid_sky.lerp(zenith, (upper_t - 0.45) / 0.55)
            };

            // Sous l'horizon : fondu doux vers la brume glacée pour éviter toute coupure
            if dir.y < 0.0 {
                let below = (-dir.y * 4.0).clamp(0.0, 1.0);
                col = horizon.lerp(horizon * 0.84, below);
            }

            // 2. Alpenglow & diffusion Mie dorée autour de l'azimut solaire près de l'horizon
            let horizon_band = (1.0 - (dir.y.abs() / 0.34).clamp(0.0, 1.0)).powi(2);
            let sun_az_align = (sun_dot * 0.5 + 0.5).powf(3.2);
            col = col.lerp(alpenglow, (horizon_band * sun_az_align * 0.58).clamp(0.0, 0.75));

            // 3. Voiles de cirrus & nuages lenticulaires d'altitude (projetés sans couture en 3D/cylindrique)
            if dir.y > 0.015 && sky.cirrus_intensity > 0.01 {
                let sky_proj_u = u;
                let sky_proj_v = (1.0 - elev.powf(0.65)).clamp(0.0, 0.999);
                let warp1 = periodic_fbm(sky_proj_u, sky_proj_v, 4, 3, 4101);
                let warp2 = periodic_fbm(
                    (sky_proj_u + 0.37).fract(),
                    (sky_proj_v + 0.19).fract(),
                    6,
                    3,
                    4177,
                );
                let streak = periodic_fbm(
                    (sky_proj_u + (warp1 - 0.5) * 0.14).fract(),
                    (sky_proj_v * 2.0 + (warp2 - 0.5) * 0.08).fract(),
                    8,
                    5,
                    4253,
                );
                let wispy = periodic_ridged_fbm(
                    (sky_proj_u + warp2 * 0.09).fract(),
                    (sky_proj_v + warp1 * 0.06).fract(),
                    12,
                    4,
                    4339,
                );

                let raw_cloud = (streak * 0.68 + wispy * 0.36 - 0.48) / 0.36;
                let horizon_fade = smoothstep(((dir.y - 0.02) / 0.16).clamp(0.0, 1.0));
                let zenith_fade = 1.0 - (elev * 0.32);
                let cloud_density =
                    (raw_cloud.clamp(0.0, 1.0).powf(1.35) * horizon_fade * zenith_fade * sky.cirrus_intensity)
                        .clamp(0.0, 0.88);

                // Diffusion argentée/dorée des cirrus éclairés par le soleil
                let forward_lit = sun_dot.max(0.0).powf(4.0);
                let cloud_base = Vec3::new(0.87, 0.92, 0.98)
                    .lerp(Vec3::new(1.0, 0.97, 0.91), 0.38 + forward_lit * 0.62);
                let cloud_shadow = Vec3::new(0.62, 0.73, 0.88);
                let shade_t = (0.35 + warp1 * 0.45 + forward_lit * 0.45).clamp(0.0, 1.0);
                let cloud_col = cloud_shadow.lerp(cloud_base, shade_t);
                col = col.lerp(cloud_col, cloud_density);
            }

            // 4. Couronne solaire Mie, halo de cristaux de glace à 22° (parhélie alpin) & disque solaire
            let mie_corona = (-sun_angle * 4.8).exp() * 0.36 + (-sun_angle * 16.0).exp() * 0.52;
            col += sun_col * mie_corona;

            if sky.sun_halo && dir.y > -0.02 {
                // Halo atmosphérique subtil à ~22° (0.384 rad) causé par les cristaux de glace en haute altitude
                let halo_dist = ((sun_angle - 0.384) / 0.048).abs();
                let halo = (-halo_dist * halo_dist).exp() * 0.085;
                // Légère irisation chaude à l'intérieur, bleutée à l'extérieur
                let tint = if sun_angle < 0.384 {
                    Vec3::new(1.0, 0.88, 0.76)
                } else {
                    Vec3::new(0.82, 0.93, 1.0)
                };
                col += tint * halo;
            }

            // Disque solaire net avec limbe adouci
            let sun_radius = 0.024f32;
            if sun_angle < sun_radius * 2.2 {
                let disc = 1.0 - smoothstep(((sun_angle - sun_radius * 0.75) / (sun_radius * 1.1)).clamp(0.0, 1.0));
                col = col.lerp(Vec3::ONE, (disc * 0.96).clamp(0.0, 1.0));
            }

            let idx = ((py * width + px) * 4) as usize;
            pixels[idx] = (col.x.clamp(0.0, 1.0) * 255.0) as u8;
            pixels[idx + 1] = (col.y.clamp(0.0, 1.0) * 255.0) as u8;
            pixels[idx + 2] = (col.z.clamp(0.0, 1.0) * 255.0) as u8;
            pixels[idx + 3] = 255;
        }
    }

    build_mipmapped_rgba_image(width, height, pixels, true, true, false, MipKind::Color)
}

/// Sphère UV Y-up inversée (faces orientées vers l'intérieur) pour le rendu du dôme céleste.
pub fn build_inverted_skydome_mesh(radius: f32) -> Mesh {
    let sectors = 64usize;
    let stacks = 32usize;
    let cols = sectors + 1;

    let mut positions = Vec::with_capacity((stacks + 1) * cols);
    let mut normals = Vec::with_capacity((stacks + 1) * cols);
    let mut uvs = Vec::with_capacity((stacks + 1) * cols);
    let mut indices = Vec::with_capacity(stacks * sectors * 6);

    for r in 0..=stacks {
        let v = r as f32 / stacks as f32;
        let phi = PI * (0.5 - v);
        let cos_phi = phi.cos();
        let sin_phi = phi.sin();

        for s in 0..=sectors {
            let u = s as f32 / sectors as f32;
            let theta = u * TAU;
            let dir = Vec3::new(cos_phi * theta.sin(), sin_phi, -cos_phi * theta.cos());
            positions.push((dir * radius).to_array());
            normals.push((-dir).to_array());
            uvs.push([u, v]);
        }
    }

    for r in 0..stacks {
        for s in 0..sectors {
            let i0 = (r * cols + s) as u32;
            let i1 = i0 + 1;
            let i2 = ((r + 1) * cols + s) as u32;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
        }
    }

    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

// ============================================================================
// 4. Maillages 3D organiques réalistes (Pics alpins, Rochers, Congères, Sapins)
// ============================================================================

pub(crate) fn finalize_smooth_mesh(
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
) -> Mesh {
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for tri in indices.chunks_exact(3) {
        let i0 = tri[0] as usize;
        let i1 = tri[1] as usize;
        let i2 = tri[2] as usize;
        let p0 = Vec3::from_array(positions[i0]);
        let p1 = Vec3::from_array(positions[i1]);
        let p2 = Vec3::from_array(positions[i2]);
        let n = (p1 - p0).cross(p2 - p0);
        normals[i0] += n;
        normals[i1] += n;
        normals[i2] += n;
    }
    let normals_arr: Vec<[f32; 3]> = normals
        .into_iter()
        .map(|n| n.normalize_or(Vec3::Y).to_array())
        .collect();

    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals_arr);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_indices(Indices::U32(indices));
    let _ = mesh.generate_tangents();
    mesh
}

fn seed_from_pos(center: Vec3) -> u32 {
    let sx = (center.x * 13.7).round() as i32;
    let sy = (center.y * 7.3).round() as i32;
    let sz = (center.z * 19.1).round() as i32;
    hash_u32(
        (sx as u32)
            .wrapping_mul(73_856_093)
            .wrapping_add((sy as u32).wrapping_mul(19_349_663))
            .wrapping_add((sz as u32).wrapping_mul(83_492_791)),
    )
}

/// Profil commun d'un pic alpin sculpté (arêtes rocheuses, couloirs glaciaires, sommet asymétrique).
fn sample_alpine_peak_point(
    t: f32,
    theta: f32,
    rx: f32,
    height: f32,
    rz: f32,
    seed: u32,
) -> (Vec3, f32) {
    let phase1 = (seed & 0xffff) as f32 * 0.001;
    let phase2 = ((seed >> 8) & 0xffff) as f32 * 0.0013;

    // 5 grandes arêtes rocheuses + arêtes secondaires
    let ridge5 = (theta * 5.0 + phase1 + t * 0.65).cos().abs();
    let ridge8 = (theta * 8.0 - phase2 - t * 0.45).sin().abs();
    let arete = (1.0 - ridge5) * 0.24 + (1.0 - ridge8) * 0.11;

    let dir3 = Vec3::new(theta.cos() * (1.2 - t * 0.6), t * 2.2, theta.sin() * (1.2 - t * 0.6));
    let crag = fbm_3d(dir3 * 2.4, 4, seed) - 0.5;

    // Profil d'épaulement alpin (base évasée en pierrier + flancs abrupts + cime acérée)
    let base_envelope = (1.0 - t).powf(0.86);
    let radial_factor = (base_envelope * (0.86 + arete + crag * 0.28)).max(0.015);

    // Légère asymétrie naturelle de la cime
    let apex_lean_x = (phase1.cos() * 0.07) * rx * t * t;
    let apex_lean_z = (phase2.sin() * 0.07) * rz * t * t;

    let y = -height * 0.5 + t * height + crag * height * 0.055 * (1.0 - t) * t * 4.0;
    let pos = Vec3::new(
        theta.cos() * rx * radial_factor + apex_lean_x,
        y,
        theta.sin() * rz * radial_factor + apex_lean_z,
    );
    // `arete` élevé = arête rocheuse saillante, faible = couloir où la neige descend plus bas
    (pos, arete)
}

/// Génère un sommet montagneux alpin réaliste à arêtes rocheuses et couloirs sculptés.
pub fn build_alpine_peak_mesh(size: Vec3, uv_tile_meters: f32, center: Vec3) -> Mesh {
    let seed = seed_from_pos(center);
    let sectors = 56usize;
    let rings = 24usize;
    let rx = size.x * 0.5;
    let rz = size.z * 0.5;
    let height = size.y;
    let tile = uv_tile_meters.max(0.5);

    let cols = sectors + 1;
    let mut positions = Vec::with_capacity((rings + 1) * cols);
    let mut uvs = Vec::with_capacity((rings + 1) * cols);
    let mut indices = Vec::with_capacity(rings * sectors * 6);

    for r in 0..=rings {
        let t = r as f32 / rings as f32;
        for s in 0..=sectors {
            let u_frac = s as f32 / sectors as f32;
            let theta = u_frac * TAU;
            let (p, _) = if r == rings {
                let (top, _) = sample_alpine_peak_point(0.992, 0.0, rx, height, rz, seed);
                (Vec3::new(top.x, height * 0.5, top.z), 0.0)
            } else {
                sample_alpine_peak_point(t, theta, rx, height, rz, seed)
            };
            positions.push(p.to_array());
            uvs.push([
                (u_frac * TAU * rx.max(rz) * 0.65) / tile,
                (t * height * 1.15) / tile,
            ]);
        }
    }

    for r in 0..rings {
        for s in 0..sectors {
            let i0 = (r * cols + s) as u32;
            let i1 = i0 + 1;
            let i2 = ((r + 1) * cols + s) as u32;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
        }
    }

    finalize_smooth_mesh(positions, uvs, indices)
}

/// Génère le manteau neigeux épousant le sommet d'un `AlpinePeak` : la neige descend plus bas
/// dans les couloirs glaciaires et laisse affleurer les arêtes rocheuses abruptes.
pub fn build_alpine_peak_snow_cap_mesh(size: Vec3, uv_tile_meters: f32, center: Vec3) -> Mesh {
    let seed = seed_from_pos(center);
    let sectors = 56usize;
    let rings = 18usize;
    let rx = size.x * 0.5;
    let rz = size.z * 0.5;
    let height = size.y;
    let tile = uv_tile_meters.max(0.5);

    let cols = sectors + 1;
    let mut positions = Vec::with_capacity((rings + 1) * cols);
    let mut uvs = Vec::with_capacity((rings + 1) * cols);
    let mut indices = Vec::with_capacity(rings * sectors * 6);

    for r in 0..=rings {
        let cap_frac = r as f32 / rings as f32;
        for s in 0..=sectors {
            let u_frac = s as f32 / sectors as f32;
            let theta = u_frac * TAU;
            let (_, arete) = sample_alpine_peak_point(0.55, theta, rx, height, rz, seed);
            let snow_noise = periodic_fbm(u_frac, 0.35, 6, 3, seed.wrapping_add(77));
            // Ligne des neiges irrégulière : descend à 34% dans les couloirs, remonte à 58% sur les arêtes
            let snowline_t = (0.34 + arete * 0.72 + (snow_noise - 0.5) * 0.12).clamp(0.30, 0.64);
            let t = snowline_t + (1.0 - snowline_t) * cap_frac;

            let p = if r == rings {
                let (top, _) = sample_alpine_peak_point(0.992, 0.0, rx, height, rz, seed);
                Vec3::new(top.x, height * 0.5 + 0.35, top.z)
            } else {
                let (base_p, _) = sample_alpine_peak_point(t, theta, rx, height, rz, seed);
                // Léger décalage vers l'extérieur nul à la lisière, épais vers le sommet
                let thickness = smoothstep((cap_frac * 2.2).clamp(0.0, 1.0)) * 0.42;
                let radial_out = Vec3::new(theta.cos(), 0.35, theta.sin()).normalize();
                base_p + radial_out * thickness
            };
            positions.push(p.to_array());
            uvs.push([
                (u_frac * TAU * rx.max(rz) * 0.55) / tile,
                (t * height) / tile,
            ]);
        }
    }

    for r in 0..rings {
        for s in 0..sectors {
            let i0 = (r * cols + s) as u32;
            let i1 = i0 + 1;
            let i2 = ((r + 1) * cols + s) as u32;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
        }
    }

    finalize_smooth_mesh(positions, uvs, indices)
}

fn sample_boulder_displacement(dir: Vec3, seed: u32) -> f32 {
    // Plans de clivage rocheux anguleux + érosion FBM
    let n1 = fbm_3d(dir * 1.9 + Vec3::splat(3.1), 4, seed);
    let ridge = 1.0 - (fbm_3d(dir * 3.1 + Vec3::splat(7.4), 3, seed.wrapping_add(53)) * 2.0 - 1.0).abs();
    let facet = (n1 * 6.0).round() / 6.0;
    0.76 + facet * 0.22 + ridge * 0.14
}

/// Génère un rocher de granit alpin sculpté et facetté (remplace les pavés rectangulaires).
pub fn build_rock_boulder_mesh(size: Vec3, uv_tile_meters: f32, center: Vec3) -> Mesh {
    let seed = seed_from_pos(center);
    let sectors = 28usize;
    let stacks = 18usize;
    let half = size * 0.5;
    let tile = uv_tile_meters.max(0.4);

    let cols = sectors + 1;
    let mut positions = Vec::with_capacity((stacks + 1) * cols);
    let mut uvs = Vec::with_capacity((stacks + 1) * cols);
    let mut indices = Vec::with_capacity(stacks * sectors * 6);

    for st in 0..=stacks {
        let v_frac = st as f32 / stacks as f32;
        let phi = PI * (0.5 - v_frac); // +PI/2 haut -> -PI/2 bas
        let cos_p = phi.cos();
        let sin_p = phi.sin();

        for sc in 0..=sectors {
            let u_frac = sc as f32 / sectors as f32;
            let theta = u_frac * TAU;
            let dir = Vec3::new(cos_p * theta.cos(), sin_p, cos_p * theta.sin());
            let disp = sample_boulder_displacement(dir, seed);
            let mut p = Vec3::new(
                dir.x * half.x * disp,
                dir.y * half.y * disp,
                dir.z * half.z * disp,
            );
            // Aplatit proprement l'assise inférieure pour ancrer le bloc dans le sol enneigé
            if p.y < -half.y * 0.42 {
                p.y = -half.y * 0.50 + (p.y + half.y * 0.42) * 0.18;
            }
            positions.push(p.to_array());
            let circum = TAU * half.x.max(half.z);
            uvs.push([(u_frac * circum) / tile, (v_frac * PI * half.y) / tile]);
        }
    }

    for st in 0..stacks {
        for sc in 0..sectors {
            let i0 = (st * cols + sc) as u32;
            let i1 = i0 + 1;
            let i2 = ((st + 1) * cols + sc) as u32;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i1, i2, i1, i3, i2]);
        }
    }

    finalize_smooth_mesh(positions, uvs, indices)
}

/// Génère une calotte de neige organique posée naturellement sur le sommet d'un `RockBoulder`.
pub fn build_boulder_snow_cap_mesh(size: Vec3, uv_tile_meters: f32, center: Vec3) -> Mesh {
    let seed = seed_from_pos(center);
    let sectors = 28usize;
    let stacks = 10usize;
    let half = size * 0.5;
    let tile = uv_tile_meters.max(0.4);

    let cols = sectors + 1;
    let mut positions = Vec::with_capacity((stacks + 1) * cols);
    let mut uvs = Vec::with_capacity((stacks + 1) * cols);
    let mut indices = Vec::with_capacity(stacks * sectors * 6);

    for st in 0..=stacks {
        let cap_t = st as f32 / stacks as f32; // 0 = sommet, 1 = bord tombant
        for sc in 0..=sectors {
            let u_frac = sc as f32 / sectors as f32;
            let theta = u_frac * TAU;
            let drip = 0.12 * (theta * 3.0 + (seed & 255) as f32 * 0.05).sin()
                + 0.07 * (theta * 5.0).cos();
            let max_angle = (0.44 + drip * 0.35) * PI;
            let phi = PI * 0.5 - cap_t * max_angle;
            let dir = Vec3::new(phi.cos() * theta.cos(), phi.sin(), phi.cos() * theta.sin());
            let disp = sample_boulder_displacement(dir, seed);

            // Coussin de neige épais au sommet, s'affinant doucement sur les flancs du rocher
            let loft = (1.0 - cap_t * cap_t) * 0.14 + 0.012;
            let p = Vec3::new(
                dir.x * (half.x * disp + loft * 0.65),
                dir.y * (half.y * disp) + loft,
                dir.z * (half.z * disp + loft * 0.65),
            );
            positions.push(p.to_array());
            uvs.push([(p.x + half.x) / tile, (p.z + half.z) / tile]);
        }
    }

    for st in 0..stacks {
        for sc in 0..sectors {
            let i0 = (st * cols + sc) as u32;
            let i1 = i0 + 1;
            let i2 = ((st + 1) * cols + sc) as u32;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i1, i2, i1, i3, i2]);
        }
    }

    finalize_smooth_mesh(positions, uvs, indices)
}

/// Génère une congère sculptée par le vent (dôme allongé asymétrique fondu au sol).
pub fn build_snow_drift_mesh(size: Vec3, uv_tile_meters: f32, center: Vec3) -> Mesh {
    let seed = seed_from_pos(center);
    let nx = 24usize;
    let nz = 16usize;
    let hx = size.x * 0.54;
    let hy = size.y;
    let hz = size.z * 0.58;
    let tile = uv_tile_meters.max(0.4);
    let base_y = -size.y * 0.5;

    let cols = nx + 1;
    let mut positions = Vec::with_capacity((nz + 1) * cols);
    let mut uvs = Vec::with_capacity((nz + 1) * cols);
    let mut indices = Vec::with_capacity(nz * nx * 6);

    for iz in 0..=nz {
        let vz = (iz as f32 / nz as f32) * 2.0 - 1.0;
        for ix in 0..=nx {
            let vx = (ix as f32 / nx as f32) * 2.0 - 1.0;

            // Crête éolienne sinueuse légèrement décentrée (côté sous le vent plus abrupt)
            let crest_shift = 0.16 * (vx * 2.6 + (seed & 127) as f32 * 0.08).sin();
            let dz = (vz - crest_shift) / (if vz > crest_shift { 0.86 } else { 1.14 });
            let r_ell = (vx * vx * 0.86 + dz * dz).sqrt();
            let dome = (1.0 - r_ell.clamp(0.0, 1.0).powf(1.75)).max(0.0);
            let ripple = fbm_3d(Vec3::new(vx * 2.5, 0.4, vz * 2.5), 3, seed) - 0.5;
            let h = (dome * (1.0 + ripple * 0.22)).clamp(0.0, 1.12) * hy;

            let px = vx * hx;
            let pz = vz * hz;
            positions.push([px, base_y + h, pz]);
            uvs.push([(px + hx) / tile, (pz + hz) / tile]);
        }
    }

    for iz in 0..nz {
        for ix in 0..nx {
            let i0 = (iz * cols + ix) as u32;
            let i1 = i0 + 1;
            let i2 = ((iz + 1) * cols + ix) as u32;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
        }
    }

    finalize_smooth_mesh(positions, uvs, indices)
}

/// Génère un étage de ramure de sapin réaliste à branches retombantes festonnées.
pub fn build_pine_bough_mesh(radius: f32, height: f32, uv_tile_meters: f32, center: Vec3) -> Mesh {
    let seed = seed_from_pos(center);
    let sectors = 40usize;
    let rings = 12usize;
    let tile = uv_tile_meters.max(0.35);
    let lobes = 9.0 + (seed % 4) as f32;
    let phase = ((seed >> 4) & 255) as f32 * 0.025;

    let cols = sectors + 1;
    let mut positions = Vec::with_capacity((rings + 1) * cols + cols + 1);
    let mut uvs = Vec::with_capacity((rings + 1) * cols + cols + 1);
    let mut indices = Vec::with_capacity(rings * sectors * 6 + sectors * 3);

    for r in 0..=rings {
        let t = r as f32 / rings as f32; // 0 = jupe basse des branches, 1 = pointe haute
        for s in 0..=sectors {
            let u_frac = s as f32 / sectors as f32;
            let theta = u_frac * TAU;

            // Lobes radiaux des branches de sapin + courbure caténaire alourdie par la neige
            let branch_lobe = (theta * lobes + phase + t * 1.4).cos();
            let sub_twig = (theta * lobes * 2.0 - phase * 1.7).sin();
            let skirt_strength = (1.0 - t).powf(0.82);

            let r_profile = (1.0 - t).powf(0.88)
                * radius
                * (1.0 + (branch_lobe * 0.16 + sub_twig * 0.06) * skirt_strength);

            // Les extrémités des branches ploient légèrement sous le poids de la neige
            let droop = (branch_lobe * 0.5 + 0.5) * skirt_strength.powi(2) * height * 0.14;
            let sag = -(1.0 - t) * t * height * 0.10;
            let y = -height * 0.5 + t * height + sag - droop;

            let p = if r == rings {
                Vec3::new(0.0, height * 0.5, 0.0)
            } else {
                Vec3::new(theta.cos() * r_profile, y, theta.sin() * r_profile)
            };
            positions.push(p.to_array());
            let slant = (radius * radius + height * height).sqrt();
            uvs.push([
                (u_frac * TAU * radius * 0.75) / tile,
                (t * slant) / tile,
            ]);
        }
    }

    for r in 0..rings {
        for s in 0..sectors {
            let i0 = (r * cols + s) as u32;
            let i1 = i0 + 1;
            let i2 = ((r + 1) * cols + s) as u32;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
        }
    }

    // Ferme le dessous de l'étage de branches vers le tronc pour éviter tout vide vu d'en bas
    let bottom_center_idx = positions.len() as u32;
    positions.push([0.0, -height * 0.36, 0.0]);
    uvs.push([0.5, 0.5]);
    for s in 0..sectors {
        indices.extend_from_slice(&[bottom_center_idx, s as u32, (s + 1) as u32]);
    }

    finalize_smooth_mesh(positions, uvs, indices)
}

// ============================================================================
// 5. Éléments HD aléatoires sur la carte (Taillis, Herbes enneigées, Plaques de neige...)
// ============================================================================

/// Plaque de neige organique 3D à profil bas (bords fondus à y = 0, aucune marche franche).
fn build_organic_snow_patch_mesh(variant: u32, uv_tile_meters: f32) -> Mesh {
    let seed = 8801 + variant * 733;
    let sectors = 32usize;
    let rings = 6usize;
    let cols = sectors + 1;
    let tile = uv_tile_meters.max(0.4);

    let mut positions = Vec::with_capacity((rings + 1) * cols);
    let mut uvs = Vec::with_capacity((rings + 1) * cols);
    let mut indices = Vec::with_capacity(rings * sectors * 6);

    for r in 0..=rings {
        let radial_t = r as f32 / rings as f32; // 0 = centre, 1 = lisière au ras du sol
        for s in 0..=sectors {
            let u_frac = s as f32 / sectors as f32;
            let theta = u_frac * TAU;
            let p1 = (seed & 255) as f32 * 0.04;
            let p2 = ((seed >> 8) & 255) as f32 * 0.03;

            let contour = 1.0
                + 0.18 * (theta * 2.0 + p1).sin()
                + 0.13 * (theta * 3.0 - p2).cos()
                + 0.08 * (theta * 5.0 + p1 * 1.7).sin()
                + 0.04 * (theta * 7.0).cos();

            let rr = radial_t * contour;
            let px = theta.cos() * rr;
            let pz = theta.sin() * rr;

            // Dôme très doux qui tangente parfaitement le sol à radial_t = 1
            let feather = (1.0 - radial_t * radial_t).max(0.0);
            let micro = 0.88 + 0.24 * fbm_3d(Vec3::new(px * 1.8, 0.0, pz * 1.8), 2, seed);
            let py = feather * feather * 0.115 * micro;

            positions.push([px, py, pz]);
            uvs.push([(px + 1.5) / tile, (pz + 1.5) / tile]);
        }
    }

    for r in 0..rings {
        for s in 0..sectors {
            let i0 = (r * cols + s) as u32;
            let i1 = i0 + 1;
            let i2 = ((r + 1) * cols + s) as u32;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i1, i2, i1, i3, i2]);
        }
    }

    finalize_smooth_mesh(positions, uvs, indices)
}

/// Touffe 3D multi-plans incurvés pour taillis givrés (`is_thicket = true`) ou herbes enneigées.
/// Les normales pointent en dôme vers le haut/extérieur pour un éclairage uniforme sans pli noir.
pub(crate) fn build_botanical_tuft_mesh(planes: usize, width: f32, height: f32, arch: f32) -> Mesh {
    let segs_y = 3usize;
    let mut positions = Vec::with_capacity(planes * (segs_y + 1) * 2);
    let mut normals = Vec::with_capacity(planes * (segs_y + 1) * 2);
    let mut uvs = Vec::with_capacity(planes * (segs_y + 1) * 2);
    let mut indices = Vec::with_capacity(planes * segs_y * 6);

    for p in 0..planes {
        let angle = (p as f32 / planes as f32) * PI + (p as f32 * 0.37).sin() * 0.14;
        let dir = Vec3::new(angle.cos(), 0.0, angle.sin());
        let outward = Vec3::new(-angle.sin(), 0.0, angle.cos());
        let tilt_sign = if p % 2 == 0 { 1.0 } else { -1.0 };
        let base_idx = positions.len() as u32;

        for iy in 0..=segs_y {
            let ty = iy as f32 / segs_y as f32;
            let y = ty * height;
            let bend = outward * (tilt_sign * arch * ty * ty * height);
            let half_w = width * 0.5 * (1.0 + ty * 0.14);

            let left = -dir * half_w + Vec3::Y * y + bend;
            let right = dir * half_w + Vec3::Y * y + bend;

            let n_left = (-dir * 0.35 + outward * tilt_sign * 0.25 + Vec3::Y * 0.90).normalize();
            let n_right = (dir * 0.35 + outward * tilt_sign * 0.25 + Vec3::Y * 0.90).normalize();

            positions.push(left.to_array());
            positions.push(right.to_array());
            normals.push(n_left.to_array());
            normals.push(n_right.to_array());
            // v = 1 en bas (racine), v = 0 en haut (pointe givrée)
            uvs.push([0.0, 1.0 - ty]);
            uvs.push([1.0, 1.0 - ty]);
        }

        for iy in 0..segs_y {
            let r0 = base_idx + (iy * 2) as u32;
            let r1 = r0 + 1;
            let r2 = r0 + 2;
            let r3 = r0 + 3;
            indices.extend_from_slice(&[r0, r1, r2, r1, r3, r2]);
        }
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

/// Disque mince légèrement bombé pour plaques de verglas / givre scintillant.
fn build_ice_glaze_quad_mesh(radius: f32) -> Mesh {
    let mut positions = Vec::with_capacity(26);
    let mut normals = Vec::with_capacity(26);
    let mut uvs = Vec::with_capacity(26);
    let mut indices = Vec::with_capacity(72);

    positions.push([0.0, 0.022, 0.0]);
    normals.push([0.0, 1.0, 0.0]);
    uvs.push([0.5, 0.5]);

    let sectors = 24usize;
    for s in 0..=sectors {
        let a = (s as f32 / sectors as f32) * TAU;
        let x = a.cos() * radius;
        let z = a.sin() * radius;
        positions.push([x, 0.006, z]);
        normals.push([0.0, 1.0, 0.0]);
        uvs.push([0.5 + a.cos() * 0.5, 0.5 + a.sin() * 0.5]);
    }

    for s in 1..=sectors {
        indices.extend_from_slice(&[0, (s + 1) as u32, s as u32]);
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

#[derive(Clone, Copy)]
pub(crate) enum PlacementZone {
    /// Plaques de neige : peuvent effleurer les bords des routes mais pas les bâtiments ni la place.
    SnowPatch,
    /// Plaques de verglas : autorisées près des routes, clairières et abords de la place.
    IcePatch,
    /// Végétation & rocailles : uniquement sur les zones enneigées hors routes pavées et bâtiments.
    NaturalFoliage,
}

pub(crate) fn find_valid_scatter_pos(
    rng: &mut impl Rng,
    half_size: f32,
    wall_thickness: f32,
    center_radius: f32,
    road_half_width: f32,
    team_spawn: Vec3,
    team_pad_radius: f32,
    obstacles: &[AabbObstacle],
    anchors: &[Vec2],
    zone: PlacementZone,
    clearance: f32,
) -> Option<Vec2> {
    let limit = (half_size - wall_thickness * 0.5 - clearance - 0.8).max(4.0);
    for _ in 0..28 {
        // Pour la végétation et les rocailles, 55 % des tirages se regroupent naturellement
        // près des sapins, rochers et clairières pour un rendu organique réaliste.
        let candidate = if matches!(zone, PlacementZone::NaturalFoliage)
            && !anchors.is_empty()
            && rng.gen_bool(0.55)
        {
            let anchor = anchors[rng.gen_range(0..anchors.len())];
            let ang = rng.gen_range(0.0..TAU);
            let dist = rng.gen_range(1.6..7.5);
            Vec2::new(anchor.x + ang.cos() * dist, anchor.y + ang.sin() * dist)
        } else {
            Vec2::new(rng.gen_range(-limit..limit), rng.gen_range(-limit..limit))
        };

        if candidate.x.abs() > limit || candidate.y.abs() > limit {
            continue;
        }

        // Évite le pad de respawn joueur
        if candidate.distance(Vec2::new(team_spawn.x, team_spawn.z))
            < team_pad_radius + clearance + 0.9
        {
            continue;
        }

        // Évite le sanctuaire central
        let plaza_margin = match zone {
            PlacementZone::IcePatch => center_radius * 0.65,
            PlacementZone::SnowPatch => center_radius + 0.8,
            PlacementZone::NaturalFoliage => center_radius + 1.4,
        };
        if candidate.x.abs() < plaza_margin && candidate.y.abs() < plaza_margin {
            continue;
        }

        // Évite le coeur des routes pavées pour les buissons/herbes
        if road_half_width > 0.0 {
            let road_excl = match zone {
                PlacementZone::NaturalFoliage => road_half_width + 0.35,
                PlacementZone::SnowPatch => (road_half_width - 1.15).max(1.2),
                PlacementZone::IcePatch => 0.0,
            };
            if road_excl > 0.0
                && (candidate.x.abs() < road_excl || candidate.y.abs() < road_excl)
            {
                continue;
            }
        }

        // Évite l'empreinte au sol de tous les obstacles / bâtiments / caisses
        let probe = Vec3::new(candidate.x, 0.45, candidate.y);
        if obstacles
            .iter()
            .any(|obs| obs.min.y < 1.8 && obs.contains_sphere(probe, clearance))
        {
            continue;
        }

        return Some(candidate);
    }
    None
}

/// Génère aléatoirement tous les éléments naturels HD (plaques de neige, verglas, taillis givrés,
/// touffes d'herbes enneigées et rocailles alpines) sur la carte.
pub fn spawn_random_ground_scatter(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    cache: &mut ProceduralSceneryCache,
    cfg: &GroundScatterConfig,
    half_size: f32,
    wall_thickness: f32,
    center_radius: f32,
    road_half_width: f32,
    team_spawn: Vec3,
    team_pad_radius: f32,
    obstacles: &[AabbObstacle],
    anchors: &[Vec2],
) {
    if cfg.is_empty() {
        return;
    }

    let mut rng = rand::thread_rng();

    // 1. Plaques de neige organiques 3D (3 variantes de silhouettes + matériau PBR fine_snow)
    if cfg.snow_patches > 0 {
        let snow_diff = cache.resolve_texture("procedural:fine_snow_diff", images);
        let snow_nor = cache.resolve_texture("procedural:fine_snow_nor", images);
        let snow_arm = cache.resolve_texture("procedural:fine_snow_arm", images);
        let snow_patch_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.97, 0.99, 1.0),
            base_color_texture: snow_diff,
            normal_map_texture: snow_nor,
            metallic_roughness_texture: snow_arm.clone(),
            occlusion_texture: snow_arm,
            perceptual_roughness: 1.0,
            ..default()
        });
        let patch_meshes: [Handle<Mesh>; 3] = [
            meshes.add(build_organic_snow_patch_mesh(0, 1.6)),
            meshes.add(build_organic_snow_patch_mesh(1, 1.6)),
            meshes.add(build_organic_snow_patch_mesh(2, 1.6)),
        ];

        for _ in 0..cfg.snow_patches {
            let Some(pos) = find_valid_scatter_pos(
                &mut rng,
                half_size,
                wall_thickness,
                center_radius,
                road_half_width,
                team_spawn,
                team_pad_radius,
                obstacles,
                anchors,
                PlacementZone::SnowPatch,
                1.15,
            ) else {
                continue;
            };
            let rx = rng.gen_range(1.15..2.35);
            let rz = rx * rng.gen_range(0.68..1.32);
            let ry = rng.gen_range(0.75..1.55);
            let yaw = rng.gen_range(0.0..TAU);
            let variant = rng.gen_range(0..patch_meshes.len());

            commands.spawn((
                Mesh3d(patch_meshes[variant].clone()),
                MeshMaterial3d(snow_patch_mat.clone()),
                Transform::from_xyz(pos.x, 0.004, pos.y)
                    .with_rotation(Quat::from_rotation_y(yaw))
                    .with_scale(Vec3::new(rx, ry, rz)),
                NotShadowCaster,
                MapEntity,
            ));
        }
    }

    // 2. Plaques de verglas / givre cristallin scintillant
    if cfg.ice_patches > 0 {
        let ice_diff = cache.resolve_texture("procedural:ice_glaze_diff", images);
        let ice_nor = cache.resolve_texture("procedural:ice_glaze_nor", images);
        let ice_patch_mat = materials.add(StandardMaterial {
            base_color: Color::srgba(0.84, 0.95, 1.0, 0.88),
            base_color_texture: ice_diff,
            normal_map_texture: ice_nor,
            perceptual_roughness: 0.13,
            metallic: 0.10,
            reflectance: 0.72,
            alpha_mode: AlphaMode::Blend,
            ..default()
        });
        let ice_mesh = meshes.add(build_ice_glaze_quad_mesh(1.0));

        for _ in 0..cfg.ice_patches {
            let Some(pos) = find_valid_scatter_pos(
                &mut rng,
                half_size,
                wall_thickness,
                center_radius,
                road_half_width,
                team_spawn,
                team_pad_radius,
                obstacles,
                anchors,
                PlacementZone::IcePatch,
                0.95,
            ) else {
                continue;
            };
            let sx = rng.gen_range(0.85..1.95);
            let sz = sx * rng.gen_range(0.72..1.28);
            let yaw = rng.gen_range(0.0..TAU);

            commands.spawn((
                Mesh3d(ice_mesh.clone()),
                MeshMaterial3d(ice_patch_mat.clone()),
                Transform::from_xyz(pos.x, 0.006, pos.y)
                    .with_rotation(Quat::from_rotation_y(yaw))
                    .with_scale(Vec3::new(sx, 1.0, sz)),
                NotShadowCaster,
                MapEntity,
            ));
        }
    }

    // 3. Taillis alpins givrés HD (arbustes ramifiés + petit coussin de neige au pied)
    if cfg.frosted_thickets > 0 {
        let thicket_diff = cache.resolve_texture("procedural:frosted_thicket_diff", images);
        let thicket_nor = cache.resolve_texture("procedural:frosted_thicket_nor", images);
        let thicket_mat = materials.add(StandardMaterial {
            base_color: Color::WHITE,
            base_color_texture: thicket_diff,
            normal_map_texture: thicket_nor,
            perceptual_roughness: 0.72,
            reflectance: 0.35,
            alpha_mode: AlphaMode::Mask(0.38),
            double_sided: true,
            cull_mode: None,
            ..default()
        });
        let thicket_mesh = meshes.add(build_botanical_tuft_mesh(3, 1.35, 1.15, 0.16));

        let snow_diff = cache.resolve_texture("procedural:fine_snow_diff", images);
        let snow_nor = cache.resolve_texture("procedural:fine_snow_nor", images);
        let mound_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.96, 0.98, 1.0),
            base_color_texture: snow_diff,
            normal_map_texture: snow_nor,
            perceptual_roughness: 0.84,
            ..default()
        });
        let mound_mesh = meshes.add(build_organic_snow_patch_mesh(3, 1.2));

        for _ in 0..cfg.frosted_thickets {
            let Some(pos) = find_valid_scatter_pos(
                &mut rng,
                half_size,
                wall_thickness,
                center_radius,
                road_half_width,
                team_spawn,
                team_pad_radius,
                obstacles,
                anchors,
                PlacementZone::NaturalFoliage,
                0.78,
            ) else {
                continue;
            };
            let scale_w = rng.gen_range(0.75..1.42);
            let scale_h = scale_w * rng.gen_range(0.82..1.20);
            let yaw = rng.gen_range(0.0..TAU);

            // Coussin de neige accumulé autour des racines du taillis
            commands.spawn((
                Mesh3d(mound_mesh.clone()),
                MeshMaterial3d(mound_mat.clone()),
                Transform::from_xyz(pos.x, 0.003, pos.y)
                    .with_rotation(Quat::from_rotation_y(yaw))
                    .with_scale(Vec3::new(scale_w * 0.52, scale_h * 0.95, scale_w * 0.52)),
                NotShadowCaster,
                MapEntity,
            ));

            commands.spawn((
                Mesh3d(thicket_mesh.clone()),
                MeshMaterial3d(thicket_mat.clone()),
                Transform::from_xyz(pos.x, -0.02, pos.y)
                    .with_rotation(Quat::from_rotation_y(yaw))
                    .with_scale(Vec3::new(scale_w, scale_h, scale_w)),
                SwayingFoliage {
                    base_yaw: yaw,
                    phase: rng.gen_range(0.0..TAU),
                    sway_amp: rng.gen_range(0.016..0.032),
                    sway_freq: rng.gen_range(1.1..1.9),
                },
                MapEntity,
            ));
        }
    }

    // 4. Touffes d'herbes enneigées HD incurvées (animées par la brise)
    if cfg.snowy_grasses > 0 {
        let grass_diff = cache.resolve_texture("procedural:snowy_grass_diff", images);
        let grass_nor = cache.resolve_texture("procedural:snowy_grass_nor", images);
        let grass_mat = materials.add(StandardMaterial {
            base_color: Color::WHITE,
            base_color_texture: grass_diff,
            normal_map_texture: grass_nor,
            perceptual_roughness: 0.68,
            reflectance: 0.32,
            alpha_mode: AlphaMode::Mask(0.35),
            double_sided: true,
            cull_mode: None,
            ..default()
        });
        let grass_mesh = meshes.add(build_botanical_tuft_mesh(3, 0.86, 0.68, 0.24));

        for _ in 0..cfg.snowy_grasses {
            let Some(pos) = find_valid_scatter_pos(
                &mut rng,
                half_size,
                wall_thickness,
                center_radius,
                road_half_width,
                team_spawn,
                team_pad_radius,
                obstacles,
                anchors,
                PlacementZone::NaturalFoliage,
                0.55,
            ) else {
                continue;
            };
            let sw = rng.gen_range(0.68..1.35);
            let sh = sw * rng.gen_range(0.78..1.25);
            let yaw = rng.gen_range(0.0..TAU);

            commands.spawn((
                Mesh3d(grass_mesh.clone()),
                MeshMaterial3d(grass_mat.clone()),
                Transform::from_xyz(pos.x, -0.015, pos.y)
                    .with_rotation(Quat::from_rotation_y(yaw))
                    .with_scale(Vec3::new(sw, sh, sw)),
                SwayingFoliage {
                    base_yaw: yaw,
                    phase: rng.gen_range(0.0..TAU),
                    sway_amp: rng.gen_range(0.032..0.062),
                    sway_freq: rng.gen_range(1.6..2.7),
                },
                NotShadowCaster,
                MapEntity,
            ));
        }
    }

    // 5. Rocailles alpines gelées à demi ensevelies sous la neige
    if cfg.rocky_outcrops > 0 {
        let rock_diff = cache.resolve_texture("procedural:alpine_granite_diff", images);
        let rock_nor = cache.resolve_texture("procedural:alpine_granite_nor", images);
        let rock_arm = cache.resolve_texture("procedural:alpine_granite_arm", images);
        let rock_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.88, 0.91, 0.96),
            base_color_texture: rock_diff,
            normal_map_texture: rock_nor,
            metallic_roughness_texture: rock_arm.clone(),
            occlusion_texture: rock_arm,
            perceptual_roughness: 1.0,
            ..default()
        });
        let snow_diff = cache.resolve_texture("procedural:fine_snow_diff", images);
        let snow_nor = cache.resolve_texture("procedural:fine_snow_nor", images);
        let snow_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.96, 0.99, 1.0),
            base_color_texture: snow_diff,
            normal_map_texture: snow_nor,
            perceptual_roughness: 0.84,
            ..default()
        });

        let pebble_meshes: [Handle<Mesh>; 2] = [
            meshes.add(build_rock_boulder_mesh(
                Vec3::new(0.62, 0.36, 0.48),
                0.9,
                Vec3::new(3.1, 0.2, 7.4),
            )),
            meshes.add(build_rock_boulder_mesh(
                Vec3::new(0.44, 0.28, 0.54),
                0.9,
                Vec3::new(-9.2, 0.3, 4.1),
            )),
        ];
        let snow_bed_mesh = meshes.add(build_organic_snow_patch_mesh(4, 1.1));

        for _ in 0..cfg.rocky_outcrops {
            let Some(pos) = find_valid_scatter_pos(
                &mut rng,
                half_size,
                wall_thickness,
                center_radius,
                road_half_width,
                team_spawn,
                team_pad_radius,
                obstacles,
                anchors,
                PlacementZone::NaturalFoliage,
                0.70,
            ) else {
                continue;
            };
            let cluster_scale = rng.gen_range(0.75..1.45);
            let yaw = rng.gen_range(0.0..TAU);

            commands.spawn((
                Mesh3d(snow_bed_mesh.clone()),
                MeshMaterial3d(snow_mat.clone()),
                Transform::from_xyz(pos.x, 0.004, pos.y)
                    .with_rotation(Quat::from_rotation_y(yaw))
                    .with_scale(Vec3::new(
                        0.68 * cluster_scale,
                        1.1 * cluster_scale,
                        0.62 * cluster_scale,
                    )),
                NotShadowCaster,
                MapEntity,
            ));

            let stone_count = rng.gen_range(2..=3);
            for k in 0..stone_count {
                let a = yaw + k as f32 * 2.15;
                let offset = if k == 0 {
                    Vec2::ZERO
                } else {
                    Vec2::new(a.cos(), a.sin()) * (0.24 * cluster_scale)
                };
                let s = cluster_scale * if k == 0 { 1.0 } else { rng.gen_range(0.55..0.82) };
                commands.spawn((
                    Mesh3d(pebble_meshes[k % 2].clone()),
                    MeshMaterial3d(rock_mat.clone()),
                    Transform::from_xyz(pos.x + offset.x, 0.09 * s, pos.y + offset.y)
                        .with_rotation(Quat::from_rotation_y(a * 1.3))
                        .with_scale(Vec3::splat(s)),
                    MapEntity,
                ));
            }
        }
    }
}

/// Installe le dôme de ciel atmosphérique HD, met à jour le soleil directionnel et configure la brume.
pub fn apply_map_sky_and_atmosphere(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    cache: &mut ProceduralSceneryCache,
    sky_opt: Option<&SkyConfig>,
    suns: &mut Query<(&mut DirectionalLight, &mut Transform), With<crate::map::SunLight>>,
    cameras: &mut Query<Entity, With<crate::player::PlayerCamera>>,
) {
    if let Some(sky) = sky_opt.filter(|s| s.enabled) {
        let sun_dir = sky.sun_direction();
        for (mut light, mut tf) in suns.iter_mut() {
            light.color = Color::srgb(sky.sun_color[0], sky.sun_color[1], sky.sun_color[2]);
            light.illuminance = sky.sun_illuminance;
            *tf = Transform::from_translation(sun_dir * 60.0).looking_at(Vec3::ZERO, Vec3::Y);
        }

        let sky_tex = cache.get_or_build_sky_texture(sky, images);
        let sky_mesh = meshes.add(build_inverted_skydome_mesh(540.0));
        let sky_mat = materials.add(StandardMaterial {
            base_color: Color::linear_rgb(sky.sky_gain, sky.sky_gain, sky.sky_gain),
            base_color_texture: Some(sky_tex),
            unlit: true,
            fog_enabled: false,
            ..default()
        });
        commands.spawn((
            Mesh3d(sky_mesh),
            MeshMaterial3d(sky_mat),
            Transform::from_xyz(0.0, -8.0, 0.0),
            SkyDome,
            NotShadowCaster,
            NotShadowReceiver,
            MapEntity,
        ));
        if sky.cumulus_coverage > 0.0 {
            let clouds = cache.get_or_build_cumulus_texture(sky, images);
            garden_scenery::spawn_cloud_layer(commands, meshes, materials, clouds, sky.sky_gain);
        }

        for cam_entity in cameras.iter() {
            if sky.fog_enabled {
                commands.entity(cam_entity).insert(DistanceFog {
                    color: Color::srgba(
                        sky.fog_color[0],
                        sky.fog_color[1],
                        sky.fog_color[2],
                        sky.fog_color[3],
                    ),
                    directional_light_color: Color::srgba(
                        sky.fog_sun_color[0],
                        sky.fog_sun_color[1],
                        sky.fog_sun_color[2],
                        sky.fog_sun_color[3],
                    ),
                    directional_light_exponent: 22.0,
                    falloff: FogFalloff::Linear {
                        start: sky.fog_start,
                        end: sky.fog_end,
                    },
                });
            } else {
                commands.entity(cam_entity).remove::<DistanceFog>();
            }
        }
    } else {
        // Restaure l'éclairage solaire par défaut pour les cartes sans [environment.sky] (Rustik)
        for (mut light, mut tf) in suns.iter_mut() {
            light.color = Color::srgb(1.0, 0.97, 0.90);
            light.illuminance = 13_500.0;
            *tf = Transform::from_xyz(24.0, 38.0, 18.0).looking_at(Vec3::ZERO, Vec3::Y);
        }
        for cam_entity in cameras.iter() {
            commands.entity(cam_entity).remove::<DistanceFog>();
        }
    }
}

fn default_true() -> bool {
    true
}
fn default_zenith_color() -> [f32; 3] {
    [0.14, 0.34, 0.70]
}
fn default_mid_sky_color() -> [f32; 3] {
    [0.42, 0.67, 0.93]
}
fn default_horizon_color() -> [f32; 3] {
    [0.78, 0.88, 0.97]
}
fn default_alpenglow_color() -> [f32; 3] {
    [0.98, 0.86, 0.73]
}
fn default_sun_azimuth() -> f32 {
    36.0
}
fn default_sun_elevation() -> f32 {
    27.0
}
fn default_sun_color() -> [f32; 3] {
    [1.0, 0.96, 0.89]
}
fn default_sun_illuminance() -> f32 {
    15_500.0
}
fn default_cirrus_intensity() -> f32 {
    0.72
}
fn default_sky_gain() -> f32 {
    1.0
}
fn default_fog_color() -> [f32; 4] {
    [0.78, 0.88, 0.97, 0.88]
}
fn default_fog_sun_color() -> [f32; 4] {
    [1.0, 0.92, 0.78, 0.55]
}
fn default_fog_start() -> f32 {
    75.0
}
fn default_fog_end() -> f32 {
    275.0
}
