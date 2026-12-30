//! Décor de jardin ensoleillé : nuages volumétriques, textures PBR teintables et éléments
//! aléatoires (arbres en fleurs, lierre, fleurs, collines, pétales et papillons).

use std::f32::consts::{PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::pbr::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;
use bevy::render::mesh::{Indices, PrimitiveTopology};
use rand::Rng;
use serde::{Deserialize, Serialize};

use crate::alpine_scenery::{
    MipKind, PlacementZone, ProceduralSceneryCache, SkyConfig, SwayingFoliage,
    build_botanical_tuft_mesh, build_mipmapped_rgba_image, build_rock_boulder_mesh, fbm_3d,
    finalize_smooth_mesh, find_valid_scatter_pos, hash3, heightfield_to_normal_image, periodic_fbm,
    periodic_ridged_fbm, periodic_value_noise, periodic_voronoi, smoothstep,
};
use crate::map::{AabbObstacle, FallingSnowflake, MapEntity};

/// Quantités d'éléments décoratifs, placés différemment à chaque chargement de la carte.
/// Aucun n'a de collision : la jouabilité reste identique d'une partie à l'autre.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GardenConfig {
    pub grass_tufts: usize,
    pub wildflowers: usize,
    pub shrubs: usize,
    pub pebbles: usize,
    pub wall_vines: usize,
    /// Arbres plantés à l'extérieur des murs.
    pub trees: usize,
    /// Collines lointaines (ajoute aussi la prairie qui entoure l'arène).
    pub hills: usize,
    pub petals: usize,
    pub butterflies: usize,
    pub palette: GardenPalette,
    /// Plaques de mousse et d'herbe rase entre les pavés.
    pub moss_patches: usize,
    pub leaf_litter: usize,
    /// Lierre grimpant sur les façades des maisons.
    pub house_ivy: usize,
    /// Oiseaux tournoyant au-dessus de la carte.
    pub birds: usize,
    /// Sommets de cheminées fumantes `[x, y, z]`.
    pub chimneys: Vec<[f32; 3]>,
    /// Bannières `[x, y, z, orientation en degrés]`, couleurs tirées au hasard.
    pub banners: Vec<[f32; 4]>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GardenPalette {
    #[default]
    Spring,
    Autumn,
}

/// Couche nuageuse dérivant lentement autour du zénith.
#[derive(Component)]
pub struct CloudLayer;

#[derive(Component)]
pub struct Butterfly {
    home: Vec3,
    radius: f32,
    speed: f32,
    phase: f32,
}

#[derive(Component)]
pub struct ButterflyWing {
    side: f32,
    phase: f32,
    rate: f32,
}

#[derive(Component)]
pub struct Bird {
    center: Vec3,
    radius: f32,
    speed: f32,
    phase: f32,
}

#[derive(Component)]
pub struct SmokePuff {
    origin: Vec3,
    phase: f32,
    drift: Vec2,
    /// Mêmes puffs, opacité décroissante : évite de modifier un matériau par image.
    fades: Vec<Handle<StandardMaterial>>,
}

// ============================================================================
// Génération parallèle de textures
// ============================================================================

/// Évalue `f(x, y)` pour chaque pixel, en répartissant les lignes sur les coeurs disponibles.
fn bake_rows<T, F>(width: usize, height: usize, f: F) -> Vec<T>
where
    T: Clone + Default + Send,
    F: Fn(usize, usize) -> T + Sync,
{
    let mut out = vec![T::default(); width * height];
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
    let rows = height.div_ceil(workers * 4).max(1);
    let queue = std::sync::Mutex::new(out.chunks_mut(rows * width).enumerate());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let Some((chunk_idx, chunk)) = queue.lock().unwrap().next() else {
                        break;
                    };
                    for (i, px) in chunk.iter_mut().enumerate() {
                        *px = f(i % width, chunk_idx * rows + i / width);
                    }
                }
            });
        }
    });
    drop(queue);
    out
}

fn to_byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0) as u8
}

#[derive(Clone, Default)]
struct Surface {
    color: Vec3,
    height: f32,
    roughness: f32,
    ao: f32,
}

type PbrSet = (Image, Image, Image);

fn bake_pbr(strength: f32, f: impl Fn(f32, f32) -> Surface + Sync) -> PbrSet {
    const SIZE: usize = 512;
    let px = bake_rows(SIZE, SIZE, |x, y| {
        f(x as f32 / SIZE as f32, y as f32 / SIZE as f32)
    });
    let diff = px
        .iter()
        .flat_map(|s| [to_byte(s.color.x), to_byte(s.color.y), to_byte(s.color.z), 255])
        .collect();
    let arm = px
        .iter()
        .flat_map(|s| [to_byte(s.ao), to_byte(s.roughness), 0, 255])
        .collect();
    let heights: Vec<f32> = px.iter().map(|s| s.height).collect();
    let n = SIZE as u32;
    (
        build_mipmapped_rgba_image(n, n, diff, true, true, true, MipKind::Color),
        heightfield_to_normal_image(&heights, SIZE, strength, true),
        build_mipmapped_rgba_image(n, n, arm, false, true, true, MipKind::Color),
    )
}

/// Appareillage à joints décalés : renvoie `(distance au joint, aléa par bloc)`.
fn running_bond(u: f32, v: f32, cols: i32, rows: i32, seed: u32) -> (f32, f32) {
    let y = v * rows as f32;
    let row = y.floor();
    let x = u * cols as f32 + if row as i32 % 2 == 0 { 0.0 } else { 0.5 };
    let (fx, fy) = (x - x.floor(), y - row);
    // Distances ramenées à la même échelle métrique sur les deux axes
    let dx = fx.min(1.0 - fx) / cols as f32;
    let dy = fy.min(1.0 - fy) / rows as f32;
    let col = (x.floor() as i32).rem_euclid(cols);
    (dx.min(dy), hash3(col, row as i32, 0, seed))
}

/// Textures PBR `procedural:<préfixe>_{diff,nor,arm}` ; teintes neutres à colorer par la carte.
pub fn generate_pbr_set(name: &str) -> Option<(&'static str, PbrSet)> {
    if name.starts_with("painted_brick_") {
        return Some(("painted_brick", bake_pbr(5.0, |u, v| {
            let wobble = (periodic_fbm(u, v, 16, 3, 5003) - 0.5) * 0.006;
            let (edge, id) = running_bond(u, v, 4, 8, 5011);
            let brick = smoothstep(((edge + wobble - 0.004) / 0.012).clamp(0.0, 1.0));
            let grain = periodic_fbm(u, v, 24, 4, 5021);
            let wear = periodic_fbm(u, v, 4, 4, 5039);
            let tone = 0.80 + id * 0.12 + (grain - 0.5) * 0.12 + (wear - 0.5) * 0.18;
            let tone = tone * (0.70 + 0.30 * brick);
            Surface {
                color: Vec3::new(tone * 1.02, tone, tone * 0.98),
                height: brick * 0.75 + grain * 0.22 + id * 0.08,
                roughness: 0.90 - brick * 0.16 + (grain - 0.5) * 0.2,
                ao: 0.55 + 0.45 * brick,
            }
        })));
    }
    if name.starts_with("stucco_") {
        return Some(("stucco", bake_pbr(3.2, |u, v| {
            let warp = periodic_fbm(u, v, 3, 3, 5101) * 0.16;
            let trowel = periodic_ridged_fbm(u + warp, v + warp * 0.6, 5, 4, 5113);
            let grain = periodic_fbm(u, v, 40, 3, 5119);
            let stain = periodic_fbm(u, v, 3, 5, 5147);
            let tone = 0.88 + (trowel - 0.5) * 0.10 + (grain - 0.5) * 0.10 + (stain - 0.5) * 0.26;
            Surface {
                color: Vec3::new(tone * 1.01, tone, tone * 0.985),
                height: trowel * 0.6 + grain * 0.4,
                roughness: 0.74 + (grain - 0.5) * 0.3,
                ao: 0.86 + trowel * 0.14,
            }
        })));
    }
    if name.starts_with("garden_pavers_") {
        return Some(("garden_pavers", bake_pbr(5.0, |u, v| {
            let wobble = (periodic_fbm(u, v, 12, 3, 5203) - 0.5) * 0.012;
            let (edge, id) = running_bond(u, v, 4, 6, 5209);
            let slab = smoothstep(((edge + wobble - 0.001) / 0.010).clamp(0.0, 1.0));
            let grain = periodic_fbm(u, v, 20, 5, 5227);
            let pit = periodic_value_noise(u, v, 90, 90, 5231);
            let tone = 0.70 + id * 0.20 + (grain - 0.5) * 0.30 - (pit - 0.8).max(0.0) * 0.5;
            let stone = Vec3::new(tone * 1.02, tone * 0.97, tone * (0.86 + id * 0.08));
            // Mousse dans les joints
            let moss = Vec3::new(0.30, 0.40, 0.20) * (0.7 + grain * 0.6);
            Surface {
                color: moss.lerp(stone, slab),
                height: slab * 0.8 + grain * 0.3 + id * 0.10,
                roughness: 0.92 - slab * 0.20,
                ao: 0.58 + 0.42 * slab,
            }
        })));
    }
    if name.starts_with("terrazzo_") {
        return Some(("terrazzo", bake_pbr(1.2, |u, v| {
            let (_, big_edge, big) = periodic_voronoi(u, v, 22, 5303);
            let (_, small_edge, small) = periodic_voronoi(u, v, 52, 5309);
            let grain = periodic_fbm(u, v, 24, 3, 5323);
            const CHIPS: [Vec3; 6] = [
                Vec3::new(0.93, 0.56, 0.54),
                Vec3::new(0.45, 0.74, 0.78),
                Vec3::new(0.94, 0.78, 0.44),
                Vec3::new(0.70, 0.62, 0.86),
                Vec3::new(0.62, 0.60, 0.58),
                Vec3::new(0.98, 0.97, 0.94),
            ];
            let mut color = Vec3::splat(0.86 + (grain - 0.5) * 0.12);
            let mut chip = 0.0;
            for (edge, id, keep, gap) in
                [(small_edge, small, 0.45, 0.22), (big_edge, big, 0.42, 0.20)]
            {
                if id < keep {
                    let mask = smoothstep(((edge - gap) / 0.10).clamp(0.0, 1.0));
                    let c = CHIPS[((id / keep * 6.0) as usize).min(5)];
                    color = color.lerp(c * (0.92 + grain * 0.16), mask);
                    chip = mask.max(chip);
                }
            }
            // Joints de dalles : une dalle par répétition de texture
            let joint = u.min(1.0 - u).min(v.min(1.0 - v));
            let slab = smoothstep(((joint - 0.002) / 0.005).clamp(0.0, 1.0));
            Surface {
                color: color * (0.62 + 0.38 * slab),
                height: slab + grain * 0.15,
                roughness: 0.44 - chip * 0.12 + (1.0 - slab) * 0.4,
                ao: 0.7 + 0.3 * slab,
            }
        })));
    }
    if name.starts_with("lawn_") {
        return Some(("lawn", generate_lawn()));
    }
    None
}

