use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::image::{
    ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor,
};
use bevy::prelude::*;
use bevy::render::mesh::{Indices, PrimitiveTopology};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::weapon::{
    OperatorLeftHand, OperatorRightHand, OperatorTriggerFinger, ResolvedHandsGrip,
};

/// Segment d'avant-bras articulé dynamiquement entre le poignet et le coude (cinématique inverse 2 os).
#[derive(Component, Debug, Clone, Copy)]
pub struct OperatorForearm {
    /// `true` = bras droit, `false` = bras gauche.
    pub is_right: bool,
}

/// Segment de bras supérieur articulé dynamiquement entre le coude et l'épaule du tireur.
#[derive(Component, Debug, Clone, Copy)]
pub struct OperatorUpperArm {
    /// `true` = bras droit, `false` = bras gauche.
    pub is_right: bool,
}

/// Éclairage rasant dédié au viewmodel FPS pour révéler le relief PBR (normales, métal, grain de peau)
/// même lorsque le joueur tourne le dos au soleil directionnel de l'arène.
#[derive(Component)]
pub struct ViewmodelRimLight;

/// Maillage 3D volumétrique de flamme de bouche (étoile de gaz à travers le cache-flamme).
#[derive(Component)]
pub struct MuzzleFlashMesh {
    pub timer: f32,
    pub duration: f32,
    pub base_scale: f32,
}

/// Douille en laiton 5.56x45mm éjectée en temps réel par la fenêtre d'éjection lors du tir.
#[derive(Component)]
pub struct EjectedBrassCasing {
    pub velocity: Vec3,
    pub angular_velocity: Vec3,
    pub age: f32,
    pub lifetime: f32,
}

/// Sous-ensemble mobile du Fusil Chromatique (`Group` dans `whimsical_blaster.glb`) reculant au tir.
#[derive(Component)]
pub struct WeaponPartReciprocatingGroup {
    pub rest_pos: Vec3,
}

/// Marqueur indiquant que le matériau PBR amélioré a été appliqué sur une primitive d'arme chargée.
#[derive(Component)]
pub struct WeaponPbrUpgraded;

/// Position locale de l'articulation du poignet dans le repère de `OperatorRightHand`.
pub fn right_wrist_local_anchor(grip_hw: f32) -> Vec3 {
    Vec3::new(grip_hw + 0.025, 0.002, 0.048)
}

/// Position locale de l'articulation du poignet dans le repère de `OperatorLeftHand`.
pub fn left_wrist_local_anchor(forend_hw: f32) -> Vec3 {
    Vec3::new(-forend_hw - 0.030, -0.015, 0.052)
}

/// Résout analytiquement la position 3D du coude `E` pour une chaîne humaine à 2 segments
/// (`shoulder -> elbow -> wrist`) avec vecteur pôle anatomique orientant le coude vers le bas et l'extérieur.
pub fn solve_two_bone_arm_ik(
    shoulder: Vec3,
    wrist: Vec3,
    upper_len: f32,
    forearm_len: f32,
    pole_dir: Vec3,
) -> Vec3 {
    let sw = wrist - shoulder;
    let dist = sw.length();
    if dist < 1e-4 {
        return shoulder + pole_dir.normalize_or_zero() * upper_len;
    }
    let dir = sw / dist;
    let min_d = (upper_len - forearm_len).abs() + 0.015;
    let max_d = (upper_len + forearm_len - 0.008).max(min_d + 0.01);
    let clamped_d = dist.clamp(min_d, max_d);

    // Loi des cosinus au départ de l'épaule : cos(alpha) = (L1² + d² - L2²) / (2 * L1 * d)
    let cos_alpha = ((upper_len * upper_len + clamped_d * clamped_d - forearm_len * forearm_len)
        / (2.0 * upper_len * clamped_d))
        .clamp(-1.0, 1.0);
    let sin_alpha = (1.0 - cos_alpha * cos_alpha).max(0.0).sqrt();

    let mut bend_dir = pole_dir - dir * pole_dir.dot(dir);
    if bend_dir.length_squared() < 1e-5 {
        bend_dir = Vec3::NEG_Y - dir * Vec3::NEG_Y.dot(dir);
    }
    let bend_dir = bend_dir.normalize_or_zero();

    shoulder + dir * (upper_len * cos_alpha) + bend_dir * (upper_len * sin_alpha)
}

/// Calcule le `Transform` orientant un segment unitaire (construit le long de `+Z` de `0.0` à `1.0`)
/// entre `start` et `end`, avec vecteur `up_hint` contrôlant la pronation/supination anatomique.
pub fn orient_unit_limb_segment(start: Vec3, end: Vec3, up_hint: Vec3, length_scale_pad: f32) -> Transform {
    let delta = end - start;
    let len = delta.length().max(0.01);
    let z_axis = delta / len;
    let mut x_axis = up_hint.cross(z_axis);
    if x_axis.length_squared() < 1e-5 {
        x_axis = Vec3::Y.cross(z_axis);
        if x_axis.length_squared() < 1e-5 {
            x_axis = Vec3::X;
        }
    }
    let x_axis = x_axis.normalize();
    let y_axis = z_axis.cross(x_axis).normalize();
    let rot = Quat::from_mat3(&Mat3::from_cols(x_axis, y_axis, z_axis));

    Transform {
        translation: start,
        rotation: rot,
        scale: Vec3::new(1.0, 1.0, len + length_scale_pad),
    }
}

/// Station transversale d'un maillage anatomique continu (tube lofté multi-sections).
#[derive(Clone, Copy)]
struct LoftStation {
    center: Vec3,
    up_hint: Vec3,
    rx: f32,
    ry: f32,
    /// Aplatissement de la face palmaire / inférieure (`0.0..0.45`).
    flatten_bottom: f32,
    /// Crête osseuse / tendineuse sur la face dorsale (`0.0..0.25`).
    dorsal_ridge: f32,
    /// Amplitude des plis de tissu 3D le long de cette section.
    fold_amp: f32,
    fold_phase: f32,
    v_coord: f32,
}

impl LoftStation {
    fn plain(center: Vec3, up_hint: Vec3, rx: f32, ry: f32, v_coord: f32) -> Self {
        Self {
            center,
            up_hint,
            rx,
            ry,
            flatten_bottom: 0.0,
            dorsal_ridge: 0.0,
            fold_amp: 0.0,
            fold_phase: 0.0,
            v_coord,
        }
    }
}

/// Génère un maillage 3D continu, soudé, lissé, texturé UV et muni de tangentes MikkTSpace
/// à partir d'une suite de sections anatomiques. Aucune discontinuité sphère/cylindre.
fn build_lofted_mesh(
    stations: &[LoftStation],
    radial_segs: usize,
    cap_start: bool,
    cap_end: bool,
    u_tiles: f32,
) -> Mesh {
    assert!(stations.len() >= 2 && radial_segs >= 6);

    let mut frames: Vec<(Vec3, Vec3, Vec3)> = Vec::with_capacity(stations.len());
    for i in 0..stations.len() {
        let dir = if i == 0 {
            stations[1].center - stations[0].center
        } else if i + 1 == stations.len() {
            stations[i].center - stations[i - 1].center
        } else {
            stations[i + 1].center - stations[i - 1].center
        };
        let fwd = dir.try_normalize().unwrap_or(Vec3::Z);
        let up_ref = if i > 0 {
            // Transport parallèle doux pour éviter tout retournement brutal de torsion
            let prev_up = frames[i - 1].1;
            (prev_up * 0.65 + stations[i].up_hint * 0.35).normalize_or_zero()
        } else {
            stations[i].up_hint
        };
        let mut right = up_ref.cross(fwd);
        if right.length_squared() < 1e-5 {
            right = if fwd.y.abs() < 0.9 {
                Vec3::Y.cross(fwd)
            } else {
                Vec3::X.cross(fwd)
            };
        }
        let right = right.normalize();
        let up = fwd.cross(right).normalize();
        frames.push((right, up, fwd));
    }

    // Construit la grille de points 3D [ring][s] (s in 0..=radial_segs)
    let mut all_stations: Vec<LoftStation> = Vec::with_capacity(stations.len() + 6);
    let mut all_frames: Vec<(Vec3, Vec3, Vec3)> = Vec::with_capacity(stations.len() + 6);

    // Dôme arrondi initial intégré au maillage continu
    if cap_start {
        let s0 = stations[0];
        let f0 = frames[0];
        let cap_len = (s0.rx.min(s0.ry) * 0.72).max(0.0005);
        for &(ang, dv) in &[(0.06f32, -0.04f32), (0.52, -0.025), (1.05, -0.01)] {
            let scale = ang.sin();
            let push = ang.cos() * cap_len;
            all_stations.push(LoftStation {
                center: s0.center - f0.2 * push,
                rx: (s0.rx * scale).max(0.00015),
                ry: (s0.ry * scale).max(0.00015),
                v_coord: s0.v_coord + dv,
                fold_amp: 0.0,
                ..s0
            });
            all_frames.push(f0);
        }
    }

    for (st, fr) in stations.iter().copied().zip(frames.iter().copied()) {
        all_stations.push(st);
        all_frames.push(fr);
    }

    // Dôme arrondi final (ex: pulpe et bout du doigt parfaitement lisses)
    if cap_end {
        let sn = *stations.last().unwrap();
        let fn_last = *frames.last().unwrap();
        let cap_len = (sn.rx.min(sn.ry) * 0.85).max(0.0005);
        for &(ang, dv) in &[(1.08f32, 0.012f32), (0.56, 0.028), (0.07, 0.042)] {
            let scale = ang.sin();
            let push = ang.cos() * cap_len;
            all_stations.push(LoftStation {
                center: sn.center + fn_last.2 * push,
                rx: (sn.rx * scale).max(0.00015),
                ry: (sn.ry * scale).max(0.00015),
                v_coord: sn.v_coord + dv,
                fold_amp: 0.0,
                ..sn
            });
            all_frames.push(fn_last);
        }
    }

    let ring_count = all_stations.len();
    let stride = radial_segs + 1;
    let vert_count = ring_count * stride;
    let mut grid_pos = vec![Vec3::ZERO; vert_count];
    let mut uvs = vec![[0.0f32; 2]; vert_count];

    for r in 0..ring_count {
        let st = all_stations[r];
        let (right, up, _fwd) = all_frames[r];
        for s in 0..=radial_segs {
            let s_mod = s % radial_segs;
            let frac = s_mod as f32 / radial_segs as f32;
            let theta = frac * TAU;
            let ct = theta.cos();
            let st_sin = theta.sin();

            // Profil anatomique : face inférieure légèrement aplatie + galbe dorsal + plis textile
            let mut local_x = ct * st.rx;
            let mut local_y = st_sin * st.ry;
            if st_sin < 0.0 && st.flatten_bottom > 0.0 {
                local_y *= 1.0 - st.flatten_bottom * (-st_sin);
            }
            if st_sin > 0.0 && st.dorsal_ridge > 0.0 {
                let ridge = st_sin.powi(3);
                local_y += st.ry * st.dorsal_ridge * ridge;
            }
            if st.fold_amp > 0.0 {
                let fold = (theta * 3.0 + st.fold_phase).sin() * 0.55
                    + (theta * 5.0 - st.fold_phase * 1.4).cos() * 0.45;
                let radial_push = st.fold_amp * fold;
                local_x += ct * radial_push;
                local_y += st_sin * radial_push;
            }

            let pos = st.center + right * local_x + up * local_y;
            let idx = r * stride + s;
            grid_pos[idx] = pos;
            uvs[idx] = [(s as f32 / radial_segs as f32) * u_tiles, st.v_coord];
        }
    }

    // Normales lissées par différences finies sur la surface paramétrique (soudées à s=0 / s=radial_segs)
    let mut normals = vec![[0.0f32; 3]; vert_count];
    for r in 0..ring_count {
        let r_prev = r.saturating_sub(1);
        let r_next = (r + 1).min(ring_count - 1);
        for s in 0..radial_segs {
            let s_prev = if s == 0 { radial_segs - 1 } else { s - 1 };
            let s_next = (s + 1) % radial_segs;

            let p_u1 = grid_pos[r * stride + s_next];
            let p_u0 = grid_pos[r * stride + s_prev];
            let p_v1 = grid_pos[r_next * stride + s];
            let p_v0 = grid_pos[r_prev * stride + s];

            let du = p_u1 - p_u0;
            let dv = p_v1 - p_v0;
            let mut n = du.cross(dv);
            if n.length_squared() < 1e-12 {
                // Aux pôles des dômes, utilise la direction axiale sortante
                n = if r == 0 {
                    -all_frames[0].2
                } else {
                    all_frames[ring_count - 1].2
                };
            } else {
                // Vérifie le sens sortant par rapport au centre de la section
                let radial_out = grid_pos[r * stride + s] - all_stations[r].center;
                if n.dot(radial_out) < 0.0 {
                    n = -n;
                }
                n = n.normalize();
            }
            let n_arr = n.to_array();
            normals[r * stride + s] = n_arr;
            if s == 0 {
                normals[r * stride + radial_segs] = n_arr;
            }
        }
    }

    let positions: Vec<[f32; 3]> = grid_pos.iter().map(|v| v.to_array()).collect();
    let mut indices = Vec::with_capacity((ring_count - 1) * radial_segs * 6);
    for r in 0..(ring_count - 1) {
        let row0 = (r * stride) as u32;
        let row1 = ((r + 1) * stride) as u32;
        for s in 0..(radial_segs as u32) {
            let a = row0 + s;
            let b = row0 + s + 1;
            let c = row1 + s + 1;
            let d = row1 + s;
            // S'assure que le winding (a, b, c) est bien cohérent avec la normale sortante
            let pa = grid_pos[a as usize];
            let pb = grid_pos[b as usize];
            let pc = grid_pos[c as usize];
            let face_n = (pb - pa).cross(pc - pa);
            let vert_n = Vec3::from_array(normals[a as usize]);
            if face_n.dot(vert_n) >= 0.0 {
                indices.extend_from_slice(&[a, b, c, a, c, d]);
            } else {
                indices.extend_from_slice(&[a, c, b, a, d, c]);
            }
        }
    }

    finalize_pbr_mesh(positions, normals, uvs, indices)
}

