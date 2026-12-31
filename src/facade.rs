//! Façades de maisons : colombages, fenêtres à volets, jardinières et portes.
//! La disposition est tirée au hasard à chaque chargement ; purement visuel, sans collision.

use std::f32::consts::PI;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::mesh::{Indices, PrimitiveTopology};
use rand::Rng;
use serde::{Deserialize, Serialize};

use crate::alpine_scenery::ProceduralSceneryCache;
use crate::garden_scenery::{CardMesh, foliage_material};
use crate::map::MapEntity;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FacadeConfig {
    /// Matériau des poutres, cadres et portes.
    pub material: String,
    /// Colombages (faux pour les bâtiments en pierre).
    #[serde(default)]
    pub framing: bool,
    /// Hauteur du seuil de la porte au-dessus du sol.
    #[serde(default)]
    pub door_base: f32,
}

/// Accumule des pavés orientés dans un unique maillage sans allocations ni calculs de tangentes intermédiaires.
struct Parts {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
    uv_tile: f32,
}

impl Parts {
    fn new(uv_tile: f32) -> Self {
        Self {
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
            uv_tile: uv_tile.max(0.25),
        }
    }

    fn add(&mut self, tf: Transform, size: Vec3) {
        let hx = size.x * 0.5;
        let hy = size.y * 0.5;
        let hz = size.z * 0.5;
        let tile = self.uv_tile;

        // 6 faces CCW vues de l'extérieur, UV box-mappées identiques à `build_box_mapped_cuboid`
        let faces: [(Vec3, [Vec3; 4]); 6] = [
            // +Z
            (Vec3::Z, [Vec3::new(-hx, -hy, hz), Vec3::new(hx, -hy, hz), Vec3::new(hx, hy, hz), Vec3::new(-hx, hy, hz)]),
            // -Z
            (Vec3::NEG_Z, [Vec3::new(hx, -hy, -hz), Vec3::new(-hx, -hy, -hz), Vec3::new(-hx, hy, -hz), Vec3::new(hx, hy, -hz)]),
            // +X
            (Vec3::X, [Vec3::new(hx, -hy, hz), Vec3::new(hx, -hy, -hz), Vec3::new(hx, hy, -hz), Vec3::new(hx, hy, hz)]),
            // -X
            (Vec3::NEG_X, [Vec3::new(-hx, -hy, -hz), Vec3::new(-hx, -hy, hz), Vec3::new(-hx, hy, hz), Vec3::new(-hx, hy, -hz)]),
            // +Y
            (Vec3::Y, [Vec3::new(-hx, hy, hz), Vec3::new(hx, hy, hz), Vec3::new(hx, hy, -hz), Vec3::new(-hx, hy, -hz)]),
            // -Y
            (Vec3::NEG_Y, [Vec3::new(-hx, -hy, -hz), Vec3::new(hx, -hy, -hz), Vec3::new(hx, -hy, hz), Vec3::new(-hx, -hy, hz)]),
        ];

        for (local_n, verts) in faces {
            let base = self.positions.len() as u32;
            let world_n = (tf.rotation * local_n).normalize_or(Vec3::Y).to_array();
            for p in verts {
                let uv = if local_n.y.abs() > 0.5 {
                    [p.x / tile, p.z / tile]
                } else if local_n.x.abs() > 0.5 {
                    [p.z / tile, -p.y / tile]
                } else {
                    [p.x / tile, -p.y / tile]
                };
                self.positions.push(tf.transform_point(p).to_array());
                self.normals.push(world_n);
                self.uvs.push(uv);
            }
            self.indices
                .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }

    fn finish(self) -> Option<Mesh> {
        if self.positions.is_empty() {
            return None;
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
        Some(mesh)
    }
}

pub fn spawn_facade(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    cache: &mut ProceduralSceneryCache,
    cfg: &FacadeConfig,
    beam_material: (Handle<StandardMaterial>, f32),
    center: Vec3,
    size: Vec3,
) {
    let rng = &mut rand::thread_rng();
    let (beam_handle, beam_uv) = beam_material;
    let mut beams = Parts::new(beam_uv);
    let mut dark_wood = Parts::new(beam_uv);
    let mut shutters = Parts::new(1.2);
    let mut lit_glass = Parts::new(1.0);
    let mut dark_glass = Parts::new(1.0);
    let mut flowers = CardMesh::default();

    let floors = (size.y / 2.7).round().max(1.0) as i32;
    let floor_h = size.y / floors as f32;
    // La porte donne sur le côté du bourg : façade la plus tournée vers la place centrale
    let door_face = (0..4)
        .max_by(|a, b| {
            let facing = |k: i32| {
                (Quat::from_rotation_y(k as f32 * PI * 0.5) * Vec3::Z).dot(-center * Vec3::new(1.0, 0.0, 1.0))
            };
            facing(*a).total_cmp(&facing(*b))
        })
        .unwrap_or(0);

    for face in 0..4 {
        let rot = Quat::from_rotation_y(face as f32 * PI * 0.5);
        let (length, depth) = if face % 2 == 0 {
            (size.x, size.z)
        } else {
            (size.z, size.x)
        };
        // Repère local : u le long du mur, v en hauteur, w vers l'extérieur
        let at = |u: f32, v: f32, w: f32, roll: f32| {
            Transform::from_translation(rot * Vec3::new(u, v - size.y * 0.5, depth * 0.5 + w))
                .with_rotation(rot * Quat::from_rotation_z(roll))
        };
        let bays = (length / 2.3).round().max(1.0) as i32;
        let bay_w = length / bays as f32;

        if cfg.framing {
            for i in 0..=bays {
                let u = (-length * 0.5 + i as f32 * bay_w).clamp(-length * 0.5 + 0.08, length * 0.5 - 0.08);
                beams.add(at(u, size.y * 0.5, 0.0, 0.0), Vec3::new(0.24, size.y, 0.16));
            }
            for f in 0..=floors {
                let v = (f as f32 * floor_h).clamp(0.13, size.y - 0.13);
                beams.add(at(0.0, v, 0.0, 0.0), Vec3::new(length + 0.14, 0.24, 0.18));
            }
        }

        for f in 0..floors {
            for b in 0..bays {
                let u = -length * 0.5 + (b as f32 + 0.5) * bay_w;
                let base = f as f32 * floor_h;
                let door_floor = (cfg.door_base / floor_h) as i32;
                if face == door_face && b == bays / 2 && f == door_floor {
                    let v = cfg.door_base;
                    dark_wood.add(at(u, v + 1.05, 0.02, 0.0), Vec3::new(1.15, 2.1, 0.12));
                    for side in [-1.0, 1.0] {
                        beams.add(at(u + side * 0.66, v + 1.1, 0.03, 0.0), Vec3::new(0.18, 2.2, 0.22));
                    }
                    beams.add(at(u, v + 2.2, 0.04, 0.0), Vec3::new(1.65, 0.2, 0.28));
                    continue;
                }

                if face == door_face && f < door_floor.max((cfg.door_base > 0.0) as i32) && !cfg.framing {
                    // Rez-de-chaussée masqué par la terrasse
                    continue;
                }

                let mid = base + floor_h * 0.52;
                let roll = rng.gen_range(0.0..1.0);
                if roll < 0.46 {
                    let (w, h) = (0.86, 1.08);
                    let glass = if rng.gen_bool(0.35) { &mut lit_glass } else { &mut dark_glass };
                    glass.add(at(u, mid, 0.0, 0.0), Vec3::new(w, h, 0.05));
                    for side in [-1.0, 1.0] {
                        beams.add(at(u + side * w * 0.5, mid, 0.02, 0.0), Vec3::new(0.09, h + 0.1, 0.14));
                        beams.add(at(u, mid + side * h * 0.5, 0.02, 0.0), Vec3::new(w + 0.18, 0.10, 0.16));
                        shutters.add(at(u + side * (w * 0.5 + 0.27), mid, 0.03, 0.0), Vec3::new(0.40, h, 0.06));
                    }
                    beams.add(at(u, mid, 0.01, 0.0), Vec3::new(0.05, h, 0.07));
                    beams.add(at(u, mid + 0.12, 0.01, 0.0), Vec3::new(w, 0.05, 0.07));
                    if rng.gen_bool(0.55) {
                        dark_wood.add(at(u, mid - h * 0.5 - 0.14, 0.14, 0.0), Vec3::new(w + 0.1, 0.18, 0.22));
                        for i in 0..9 {
                            let p = at(
                                u + (i as f32 / 8.0 - 0.5) * w,
                                mid - h * 0.5 + rng.gen_range(-0.04..0.08),
                                rng.gen_range(0.12..0.26),
                                0.0,
                            );
                            let facing = rot * Vec3::new(rng.gen_range(-0.6..0.6), 0.5, 1.0);
                            flowers.card(p.translation, facing, facing + Vec3::Y, 0.13, i as f32);
                        }
                    }
                } else if cfg.framing && roll < 0.86 {
                    let (w, h) = (bay_w - 0.24, floor_h - 0.24);
                    let brace = Vec3::new(w.hypot(h) - 0.10, 0.17, 0.10);
                    let angle = h.atan2(w);
                    let cross = rng.gen_bool(0.3);
                    let lean = if b * 2 < bays { 1.0 } else { -1.0 };
                    beams.add(at(u, base + floor_h * 0.5, 0.0, angle * lean), brace);
                    if cross {
                        beams.add(at(u, base + floor_h * 0.5, -0.01, -angle * lean), brace);
                    }
                }
            }
        }
    }

    const SHUTTER_COLORS: [[f32; 3]; 5] = [
        [0.32, 0.44, 0.38],
        [0.50, 0.22, 0.18],
        [0.28, 0.38, 0.50],
        [0.58, 0.46, 0.26],
        [0.40, 0.34, 0.30],
    ];
    let [r, g, b] = SHUTTER_COLORS[rng.gen_range(0..SHUTTER_COLORS.len())];
    let shutter_mat = StandardMaterial {
        base_color: Color::srgb(r, g, b),
        base_color_texture: cache.resolve_texture("procedural:stucco_diff", images),
        perceptual_roughness: 0.8,
        ..default()
    };
    let door_mat = match materials.get(&beam_handle) {
        Some(base) => StandardMaterial {
            base_color: Color::srgb(0.62, 0.46, 0.34),
            ..base.clone()
        },
        None => StandardMaterial::from(Color::srgb(0.30, 0.20, 0.13)),
    };
    let glass = |color: Color, emissive: LinearRgba| StandardMaterial {
        base_color: color,
        emissive,
        perceptual_roughness: 0.12,
        reflectance: 0.7,
        ..default()
    };
    let tf = Transform::from_translation(center);
    let layers = [
        (beams, beam_handle),
        (dark_wood, materials.add(door_mat)),
        (shutters, materials.add(shutter_mat)),
        (
            lit_glass,
            materials.add(glass(Color::srgb(0.95, 0.72, 0.38), LinearRgba::rgb(1.5, 0.75, 0.24))),
        ),
        (
            dark_glass,
            materials.add(glass(Color::srgb(0.13, 0.17, 0.21), LinearRgba::BLACK)),
        ),
    ];
    for (parts, material) in layers {
        if let Some(mesh) = parts.finish() {
            commands.spawn((Mesh3d(meshes.add(mesh)), MeshMaterial3d(material), tf, MapEntity));
        }
    }
    let bloom = [
        Vec3::new(0.92, 0.36, 0.30),
        Vec3::new(0.96, 0.80, 0.42),
        Vec3::new(0.88, 0.60, 0.80),
    ][rng.gen_range(0..3)];
    let bloom = materials.add(foliage_material("blossom_cluster", bloom, cache, images));
    commands.spawn((Mesh3d(meshes.add(flowers.build())), MeshMaterial3d(bloom), tf, MapEntity));
}