/// Gazon vu de dessus : milliers de brins superposés, tuilables sur les deux axes.
fn generate_lawn() -> PbrSet {
    const N: usize = 512;
    const BLADES: i32 = 26_000;
    // (hauteur, teinte) par pixel ; les brins tracés en dernier sont au-dessus
    let mut field = vec![(0.0f32, 0.5f32); N * N];
    for i in 0..BLADES {
        let rnd = |k: i32| hash3(i, k, 5, 5407);
        let level = i as f32 / BLADES as f32;
        let dir = Vec2::from_angle(rnd(0) * TAU);
        let bend = dir.perp() * (rnd(1) - 0.5) * 0.7;
        let root = Vec2::new(rnd(2), rnd(3)) * N as f32;
        let length = 7.0 + rnd(4) * 11.0;
        for step in 0..length as i32 {
            let t = step as f32 / length;
            let p = root + (dir + bend * t) * step as f32;
            for side in 0..if t < 0.6 { 2 } else { 1 } {
                let q = p + dir.perp() * side as f32;
                let x = (q.x.floor() as i32).rem_euclid(N as i32) as usize;
                let y = (q.y.floor() as i32).rem_euclid(N as i32) as usize;
                field[y * N + x] = (0.25 + level * 0.45 + t * 0.30, rnd(5));
            }
        }
    }
    bake_pbr(1.8, |u, v| {
        let (h, hue) = field[(v * N as f32) as usize * N + (u * N as f32) as usize];
        let patch = periodic_fbm(u, v, 4, 4, 5431) - 0.5;
        let green = Vec3::new(0.38, 0.60, 0.22).lerp(Vec3::new(0.62, 0.70, 0.30), hue * hue);
        Surface {
            color: green * (0.48 + h * 0.66 + patch * 0.22),
            height: h,
            roughness: 0.90,
            ao: 0.6 + h * 0.4,
        }
    })
}

// ============================================================================
// Feuillages détourés
// ============================================================================

struct Canvas {
    size: usize,
    px: Vec<[f32; 4]>,
    heights: Vec<f32>,
}

impl Canvas {
    fn new(size: usize, background: Vec3) -> Self {
        Self {
            size,
            // Fond transparent mais coloré : évite les liserés sombres au filtrage
            px: vec![[background.x, background.y, background.z, 0.0]; size * size],
            heights: vec![0.0; size * size],
        }
    }

    /// Ellipse pointue (feuille ou pétale) ; `point` vaut 0 pour une ellipse, 1 pour une feuille.
    fn leaf(&mut self, center: Vec2, half: Vec2, angle: f32, point: f32, color: Vec3) {
        let n = self.size as f32;
        let r = half.max_element() + 2.0 / n;
        let lo = ((center - r) * n).max(Vec2::ZERO);
        let hi = ((center + r) * n).min(Vec2::splat(n - 1.0));
        let axis = Vec2::from_angle(angle);
        for y in lo.y as usize..=hi.y.max(0.0) as usize {
            for x in lo.x as usize..=hi.x.max(0.0) as usize {
                let d = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) / n - center;
                let l = d.dot(axis) / half.x;
                if l.abs() >= 1.0 {
                    continue;
                }
                let w = half.y * (1.0 - l * l).powf(0.5 + point * 0.5);
                let across = d.dot(axis.perp());
                let cover = ((w - across.abs()) * n + 0.5).clamp(0.0, 1.0);
                if cover <= 0.0 {
                    continue;
                }
                let vein = 1.0 - (across.abs() / w.max(1e-4)).min(1.0);
                let shaded = color * (0.84 + 0.12 * vein + 0.10 * l);
                let i = y * self.size + x;
                let p = &mut self.px[i];
                for (c, s) in p.iter_mut().zip(shaded.to_array()) {
                    *c += (s - *c) * cover;
                }
                p[3] = p[3].max(cover);
                self.heights[i] = 0.3 + vein * 0.7;
            }
        }
    }

    /// Brin effilé partant du sol et se courbant vers `tip`.
    fn blade(&mut self, root: Vec2, tip: Vec2, width: f32, from: Vec3, to: Vec3) {
        let steps = 48;
        let bend = Vec2::new((root.x * 0.75) + tip.x * 0.25, (root.y + tip.y) * 0.5);
        let at = |t: f32| root.lerp(bend, t).lerp(bend.lerp(tip, t), t);
        for i in 0..steps {
            let t = i as f32 / steps as f32;
            let (a, b) = (at(t), at(t + 1.0 / steps as f32));
            let half = Vec2::new((b - a).length() * 1.6, width * (1.0 - t * 0.85));
            self.leaf((a + b) * 0.5, half.max(Vec2::splat(0.002)), (b - a).to_angle(), 0.0, from.lerp(to, t));
        }
    }

    fn flower(&mut self, c: Vec2, r: f32, petals: usize, spin: f32, color: Vec3, heart: Vec3) {
        for k in 0..petals {
            let a = spin + k as f32 / petals as f32 * TAU;
            let shade = 0.88 + 0.12 * (k % 2) as f32;
            self.leaf(
                c + Vec2::from_angle(a) * r * 0.55,
                Vec2::new(r * 0.55, r * 0.34),
                a,
                0.1,
                color * shade,
            );
        }
        self.leaf(c, Vec2::splat(r * 0.26), 0.0, 0.0, heart);
    }

    fn finish(self) -> (Image, Image) {
        let bytes = self.px.iter().flat_map(|p| p.map(to_byte)).collect();
        let n = self.size as u32;
        (
            build_mipmapped_rgba_image(n, n, bytes, true, false, false, MipKind::FoliageAlpha),
            heightfield_to_normal_image(&self.heights, self.size, 2.0, false),
        )
    }
}

const FLOWER_COLORS: [Vec3; 5] = [
    Vec3::new(0.98, 0.42, 0.50),
    Vec3::new(1.00, 0.80, 0.24),
    Vec3::new(0.66, 0.50, 0.96),
    Vec3::new(0.98, 0.97, 0.94),
    Vec3::new(0.36, 0.62, 0.98),
];

const AUTUMN_LEAVES: [Vec3; 4] = [
    Vec3::new(0.92, 0.52, 0.18),
    Vec3::new(0.80, 0.30, 0.16),
    Vec3::new(0.95, 0.76, 0.28),
    Vec3::new(0.62, 0.42, 0.22),
];

fn rgba_set(size: usize, pixels: Vec<[f32; 4]>) -> (Image, Image) {
    let bytes = pixels.iter().flat_map(|p| p.map(to_byte)).collect();
    let n = size as u32;
    (
        build_mipmapped_rgba_image(n, n, bytes, true, false, false, MipKind::Color),
        heightfield_to_normal_image(&vec![0.0; size * size], size, 1.0, false),
    )
}