fn finalize_pbr_mesh(
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
) -> Mesh {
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

/// Construit une phalange / doigt continu en peau réaliste le long d'une chaîne d'articulations,
/// avec léger renflement osseux aux jointures interphalangiennes, pulpe aplatie et bout arrondi.
fn build_anatomical_finger_skin_mesh(
    joints: &[Vec3],
    radii: &[f32],
    up_hint: Vec3,
) -> Mesh {
    assert!(joints.len() >= 2 && joints.len() == radii.len());
    let mut stations = Vec::with_capacity(joints.len() * 3);
    let total_segs = (joints.len() - 1) as f32;

    for i in 0..(joints.len() - 1) {
        let a = joints[i];
        let b = joints[i + 1];
        let ra = radii[i];
        let rb = radii[i + 1];
        let sub_steps = if i + 2 == joints.len() { 4 } else { 3 };
        let end_k = if i + 2 == joints.len() { sub_steps } else { sub_steps - 1 };

        for k in 0..=end_k {
            let t = k as f32 / sub_steps as f32;
            let global_v = (i as f32 + t) / total_segs;
            let pos = a.lerp(b, t);
            let base_r = ra + (rb - ra) * t;
            // Renflement anatomique subtil sur l'articulation PIP/DIP + léger pincement diaphysaire
            let joint_prox = 1.0 - (t * 2.0 - 1.0).abs();
            let shaft_waist = 1.0 - 0.045 * joint_prox;
            let knuckle_swell = if (k == 0 && i > 0) || (k == sub_steps && i + 2 < joints.len()) {
                1.045
            } else {
                1.0
            };
            let rx = base_r * 1.05 * shaft_waist * knuckle_swell;
            let ry = base_r * 0.94 * shaft_waist * (1.0 + (knuckle_swell - 1.0) * 0.6);

            stations.push(LoftStation {
                center: pos,
                up_hint,
                rx,
                ry,
                flatten_bottom: 0.20 + 0.12 * global_v,
                dorsal_ridge: 0.07 * (1.0 - global_v),
                fold_amp: 0.0,
                fold_phase: 0.0,
                v_coord: global_v * 1.4,
            });
        }
    }

    build_lofted_mesh(&stations, 16, true, true, 1.0)
}

/// Construit le fourreau proximal d'une mitaine tactique (avec ourlet cousu en bourrelet net à l'ouverture).
fn build_glove_finger_cuff_mesh(a: Vec3, b: Vec3, r_base: f32, r_cuff: f32, up_hint: Vec3) -> Mesh {
    let stations = [
        LoftStation {
            center: a,
            up_hint,
            rx: r_base * 1.08,
            ry: r_base * 0.98,
            flatten_bottom: 0.16,
            dorsal_ridge: 0.08,
            fold_amp: 0.00025,
            fold_phase: 0.4,
            v_coord: 0.0,
        },
        LoftStation {
            center: a.lerp(b, 0.50),
            up_hint,
            rx: (r_base * 0.5 + r_cuff * 0.5) * 1.06,
            ry: (r_base * 0.5 + r_cuff * 0.5) * 0.97,
            flatten_bottom: 0.16,
            dorsal_ridge: 0.06,
            fold_amp: 0.0003,
            fold_phase: 1.5,
            v_coord: 0.35,
        },
        // Bourrelet d'ourlet cousu à l'extrémité de la mitaine
        LoftStation {
            center: a.lerp(b, 0.88),
            up_hint,
            rx: r_cuff * 1.13,
            ry: r_cuff * 1.05,
            flatten_bottom: 0.14,
            dorsal_ridge: 0.04,
            fold_amp: 0.0,
            fold_phase: 0.0,
            v_coord: 0.62,
        },
        LoftStation {
            center: b,
            up_hint,
            rx: r_cuff * 1.03,
            ry: r_cuff * 0.96,
            flatten_bottom: 0.14,
            dorsal_ridge: 0.02,
            fold_amp: 0.0,
            fold_phase: 0.0,
            v_coord: 0.72,
        },
    ];
    build_lofted_mesh(&stations, 16, true, false, 1.0)
}

/// Construit une plaque d'ongle anatomique bombée épousant le lit unguéal de la phalange distale.
fn build_curved_fingernail_mesh(width: f32, length: f32, arch_height: f32) -> Mesh {
    let cols = 7usize;
    let rows = 6usize;
    let mut positions = Vec::with_capacity(cols * rows);
    let mut normals = Vec::with_capacity(cols * rows);
    let mut uvs = Vec::with_capacity(cols * rows);
    let mut indices = Vec::with_capacity((cols - 1) * (rows - 1) * 6);

    for r in 0..rows {
        let v = r as f32 / (rows - 1) as f32; // 0 = cuticule proximale, 1 = bord libre distal
        // Contour effilé à la base (cuticule) et légèrement arrondi au bord libre
        let width_taper = 1.0 - 0.24 * (1.0 - v).powi(2) - 0.10 * v.powi(3);
        let z = (v - 0.5) * length;
        let long_curve = -(v - 0.45).powi(2) * arch_height * 0.42;

        for c in 0..cols {
            let u = c as f32 / (cols - 1) as f32;
            let s = u * 2.0 - 1.0; // -1..1 transversal
            let x = s * (width * 0.5) * width_taper;
            let dome = (1.0 - s * s).max(0.0) * arch_height;
            let y = dome + long_curve;

            let nx = s * 0.52;
            let ny = 1.0;
            let nz = (v - 0.45) * 0.16;
            let n = Vec3::new(nx, ny, nz).normalize();

            positions.push([x, y, z]);
            normals.push(n.to_array());
            uvs.push([u, v]);
        }
    }

    for r in 0..(rows - 1) {
        for c in 0..(cols - 1) {
            let a = (r * cols + c) as u32;
            let b = a + 1;
            let d = ((r + 1) * cols + c) as u32;
            let e = d + 1;
            indices.extend_from_slice(&[a, d, e, a, e, b]);
        }
    }

    finalize_pbr_mesh(positions, normals, uvs, indices)
}

/// Construit le corps anatomique d'une mitaine tactique (métacarpe arqué, paume creusée, poignet ovale).
fn build_glove_palm_chassis_mesh(is_right: bool, grip_hw: f32) -> Mesh {
    let sgn = if is_right { 1.0 } else { -1.0 };
    let stations = if is_right {
        vec![
            // Ourlet avant des 4 articulations MCP
            LoftStation {
                center: Vec3::new(grip_hw + 0.011, -0.002, -0.014),
                up_hint: Vec3::X,
                rx: 0.030,
                ry: 0.0125,
                flatten_bottom: 0.28,
                dorsal_ridge: 0.12,
                fold_amp: 0.0004,
                fold_phase: 0.2,
                v_coord: 0.0,
            },
            // Arche métacarpienne centrale
            LoftStation {
                center: Vec3::new(grip_hw + 0.0135, 0.001, 0.005),
                up_hint: Vec3::new(1.0, 0.12, 0.0).normalize(),
                rx: 0.033,
                ry: 0.0145,
                flatten_bottom: 0.26,
                dorsal_ridge: 0.10,
                fold_amp: 0.0006,
                fold_phase: 1.1,
                v_coord: 0.42,
            },
            // Talon de la paume (éminences thénar / hypothénar)
            LoftStation {
                center: Vec3::new(grip_hw + 0.0155, 0.003, 0.022),
                up_hint: Vec3::new(1.0, 0.18, 0.0).normalize(),
                rx: 0.0285,
                ry: 0.0165,
                flatten_bottom: 0.18,
                dorsal_ridge: 0.06,
                fold_amp: 0.0005,
                fold_phase: 2.3,
                v_coord: 0.78,
            },
            // Jonction ovale au poignet ganté
            LoftStation {
                center: Vec3::new(grip_hw + 0.0185, 0.003, 0.036),
                up_hint: Vec3::new(1.0, 0.22, 0.0).normalize(),
                rx: 0.025,
                ry: 0.0195,
                flatten_bottom: 0.12,
                dorsal_ridge: 0.04,
                fold_amp: 0.0004,
                fold_phase: 3.1,
                v_coord: 1.05,
            },
        ]
    } else {
        vec![
            LoftStation {
                center: Vec3::new(sgn * (grip_hw + 0.008), -0.008, -0.020),
                up_hint: Vec3::new(-0.86, -0.50, 0.0).normalize(),
                rx: 0.031,
                ry: 0.013,
                flatten_bottom: 0.28,
                dorsal_ridge: 0.12,
                fold_amp: 0.0004,
                fold_phase: 0.5,
                v_coord: 0.0,
            },
            LoftStation {
                center: Vec3::new(sgn * (grip_hw + 0.010), -0.007, 0.002),
                up_hint: Vec3::new(-0.88, -0.46, 0.0).normalize(),
                rx: 0.0335,
                ry: 0.015,
                flatten_bottom: 0.25,
                dorsal_ridge: 0.10,
                fold_amp: 0.0006,
                fold_phase: 1.4,
                v_coord: 0.44,
            },
            LoftStation {
                center: Vec3::new(sgn * (grip_hw + 0.015), -0.009, 0.022),
                up_hint: Vec3::new(-0.90, -0.42, 0.0).normalize(),
                rx: 0.029,
                ry: 0.017,
                flatten_bottom: 0.18,
                dorsal_ridge: 0.06,
                fold_amp: 0.0005,
                fold_phase: 2.5,
                v_coord: 0.80,
            },
            LoftStation {
                center: Vec3::new(sgn * (grip_hw + 0.021), -0.011, 0.038),
                up_hint: Vec3::new(-0.92, -0.38, 0.0).normalize(),
                rx: 0.0255,
                ry: 0.020,
                flatten_bottom: 0.12,
                dorsal_ridge: 0.04,
                fold_amp: 0.0004,
                fold_phase: 3.3,
                v_coord: 1.08,
            },
        ]
    };

    build_lofted_mesh(&stations, 20, true, true, 1.4)
}

/// Construit la coque dorsale continue moulée en fibre de carbone protégeant les 4 articulations MCP.
fn build_carbon_knuckle_bridge_mesh(knuckle_points: &[Vec3; 4], outward_normal: Vec3) -> Mesh {
    let mut stations = Vec::with_capacity(9);
    for i in 0..3 {
        let a = knuckle_points[i];
        let b = knuckle_points[i + 1];
        let steps = if i == 2 { 3 } else { 2 };
        for k in 0..=steps {
            if i < 2 && k == steps {
                continue;
            }
            let t = k as f32 / 3.0;
            let base = a.lerp(b, t);
            // Bossage prononcé sur chaque tête métacarpienne, vallon entre deux jointures
            let bump = (t * PI).cos().abs();
            let center = base + outward_normal * (0.0022 * bump);
            stations.push(LoftStation {
                center,
                up_hint: outward_normal,
                rx: 0.0095 + 0.0022 * bump,
                ry: 0.0046 + 0.0020 * bump,
                flatten_bottom: 0.42,
                dorsal_ridge: 0.18 * bump,
                fold_amp: 0.0,
                fold_phase: 0.0,
                v_coord: (i as f32 + t) * 0.5,
            });
        }
    }
    build_lofted_mesh(&stations, 14, true, true, 1.0)
}

/// Construit le maillage unitaire d'avant-bras habillé d'une manche tactique BDU/Combat Shirt
/// le long de `+Z` (`z = 0.0` au poignet -> `z = 1.0` au coude) :
/// - Poignet anatomique ovale + manchette resserrée
/// - Galbe musculaire progressif (brachioradial / fléchisseurs près du coude)
/// - Vrais plis 3D de compression textile près du poignet et du pli du coude !
pub fn build_unit_forearm_sleeve_mesh() -> Mesh {
    let samples = [
        // Manchette tactique serrée au poignet (z = 0.00..0.11)
        (0.00f32, 0.0275f32, 0.0225f32, 0.0004f32, 0.3f32),
        (0.05, 0.0295, 0.0245, 0.0008, 1.1),
        (0.11, 0.0320, 0.0275, 0.0018, 2.2),
        // Plis d'accordéon réalistes au-dessus du poignet (z = 0.17..0.34)
        (0.17, 0.0355, 0.0310, 0.0024, 3.6),
        (0.24, 0.0345, 0.0305, 0.0021, 5.1),
        (0.32, 0.0385, 0.0345, 0.0019, 6.4),
        // Galbe charnu du milieu et haut d'avant-bras (brachioradial, z = 0.46..0.78)
        (0.46, 0.0425, 0.0385, 0.0015, 7.8),
        (0.62, 0.0465, 0.0425, 0.0014, 9.1),
        (0.78, 0.0485, 0.0445, 0.0018, 10.5),
        // Plis de flexion à l'approche du coude (z = 0.90..1.00)
        (0.90, 0.0475, 0.0440, 0.0022, 12.0),
        (1.00, 0.0455, 0.0425, 0.0012, 13.2),
    ];

    let stations: Vec<LoftStation> = samples
        .iter()
        .map(|&(z, rx, ry, fold_amp, phase)| LoftStation {
            center: Vec3::new(0.0, 0.0, z),
            up_hint: Vec3::Y,
            rx,
            ry,
            flatten_bottom: 0.10 * (1.0 - z),
            dorsal_ridge: 0.04,
            fold_amp,
            fold_phase: phase,
            v_coord: z * 2.4,
        })
        .collect();

    build_lofted_mesh(&stations, 22, true, true, 2.0)
}

/// Construit le maillage unitaire du bras supérieur (coude `z = 0.0` -> épaule `z = 1.0`)
/// avec plis de manche tactique et volume deltoïde/biceps.
pub fn build_unit_upper_arm_sleeve_mesh() -> Mesh {
    let samples = [
        (0.00f32, 0.0455f32, 0.0430f32, 0.0018f32, 0.5f32),
        (0.16, 0.0490, 0.0465, 0.0022, 2.1),
        (0.38, 0.0535, 0.0505, 0.0016, 3.8),
        (0.65, 0.0575, 0.0545, 0.0014, 5.4),
        (0.86, 0.0605, 0.0575, 0.0012, 7.0),
        (1.00, 0.0585, 0.0560, 0.0008, 8.2),
    ];

    let stations: Vec<LoftStation> = samples
        .iter()
        .map(|&(z, rx, ry, fold_amp, phase)| LoftStation {
            center: Vec3::new(0.0, 0.0, z),
            up_hint: Vec3::Y,
            rx,
            ry,
            flatten_bottom: 0.06,
            dorsal_ridge: 0.05,
            fold_amp,
            fold_phase: phase,
            v_coord: z * 2.0,
        })
        .collect();

    build_lofted_mesh(&stations, 20, true, true, 2.0)
}

/// Construit une flamme de tir 3D multi-pales réaliste (jet axial chaud + 4 pétales radiaux de cache-flamme).
pub fn build_muzzle_flash_star_mesh() -> Mesh {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();

    let mut add_double_quad = |p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3| {
        let base = positions.len() as u32;
        let n = (p1 - p0).cross(p3 - p0).normalize_or_zero().to_array();
        positions.extend_from_slice(&[p0.to_array(), p1.to_array(), p2.to_array(), p3.to_array()]);
        normals.extend_from_slice(&[n, n, n, n]);
        uvs.extend_from_slice(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
        indices.extend_from_slice(&[
            base, base + 1, base + 2, base, base + 2, base + 3,
            base, base + 2, base + 1, base, base + 3, base + 2,
        ]);
    };

    // 2 plans axiaux croisés projetant le dard incandescent vers -Z
    let len = 0.145;
    let half_w = 0.036;
    add_double_quad(
        Vec3::new(-half_w, 0.0, 0.008),
        Vec3::new(half_w, 0.0, 0.008),
        Vec3::new(0.005, 0.0, -len),
        Vec3::new(-0.005, 0.0, -len),
    );
    add_double_quad(
        Vec3::new(0.0, -half_w, 0.008),
        Vec3::new(0.0, half_w, 0.008),
        Vec3::new(0.0, 0.005, -len),
        Vec3::new(0.0, -0.005, -len),
    );

    // 4 jets obliques d'évents de cache-flamme à 45°
    for i in 0..4 {
        let ang = FRAC_PI_2 * (i as f32) + PI * 0.25;
        let dir = Vec3::new(ang.cos() * 0.072, ang.sin() * 0.072, -0.048);
        let perp = Vec3::new(-ang.sin() * 0.015, ang.cos() * 0.015, 0.0);
        add_double_quad(-perp, perp, dir + perp * 0.25, dir - perp * 0.25);
    }

    finalize_pbr_mesh(positions, normals, uvs, indices)
}

/// Construit une douille en laiton 5.56x45mm NATO réaliste (culot à gorge d'extraction, corps conique, collet).
pub fn build_brass_casing_556_mesh() -> Mesh {
    let profile = [
        (-0.022f32, 0.0047f32),
        (-0.020, 0.0040),
        (-0.018, 0.0048),
        (0.011, 0.0045),
        (0.016, 0.0031),
        (0.022, 0.0030),
    ];
    let stations: Vec<LoftStation> = profile
        .iter()
        .enumerate()
        .map(|(i, &(z, r))| {
            LoftStation::plain(
                Vec3::new(0.0, 0.0, z),
                Vec3::Y,
                r,
                r,
                i as f32 / (profile.len() - 1) as f32,
            )
        })
        .collect();
    build_lofted_mesh(&stations, 12, true, false, 1.0)
}

// ==============================================================================
// GÉNÉRATEURS DE TEXTURES PBR HAUTE RÉSOLUTION (ALBEDO + NORMAL OPENGL + ORM)
// ==============================================================================

fn hash2d_u32(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h = h ^ (h >> 16);
    (h & 0xFF_FFFF) as f32 / (0x100_0000 as f32)
}

fn value_noise_tiled(fx: f32, fy: f32, period: i32, seed: u32) -> f32 {
    let ix = fx.floor() as i32;
    let iy = fy.floor() as i32;
    let tx = fx - ix as f32;
    let ty = fy - iy as f32;
    let sx = tx * tx * (3.0 - 2.0 * tx);
    let sy = ty * ty * (3.0 - 2.0 * ty);

    let p = period.max(1);
    let x0 = ix.rem_euclid(p);
    let x1 = (ix + 1).rem_euclid(p);
    let y0 = iy.rem_euclid(p);
    let y1 = (iy + 1).rem_euclid(p);

    let n00 = hash2d_u32(x0, y0, seed);
    let n10 = hash2d_u32(x1, y0, seed);
    let n01 = hash2d_u32(x0, y1, seed);
    let n11 = hash2d_u32(x1, y1, seed);
    let nx0 = n00 + (n10 - n00) * sx;
    let nx1 = n01 + (n11 - n01) * sy;
    nx0 + (nx1 - nx0) * sy
}

fn make_repeating_image(size: usize, pixels: Vec<u8>, srgb: bool) -> Image {
    let format = if srgb {
        TextureFormat::Rgba8UnormSrgb
    } else {
        TextureFormat::Rgba8Unorm
    };
    let mut img = Image::new(
        Extent3d {
            width: size as u32,
            height: size as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        address_mode_w: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    });
    img
}

fn height_field_to_normal_image(size: usize, height: &[f32], strength: f32) -> Image {
    let mut pixels = vec![0u8; size * size * 4];
    for y in 0..size {
        let ym = (y + size - 1) % size;
        let yp = (y + 1) % size;
        for x in 0..size {
            let xm = (x + size - 1) % size;
            let xp = (x + 1) % size;
            let dhx = (height[y * size + xp] - height[y * size + xm]) * strength;
            let dhy = (height[yp * size + x] - height[ym * size + x]) * strength;
            let v = Vec3::new(-dhx, dhy, 1.0).normalize();
            let idx = (y * size + x) * 4;
            pixels[idx] = ((v.x * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            pixels[idx + 1] = ((v.y * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            pixels[idx + 2] = ((v.z * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            pixels[idx + 3] = 255;
        }
    }
    make_repeating_image(size, pixels, false)
}

/// Génère le trio PBR `(Albedo, Normal, ORM)` réaliste de peau humaine (pores, sillons cutanés,
/// plis articulaires des phalanges et chaleur sous-cutanée).
pub fn build_human_skin_pbr_maps() -> (Image, Image, Image) {
    const SIZE: usize = 256;
    let mut albedo = vec![0u8; SIZE * SIZE * 4];
    let mut orm = vec![0u8; SIZE * SIZE * 4];
    let mut height = vec![0.0f32; SIZE * SIZE];

    for y in 0..SIZE {
        let v = y as f32 / SIZE as f32;
        // Fines ridules transversales aux articulations interphalangiennes (autour de v=0.33 et v=0.67)
        let j1 = (-((v - 0.34) / 0.055).powi(2)).exp();
        let j2 = (-((v - 0.68) / 0.055).powi(2)).exp();
        let knuckle_zone = (j1 + j2).min(1.0);

        for x in 0..SIZE {
            let u = x as f32 / SIZE as f32;
            let pores = value_noise_tiled(u * 64.0, v * 64.0, 64, 101);
            let micro_cells = (u * TAU * 38.0 + (v * TAU * 6.0).sin() * 1.3).sin()
                * (v * TAU * 42.0 + (u * TAU * 5.0).cos() * 1.3).cos();
            let creases = (v * TAU * 26.0 + value_noise_tiled(u * 12.0, v * 12.0, 12, 102) * 3.2)
                .sin()
                * knuckle_zone;
            let dermis = value_noise_tiled(u * 8.0, v * 8.0, 8, 103);

            let pore_pit = (pores - 0.32).min(0.0) * 1.4;
            let h = pore_pit * 0.45 + micro_cells * 0.14 + creases * 0.42;
            height[y * SIZE + x] = h;

            // Sous-tons chauds sous-cutanés (légèrement plus rosés sur les jointures, dorés/beiges ailleurs)
            let base_l = 236.0 + (dermis - 0.5) * 11.0 + h * 14.0 - knuckle_zone * 6.0;
            let r = (base_l * 1.02 + knuckle_zone * 7.0).clamp(195.0, 255.0) as u8;
            let g = (base_l * 0.965 - knuckle_zone * 3.5).clamp(175.0, 250.0) as u8;
            let b = (base_l * 0.935 - knuckle_zone * 4.5).clamp(165.0, 245.0) as u8;

            let ao = (242.0 + pore_pit * 55.0 - creases.abs() * 18.0).clamp(185.0, 255.0) as u8;
            let rough = (132.0 - pore_pit * 35.0 + creases.abs() * 22.0 + (1.0 - dermis) * 14.0)
                .clamp(104.0, 178.0) as u8;

            let idx = (y * SIZE + x) * 4;
            albedo[idx] = r;
            albedo[idx + 1] = g;
            albedo[idx + 2] = b;
            albedo[idx + 3] = 255;

            orm[idx] = ao;
            orm[idx + 1] = rough;
            orm[idx + 2] = 0;
            orm[idx + 3] = 255;
        }
    }

    (
        make_repeating_image(SIZE, albedo, true),
        height_field_to_normal_image(SIZE, &height, 1.85),
        make_repeating_image(SIZE, orm, false),
    )
}

/// Texture PBR d'ongle humain (lunule claire à la base, lit rosé kératinisé, bord libre ivoire).
pub fn build_fingernail_albedo_texture() -> Image {
    const SIZE: usize = 128;
    let mut pixels = vec![0u8; SIZE * SIZE * 4];
    for y in 0..SIZE {
        let v = y as f32 / (SIZE - 1) as f32; // 0 = cuticule, 1 = bord libre
        for x in 0..SIZE {
            let u = x as f32 / (SIZE - 1) as f32;
            let s = (u - 0.5) * 2.0;
            // Croissant de lunule à la base et bord libre distal légèrement ivoire
            let lunula_dist = ((s * 0.82).powi(2) + ((v - 0.06) * 2.4).powi(2)).sqrt();
            let lunula = (1.0 - ((lunula_dist - 0.34) / 0.14).clamp(0.0, 1.0)) * 0.55;
            let free_edge = ((v - 0.82) / 0.16).clamp(0.0, 1.0);
            let striae = ((u * 58.0).sin() * 0.5 + 0.5) * 3.0;

            let r = (232.0 + lunula * 16.0 + free_edge * 14.0 + striae).clamp(0.0, 255.0) as u8;
            let g = (188.0 + lunula * 30.0 + free_edge * 34.0 + striae).clamp(0.0, 255.0) as u8;
            let b = (176.0 + lunula * 34.0 + free_edge * 36.0 + striae).clamp(0.0, 255.0) as u8;

            let idx = (y * SIZE + x) * 4;
            pixels[idx] = r;
            pixels[idx + 1] = g;
            pixels[idx + 2] = b;
            pixels[idx + 3] = 255;
        }
    }
    make_repeating_image(SIZE, pixels, true)
}

/// Génère le trio PBR `(Albedo, Normal, ORM)` de cuir synthétique tactique micro-perforé (mitaines).
pub fn build_tactical_glove_leather_pbr_maps() -> (Image, Image, Image) {
    const SIZE: usize = 256;
    let mut albedo = vec![0u8; SIZE * SIZE * 4];
    let mut orm = vec![0u8; SIZE * SIZE * 4];
    let mut height = vec![0.0f32; SIZE * SIZE];

    for y in 0..SIZE {
        let v = y as f32 / SIZE as f32;
        for x in 0..SIZE {
            let u = x as f32 / SIZE as f32;
            let pebble = value_noise_tiled(u * 48.0, v * 48.0, 48, 201);
            let fine = value_noise_tiled(u * 96.0, v * 96.0, 96, 202);

            // Micro-perforations respirantes en quinconce
            let gx = (u * 24.0).fract() - 0.5;
            let row = (u * 24.0).floor() as i32;
            let gy = (v * 24.0 + if row % 2 == 0 { 0.0 } else { 0.5 }).fract() - 0.5;
            let hole_d = (gx * gx + gy * gy).sqrt();
            let perf = (1.0 - (hole_d / 0.17).clamp(0.0, 1.0)).powi(2);

            // Double couture sellier longitudinale subtile sur le bord du patron
            let stitch_band = if (u - 0.12).abs() < 0.012 || (u - 0.88).abs() < 0.012 {
                ((v * TAU * 32.0).sin()).max(0.0) * 0.55
            } else {
                0.0
            };

            let h = pebble * 0.45 + fine * 0.18 - perf * 0.85 + stitch_band;
            height[y * SIZE + x] = h;

            let base = 218.0 + pebble * 20.0 - perf * 85.0 + stitch_band * 28.0;
            let idx = (y * SIZE + x) * 4;
            albedo[idx] = (base * 0.98).clamp(70.0, 255.0) as u8;
            albedo[idx + 1] = (base * 1.00).clamp(70.0, 255.0) as u8;
            albedo[idx + 2] = (base * 1.03).clamp(70.0, 255.0) as u8;
            albedo[idx + 3] = 255;

            orm[idx] = (238.0 - perf * 120.0 - (1.0 - pebble) * 24.0).clamp(80.0, 255.0) as u8;
            orm[idx + 1] = (176.0 + (1.0 - pebble) * 28.0 + perf * 40.0).clamp(130.0, 240.0) as u8;
            orm[idx + 2] = 12;
            orm[idx + 3] = 255;
        }
    }

    (
        make_repeating_image(SIZE, albedo, true),
        height_field_to_normal_image(SIZE, &height, 2.4),
        make_repeating_image(SIZE, orm, false),
    )
}

/// Génère le trio PBR `(Albedo, Normal, ORM)` de fibre de carbone sergé 2x2 vernie (coque de jointures).
pub fn build_carbon_fiber_pbr_maps() -> (Image, Image, Image) {
    const SIZE: usize = 128;
    let mut albedo = vec![0u8; SIZE * SIZE * 4];
    let mut orm = vec![0u8; SIZE * SIZE * 4];
    let mut height = vec![0.0f32; SIZE * SIZE];

    for y in 0..SIZE {
        for x in 0..SIZE {
            // Tissage sergé 2x2 diagonal caractéristique du carbone moulé
            let tx = x / 4;
            let ty = y / 4;
            let warp = ((tx + ty) % 4) < 2;
            let local_u = (x % 4) as f32 / 3.0 - 0.5;
            let local_v = (y % 4) as f32 / 3.0 - 0.5;
            let tow_arch = if warp {
                1.0 - (local_u * 1.5).powi(2)
            } else {
                1.0 - (local_v * 1.5).powi(2)
            };

            height[y * SIZE + x] = tow_arch * 0.42;
            let sheen = if warp { 232.0 } else { 172.0 } + tow_arch * 22.0;

            let idx = (y * SIZE + x) * 4;
            albedo[idx] = sheen.clamp(120.0, 255.0) as u8;
            albedo[idx + 1] = (sheen * 1.01).clamp(120.0, 255.0) as u8;
            albedo[idx + 2] = (sheen * 1.04).clamp(120.0, 255.0) as u8;
            albedo[idx + 3] = 255;

            orm[idx] = (205.0 + tow_arch * 45.0).clamp(170.0, 255.0) as u8;
            orm[idx + 1] = (68.0 + (1.0 - tow_arch) * 34.0).clamp(52.0, 128.0) as u8;
            orm[idx + 2] = 64;
            orm[idx + 3] = 255;
        }
    }

    (
        make_repeating_image(SIZE, albedo, true),
        height_field_to_normal_image(SIZE, &height, 1.9),
        make_repeating_image(SIZE, orm, false),
    )
}

/// Génère le trio PBR `(Albedo, Normal, ORM)` de tissu tactique Ripstop & sergé de veste d'opérateur.
pub fn build_ripstop_sleeve_pbr_maps() -> (Image, Image, Image) {
    const SIZE: usize = 256;
    let mut albedo = vec![0u8; SIZE * SIZE * 4];
    let mut orm = vec![0u8; SIZE * SIZE * 4];
    let mut height = vec![0.0f32; SIZE * SIZE];

    for y in 0..SIZE {
        let v = y as f32 / SIZE as f32;
        for x in 0..SIZE {
            let u = x as f32 / SIZE as f32;
            // Grille de fils de renfort Ripstop tous les 12 pixels + armure sergée fine
            let rip_x = (x % 12 == 0) || (x % 12 == 1);
            let rip_y = (y % 12 == 0) || (y % 12 == 1);
            let rip = if rip_x || rip_y { 0.35 } else { 0.0 };
            let twill = if ((x + y * 2) % 4) < 2 { 0.14 } else { -0.14 };
            // Micro-plis textiles organiques
            let crease = ((v * TAU * 7.0 + value_noise_tiled(u * 6.0, v * 6.0, 6, 301) * 2.4).sin())
                * 0.28;
            let macro_var = value_noise_tiled(u * 10.0, v * 10.0, 10, 302);
            // Couture rabattue réaliste le long de la manche (u ~ 0.5)
            let seam = if (u - 0.50).abs() < 0.014 {
                0.55 - ((u - 0.50).abs() / 0.014) * 0.45
            } else {
                0.0
            };

            let h = rip + twill + crease + seam;
            height[y * SIZE + x] = h;

            let shade = 224.0 + rip * 16.0 + twill * 18.0 + crease * 22.0 + (macro_var - 0.5) * 14.0
                - if (u - 0.50).abs() < 0.020 && seam == 0.0 {
                    20.0
                } else {
                    0.0
                };
            let idx = (y * SIZE + x) * 4;
            albedo[idx] = shade.clamp(155.0, 255.0) as u8;
            albedo[idx + 1] = (shade * 1.01).clamp(155.0, 255.0) as u8;
            albedo[idx + 2] = (shade * 1.02).clamp(155.0, 255.0) as u8;
            albedo[idx + 3] = 255;

            orm[idx] = (232.0 + crease * 24.0 - rip * 10.0).clamp(175.0, 255.0) as u8;
            orm[idx + 1] = (204.0 - rip * 16.0 + (1.0 - macro_var) * 18.0).clamp(168.0, 240.0) as u8;
            orm[idx + 2] = 6;
            orm[idx + 3] = 255;
        }
    }

    (
        make_repeating_image(SIZE, albedo, true),
        height_field_to_normal_image(SIZE, &height, 2.25),
        make_repeating_image(SIZE, orm, false),
    )
}

/// Génère le trio PBR `(Albedo, Normal, ORM)` de sangle nylon balistique côtelée (velcro & bracelet NATO).
pub fn build_ballistic_webbing_pbr_maps() -> (Image, Image, Image) {
    const SIZE: usize = 128;
    let mut albedo = vec![0u8; SIZE * SIZE * 4];
    let mut orm = vec![0u8; SIZE * SIZE * 4];
    let mut height = vec![0.0f32; SIZE * SIZE];

    for y in 0..SIZE {
        for x in 0..SIZE {
            // Chevrons balistiques serrés
            let chevron = if (x / 16) % 2 == 0 { x + y } else { x + (SIZE - y) };
            let rib = ((chevron as f32 * 1.05).sin()) * 0.45;
            height[y * SIZE + x] = rib;
            let v = (222.0 + rib * 32.0).clamp(165.0, 255.0) as u8;

            let idx = (y * SIZE + x) * 4;
            albedo[idx] = v;
            albedo[idx + 1] = v;
            albedo[idx + 2] = v;
            albedo[idx + 3] = 255;

            orm[idx] = (224.0 + rib * 32.0).clamp(170.0, 255.0) as u8;
            orm[idx + 1] = (182.0 - rib * 20.0).clamp(145.0, 220.0) as u8;
            orm[idx + 2] = 8;
            orm[idx + 3] = 255;
        }
    }

    (
        make_repeating_image(SIZE, albedo, true),
        height_field_to_normal_image(SIZE, &height, 2.3),
        make_repeating_image(SIZE, orm, false),
    )
}

/// Génère une texture haute précision 256x256 de cadran OLED de montre chronographe tactique
/// (couronne azimutale, graduations 60s, aiguilles luminescentes, télémétrie numérique).
pub fn build_tactical_watch_oled_texture() -> Image {
    const SIZE: usize = 256;
    let mut pixels = vec![0u8; SIZE * SIZE * 4];
    let center = (SIZE as f32 - 1.0) * 0.5;

    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = (x as f32 - center) / center;
            let dy = (y as f32 - center) / center;
            let r = (dx * dx + dy * dy).sqrt();
            let ang = dy.atan2(dx);

            // Fond OLED obsidienne profond
            let mut red = 8.0f32;
            let mut green = 14.0f32;
            let mut blue = 18.0f32;

            if r < 0.96 {
                // Couronne tachymétrique / boussole extérieure (60 graduations + 12 index majeurs)
                let ticks60 = ((ang / TAU * 60.0).fract() - 0.5).abs();
                let ticks12 = ((ang / TAU * 12.0).fract() - 0.5).abs();
                if (0.83..0.93).contains(&r) && ticks60 < 0.09 {
                    red += 28.0;
                    green += 165.0;
                    blue += 150.0;
                }
                if (0.74..0.93).contains(&r) && ticks12 < 0.075 {
                    red += 55.0;
                    green += 235.0;
                    blue += 205.0;
                }

                // Anneau télémétrique intermédiaire fin
                if (r - 0.66).abs() < 0.012 || (r - 0.36).abs() < 0.009 {
                    red += 18.0;
                    green += 120.0;
                    blue += 110.0;
                }

                // Réticule radar discret
                if r < 0.64 && (dx.abs() < 0.010 || dy.abs() < 0.010) {
                    red += 14.0;
                    green += 75.0;
                    blue += 72.0;
                }

                // Aiguille des heures (10h10) et des minutes + trotteuse tactique orange
                let check_hand = |target_ang: f32, max_r: f32, half_w: f32| -> bool {
                    let dir = Vec2::new(target_ang.cos(), target_ang.sin());
                    let p = Vec2::new(dx, dy);
                    let along = p.dot(dir);
                    let perp = (p - dir * along).length();
                    along >= -0.06 && along <= max_r && perp <= half_w
                };
                if check_hand(-2.45, 0.44, 0.032) || check_hand(-0.62, 0.64, 0.022) {
                    red = 165.0;
                    green = 255.0;
                    blue = 228.0;
                }
                if check_hand(1.18, 0.72, 0.011) {
                    red = 255.0;
                    green = 126.0;
                    blue = 36.0;
                }

                // Guichet numérique bas (barres LED télémétrie)
                if dy > 0.22 && dy < 0.44 && dx.abs() < 0.34 {
                    let cell_x = ((dx + 0.34) * 26.0) as i32;
                    let cell_y = ((dy - 0.22) * 26.0) as i32;
                    if cell_x % 3 != 2 && (cell_y == 1 || cell_y == 3 || (cell_x + cell_y) % 2 == 0) {
                        red = 56.0;
                        green = 242.0;
                        blue = 198.0;
                    }
                }

                // Pivot central métallique
                if r < 0.055 {
                    red = 220.0;
                    green = 235.0;
                    blue = 240.0;
                }
            }

            let idx = (y * SIZE + x) * 4;
            pixels[idx] = red.clamp(0.0, 255.0) as u8;
            pixels[idx + 1] = green.clamp(0.0, 255.0) as u8;
            pixels[idx + 2] = blue.clamp(0.0, 255.0) as u8;
            pixels[idx + 3] = 255;
        }
    }

    make_repeating_image(SIZE, pixels, true)
}

/// Génère une carte de normales + ORM d'alliage anodisé brossé pour enrichir les armes glTF dépourvues de normal map
/// (comme `whimsical_blaster.glb`).
pub fn build_anodized_weapon_detail_maps() -> (Image, Image) {
    const SIZE: usize = 128;
    let mut orm = vec![0u8; SIZE * SIZE * 4];
    let mut height = vec![0.0f32; SIZE * SIZE];

    for y in 0..SIZE {
        let v = y as f32 / SIZE as f32;
        for x in 0..SIZE {
            let u = x as f32 / SIZE as f32;
            let brush = value_noise_tiled(u * 14.0, v * 96.0, 96, 401);
            let grain = value_noise_tiled(u * 48.0, v * 48.0, 48, 402);
            height[y * SIZE + x] = brush * 0.24 + grain * 0.14;

            let idx = (y * SIZE + x) * 4;
            orm[idx] = (238.0 + brush * 16.0).clamp(210.0, 255.0) as u8;
            orm[idx + 1] = (86.0 + (1.0 - brush) * 32.0).clamp(64.0, 140.0) as u8;
            orm[idx + 2] = 112;
            orm[idx + 3] = 255;
        }
    }

    (
        height_field_to_normal_image(SIZE, &height, 1.35),
        make_repeating_image(SIZE, orm, false),
    )
}

// ==============================================================================
// RESSOURCE ET CONSTRUCTION COMPLÈTE DES MAINS ET BRAS PBR DU TIREUR PRINCIPAL
// ==============================================================================

/// Maillages anatomiques continus et matériaux PBR haute définition (Albédo + Normal + ORM)
/// pour les mains, mitaines carbone, montre chronographe et bras du tireur principal.
#[derive(Resource, Clone)]
pub struct OperatorHandAssets {
    pub unit_sphere: Handle<Mesh>,
    pub unit_cylinder: Handle<Mesh>,
    pub unit_box: Handle<Mesh>,
    pub watch_ring: Handle<Mesh>,
    pub thumb_nail_mesh: Handle<Mesh>,
    pub finger_nail_mesh: Handle<Mesh>,
    pub forearm_sleeve_mesh: Handle<Mesh>,
    pub upper_arm_sleeve_mesh: Handle<Mesh>,
    pub muzzle_flash_mesh: Handle<Mesh>,
    pub brass_casing_mesh: Handle<Mesh>,
    pub skin_mat: Handle<StandardMaterial>,
    pub nail_mat: Handle<StandardMaterial>,
    pub glove_mat: Handle<StandardMaterial>,
    pub suede_palm_mat: Handle<StandardMaterial>,
    pub knuckle_mat: Handle<StandardMaterial>,
    pub strap_mat: Handle<StandardMaterial>,
    pub sleeve_mat: Handle<StandardMaterial>,
    pub cuff_mat: Handle<StandardMaterial>,
    pub patch_mat: Handle<StandardMaterial>,
    pub watch_case_mat: Handle<StandardMaterial>,
    pub watch_screen_mat: Handle<StandardMaterial>,
    pub watch_glass_mat: Handle<StandardMaterial>,
    pub brass_casing_mat: Handle<StandardMaterial>,
    pub tactical_flash_mat: Handle<StandardMaterial>,
    pub blaster_mount_mat: Handle<StandardMaterial>,
    pub blaster_detail_normal: Handle<Image>,
    pub blaster_detail_orm: Handle<Image>,
}

impl OperatorHandAssets {
    pub fn new(
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Self {
        let (skin_albedo, skin_normal, skin_orm) = build_human_skin_pbr_maps();
        let skin_albedo_h = images.add(skin_albedo);
        let skin_normal_h = images.add(skin_normal);
        let skin_orm_h = images.add(skin_orm);

        let nail_albedo_h = images.add(build_fingernail_albedo_texture());

        let (glove_albedo, glove_normal, glove_orm) = build_tactical_glove_leather_pbr_maps();
        let glove_albedo_h = images.add(glove_albedo);
        let glove_normal_h = images.add(glove_normal);
        let glove_orm_h = images.add(glove_orm);

        let (carbon_albedo, carbon_normal, carbon_orm) = build_carbon_fiber_pbr_maps();
        let carbon_albedo_h = images.add(carbon_albedo);
        let carbon_normal_h = images.add(carbon_normal);
        let carbon_orm_h = images.add(carbon_orm);

        let (sleeve_albedo, sleeve_normal, sleeve_orm) = build_ripstop_sleeve_pbr_maps();
        let sleeve_albedo_h = images.add(sleeve_albedo);
        let sleeve_normal_h = images.add(sleeve_normal);
        let sleeve_orm_h = images.add(sleeve_orm);

        let (web_albedo, web_normal, web_orm) = build_ballistic_webbing_pbr_maps();
        let web_albedo_h = images.add(web_albedo);
        let web_normal_h = images.add(web_normal);
        let web_orm_h = images.add(web_orm);

        let watch_oled_h = images.add(build_tactical_watch_oled_texture());
        let (blaster_nrm, blaster_orm) = build_anodized_weapon_detail_maps();
        let blaster_detail_normal = images.add(blaster_nrm);
        let blaster_detail_orm = images.add(blaster_orm);

        let skin_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.88, 0.70, 0.58),
            base_color_texture: Some(skin_albedo_h),
            normal_map_texture: Some(skin_normal_h),
            metallic_roughness_texture: Some(skin_orm_h.clone()),
            occlusion_texture: Some(skin_orm_h),
            perceptual_roughness: 1.0,
            metallic: 0.0,
            reflectance: 0.42,
            ..default()
        });

        let nail_mat = materials.add(StandardMaterial {
            base_color: Color::WHITE,
            base_color_texture: Some(nail_albedo_h),
            perceptual_roughness: 0.22,
            metallic: 0.0,
            reflectance: 0.56,
            ..default()
        });

        let glove_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.18, 0.20, 0.23),
            base_color_texture: Some(glove_albedo_h.clone()),
            normal_map_texture: Some(glove_normal_h.clone()),
            metallic_roughness_texture: Some(glove_orm_h.clone()),
            occlusion_texture: Some(glove_orm_h.clone()),
            perceptual_roughness: 1.0,
            metallic: 1.0,
            reflectance: 0.38,
            ..default()
        });

        let suede_palm_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.27, 0.25, 0.22),
            base_color_texture: Some(glove_albedo_h),
            normal_map_texture: Some(glove_normal_h),
            metallic_roughness_texture: Some(glove_orm_h.clone()),
            occlusion_texture: Some(glove_orm_h),
            perceptual_roughness: 1.0,
            metallic: 0.2,
            ..default()
        });

        let knuckle_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.14, 0.15, 0.17),
            base_color_texture: Some(carbon_albedo_h),
            normal_map_texture: Some(carbon_normal_h),
            metallic_roughness_texture: Some(carbon_orm_h.clone()),
            occlusion_texture: Some(carbon_orm_h),
            perceptual_roughness: 1.0,
            metallic: 1.0,
            reflectance: 0.55,
            ..default()
        });

        let strap_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.45, 0.40, 0.31),
            base_color_texture: Some(web_albedo_h.clone()),
            normal_map_texture: Some(web_normal_h.clone()),
            metallic_roughness_texture: Some(web_orm_h.clone()),
            occlusion_texture: Some(web_orm_h.clone()),
            perceptual_roughness: 1.0,
            metallic: 1.0,
            ..default()
        });

        let sleeve_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.22, 0.27, 0.31),
            base_color_texture: Some(sleeve_albedo_h.clone()),
            normal_map_texture: Some(sleeve_normal_h.clone()),
            metallic_roughness_texture: Some(sleeve_orm_h.clone()),
            occlusion_texture: Some(sleeve_orm_h.clone()),
            perceptual_roughness: 1.0,
            metallic: 1.0,
            reflectance: 0.32,
            ..default()
        });

        let cuff_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.14, 0.16, 0.19),
            base_color_texture: Some(web_albedo_h),
            normal_map_texture: Some(web_normal_h),
            metallic_roughness_texture: Some(web_orm_h.clone()),
            occlusion_texture: Some(web_orm_h),
            perceptual_roughness: 1.0,
            metallic: 1.0,
            ..default()
        });

        let patch_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.17, 0.21, 0.24),
            base_color_texture: Some(sleeve_albedo_h),
            normal_map_texture: Some(sleeve_normal_h),
            perceptual_roughness: 0.86,
            metallic: 0.02,
            ..default()
        });

        let watch_case_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.26, 0.28, 0.31),
            normal_map_texture: Some(blaster_detail_normal.clone()),
            perceptual_roughness: 0.26,
            metallic: 0.88,
            reflectance: 0.62,
            ..default()
        });

        let watch_screen_mat = materials.add(StandardMaterial {
            base_color: Color::WHITE,
            base_color_texture: Some(watch_oled_h.clone()),
            emissive: LinearRgba::new(0.45, 1.85, 1.65, 1.0),
            emissive_texture: Some(watch_oled_h),
            perceptual_roughness: 0.18,
            metallic: 0.05,
            ..default()
        });

        let watch_glass_mat = materials.add(StandardMaterial {
            base_color: Color::srgba(0.62, 0.88, 0.98, 0.11),
            perceptual_roughness: 0.04,
            metallic: 0.18,
            reflectance: 0.90,
            alpha_mode: AlphaMode::Blend,
            ..default()
        });

        let brass_casing_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.88, 0.71, 0.31),
            perceptual_roughness: 0.22,
            metallic: 0.94,
            reflectance: 0.65,
            ..default()
        });

        let tactical_flash_mat = materials.add(StandardMaterial {
            base_color: Color::srgba(1.0, 0.82, 0.42, 0.88),
            emissive: LinearRgba::new(11.0, 6.2, 1.8, 1.0),
            alpha_mode: AlphaMode::Add,
            unlit: true,
            cull_mode: None,
            ..default()
        });

        let blaster_mount_mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.18, 0.20, 0.25),
            normal_map_texture: Some(blaster_detail_normal.clone()),
            metallic_roughness_texture: Some(blaster_detail_orm.clone()),
            occlusion_texture: Some(blaster_detail_orm.clone()),
            perceptual_roughness: 0.34,
            metallic: 0.86,
            ..default()
        });

        let mut sphere_mesh = Sphere::new(1.0).mesh().uv(24, 16);
        let _ = sphere_mesh.generate_tangents();
        let mut cyl_mesh = Cylinder::new(1.0, 1.0).mesh().resolution(20).build();
        let _ = cyl_mesh.generate_tangents();
        let mut box_mesh = Cuboid::new(1.0, 1.0, 1.0).mesh().build();
        let _ = box_mesh.generate_tangents();
        let mut ring_mesh = Torus::new(0.0024, 0.0138).mesh().minor_resolution(12).major_resolution(28).build();
        let _ = ring_mesh.generate_tangents();

        Self {
            unit_sphere: meshes.add(sphere_mesh),
            unit_cylinder: meshes.add(cyl_mesh),
            unit_box: meshes.add(box_mesh),
            watch_ring: meshes.add(ring_mesh),
            thumb_nail_mesh: meshes.add(build_curved_fingernail_mesh(0.0105, 0.0112, 0.0018)),
            finger_nail_mesh: meshes.add(build_curved_fingernail_mesh(0.0082, 0.0096, 0.0015)),
            forearm_sleeve_mesh: meshes.add(build_unit_forearm_sleeve_mesh()),
            upper_arm_sleeve_mesh: meshes.add(build_unit_upper_arm_sleeve_mesh()),
            muzzle_flash_mesh: meshes.add(build_muzzle_flash_star_mesh()),
            brass_casing_mesh: meshes.add(build_brass_casing_556_mesh()),
            skin_mat,
            nail_mat,
            glove_mat,
            suede_palm_mat,
            knuckle_mat,
            strap_mat,
            sleeve_mat,
            cuff_mat,
            patch_mat,
            watch_case_mat,
            watch_screen_mat,
            watch_glass_mat,
            brass_casing_mat,
            tactical_flash_mat,
            blaster_mount_mat,
            blaster_detail_normal,
            blaster_detail_orm,
        }
    }
}

/// Place un ongle bombé anatomique aligné avec la direction de la phalange distale et sa normale dorsale.
fn spawn_aligned_fingernail(
    parent: &mut ChildSpawnerCommands,
    nail_mesh: Handle<Mesh>,
    nail_mat: Handle<StandardMaterial>,
    dip_joint: Vec3,
    tip: Vec3,
    dorsal_up: Vec3,
    tip_radius: f32,
) {
    let dir = (tip - dip_joint).try_normalize().unwrap_or(Vec3::NEG_Z);
    let mut right = dorsal_up.cross(dir);
    if right.length_squared() < 1e-6 {
        right = Vec3::X.cross(dir);
    }
    let right = right.normalize_or_zero();
    let dorsal = dir.cross(right).normalize_or_zero();
    let rot = Quat::from_mat3(&Mat3::from_cols(right, dorsal, dir));
    let nail_center = dip_joint.lerp(tip, 0.62) + dorsal * (tip_radius * 0.84);

    parent.spawn((
        Mesh3d(nail_mesh),
        MeshMaterial3d(nail_mat),
        Transform::from_translation(nail_center).with_rotation(rot),
    ));
}

/// Construit la main droite 3D haute définition du tireur principal :
/// - Châssis anatomique de mitaine tactique en cuir perforé + renfort palmaire suédé
/// - Pont moulé continu en fibre de carbone sur les 4 articulations dorsales
/// - Pouce, index articulé (`OperatorTriggerFinger`) et 3 doigts continus lissés avec ongles bombés
/// - Poignet anatomique ovale (peau + sangle nylon balistique à boucle métal) relié dynamiquement à l'avant-bras
pub fn spawn_operator_right_hand(
    parent: &mut ChildSpawnerCommands,
    meshes: &mut Assets<Mesh>,
    assets: &OperatorHandAssets,
    grip: &ResolvedHandsGrip,
) {
    let hw = grip.grip_half_width;

    // Pré-construction des maillages continus spécifiques à la largeur de poignée de cette arme
    let palm_mesh = meshes.add(build_glove_palm_chassis_mesh(true, hw));
    let knuckle_pts = [
        Vec3::new(hw + 0.022, 0.021, -0.013),
        Vec3::new(hw + 0.023, 0.007, -0.011),
        Vec3::new(hw + 0.023, -0.008, -0.009),
        Vec3::new(hw + 0.021, -0.022, -0.007),
    ];
    let knuckle_bridge_mesh =
        meshes.add(build_carbon_knuckle_bridge_mesh(&knuckle_pts, Vec3::X));

    // Pouce droit continu (fourreau mitaine + phalanges peau + éminence thénar)
    let thumb_thenar = Vec3::new(hw * 0.65 + 0.008, 0.018, 0.026);
    let thumb_mcp = Vec3::new(0.006, 0.025, 0.023);
    let thumb_ip = Vec3::new(-hw - 0.007, 0.022, 0.010);
    let thumb_tip = Vec3::new(-hw - 0.009, 0.012, -0.014);
    let thumb_glove_mesh = meshes.add(build_glove_finger_cuff_mesh(
        thumb_thenar,
        thumb_mcp.lerp(thumb_ip, 0.78),
        0.0145,
        0.0096,
        Vec3::Y,
    ));
    let thumb_skin_mesh = meshes.add(build_anatomical_finger_skin_mesh(
        &[thumb_mcp.lerp(thumb_ip, 0.65), thumb_ip, thumb_tip],
        &[0.0092, 0.0086, 0.0072],
        Vec3::new(-0.75, 0.65, 0.0).normalize(),
    ));

    // Index droit articulé sur la queue de détente
    let idx_p1 = Vec3::new(-0.002, -0.001, -0.017);
    let idx_p2 = Vec3::new(-hw * 0.45 - 0.002, -0.002, -0.026);
    let idx_tip = Vec3::new(-hw - 0.006, -0.003, -0.033);
    let idx_glove_mesh = meshes.add(build_glove_finger_cuff_mesh(
        Vec3::ZERO,
        idx_p1 * 0.88,
        0.0088,
        0.0080,
        Vec3::X,
    ));
    let idx_skin_mesh = meshes.add(build_anatomical_finger_skin_mesh(
        &[idx_p1 * 0.72, idx_p1, idx_p2, idx_tip],
        &[0.0078, 0.0075, 0.0068, 0.0058],
        Vec3::new(0.45, 0.35, -0.82).normalize(),
    ));

    // Majeur, annulaire et auriculaire enroulés autour de la poignée pistolet
    let mut curled_fingers = Vec::with_capacity(3);
    for (ky, len_scale, r_scale) in [
        (-0.001f32, 1.00f32, 1.00f32),
        (-0.015, 0.96, 0.96),
        (-0.028, 0.88, 0.89),
    ] {
        let k0 = Vec3::new(hw + 0.011, ky, -0.014);
        let k1 = Vec3::new(hw * 0.42, ky - 0.001, -0.025 * len_scale);
        let k2 = Vec3::new(-hw - 0.007, ky + 0.001, -0.019 * len_scale);
        let k3 = Vec3::new(-hw - 0.008, ky + 0.003, -0.002);
        let f_glove = meshes.add(build_glove_finger_cuff_mesh(
            k0,
            k0.lerp(k1, 0.85),
            0.0085 * r_scale,
            0.0078 * r_scale,
            Vec3::new(0.65, 0.1, -0.75).normalize(),
        ));
        let f_skin = meshes.add(build_anatomical_finger_skin_mesh(
            &[k0.lerp(k1, 0.70), k1, k2, k3],
            &[
                0.0076 * r_scale,
                0.0073 * r_scale,
                0.0067 * r_scale,
                0.0056 * r_scale,
            ],
            Vec3::new(-1.0, 0.15, -0.25).normalize(),
        ));
        curled_fingers.push((f_glove, f_skin, k2, k3, 0.0056 * r_scale));
    }

    // Poignet ovale continu (sangle velcro + peau du poignet s'emboîtant dans la manchette de l'avant-bras)
    let wrist_glove = Vec3::new(hw + 0.018, 0.003, 0.033);
    let wrist_mid = Vec3::new(hw + 0.023, 0.002, 0.044);
    let wrist_anchor = right_wrist_local_anchor(hw);
    let wrist_end = wrist_anchor + Vec3::new(0.006, -0.002, 0.014);

    let strap_mesh = meshes.add(build_lofted_mesh(
        &[
            LoftStation::plain(wrist_glove, Vec3::Y, 0.0265, 0.0215, 0.0),
            LoftStation::plain(wrist_mid, Vec3::Y, 0.0270, 0.0220, 0.5),
        ],
        18,
        true,
        true,
        2.0,
    ));
    let wrist_skin_mesh = meshes.add(build_lofted_mesh(
        &[
            LoftStation {
                center: wrist_mid,
                up_hint: Vec3::Y,
                rx: 0.0245,
                ry: 0.0195,
                flatten_bottom: 0.12,
                dorsal_ridge: 0.06, // Relief subtil de la tête ulnaire / tendons extenseurs
                fold_amp: 0.0,
                fold_phase: 0.0,
                v_coord: 0.2,
            },
            LoftStation {
                center: wrist_end,
                up_hint: Vec3::Y,
                rx: 0.0255,
                ry: 0.0205,
                flatten_bottom: 0.10,
                dorsal_ridge: 0.05,
                fold_amp: 0.0,
                fold_phase: 0.0,
                v_coord: 0.7,
            },
        ],
        18,
        false,
        true,
        1.4,
    ));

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
            // 1. Châssis anatomique de mitaine tactique + coque carbone moulée 4 jointures
            hand.spawn((Mesh3d(palm_mesh), MeshMaterial3d(assets.glove_mat.clone())));
            hand.spawn((
                Mesh3d(knuckle_bridge_mesh),
                MeshMaterial3d(assets.knuckle_mat.clone()),
            ));
            // Renfort suédé intérieur de paume
            hand.spawn((
                Mesh3d(assets.unit_sphere.clone()),
                MeshMaterial3d(assets.suede_palm_mat.clone()),
                Transform::from_xyz(hw + 0.004, -0.002, 0.008)
                    .with_scale(Vec3::new(0.007, 0.026, 0.022)),
            ));

            // 2. Pouce droit continu + ongle bombé
            hand.spawn((
                Mesh3d(thumb_glove_mesh),
                MeshMaterial3d(assets.glove_mat.clone()),
            ));
            hand.spawn((
                Mesh3d(thumb_skin_mesh),
                MeshMaterial3d(assets.skin_mat.clone()),
            ));
            spawn_aligned_fingernail(
                hand,
                assets.thumb_nail_mesh.clone(),
                assets.nail_mat.clone(),
                thumb_ip,
                thumb_tip,
                Vec3::new(-0.92, 0.35, 0.12).normalize(),
                0.0072,
            );

            // 3. Index droit articulé posé sur la queue de détente + ongle bombé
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
                idx_finger.spawn((
                    Mesh3d(idx_glove_mesh),
                    MeshMaterial3d(assets.glove_mat.clone()),
                ));
                idx_finger.spawn((
                    Mesh3d(idx_skin_mesh),
                    MeshMaterial3d(assets.skin_mat.clone()),
                ));
                spawn_aligned_fingernail(
                    idx_finger,
                    assets.finger_nail_mesh.clone(),
                    assets.nail_mat.clone(),
                    idx_p2,
                    idx_tip,
                    Vec3::new(0.25, 0.85, -0.45).normalize(),
                    0.0058,
                );
            });

            // 4. Majeur, annulaire et auriculaire continus + ongles visibles sur le flanc gauche
            for (f_glove, f_skin, k2, k3, r_tip) in curled_fingers {
                hand.spawn((Mesh3d(f_glove), MeshMaterial3d(assets.glove_mat.clone())));
                hand.spawn((Mesh3d(f_skin), MeshMaterial3d(assets.skin_mat.clone())));
                spawn_aligned_fingernail(
                    hand,
                    assets.finger_nail_mesh.clone(),
                    assets.nail_mat.clone(),
                    k2,
                    k3,
                    Vec3::new(-0.95, 0.18, 0.22).normalize(),
                    r_tip,
                );
            }

            // 5. Poignet (sangle velcro + boucle métal + peau ovale)
            hand.spawn((Mesh3d(strap_mesh), MeshMaterial3d(assets.strap_mat.clone())));
            hand.spawn((
                Mesh3d(assets.unit_box.clone()),
                MeshMaterial3d(assets.watch_case_mat.clone()),
                Transform::from_translation(wrist_glove + Vec3::new(0.024, 0.009, 0.005))
                    .with_rotation(Quat::from_rotation_z(-0.32))
                    .with_scale(Vec3::new(0.0055, 0.014, 0.012)),
            ));
            hand.spawn((
                Mesh3d(wrist_skin_mesh),
                MeshMaterial3d(assets.skin_mat.clone()),
            ));
        });
}