fn generate_smoke_puff() -> (Image, Image) {
    const N: usize = 128;
    let px = bake_rows(N, N, |x, y| {
        let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) / N as f32 * 2.0 - 1.0;
        let billow = fbm_3d(p.extend(0.0) * 2.6, 4, 6401);
        let alpha = smoothstep(((1.0 - p.length()) * 1.3 + (billow - 0.5) * 1.1).clamp(0.0, 1.0));
        let edge = smoothstep(((1.0 - p.length()) * 5.0).clamp(0.0, 1.0));
        let tone = 0.78 + billow * 0.30;
        [tone, tone, tone, alpha * edge]
    });
    rgba_set(N, px)
}

/// Bannière à deux pointes : champ mi-parti, galon doré et losange central.
fn generate_banner(kind: usize) -> Option<(Image, Image)> {
    const N: usize = 256;
    let (left, right) = *[
        (Vec3::new(0.56, 0.10, 0.10), Vec3::new(0.44, 0.07, 0.08)),
        (Vec3::new(0.12, 0.22, 0.44), Vec3::new(0.80, 0.74, 0.60)),
        (Vec3::new(0.14, 0.32, 0.20), Vec3::new(0.10, 0.24, 0.16)),
        (Vec3::new(0.56, 0.10, 0.10), Vec3::new(0.80, 0.74, 0.60)),
    ]
    .get(kind)?;
    let gold = Vec3::new(0.82, 0.62, 0.24);
    let px = bake_rows(N, N, |x, y| {
        let (u, v) = (x as f32 / N as f32, y as f32 / N as f32);
        let side = (u - 0.5).abs();
        let bottom = 0.86 + (side * 2.0) * 0.13;
        let mut color = if u < 0.5 { left } else { right };
        // Coordonnées corrigées du rapport largeur / hauteur de l'étoffe
        let diamond = side * 1.5 + (v - 0.42).abs() * 3.6;
        if side > 0.45 || v < 0.03 || bottom - v < 0.025 || (0.40..0.46).contains(&diamond) || diamond < 0.20 {
            color = gold;
        }
        let weave = periodic_value_noise(u, v, 128, 200, 6421);
        let dirt = periodic_fbm(u, v, 3, 4, 6427);
        let c = color * (0.70 + weave * 0.22 + dirt * 0.28);
        [c.x, c.y, c.z, if v < bottom { 1.0 } else { 0.0 }]
    });
    Some(rgba_set(N, px))
}

/// Textures détourées `procedural:<préfixe>_{diff,nor}`.
pub fn generate_cutout_set(name: &str) -> Option<(String, (Image, Image))> {
    let prefix = name.rsplit_once('_')?.0;
    if prefix == "smoke_puff" {
        return Some((prefix.to_string(), generate_smoke_puff()));
    }
    if let Some(kind) = prefix.strip_prefix("banner") {
        let set = generate_banner(kind.parse().ok()?)?;
        return Some((prefix.to_string(), set));
    }
    let mut seed = 0i32;
    let mut rnd = |lo: f32, hi: f32| {
        seed += 1;
        lo + (hi - lo) * hash3(seed, 17, 3, 6007)
    };
    let green = Vec3::new(0.34, 0.54, 0.18);
    let mut canvas;
    match prefix {
        // Feuillage clair et neutre, teinté par le matériau
        "leaf_cluster" => {
            canvas = Canvas::new(256, Vec3::splat(0.6));
            for i in 0..110 {
                let depth = i as f32 / 110.0;
                let pos = Vec2::from_angle(rnd(0.0, TAU)) * rnd(0.0, 1.0).sqrt() * 0.40;
                let len = rnd(0.055, 0.090);
                let tone = 0.42 + depth * 0.46 + rnd(-0.06, 0.06);
                canvas.leaf(
                    pos + 0.5,
                    Vec2::new(len, len * 0.46),
                    rnd(0.0, TAU),
                    0.8,
                    Vec3::new(tone * 1.02, tone, tone * 0.86),
                );
            }
        }
        "blossom_cluster" => {
            canvas = Canvas::new(256, Vec3::splat(0.85));
            for i in 0..46 {
                let depth = i as f32 / 46.0;
                let pos = Vec2::from_angle(rnd(0.0, TAU)) * rnd(0.0, 1.0).sqrt() * 0.39 + 0.5;
                let tone = 0.68 + depth * 0.30;
                canvas.flower(
                    pos,
                    rnd(0.06, 0.085),
                    5,
                    rnd(0.0, TAU),
                    Vec3::splat(tone),
                    Vec3::new(0.95, 0.72, 0.50) * tone,
                );
            }
        }
        "moss_patch" => {
            canvas = Canvas::new(256, Vec3::new(0.36, 0.44, 0.20));
            for i in 0..2600 {
                let depth = i as f32 / 2600.0;
                let angle = rnd(0.0, TAU);
                let edge = 0.33 + 0.07 * (angle * 3.0 + 0.8).sin() + 0.05 * (angle * 5.0).cos();
                let pos = Vec2::from_angle(angle) * rnd(0.0, 1.0).powf(1.05) * edge * 1.15 + 0.5;
                let hue = rnd(0.0, 1.0);
                let tone = 0.55 + depth * 0.45;
                let color = Vec3::new(0.33, 0.39, 0.18).lerp(Vec3::new(0.55, 0.50, 0.28), hue * hue);
                canvas.leaf(pos, Vec2::new(rnd(0.010, 0.020), 0.0045), rnd(0.0, TAU), 0.3, color * tone);
            }
        }
        "leaf_litter" => {
            canvas = Canvas::new(256, Vec3::new(0.60, 0.36, 0.16));
            for _ in 0..150 {
                let pos = Vec2::from_angle(rnd(0.0, TAU)) * rnd(0.0, 1.0).powf(0.8) * 0.45 + 0.5;
                let color = AUTUMN_LEAVES[(rnd(0.0, 3.999)) as usize] * rnd(0.55, 0.95);
                let len = rnd(0.016, 0.028);
                canvas.leaf(pos, Vec2::new(len, len * 0.55), rnd(0.0, TAU), 0.7, color);
            }
        }
        "meadow_grass" => {
            canvas = Canvas::new(256, green);
            for _ in 0..46 {
                let x = rnd(0.18, 0.82);
                let tip = Vec2::new(x + (x - 0.5) * rnd(0.1, 0.7) + rnd(-0.08, 0.08), rnd(0.10, 0.62));
                let hue = rnd(0.0, 1.0);
                let top = Vec3::new(0.56, 0.72, 0.28).lerp(Vec3::new(0.78, 0.74, 0.40), hue * hue);
                canvas.blade(Vec2::new(x, 1.0), tip, rnd(0.007, 0.012), green * 0.75, top);
            }
        }
        _ => {
            let kind: usize = prefix.strip_prefix("wildflower")?.parse().ok()?;
            let color = *FLOWER_COLORS.get(kind)?;
            canvas = Canvas::new(256, green);
            for _ in 0..16 {
                let x = rnd(0.25, 0.75);
                let tip = Vec2::new(x + rnd(-0.18, 0.18), rnd(0.55, 0.80));
                canvas.blade(Vec2::new(x, 1.0), tip, 0.010, green * 0.75, green * 1.35);
            }
            for i in 0..8 {
                let root = rnd(0.36, 0.64);
                let head = Vec2::new(0.14 + i as f32 * 0.103, rnd(0.12, 0.46));
                canvas.blade(Vec2::new(root, 1.0), head, 0.007, green * 0.8, green * 1.2);
                let heart = if kind == 1 {
                    Vec3::new(0.62, 0.34, 0.12)
                } else {
                    Vec3::new(1.0, 0.82, 0.30)
                };
                canvas.flower(head, rnd(0.058, 0.082), 6 + kind % 3, rnd(0.0, TAU), color, heart);
            }
        }
    }
    Some((prefix.to_string(), canvas.finish()))
}

// ============================================================================
// Cumulus volumétriques
// ============================================================================

const CLOUD_BASE: f32 = 1.0;
const CLOUD_DEPTH: f32 = 0.62;

fn cloud_density(p: Vec3, coverage: f32, octaves: u32) -> f32 {
    let h = (p.y - CLOUD_BASE) / CLOUD_DEPTH;
    if !(0.0..=1.0).contains(&h) {
        return 0.0;
    }
    let mass = fbm_3d(p * Vec3::new(0.85, 0.5, 0.85), 2, 6101);
    let threshold = 0.74 - coverage * 0.42 + h * h * 0.20;
    // Évite le bruit détaillé là où aucun nuage ne peut se former
    if mass * 0.62 + 0.38 * 0.85 < threshold {
        return 0.0;
    }
    let detail = fbm_3d(p * 3.1 + Vec3::new(7.0, 0.0, 3.0), octaves, 6151);
    let base = smoothstep((h / 0.10).min(1.0));
    ((mass * 0.62 + detail * 0.38 - threshold) * 9.0).clamp(0.0, 1.0) * base
}

/// Lance un rayon dans la couche nuageuse et renvoie `(couleur, opacité)`.
fn march_clouds(dir: Vec3, sun: Vec3, sky: &SkyConfig, jitter: f32) -> (Vec3, f32) {
    const STEPS: usize = 34;
    // Rayon rallongé près de l'horizon comme sur une couche courbe
    let slope = (dir.y * dir.y + 0.006).sqrt();
    let near = CLOUD_BASE / slope;
    let step = CLOUD_DEPTH / slope / STEPS as f32;
    let horizontal = Vec3::new(dir.x, 0.0, dir.z);
    let haze = Vec3::from_array(sky.horizon_color);
    let sun_col = Vec3::from_array(sky.sun_color);
    let forward = dir.dot(sun).max(0.0).powi(6);

    let drift = Vec3::new(37.0, 0.0, 53.0) * sky.cloud_seed as f32;

    let mut transmit = 1.0f32;
    let mut light = Vec3::ZERO;
    for i in 0..STEPS {
        let k = i as f32 + 0.15 + jitter * 0.7;
        let p = horizontal * (near + step * k) + Vec3::Y * (CLOUD_BASE + CLOUD_DEPTH * k / STEPS as f32);
        let sample = p + drift;
        let d = cloud_density(sample, sky.cumulus_coverage, 5);
        if d <= 0.0 {
            continue;
        }
        let toward_sun: f32 = (1..=4)
            .map(|s| cloud_density(sample + sun * (s as f32 * 0.075), sky.cumulus_coverage, 3))
            .sum();
        let h = (p.y - CLOUD_BASE) / CLOUD_DEPTH;
        let direct = (-toward_sun * 0.50).exp();
        let ambient = Vec3::new(0.66, 0.73, 0.83).lerp(Vec3::new(0.80, 0.86, 0.95), h);
        let lit = ambient * 0.80 + sun_col * direct * (0.52 + forward * 0.35);
        let absorbed = 1.0 - (-d * step.min(0.12) * 26.0).exp();
        light += lit * absorbed * transmit;
        transmit *= 1.0 - absorbed;
        if transmit < 0.02 {
            break;
        }
    }
    let alpha = 1.0 - transmit;
    if alpha < 1e-3 {
        return (haze, 0.0);
    }
    // Perspective aérienne : les nuages lointains se fondent dans la brume
    let far = smoothstep(((dir.y - 0.03) / 0.22).clamp(0.0, 1.0));
    let color = haze.lerp(light / alpha, 0.35 + 0.65 * far);
    let fade = smoothstep(((dir.y - 0.02) / 0.09).clamp(0.0, 1.0));
    (color, alpha * fade)
}

/// Texture panoramique de l'hémisphère supérieur (v = 0 au zénith, v = 1 à l'horizon).
pub fn generate_cumulus_texture(sky: &SkyConfig) -> Image {
    const W: usize = 3072;
    const H: usize = 768;
    let sun = sky.sun_direction();
    let px = bake_rows(W, H, |x, y| {
        let dir = hemisphere_dir((x as f32 + 0.5) / W as f32, (y as f32 + 0.5) / H as f32);
        let (c, a) = march_clouds(dir, sun, sky, hash3(x as i32, y as i32, 0, 6203));
        [to_byte(c.x), to_byte(c.y), to_byte(c.z), to_byte(a)]
    });
    let bytes = px.into_iter().flatten().collect();
    build_mipmapped_rgba_image(W as u32, H as u32, bytes, true, true, false, MipKind::Color)
}

fn hemisphere_dir(u: f32, v: f32) -> Vec3 {
    let (sin_e, cos_e) = ((1.0 - v) * PI * 0.5).sin_cos();
    let (sin_t, cos_t) = (u * TAU).sin_cos();
    Vec3::new(cos_e * sin_t, sin_e, -cos_e * cos_t)
}

fn build_cloud_dome_mesh(radius: f32) -> Mesh {
    let (sectors, stacks) = (64u32, 16u32);
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    for r in 0..=stacks {
        for s in 0..=sectors {
            let (u, v) = (s as f32 / sectors as f32, r as f32 / stacks as f32);
            positions.push((hemisphere_dir(u, v) * radius).to_array());
            uvs.push([u, v]);
            if r < stacks && s < sectors {
                let a = r * (sectors + 1) + s;
                let b = a + sectors + 1;
                indices.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
    }
    finalize_smooth_mesh(positions, uvs, indices)
}

pub fn spawn_cloud_layer(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    texture: Handle<Image>,
    gain: f32,
) {
    commands.spawn((
        Mesh3d(meshes.add(build_cloud_dome_mesh(520.0))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::linear_rgb(gain, gain, gain),
            base_color_texture: Some(texture),
            unlit: true,
            fog_enabled: false,
            cull_mode: None,
            alpha_mode: AlphaMode::Blend,
            // Trie la couche derrière tous les autres objets transparents
            depth_bias: -1000.0,
            ..default()
        })),
        Transform::from_xyz(0.0, -8.0, 0.0),
        CloudLayer,
        NotShadowCaster,
        NotShadowReceiver,
        MapEntity,
    ));
}

// ============================================================================
// Maillages
// ============================================================================

#[derive(Default)]
pub(crate) struct CardMesh {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

impl CardMesh {
    /// Ajoute une carte de feuillage carrée orientée vers `facing`, éclairée selon `normal`.
    pub(crate) fn card(&mut self, center: Vec3, facing: Vec3, normal: Vec3, half: f32, roll: f32) {
        let rot = Quat::from_rotation_arc(Vec3::Z, facing.normalize_or(Vec3::Z))
            * Quat::from_rotation_z(roll);
        let base = self.positions.len() as u32;
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let p = center + rot * Vec3::new(x * half, y * half, 0.0);
            self.positions.push(p.to_array());
            self.normals.push(normal.normalize_or(Vec3::Y).to_array());
            self.uvs.push([x * 0.5 + 0.5, 0.5 - y * 0.5]);
        }
        self.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    pub(crate) fn build(self) -> Mesh {
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs)
            .with_inserted_indices(Indices::U32(self.indices))
    }
}

fn random_dir(rng: &mut impl Rng) -> Vec3 {
    let y: f32 = rng.gen_range(-1.0..1.0);
    let (s, c) = rng.gen_range(0.0..TAU).sin_cos();
    let r = (1.0 - y * y).sqrt();
    Vec3::new(r * c, y, r * s)
}

/// Couronne de feuillage : cartes réparties sur plusieurs masses arrondies `(centre, rayon)`.
fn build_canopy_mesh(rng: &mut impl Rng, blobs: &[(Vec3, f32)], cards: usize, half: f32) -> Mesh {
    let center = blobs.iter().map(|b| b.0).sum::<Vec3>() / blobs.len() as f32;
    let mut mesh = CardMesh::default();
    for i in 0..cards {
        let (c, r) = blobs[i % blobs.len()];
        let out = random_dir(rng);
        let p = c + out * r * rng.gen_range(0.72..1.02);
        let normal = out * 0.6 + (p - center).normalize_or(Vec3::Y) * 0.6 + Vec3::Y * 0.25;
        mesh.card(
            p,
            out + random_dir(rng) * 0.7,
            normal,
            half * rng.gen_range(0.75..1.25),
            rng.gen_range(0.0..TAU),
        );
    }
    mesh.build()
}

/// Tronc et branches maîtresses reliant le sol aux masses de feuillage.
fn build_trunk_mesh(fork: Vec3, blobs: &[(Vec3, f32)]) -> Mesh {
    const SIDES: u32 = 9;
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    let mut tube = |a: Vec3, b: Vec3, ra: f32, rb: f32| {
        let rot = Quat::from_rotation_arc(Vec3::Y, (b - a).normalize());
        let base = positions.len() as u32;
        for (p, r, v) in [(a, ra, 0.0), (b, rb, (b - a).length() * 0.5)] {
            for s in 0..=SIDES {
                let ang = s as f32 / SIDES as f32 * TAU;
                positions.push((p + rot * Vec3::new(ang.cos() * r, 0.0, ang.sin() * r)).to_array());
                uvs.push([s as f32 / SIDES as f32, v]);
            }
        }
        for s in 0..SIDES {
            let (i, j) = (base + s, base + SIDES + 1 + s);
            indices.extend([i, j, i + 1, i + 1, j, j + 1]);
        }
    };
    tube(Vec3::NEG_Y * 0.3, Vec3::Y * 0.5, 0.42, 0.27);
    // Emboîté dans la souche pour ne laisser aucun jour à la jointure
    tube(Vec3::Y * 0.38, fork, 0.28, 0.20);
    for (c, _) in blobs {
        tube(fork - Vec3::Y * 0.1, *c, 0.14, 0.04);
    }
    finalize_smooth_mesh(positions, uvs, indices)
}