/// Construit la main gauche 3D de soutien du tireur principal :
/// - Mitaine tactique en cuir micro-perforé berçant le garde-main + coussin suédé anti-chaleur
/// - Coque dorsale moulée en fibre de carbone sur les 4 têtes métacarpiennes
/// - Pouce tactique C-clamp allongé le long du rail gauche (strictement sous la ligne de visée Red Dot) + ongle
/// - 4 doigts continus refermés sous le fût + ongles bombés
/// - Montre chronographe tactique haute définition (écran OLED télémétrique + verre saphir bombé + couronne/poussoirs)
pub fn spawn_operator_left_hand(
    parent: &mut ChildSpawnerCommands,
    meshes: &mut Assets<Mesh>,
    assets: &OperatorHandAssets,
    grip: &ResolvedHandsGrip,
) {
    let hw = grip.forend_half_width;

    let palm_mesh = meshes.add(build_glove_palm_chassis_mesh(false, hw));
    let knuckle_pts = [
        Vec3::new(-hw - 0.021, -0.009, -0.022),
        Vec3::new(-hw - 0.021, -0.011, -0.008),
        Vec3::new(-hw - 0.020, -0.013, 0.006),
        Vec3::new(-hw - 0.019, -0.015, 0.020),
    ];
    let knuckle_bridge_mesh = meshes.add(build_carbon_knuckle_bridge_mesh(
        &knuckle_pts,
        Vec3::new(-0.92, -0.38, 0.0).normalize(),
    ));

    // Pouce gauche tactique indexé le long du rail gauche (sommet <= +0.036 pour laisser l'optique Red Dot 100 % dégagée)
    let thumb_thenar = Vec3::new(-hw - 0.015, -0.001, 0.026);
    let thumb_mcp = Vec3::new(-hw - 0.013, 0.009, 0.016);
    let thumb_ip = Vec3::new(-hw - 0.010, 0.023, -0.008);
    let thumb_tip = Vec3::new(-hw - 0.008, 0.031, -0.034);
    let thumb_glove_mesh = meshes.add(build_glove_finger_cuff_mesh(
        thumb_thenar,
        thumb_mcp.lerp(thumb_ip, 0.72),
        0.014,
        0.0096,
        Vec3::new(-0.85, 0.52, 0.0).normalize(),
    ));
    let thumb_skin_mesh = meshes.add(build_anatomical_finger_skin_mesh(
        &[thumb_mcp.lerp(thumb_ip, 0.58), thumb_ip, thumb_tip],
        &[0.0092, 0.0086, 0.0073],
        Vec3::new(-0.86, 0.50, 0.0).normalize(),
    ));

    // 4 doigts gauches continus passant sous le fût et remontant agripper le flanc droit
    let mut support_fingers = Vec::with_capacity(4);
    for (kz, reach_y, r_scale) in [
        (-0.026f32, 0.023f32, 0.96f32),
        (-0.010, 0.026, 1.00),
        (0.006, 0.023, 0.97),
        (0.021, 0.018, 0.90),
    ] {
        let f0 = Vec3::new(-hw - 0.010, -0.013, kz);
        let f1 = Vec3::new(hw * 0.52, -0.017, kz);
        let f2 = Vec3::new(hw + 0.009, 0.002, kz - 0.002);
        let f3 = Vec3::new(hw + 0.007, reach_y, kz - 0.003);
        let f_glove = meshes.add(build_glove_finger_cuff_mesh(
            f0,
            f0.lerp(f1, 0.86),
            0.0086 * r_scale,
            0.0079 * r_scale,
            Vec3::NEG_Y,
        ));
        let f_skin = meshes.add(build_anatomical_finger_skin_mesh(
            &[f0.lerp(f1, 0.72), f1, f2, f3],
            &[
                0.0077 * r_scale,
                0.0074 * r_scale,
                0.0068 * r_scale,
                0.0057 * r_scale,
            ],
            Vec3::X,
        ));
        support_fingers.push((f_glove, f_skin, f2, f3, 0.0057 * r_scale));
    }

    // Poignet gauche ovale + bracelet NATO + montre chronographe tactique
    let wrist_glove = Vec3::new(-hw - 0.020, -0.011, 0.036);
    let wrist_mid = Vec3::new(-hw - 0.026, -0.013, 0.046);
    let wrist_anchor = left_wrist_local_anchor(hw);
    let wrist_end = wrist_anchor + Vec3::new(-0.010, -0.006, 0.018);

    let strap_mesh = meshes.add(build_lofted_mesh(
        &[
            LoftStation::plain(wrist_glove, Vec3::Y, 0.0268, 0.0218, 0.0),
            LoftStation::plain(wrist_mid, Vec3::Y, 0.0272, 0.0222, 0.5),
        ],
        18,
        true,
        true,
        2.0,
    ));
    let wrist_skin_mesh = meshes.add(build_lofted_mesh(
        &[
            LoftStation {
                center: wrist_mid,
                up_hint: Vec3::Y,
                rx: 0.0248,
                ry: 0.0198,
                flatten_bottom: 0.12,
                dorsal_ridge: 0.06,
                fold_amp: 0.0,
                fold_phase: 0.0,
                v_coord: 0.2,
            },
            LoftStation {
                center: wrist_end,
                up_hint: Vec3::Y,
                rx: 0.0260,
                ry: 0.0210,
                flatten_bottom: 0.10,
                dorsal_ridge: 0.05,
                fold_amp: 0.0,
                fold_phase: 0.0,
                v_coord: 0.75,
            },
        ],
        18,
        false,
        true,
        1.4,
    ));

    let watch_pos = wrist_anchor + Vec3::new(-0.004, -0.002, 0.007);
    let watch_band_mesh = meshes.add(build_lofted_mesh(
        &[
            LoftStation::plain(
                watch_pos - Vec3::new(-0.004, -0.002, 0.007),
                Vec3::Y,
                0.0272,
                0.0225,
                0.0,
            ),
            LoftStation::plain(
                watch_pos + Vec3::new(-0.004, -0.002, 0.007),
                Vec3::Y,
                0.0276,
                0.0228,
                0.55,
            ),
        ],
        20,
        true,
        true,
        2.5,
    ));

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
            // 1. Mitaine tactique + coque carbone + coussin palmaire suédé sous le fût
            hand.spawn((Mesh3d(palm_mesh), MeshMaterial3d(assets.glove_mat.clone())));
            hand.spawn((
                Mesh3d(knuckle_bridge_mesh),
                MeshMaterial3d(assets.knuckle_mat.clone()),
            ));
            hand.spawn((
                Mesh3d(assets.unit_sphere.clone()),
                MeshMaterial3d(assets.suede_palm_mat.clone()),
                Transform::from_xyz(-hw * 0.35, -0.015, 0.002)
                    .with_scale(Vec3::new(hw * 0.65 + 0.012, 0.0085, 0.028)),
            ));

            // 2. Pouce gauche C-clamp + ongle bombé
            hand.spawn((
                Mesh3d(thumb_glove_mesh),
                MeshMaterial3d(assets.glove_mat.clone()),
            ));
            hand.spawn((
                Mesh3d(thumb_skin_mesh),
                MeshMaterial3d(assets.skin_mat.clone()),
            ));
            spawn_aligned_fingernail(
                hand,
                assets.thumb_nail_mesh.clone(),
                assets.nail_mat.clone(),
                thumb_ip,
                thumb_tip,
                Vec3::new(-0.88, 0.44, 0.14).normalize(),
                0.0073,
            );

            // 3. Quatre doigts de soutien continus + ongles
            for (f_glove, f_skin, f2, f3, r_tip) in support_fingers {
                hand.spawn((Mesh3d(f_glove), MeshMaterial3d(assets.glove_mat.clone())));
                hand.spawn((Mesh3d(f_skin), MeshMaterial3d(assets.skin_mat.clone())));
                spawn_aligned_fingernail(
                    hand,
                    assets.finger_nail_mesh.clone(),
                    assets.nail_mat.clone(),
                    f2,
                    f3,
                    Vec3::new(0.95, 0.20, -0.15).normalize(),
                    r_tip,
                );
            }

            // 4. Sangle poignet + peau + Montre Chronographe Tactique orientée vers l'oeil du tireur
            hand.spawn((Mesh3d(strap_mesh), MeshMaterial3d(assets.strap_mat.clone())));
            hand.spawn((
                Mesh3d(wrist_skin_mesh),
                MeshMaterial3d(assets.skin_mat.clone()),
            ));
            hand.spawn((
                Mesh3d(watch_band_mesh),
                MeshMaterial3d(assets.cuff_mat.clone()),
            ));

            let dial_normal = Vec3::new(0.44, 0.85, -0.28).normalize();
            let dial_rot = Quat::from_rotation_arc(Vec3::Y, dial_normal);
            let dial_center = watch_pos + dial_normal * 0.0225;

            // Boîtier titane gunmetal + cornes (lugs) + couronne et poussoirs chrono
            hand.spawn((
                Mesh3d(assets.unit_cylinder.clone()),
                MeshMaterial3d(assets.watch_case_mat.clone()),
                Transform::from_translation(dial_center)
                    .with_rotation(dial_rot)
                    .with_scale(Vec3::new(0.0152, 0.0062, 0.0152)),
            ));
            hand.spawn((
                Mesh3d(assets.unit_box.clone()),
                MeshMaterial3d(assets.watch_case_mat.clone()),
                Transform::from_translation(dial_center - dial_normal * 0.0005)
                    .with_rotation(dial_rot)
                    .with_scale(Vec3::new(0.014, 0.0045, 0.035)),
            ));
            // Couronne moletée + 2 poussoirs latéraux
            let crown_axis = dial_rot * Vec3::X;
            for (z_off, r_btn) in [(0.0f32, 0.0022f32), (-0.0065, 0.0014), (0.0065, 0.0014)] {
                let btn_pos =
                    dial_center + crown_axis * 0.0158 + (dial_rot * Vec3::Z) * z_off;
                hand.spawn((
                    Mesh3d(assets.unit_cylinder.clone()),
                    MeshMaterial3d(assets.watch_case_mat.clone()),
                    Transform::from_translation(btn_pos)
                        .with_rotation(Quat::from_rotation_arc(Vec3::Y, crown_axis))
                        .with_scale(Vec3::new(r_btn, 0.0032, r_btn)),
                ));
            }
            // Lunette tachymétrique biseautée
            hand.spawn((
                Mesh3d(assets.watch_ring.clone()),
                MeshMaterial3d(assets.watch_case_mat.clone()),
                Transform::from_translation(dial_center + dial_normal * 0.0029)
                    .with_rotation(dial_rot),
            ));
            // Écran OLED haute précision
            hand.spawn((
                Mesh3d(assets.unit_cylinder.clone()),
                MeshMaterial3d(assets.watch_screen_mat.clone()),
                Transform::from_translation(dial_center + dial_normal * 0.0028)
                    .with_rotation(dial_rot)
                    .with_scale(Vec3::new(0.0124, 0.0010, 0.0124)),
            ));
            // Verre saphir légèrement bombé captant les reflets spéculaires
            hand.spawn((
                Mesh3d(assets.unit_sphere.clone()),
                MeshMaterial3d(assets.watch_glass_mat.clone()),
                Transform::from_translation(dial_center + dial_normal * 0.0033)
                    .with_rotation(dial_rot)
                    .with_scale(Vec3::new(0.0125, 0.0018, 0.0125)),
            ));
        });
}