/// Rideau végétal retombant du haut d'un mur ; la face visible regarde vers +Z.
fn build_vine_mesh(rng: &mut impl Rng, cards: usize, half: f32) -> Mesh {
    let mut mesh = CardMesh::default();
    let strands: Vec<(f32, f32)> = (0..7)
        .map(|i| (i as f32 / 3.0 - 1.0 + rng.gen_range(-0.12..0.12), rng.gen_range(0.8..3.0)))
        .collect();
    for i in 0..cards {
        let (x, length) = strands[i % strands.len()];
        let t = rng.gen_range(0.0f32..1.0);
        let p = Vec3::new(
            x * 1.1 + rng.gen_range(-0.26..0.26) * (1.2 - t),
            0.25 - t * length,
            rng.gen_range(0.08..0.24),
        );
        let facing = Vec3::new(rng.gen_range(-0.5..0.5), rng.gen_range(-0.2..0.6), 1.0);
        let normal = Vec3::new(facing.x, 0.45, 1.0);
        mesh.card(p, facing, normal, half * rng.gen_range(0.7..1.2), rng.gen_range(0.0..TAU));
    }
    mesh.build()
}

/// Colline douce de rayon et hauteur unitaires.
fn build_hill_mesh(variant: u32) -> Mesh {
    let (rings, sectors) = (18u32, 48u32);
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    for r in 0..=rings {
        let t = r as f32 / rings as f32;
        for s in 0..=sectors {
            let a = (s % sectors) as f32 / sectors as f32 * TAU;
            let (x, z) = (a.cos() * t, a.sin() * t);
            let relief = fbm_3d(Vec3::new(x * 2.4, variant as f32 * 5.3, z * 2.4), 3, 6301);
            let y = smoothstep(1.0 - t) * (0.55 + relief * 0.75);
            positions.push([x, y, z]);
            uvs.push([x * 7.0, z * 7.0]);
            if r < rings && s < sectors {
                let i = r * (sectors + 1) + s;
                let j = i + sectors + 1;
                indices.extend([i, i + 1, j, i + 1, j + 1, j]);
            }
        }
    }
    finalize_smooth_mesh(positions, uvs, indices)
}

// ============================================================================
// Placement aléatoire
// ============================================================================

pub struct GardenSite<'a> {
    pub half_size: f32,
    pub wall_height: f32,
    pub wall_thickness: f32,
    pub center_radius: f32,
    pub road_half_width: f32,
    pub team_spawn: Vec3,
    pub team_pad_radius: f32,
    pub obstacles: &'a [AabbObstacle],
}

/// Matériau de feuillage détouré, visible des deux côtés.
pub(crate) fn foliage_material(
    name: &str,
    tint: Vec3,
    cache: &mut ProceduralSceneryCache,
    images: &mut Assets<Image>,
) -> StandardMaterial {
    StandardMaterial {
        base_color: Color::srgb(tint.x, tint.y, tint.z),
        base_color_texture: cache.resolve_texture(&format!("procedural:{name}_diff"), images),
        perceptual_roughness: 0.8,
        reflectance: 0.25,
        alpha_mode: AlphaMode::Mask(0.4),
        cull_mode: None,
        ..default()
    }
}

pub fn spawn_garden(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    cache: &mut ProceduralSceneryCache,
    cfg: &GardenConfig,
    site: &GardenSite,
) {
    if *cfg == GardenConfig::default() {
        return;
    }
    let rng = &mut rand::thread_rng();

    let autumn = cfg.palette == GardenPalette::Autumn;
    let mut foliage = |name: &str, spring: Vec3, fall: Vec3| {
        let tint = if autumn { fall } else { spring };
        materials.add(foliage_material(name, tint, cache, images))
    };
    let leaf_green = foliage("leaf_cluster", Vec3::new(0.56, 0.80, 0.34), Vec3::new(0.62, 0.66, 0.30));
    let leaf_deep = foliage("leaf_cluster", Vec3::new(0.40, 0.68, 0.34), Vec3::new(0.38, 0.50, 0.26));
    let leaf_gold = foliage("leaf_cluster", Vec3::new(0.96, 0.80, 0.34), Vec3::new(1.00, 0.76, 0.30));
    let leaf_orange = foliage("leaf_cluster", Vec3::ONE, Vec3::new(1.00, 0.54, 0.24));
    let leaf_rust = foliage("leaf_cluster", Vec3::ONE, Vec3::new(0.86, 0.36, 0.24));
    let blossom_pink = foliage("blossom_cluster", Vec3::new(1.00, 0.66, 0.78), Vec3::new(0.80, 0.42, 0.52));
    let blossom_white = foliage("blossom_cluster", Vec3::new(1.00, 0.95, 0.94), Vec3::new(0.92, 0.88, 0.78));
    let blossom_lilac = foliage("blossom_cluster", Vec3::new(0.80, 0.68, 1.00), Vec3::new(0.64, 0.52, 0.74));
    let blossom_coral = foliage("blossom_cluster", Vec3::new(1.00, 0.58, 0.50), Vec3::new(0.90, 0.46, 0.30));
    let grass_mat = foliage("meadow_grass", Vec3::ONE, Vec3::new(0.92, 0.72, 0.52));
    let flower_mats: Vec<_> = (0..FLOWER_COLORS.len())
        .map(|i| foliage(&format!("wildflower{i}"), Vec3::ONE, Vec3::new(0.90, 0.84, 0.76)))
        .collect();
    let blossoms = [&blossom_pink, &blossom_white, &blossom_lilac, &blossom_coral];

    let ground_spot = |rng: &mut rand::rngs::ThreadRng, clearance: f32| {
        find_valid_scatter_pos(
            rng,
            site.half_size,
            site.wall_thickness,
            site.center_radius,
            site.road_half_width,
            site.team_spawn,
            site.team_pad_radius,
            site.obstacles,
            &[],
            PlacementZone::NaturalFoliage,
            clearance,
        )
    };

    // 1. Herbes hautes et massifs de fleurs, groupés par taches d'une même couleur
    let tuft_mesh = meshes.add(build_botanical_tuft_mesh(3, 0.62, 0.42, 0.22));
    let tuft = |commands: &mut Commands,
                    rng: &mut rand::rngs::ThreadRng,
                    pos: Vec2,
                    mat: &Handle<StandardMaterial>,
                    size: f32| {
        let yaw = rng.gen_range(0.0..TAU);
        commands.spawn((
            Mesh3d(tuft_mesh.clone()),
            MeshMaterial3d(mat.clone()),
            Transform::from_xyz(pos.x, -0.01, pos.y)
                .with_rotation(Quat::from_rotation_y(yaw))
                .with_scale(Vec3::new(size, size * rng.gen_range(0.8..1.25), size)),
            SwayingFoliage {
                base_yaw: yaw,
                phase: rng.gen_range(0.0..TAU),
                sway_amp: rng.gen_range(0.03..0.07),
                sway_freq: rng.gen_range(1.3..2.3),
            },
            NotShadowCaster,
            MapEntity,
        ));
    };
    for _ in 0..cfg.grass_tufts {
        if let Some(pos) = ground_spot(rng, 0.35) {
            let size = rng.gen_range(0.6..1.2);
            tuft(commands, rng, pos, &grass_mat, size);
        }
    }
    let mut planted = 0;
    while planted < cfg.wildflowers {
        let group = rng.gen_range(4..10).min(cfg.wildflowers - planted);
        planted += group;
        let Some(heart) = ground_spot(rng, 1.0) else {
            continue;
        };
        let mat = &flower_mats[rng.gen_range(0..flower_mats.len())];
        for _ in 0..group {
            let offset = Vec2::from_angle(rng.gen_range(0.0..TAU)) * rng.gen_range(0.0..0.95);
            let size = rng.gen_range(0.75..1.25);
            tuft(commands, rng, heart + offset, mat, size);
        }
    }

    // 2. Buissons bas, parfois fleuris
    if cfg.shrubs > 0 {
        let blobs = [
            (Vec3::new(0.0, 0.30, 0.0), 0.36),
            (Vec3::new(0.32, 0.22, 0.10), 0.28),
            (Vec3::new(-0.26, 0.24, -0.16), 0.30),
        ];
        let leaves = meshes.add(build_canopy_mesh(rng, &blobs, 84, 0.20));
        let flowers = meshes.add(build_canopy_mesh(rng, &blobs, 15, 0.12));
        for _ in 0..cfg.shrubs {
            let Some(pos) = ground_spot(rng, 0.75) else {
                continue;
            };
            let tf = Transform::from_xyz(pos.x, 0.0, pos.y)
                .with_rotation(Quat::from_rotation_y(rng.gen_range(0.0..TAU)))
                .with_scale(Vec3::splat(rng.gen_range(0.75..1.25)));
            let leaf = if rng.gen_bool(0.5) { &leaf_green } else { &leaf_deep };
            commands.spawn((Mesh3d(leaves.clone()), MeshMaterial3d(leaf.clone()), tf, MapEntity));
            if rng.gen_bool(0.65) {
                let bloom = blossoms[rng.gen_range(0..blossoms.len())].clone();
                commands.spawn((
                    Mesh3d(flowers.clone()),
                    MeshMaterial3d(bloom),
                    tf.with_scale(tf.scale * 1.06),
                    NotShadowCaster,
                    MapEntity,
                ));
            }
        }
    }

    // 3. Lierre et glycines retombant des murs
    if cfg.wall_vines > 0 {
        let variants: Vec<_> = (0..3)
            .map(|_| {
                (
                    meshes.add(build_vine_mesh(rng, 130, 0.19)),
                    meshes.add(build_vine_mesh(rng, 34, 0.15)),
                )
            })
            .collect();
        let inner = site.half_size - site.wall_thickness * 0.5;
        for i in 0..cfg.wall_vines {
            // Répartition équilibrée sur les quatre murs, position libre le long de chacun
            let yaw = i as f32 * PI * 0.5;
            let along = rng.gen_range(-(inner - 2.5)..inner - 2.5);
            let rot = Quat::from_rotation_y(yaw);
            let tf = Transform::from_translation(
                rot * Vec3::new(along, site.wall_height, -inner),
            )
            .with_rotation(rot)
            .with_scale(Vec3::new(rng.gen_range(0.8..1.7), rng.gen_range(0.75..1.15), 1.0));
            let (leaves, flowers) = &variants[rng.gen_range(0..variants.len())];
            commands.spawn((
                Mesh3d(leaves.clone()),
                MeshMaterial3d(leaf_deep.clone()),
                tf,
                NotShadowCaster,
                MapEntity,
            ));
            if rng.gen_bool(0.7) {
                commands.spawn((
                    Mesh3d(flowers.clone()),
                    MeshMaterial3d(blossoms[rng.gen_range(0..blossoms.len())].clone()),
                    tf.with_translation(tf.translation + rot * Vec3::Z * 0.06),
                    NotShadowCaster,
                    MapEntity,
                ));
            }
        }
    }

    // 4. Arbres derrière les murs
    if cfg.trees > 0 {
        let bark = materials.add(StandardMaterial {
            base_color: Color::srgb(0.78, 0.66, 0.58),
            base_color_texture: cache.resolve_texture("procedural:pine_bark_diff", images),
            normal_map_texture: cache.resolve_texture("procedural:pine_bark_nor", images),
            perceptual_roughness: 0.92,
            ..default()
        });
        let variants: Vec<_> = (0..4)
            .map(|_| {
                let fork = Vec3::new(rng.gen_range(-0.2..0.2), 2.5, rng.gen_range(-0.2..0.2));
                let mut blobs = vec![(Vec3::new(0.0, 5.3, 0.0), 1.7)];
                let count = rng.gen_range(5..8);
                for k in 0..count {
                    let a = (k as f32 + rng.gen_range(-0.3..0.3)) / count as f32 * TAU;
                    let r = rng.gen_range(1.2..1.9);
                    blobs.push((
                        Vec3::new(a.cos() * r, rng.gen_range(3.6..5.0), a.sin() * r),
                        rng.gen_range(1.0..1.5),
                    ));
                }
                (
                    meshes.add(build_trunk_mesh(fork, &blobs)),
                    meshes.add(build_canopy_mesh(rng, &blobs, 420, 0.62)),
                )
            })
            .collect();
        let crowns = if autumn {
            [
                &leaf_green, &leaf_deep, &leaf_gold, &leaf_gold, &leaf_orange, &leaf_orange,
                &leaf_rust, &leaf_rust,
            ]
        } else {
            [
                &leaf_green, &leaf_green, &leaf_deep, &leaf_gold, &blossom_pink, &blossom_pink,
                &blossom_white, &blossom_lilac,
            ]
        };
        for i in 0..cfg.trees {
            let rot = Quat::from_rotation_y(i as f32 * PI * 0.5);
            // Densité décroissante en s'éloignant du mur
            let depth = 4.5 + rng.gen_range(0.0f32..1.0).powi(2) * 42.0;
            let reach = site.half_size + depth;
            let pos = rot * Vec3::new(rng.gen_range(-reach..reach), -0.25, -reach);
            let tf = Transform::from_translation(pos)
                .with_rotation(Quat::from_rotation_y(rng.gen_range(0.0..TAU)))
                .with_scale(Vec3::splat(rng.gen_range(1.0..1.65)));
            let (trunk, crown) = &variants[rng.gen_range(0..variants.len())];
            let leaves = crowns[rng.gen_range(0..crowns.len())];
            commands.spawn((Mesh3d(trunk.clone()), MeshMaterial3d(bark.clone()), tf, MapEntity));
            commands.spawn((Mesh3d(crown.clone()), MeshMaterial3d(leaves.clone()), tf, MapEntity));
        }
    }

    // 5. Prairie et collines à l'horizon
    if cfg.hills > 0 {
        let mut lawn = |color: Color, tile: f32| {
            materials.add(StandardMaterial {
                base_color: color,
                base_color_texture: cache.resolve_texture("procedural:lawn_diff", images),
                perceptual_roughness: 0.95,
                reflectance: 0.2,
                uv_transform: bevy::math::Affine2::from_scale(Vec2::splat(tile)),
                ..default()
            })
        };
        let (meadow, near, far) = if autumn {
            ([1.0, 0.86, 0.60], [1.0, 0.80, 0.52], [0.86, 0.74, 0.54])
        } else {
            ([0.92, 1.0, 0.86], [0.86, 1.0, 0.80], [0.74, 0.92, 0.80])
        };
        let meadow = lawn(Color::srgb_from_array(meadow), 120.0);
        let slopes = [
            lawn(Color::srgb_from_array(near), 1.0),
            lawn(Color::srgb_from_array(far), 1.0),
        ];
        commands.spawn((
            Mesh3d(meshes.add(Plane3d::new(Vec3::Y, Vec2::splat(500.0)))),
            MeshMaterial3d(meadow),
            Transform::from_xyz(0.0, -0.25, 0.0),
            NotShadowCaster,
            MapEntity,
        ));
        let variants: Vec<_> = (0..3).map(|v| meshes.add(build_hill_mesh(v))).collect();
        for i in 0..cfg.hills {
            let a = (i as f32 + rng.gen_range(-0.35..0.35)) / cfg.hills as f32 * TAU;
            let dist = rng.gen_range(190.0..330.0);
            let radius = rng.gen_range(75.0..125.0);
            commands.spawn((
                Mesh3d(variants[i % variants.len()].clone()),
                MeshMaterial3d(slopes[i % slopes.len()].clone()),
                Transform::from_xyz(a.cos() * dist, -0.6, a.sin() * dist)
                    .with_rotation(Quat::from_rotation_y(rng.gen_range(0.0..TAU)))
                    .with_scale(Vec3::new(radius, dist * rng.gen_range(0.10..0.19), radius)),
                NotShadowCaster,
                MapEntity,
            ));
        }
    }

    // 6. Petits galets
    if cfg.pebbles > 0 {
        let stone = materials.add(StandardMaterial {
            base_color: if autumn {
                Color::srgb(0.58, 0.53, 0.46)
            } else {
                Color::srgb(0.93, 0.89, 0.82)
            },
            base_color_texture: cache.resolve_texture("procedural:stucco_diff", images),
            normal_map_texture: cache.resolve_texture("procedural:stucco_nor", images),
            perceptual_roughness: 0.85,
            ..default()
        });
        let mesh = meshes.add(build_rock_boulder_mesh(
            Vec3::new(0.34, 0.20, 0.27),
            0.6,
            Vec3::new(2.3, 0.1, 5.1),
        ));
        for _ in 0..cfg.pebbles {
            let Some(pos) = ground_spot(rng, 0.4) else {
                continue;
            };
            commands.spawn((
                Mesh3d(mesh.clone()),
                MeshMaterial3d(stone.clone()),
                Transform::from_xyz(pos.x, 0.03, pos.y)
                    .with_rotation(Quat::from_rotation_y(rng.gen_range(0.0..TAU)))
                    .with_scale(Vec3::splat(rng.gen_range(0.5..1.4))),
                MapEntity,
            ));
        }
    }

    // 7. Pétales portés par la brise
    if cfg.petals > 0 {
        let mesh = meshes.add(Mesh::from(Ellipse::new(0.055, 0.034)));
        let colors = if autumn {
            [AUTUMN_LEAVES[0], AUTUMN_LEAVES[2]]
        } else {
            [Vec3::new(1.0, 0.72, 0.82), Vec3::new(1.0, 0.94, 0.95)]
        };
        let mats = colors.map(|c| {
            materials.add(StandardMaterial {
                base_color: Color::srgb(c.x, c.y, c.z),
                perceptual_roughness: 0.7,
                cull_mode: None,
                ..default()
            })
        });
        let span = site.half_size * 0.96;
        let top_y = 13.0;
        for i in 0..cfg.petals {
            let (base_x, base_z) = (rng.gen_range(-span..span), rng.gen_range(-span..span));
            commands.spawn((
                Mesh3d(mesh.clone()),
                MeshMaterial3d(mats[i % 2].clone()),
                Transform::from_xyz(base_x, rng.gen_range(0.2..top_y), base_z)
                    .with_scale(Vec3::splat(rng.gen_range(0.8..1.5))),
                FallingSnowflake {
                    fall_speed: rng.gen_range(0.35..0.8),
                    sway_amp: rng.gen_range(0.8..2.2),
                    sway_freq: rng.gen_range(0.4..0.9),
                    phase: rng.gen_range(0.0..TAU),
                    base_x,
                    base_z,
                    top_y,
                    tumble: rng.gen_range(0.8..2.4),
                },
                NotShadowCaster,
                MapEntity,
            ));
        }
    }

    // 8. Papillons
    if cfg.butterflies > 0 {
        // Aile accrochée au corps par son bord x = 0
        let lobe = |w: f32, h: f32, x: f32, y: f32, tilt: f32| {
            Mesh::from(Ellipse::new(w, h))
                .rotated_by(Quat::from_rotation_z(tilt))
                .translated_by(Vec3::new(x, y, 0.0))
        };
        let mut wing = lobe(0.034, 0.058, 0.040, 0.034, -0.75);
        let _ = wing.merge(&lobe(0.028, 0.038, 0.030, -0.026, 0.6));
        let wing = meshes.add(wing.rotated_by(Quat::from_rotation_x(-PI * 0.5)));
        let body = meshes.add(
            Mesh::from(Capsule3d::new(0.006, 0.06)).rotated_by(Quat::from_rotation_x(PI * 0.5)),
        );
        let body_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.16, 0.12, 0.12),
            ..default()
        });
        let mats: Vec<_> = FLOWER_COLORS
            .iter()
            .map(|c| {
                materials.add(StandardMaterial {
                    base_color: Color::srgb(c.x, c.y, c.z),
                    emissive: LinearRgba::rgb(c.x * 0.12, c.y * 0.12, c.z * 0.12),
                    cull_mode: None,
                    ..default()
                })
            })
            .collect();
        for i in 0..cfg.butterflies {
            let Some(pos) = ground_spot(rng, 1.2) else {
                continue;
            };
            let phase = rng.gen_range(0.0..TAU);
            let home = Vec3::new(pos.x, rng.gen_range(0.8..1.8), pos.y);
            commands
                .spawn((
                    Transform::from_translation(home),
                    Visibility::default(),
                    Butterfly {
                        home,
                        radius: rng.gen_range(0.8..2.2),
                        speed: rng.gen_range(0.35..0.7),
                        phase,
                    },
                    MapEntity,
                ))
                .with_children(|parent| {
                    parent.spawn((
                        Mesh3d(body.clone()),
                        MeshMaterial3d(body_mat.clone()),
                        NotShadowCaster,
                    ));
                    for side in [1.0, -1.0] {
                        parent.spawn((
                            Mesh3d(wing.clone()),
                            MeshMaterial3d(mats[i % mats.len()].clone()),
                            Transform::default(),
                            ButterflyWing { side, phase, rate: 17.0 },
                            NotShadowCaster,
                        ));
                    }
                });
        }
    }

    // 9. Mousse entre les pavés et tapis de feuilles mortes
    let patch_mesh = meshes.add(Plane3d::new(Vec3::Y, Vec2::ONE));
    for (count, name, tint, sizes) in [
        (cfg.moss_patches, "moss_patch", Vec3::new(0.88, 0.90, 0.78), 0.9..2.6),
        (cfg.leaf_litter, "leaf_litter", Vec3::ONE, 0.8..1.8),
    ] {
        if count == 0 {
            continue;
        }
        let material = materials.add(foliage_material(name, tint, cache, images));
        for i in 0..count {
            // Autorisé sur les chaussées : seuls les bâtiments sont évités
            let Some(pos) = find_valid_scatter_pos(
                rng,
                site.half_size,
                site.wall_thickness,
                0.0,
                0.0,
                site.team_spawn,
                site.team_pad_radius,
                site.obstacles,
                &[],
                PlacementZone::NaturalFoliage,
                0.7,
            ) else {
                continue;
            };
            let size = rng.gen_range(sizes.clone());
            // Hauteurs légèrement décalées : pas de scintillement là où deux plaques se croisent
            let y = 0.006 + (i % 12) as f32 * 0.0012;
            commands.spawn((
                Mesh3d(patch_mesh.clone()),
                MeshMaterial3d(material.clone()),
                Transform::from_xyz(pos.x, y, pos.y)
                    .with_rotation(Quat::from_rotation_y(rng.gen_range(0.0..TAU)))
                    .with_scale(Vec3::new(size, 1.0, size * rng.gen_range(0.6..1.0))),
                NotShadowCaster,
                MapEntity,
            ));
        }
    }

    // 10. Lierre sur les maisons (volumes larges et peu élevés, hors tours rondes et donjon)
    let houses: Vec<&AabbObstacle> = site
        .obstacles
        .iter()
        .filter(|o| {
            let size = o.max - o.min;
            size.x.min(size.z) > 7.0 && (4.0..8.0).contains(&size.y)
        })
        .collect();
    if cfg.house_ivy > 0 && !houses.is_empty() {
        let variants: Vec<_> = (0..3)
            .map(|_| meshes.add(build_vine_mesh(rng, 150, 0.19)))
            .collect();
        let tints = if autumn {
            [&leaf_deep, &leaf_rust, &leaf_green]
        } else {
            [&leaf_deep, &leaf_green, &leaf_deep]
        };
        for i in 0..cfg.house_ivy {
            let house = houses[rng.gen_range(0..houses.len())];
            let size = house.max - house.min;
            let face = rng.gen_range(0..4);
            let rot = Quat::from_rotation_y(face as f32 * PI * 0.5);
            let (length, depth) = if face % 2 == 0 { (size.x, size.z) } else { (size.z, size.x) };
            // Près d'un angle, pour laisser la porte dégagée
            let side = if rng.gen_bool(0.5) { 1.0 } else { -1.0 };
            let u = side * (length * 0.5 - rng.gen_range(0.9..1.8));
            let base = (house.min + house.max) * 0.5;
            let pos = base + rot * Vec3::new(u, 0.0, depth * 0.5 + 0.04) + Vec3::Y * (size.y * 0.5 - 0.3);
            commands.spawn((
                Mesh3d(variants[i % variants.len()].clone()),
                MeshMaterial3d(tints[i % tints.len()].clone()),
                Transform::from_translation(pos)
                    .with_rotation(rot)
                    .with_scale(Vec3::new(rng.gen_range(0.6..1.0), size.y / 3.4, 1.0)),
                NotShadowCaster,
                MapEntity,
            ));
        }
    }

    // 11. Oiseaux
    if cfg.birds > 0 {
        let mut wing = CardlessWing::default();
        wing.quad([[0.0, -0.13], [0.0, 0.13], [0.42, 0.10], [0.42, -0.07]]);
        wing.quad([[0.42, -0.07], [0.42, 0.10], [0.92, -0.02], [0.92, -0.08]]);
        let wing = meshes.add(wing.build());
        let body = meshes.add(
            Mesh::from(Capsule3d::new(0.07, 0.34)).rotated_by(Quat::from_rotation_x(PI * 0.5)),
        );
        let feathers = materials.add(StandardMaterial {
            base_color: Color::srgb(0.12, 0.11, 0.12),
            cull_mode: None,
            ..default()
        });
        for i in 0..cfg.birds {
            // Petits vols de quatre oiseaux partageant le même centre
            let flock = (i / 4) as f32;
            let phase = flock * 2.1 + rng.gen_range(0.0..0.7);
            let center = Vec3::new((flock * 2.4).sin() * 22.0, 21.0 + flock * 4.0, (flock * 1.7).cos() * 22.0);
            commands
                .spawn((
                    Transform::from_translation(center),
                    Visibility::default(),
                    Bird {
                        center: center + Vec3::Y * rng.gen_range(-1.5..1.5),
                        radius: 24.0 + flock * 5.0 + rng.gen_range(-3.0..3.0),
                        speed: 0.20,
                        phase,
                    },
                    MapEntity,
                ))
                .with_children(|parent| {
                    parent.spawn((Mesh3d(body.clone()), MeshMaterial3d(feathers.clone()), NotShadowCaster));
                    for side in [1.0, -1.0] {
                        parent.spawn((
                            Mesh3d(wing.clone()),
                            MeshMaterial3d(feathers.clone()),
                            Transform::default(),
                            ButterflyWing { side, phase: phase * 7.0, rate: 6.5 },
                            NotShadowCaster,
                        ));
                    }
                });
        }
    }

    // 12. Fumée des cheminées
    if !cfg.chimneys.is_empty() {
        let puff = meshes.add(Rectangle::new(2.0, 2.0));
        let texture = cache.resolve_texture("procedural:smoke_puff_diff", images);
        let fades: Vec<_> = (0..10)
            .map(|i| {
                materials.add(StandardMaterial {
                    base_color: Color::srgba(0.80, 0.78, 0.76, 0.42 * (1.0 - i as f32 / 10.0)),
                    base_color_texture: texture.clone(),
                    unlit: true,
                    alpha_mode: AlphaMode::Blend,
                    cull_mode: None,
                    ..default()
                })
            })
            .collect();
        const PUFFS: usize = 14;
        for top in &cfg.chimneys {
            for i in 0..PUFFS {
                commands.spawn((
                    Mesh3d(puff.clone()),
                    MeshMaterial3d(fades[0].clone()),
                    Transform::from_translation(Vec3::from_array(*top)).with_scale(Vec3::ZERO),
                    SmokePuff {
                        origin: Vec3::from_array(*top),
                        phase: i as f32 / PUFFS as f32,
                        drift: Vec2::new(rng.gen_range(2.2..3.4), rng.gen_range(-0.7..0.7)),
                        fades: fades.clone(),
                    },
                    NotShadowCaster,
                    MapEntity,
                ));
            }
        }
    }

    // 13. Bannières héraldiques
    if !cfg.banners.is_empty() {
        let mesh = meshes.add(build_banner_mesh());
        let mats: Vec<_> = (0..4)
            .map(|i| {
                materials.add(StandardMaterial {
                    base_color_texture: cache
                        .resolve_texture(&format!("procedural:banner{i}_diff"), images),
                    perceptual_roughness: 0.9,
                    reflectance: 0.15,
                    alpha_mode: AlphaMode::Mask(0.5),
                    double_sided: true,
                    cull_mode: None,
                    ..default()
                })
            })
            .collect();
        for b in &cfg.banners {
            let yaw = b[3].to_radians();
            commands.spawn((
                Mesh3d(mesh.clone()),
                MeshMaterial3d(mats[rng.gen_range(0..mats.len())].clone()),
                Transform::from_xyz(b[0], b[1], b[2]).with_rotation(Quat::from_rotation_y(yaw)),
                SwayingFoliage {
                    base_yaw: yaw,
                    phase: rng.gen_range(0.0..TAU),
                    sway_amp: 0.018,
                    sway_freq: rng.gen_range(0.8..1.3),
                },
                MapEntity,
            ));
        }
    }
}