/// Construit les deux bras articulés complets (avant-bras + bras supérieur à plis 3D, manchette et écusson tactique)
/// qui relient en continu les poignets du tireur à ses épaules via IK à 2 os.
pub fn spawn_operator_articulated_arms(
    weapon_parent: &mut ChildSpawnerCommands,
    assets: &OperatorHandAssets,
) {
    for is_right in [true, false] {
        let side_sgn = if is_right { 1.0f32 } else { -1.0f32 };

        // Avant-bras (poignet z=0 -> coude z=1) avec manchette tactique resserrée
        weapon_parent
            .spawn((
                Transform::default(),
                Visibility::default(),
                OperatorForearm { is_right },
            ))
            .with_children(|forearm| {
                forearm.spawn((
                    Mesh3d(assets.forearm_sleeve_mesh.clone()),
                    MeshMaterial3d(assets.sleeve_mat.clone()),
                ));
                // Patte de serrage velcro à la manchette (z ~ 0.05)
                forearm.spawn((
                    Mesh3d(assets.unit_cylinder.clone()),
                    MeshMaterial3d(assets.cuff_mat.clone()),
                    Transform::from_xyz(0.0, 0.0, 0.035)
                        .with_rotation(Quat::from_rotation_x(FRAC_PI_2))
                        .with_scale(Vec3::new(0.0298, 0.052, 0.0248)),
                ));
                forearm.spawn((
                    Mesh3d(assets.unit_box.clone()),
                    MeshMaterial3d(assets.strap_mat.clone()),
                    Transform::from_xyz(side_sgn * 0.027, 0.006, 0.042)
                        .with_scale(Vec3::new(0.005, 0.014, 0.038)),
                ));
            });

        // Bras supérieur (coude z=0 -> épaule z=1) avec renfort de coude et panneau velcro d'épaule
        weapon_parent
            .spawn((
                Transform::default(),
                Visibility::default(),
                OperatorUpperArm { is_right },
            ))
            .with_children(|upper| {
                upper.spawn((
                    Mesh3d(assets.upper_arm_sleeve_mesh.clone()),
                    MeshMaterial3d(assets.sleeve_mat.clone()),
                ));
                // Coudière tactique souple intégrée au coude (z ~ 0.05)
                upper.spawn((
                    Mesh3d(assets.unit_sphere.clone()),
                    MeshMaterial3d(assets.cuff_mat.clone()),
                    Transform::from_xyz(side_sgn * 0.008, -0.024, 0.06)
                        .with_scale(Vec3::new(0.034, 0.026, 0.068)),
                ));
                // Panneau velcro tactique sur la poche d'épaule BDU
                upper.spawn((
                    Mesh3d(assets.unit_box.clone()),
                    MeshMaterial3d(assets.patch_mat.clone()),
                    Transform::from_xyz(side_sgn * 0.052, 0.006, 0.56)
                        .with_scale(Vec3::new(0.006, 0.052, 0.095)),
                ));
            });
    }
}