/// Étoffe suspendue par le haut (origine), plissée vers l'avant (+Z).
fn build_banner_mesh() -> Mesh {
    const COLS: u32 = 8;
    const ROWS: u32 = 14;
    let (mut positions, mut uvs, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for r in 0..=ROWS {
        for c in 0..=COLS {
            let (u, v) = (c as f32 / COLS as f32, r as f32 / ROWS as f32);
            let fold = (u * TAU * 1.5 + v * 2.0).sin() * 0.05 * (0.3 + v);
            positions.push([(u - 0.5) * 1.5, -v * 3.6, 0.20 + fold + v * v * 0.08]);
            uvs.push([u, v]);
            if r < ROWS && c < COLS {
                let i = r * (COLS + 1) + c;
                let j = i + COLS + 1;
                indices.extend([i, j, i + 1, i + 1, j, j + 1]);
            }
        }
    }
    finalize_smooth_mesh(positions, uvs, indices)
}

/// Aile d'oiseau plate dans le plan XZ, coordonnées `[x, z]`.
#[derive(Default)]
struct CardlessWing {
    positions: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

impl CardlessWing {
    fn quad(&mut self, corners: [[f32; 2]; 4]) {
        let base = self.positions.len() as u32;
        self.positions.extend(corners.map(|[x, z]| [x, 0.0, -z]));
        self.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    fn build(self) -> Mesh {
        let uvs = vec![[0.0, 0.0]; self.positions.len()];
        finalize_smooth_mesh(self.positions, uvs, self.indices)
    }
}

pub fn animate_village(
    time: Res<Time>,
    camera: Query<&GlobalTransform, With<crate::player::PlayerCamera>>,
    mut birds: Query<(&mut Transform, &Bird), Without<SmokePuff>>,
    mut puffs: Query<(&mut Transform, &mut MeshMaterial3d<StandardMaterial>, &SmokePuff)>,
) {
    let t = time.elapsed_secs();
    for (mut tf, b) in &mut birds {
        let a = t * b.speed + b.phase;
        let bob = (a * 3.0).sin() * 1.2;
        tf.translation = b.center + Vec3::new(a.cos() * b.radius, bob, a.sin() * b.radius);
        tf.rotation = Quat::from_rotation_y(PI - a) * Quat::from_rotation_z(-0.25);
    }
    let facing = camera.iter().next().map(|c| c.rotation());
    for (mut tf, mut material, p) in &mut puffs {
        let age = (t * 0.085 + p.phase).fract();
        let wind = p.drift * age * age * 2.0;
        tf.translation = p.origin + Vec3::new(wind.x, age * 7.0, wind.y);
        tf.scale = Vec3::splat(0.35 + age * 1.5);
        tf.rotation = facing.unwrap_or_default() * Quat::from_rotation_z(p.phase * TAU + age);
        let fade = &p.fades[((age * p.fades.len() as f32) as usize).min(p.fades.len() - 1)];
        if material.0 != *fade {
            material.0 = fade.clone();
        }
    }
}

pub fn animate_garden(
    time: Res<Time>,
    mut clouds: Query<&mut Transform, (With<CloudLayer>, Without<Butterfly>, Without<ButterflyWing>)>,
    mut butterflies: Query<(&mut Transform, &Butterfly), Without<ButterflyWing>>,
    mut wings: Query<(&mut Transform, &ButterflyWing)>,
) {
    let t = time.elapsed_secs();
    for mut tf in &mut clouds {
        tf.rotation = Quat::from_rotation_y(t * 0.0016);
    }
    for (mut tf, b) in &mut butterflies {
        let at = |t: f32| {
            let a = t * b.speed + b.phase;
            b.home
                + Vec3::new(
                    (a.sin() + (a * 2.3).sin() * 0.35) * b.radius,
                    (a * 3.1).sin() * 0.22 + (a * 7.0).sin() * 0.06,
                    ((a * 1.3).cos() + (a * 2.9).cos() * 0.3) * b.radius,
                )
        };
        let (now, next) = (at(t), at(t + 0.08));
        let heading = (next - now) * Vec3::new(1.0, 0.0, 1.0);
        tf.translation = now;
        if let Ok(dir) = Dir3::new(heading) {
            tf.look_to(dir, Vec3::Y);
        }
    }
    for (mut tf, w) in &mut wings {
        let flap = 0.35 + (t * w.rate + w.phase).sin() * 0.85;
        // L'aile gauche est l'image miroir de l'aile droite
        tf.scale.x = w.side;
        tf.rotation = Quat::from_rotation_z(flap * w.side);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::{MapDefinition, spawn_map_environment};

    #[test]
    fn cour_chromatique_textures_resolve() {
        let env = MapDefinition::builtin_cour_chromatique().environment;
        let mut images = Assets::<Image>::default();
        let mut cache = ProceduralSceneryCache::default();
        for (name, mat) in &env.materials {
            for key in [&mat.base_color_texture, &mat.normal_map_texture, &mat.arm_texture] {
                let key = key.as_deref().expect("triplet PBR complet");
                assert!(cache.resolve_texture(key, &mut images).is_some(), "{name}: {key}");
            }
        }
        let known = |m: &Option<String>| m.as_ref().is_none_or(|m| env.materials.contains_key(m));
        assert!(env.obstacles.iter().all(|o| known(&o.material) && known(&o.trim_material)));
        for key in ["leaf_cluster", "blossom_cluster", "meadow_grass", "wildflower4"] {
            let key = format!("procedural:{key}_diff");
            assert!(cache.resolve_texture(&key, &mut images).is_some(), "{key}");
        }
        assert!(cache.resolve_texture("procedural:wildflower9_diff", &mut images).is_none());
    }

    #[test]
    fn cumulus_leave_blue_sky_and_fade_at_horizon() {
        let env = MapDefinition::builtin_cour_chromatique().environment;
        let sky = env.sky.expect("ciel défini");
        let sun = sky.sun_direction();
        let alphas: Vec<f32> = (0..600)
            .map(|i| {
                let dir = hemisphere_dir((i % 40) as f32 / 40.0, (i / 40) as f32 / 18.0);
                march_clouds(dir, sun, &sky, 0.5).1
            })
            .collect();
        let cover = alphas.iter().filter(|a| **a > 0.5).count() as f32 / alphas.len() as f32;
        assert!((0.1..0.7).contains(&cover), "couverture nuageuse : {cover}");
        assert!(march_clouds(hemisphere_dir(0.3, 1.0), sun, &sky, 0.5).1 < 0.01);
    }

    #[test]
    fn garden_adds_no_collider() {
        let map = MapDefinition::builtin_cour_chromatique();
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Scene>();
        let assets = app.world().resource::<AssetServer>().clone();
        let mut meshes = Assets::<Mesh>::default();
        let arena = spawn_map_environment(
            &mut app.world_mut().commands(),
            &mut meshes,
            &mut Assets::default(),
            &mut Assets::default(),
            &mut ProceduralSceneryCache::default(),
            &assets,
            &map,
        );
        app.world_mut().flush();
        assert_eq!(arena.obstacles.len(), map.environment.obstacles.len());
        let world = app.world_mut();
        assert!(world.query::<&Butterfly>().iter(world).count() > 0);
        assert!(world.query::<&SwayingFoliage>().iter(world).count() > 300);
    }
}