/// Construit les montures mécaniques réalistes du Fusil Chromatique :
/// - Berceau de confinement magnétique sur rail autour du cristal prismatique
/// - Manchon accélérateur ventilé en gunmetal autour de l'anneau de bouche
pub fn spawn_chroma_blaster_mechanical_mounts(
    body: &mut ChildSpawnerCommands,
    meshes: &mut Assets<Mesh>,
    assets: &OperatorHandAssets,
    has_prism: bool,
    has_muzzle_ring: bool,
) {
    if has_prism {
        // Embase usinée + 2 griffes de confinement encadrant le prisme à (0.0, 0.145, -0.02)
        body.spawn((
            Mesh3d(assets.unit_box.clone()),
            MeshMaterial3d(assets.blaster_mount_mat.clone()),
            Transform::from_xyz(0.0, 0.088, -0.02).with_scale(Vec3::new(0.044, 0.018, 0.096)),
        ));
        for z_claw in [-0.056f32, 0.016f32] {
            let dir_to_core = Vec3::new(0.0, 0.052, (-0.02 - z_claw) * 0.35).normalize();
            body.spawn((
                Mesh3d(assets.unit_box.clone()),
                MeshMaterial3d(assets.blaster_mount_mat.clone()),
                Transform::from_xyz(0.0, 0.108, z_claw)
                    .with_rotation(Quat::from_rotation_arc(Vec3::Y, dir_to_core))
                    .with_scale(Vec3::new(0.024, 0.036, 0.011)),
            ));
        }
        body.spawn((
            Mesh3d(meshes.add(
                Torus::new(0.0045, 0.034)
                    .mesh()
                    .minor_resolution(10)
                    .major_resolution(24)
                    .build(),
            )),
            MeshMaterial3d(assets.watch_case_mat.clone()),
            Transform::from_xyz(0.0, 0.102, -0.02),
        ));
    }

    if has_muzzle_ring {
        // Manchon de bouche anodisé ventilé + ailettes dissipatrices autour de (0.0, 0.03, -0.34)
        body.spawn((
            Mesh3d(assets.unit_cylinder.clone()),
            MeshMaterial3d(assets.blaster_mount_mat.clone()),
            Transform::from_xyz(0.0, 0.03, -0.315)
                .with_rotation(Quat::from_rotation_x(FRAC_PI_2))
                .with_scale(Vec3::new(0.043, 0.058, 0.043)),
        ));
        // Âme sombre du canon
        body.spawn((
            Mesh3d(assets.unit_cylinder.clone()),
            MeshMaterial3d(assets.knuckle_mat.clone()),
            Transform::from_xyz(0.0, 0.03, -0.345)
                .with_rotation(Quat::from_rotation_x(FRAC_PI_2))
                .with_scale(Vec3::new(0.026, 0.016, 0.026)),
        ));
        for i in 0..3 {
            let ang = (i as f32 / 3.0) * TAU + FRAC_PI_2;
            let offset = Vec3::new(ang.cos() * 0.054, 0.03 + ang.sin() * 0.054, -0.328);
            body.spawn((
                Mesh3d(assets.unit_box.clone()),
                MeshMaterial3d(assets.watch_case_mat.clone()),
                Transform::from_translation(offset)
                    .with_rotation(Quat::from_rotation_z(ang))
                    .with_scale(Vec3::new(0.014, 0.008, 0.058)),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_valid_tangent_mapped_mesh(mesh: &Mesh, label: &str) {
        assert!(
            mesh.attribute(Mesh::ATTRIBUTE_POSITION).is_some(),
            "{label}: ATTRIBUTE_POSITION manquant"
        );
        let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(normals)) =
            mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
        else {
            panic!("{label}: ATTRIBUTE_NORMAL manquant");
        };
        assert!(!normals.is_empty(), "{label}: aucun sommet");
        for n in normals {
            let len = Vec3::from_array(*n).length();
            assert!(
                len.is_finite() && (len - 1.0).abs() < 0.02,
                "{label}: normale non unitaire ({n:?}, len={len})"
            );
        }
        assert!(
            mesh.attribute(Mesh::ATTRIBUTE_UV_0).is_some(),
            "{label}: ATTRIBUTE_UV_0 manquant"
        );
        assert!(
            mesh.attribute(Mesh::ATTRIBUTE_TANGENT).is_some(),
            "{label}: ATTRIBUTE_TANGENT manquant (requis pour le normal mapping PBR)"
        );
    }

    #[test]
    fn procedural_anatomical_arm_and_hand_meshes_have_unit_normals_and_mikktspace_tangents() {
        assert_valid_tangent_mapped_mesh(&build_unit_forearm_sleeve_mesh(), "forearm_sleeve");
        assert_valid_tangent_mapped_mesh(&build_unit_upper_arm_sleeve_mesh(), "upper_arm_sleeve");
        assert_valid_tangent_mapped_mesh(
            &build_glove_palm_chassis_mesh(true, 0.017),
            "right_glove_palm",
        );
        assert_valid_tangent_mapped_mesh(
            &build_glove_palm_chassis_mesh(false, 0.029),
            "left_glove_palm",
        );
        assert_valid_tangent_mapped_mesh(
            &build_anatomical_finger_skin_mesh(
                &[
                    Vec3::new(0.0, 0.0, 0.0),
                    Vec3::new(0.0, 0.002, -0.018),
                    Vec3::new(0.0, -0.001, -0.034),
                ],
                &[0.0085, 0.0078, 0.0064],
                Vec3::Y,
            ),
            "finger_skin",
        );
        assert_valid_tangent_mapped_mesh(
            &build_glove_finger_cuff_mesh(
                Vec3::ZERO,
                Vec3::new(0.0, 0.0, -0.018),
                0.009,
                0.008,
                Vec3::Y,
            ),
            "glove_finger_cuff",
        );
        assert_valid_tangent_mapped_mesh(
            &build_carbon_knuckle_bridge_mesh(
                &[
                    Vec3::new(0.04, 0.02, -0.01),
                    Vec3::new(0.04, 0.007, -0.01),
                    Vec3::new(0.04, -0.007, -0.01),
                    Vec3::new(0.04, -0.02, -0.01),
                ],
                Vec3::X,
            ),
            "carbon_knuckle_bridge",
        );
        assert_valid_tangent_mapped_mesh(
            &build_curved_fingernail_mesh(0.008, 0.010, 0.0015),
            "curved_fingernail",
        );
        assert_valid_tangent_mapped_mesh(&build_muzzle_flash_star_mesh(), "muzzle_flash_3d");
        assert_valid_tangent_mapped_mesh(&build_brass_casing_556_mesh(), "brass_casing_556");
    }

    #[test]
    fn procedural_pbr_maps_use_srgb_for_albedo_and_linear_unorm_for_normals_and_orm() {
        for (label, (albedo, normal, orm)) in [
            ("skin", build_human_skin_pbr_maps()),
            ("glove_leather", build_tactical_glove_leather_pbr_maps()),
            ("carbon_fiber", build_carbon_fiber_pbr_maps()),
            ("ripstop_sleeve", build_ripstop_sleeve_pbr_maps()),
            ("ballistic_webbing", build_ballistic_webbing_pbr_maps()),
        ] {
            assert_eq!(
                albedo.texture_descriptor.format,
                TextureFormat::Rgba8UnormSrgb,
                "{label}: albédo doit être sRGB"
            );
            assert_eq!(
                normal.texture_descriptor.format,
                TextureFormat::Rgba8Unorm,
                "{label}: normal map doit être linéaire (Rgba8Unorm)"
            );
            assert_eq!(
                orm.texture_descriptor.format,
                TextureFormat::Rgba8Unorm,
                "{label}: ORM map doit être linéaire (Rgba8Unorm)"
            );
        }

        let watch = build_tactical_watch_oled_texture();
        assert_eq!(watch.texture_descriptor.size.width, 256);
        assert_eq!(watch.texture_descriptor.format, TextureFormat::Rgba8UnormSrgb);

        let (wep_nrm, wep_orm) = build_anodized_weapon_detail_maps();
        assert_eq!(wep_nrm.texture_descriptor.format, TextureFormat::Rgba8Unorm);
        assert_eq!(wep_orm.texture_descriptor.format, TextureFormat::Rgba8Unorm);
    }

    #[test]
    fn two_bone_shoulder_elbow_wrist_ik_maintains_anatomical_continuity_and_clears_sightline() {
        let shoulder_l = Vec3::new(-0.21, -0.26, 0.08);
        let pole_l = Vec3::new(-0.48, -0.85, 0.16).normalize();

        // Teste au jugé, en visée Red Dot, à l'extraction basse du chargeur et au tirage du levier d'armement
        for (pose_name, wrist_cam) in [
            ("tir au jugé", Vec3::new(0.16, -0.24, -0.60)),
            ("visée Red Dot", Vec3::new(-0.06, -0.14, -0.37)),
            ("extraction chargeur", Vec3::new(0.15, -0.52, -0.45)),
            ("armement culasse", Vec3::new(0.12, -0.14, -0.24)),
        ] {
            let elbow = solve_two_bone_arm_ik(shoulder_l, wrist_cam, 0.305, 0.290, pole_l);
            assert!(elbow.is_finite(), "{pose_name}: coude invalide");
            assert!(
                elbow.y < wrist_cam.y.max(shoulder_l.y) - 0.03,
                "{pose_name}: le coude doit fléchir naturellement vers le bas ({elbow:?})"
            );
            // Vérifie que ni le coude ni l'avant-bras ne croisent l'axe optique central (0, 0, z)
            assert!(
                elbow.y < -0.12,
                "{pose_name}: le bras ne doit jamais masquer l'axe de visée ({elbow:?})"
            );

            let fa_tf = orient_unit_limb_segment(wrist_cam, elbow, Vec3::Y, 0.0);
            let reconstructed_end = fa_tf.transform_point(Vec3::Z);
            assert!(
                reconstructed_end.distance(elbow) < 1e-4,
                "{pose_name}: l'avant-bras doit joindre exactement le poignet au coude"
            );
        }
    }
}
