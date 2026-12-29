use std::sync::atomic::{AtomicU32, Ordering};

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use rand::Rng;

use crate::map::MapEntity;

const SPLATTER_VARIANTS: usize = 4;
const MAX_PAINT_SPLATTERS: u32 = 180;

/// Palette joyeuse et colorée (style bonbon / arc-en-ciel pastel) utilisée
/// pour les projectiles, les confettis et les explosions non réalistes.
pub const CHROMA_PALETTE: [Color; 7] = [
    Color::srgb(1.00, 0.34, 0.62), // Rose bonbon
    Color::srgb(0.18, 0.85, 0.96), // Cyan lumineux
    Color::srgb(1.00, 0.84, 0.20), // Jaune soleil
    Color::srgb(0.30, 0.92, 0.54), // Vert menthe
    Color::srgb(1.00, 0.56, 0.22), // Mandarine vive
    Color::srgb(0.68, 0.44, 1.00), // Lavande électrique
    Color::srgb(0.36, 0.66, 1.00), // Bleu azur
];

/// Ressource partagée contenant les maillages pré-créés pour les particules festives
/// et les tâches de peinture sur les murs.
#[derive(Resource)]
pub struct EffectAssets {
    pub confetti_cube: Handle<Mesh>,
    pub bubble_sphere: Handle<Mesh>,
    pub star_diamond: Handle<Mesh>,
    pub shockwave_sphere: Handle<Mesh>,
    pub splatter_quad: Handle<Mesh>,
    pub palette_materials: Vec<Handle<StandardMaterial>>,
    pub splatter_materials: Vec<Vec<Handle<StandardMaterial>>>,
    pub splatter_seq: AtomicU32,
}

impl EffectAssets {
    pub fn new(
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Self {
        let palette_materials = CHROMA_PALETTE
            .iter()
            .map(|&color| {
                let lin = color.to_linear();
                materials.add(StandardMaterial {
                    base_color: color,
                    emissive: LinearRgba::new(lin.red * 1.8, lin.green * 1.8, lin.blue * 1.8, 1.0),
                    perceptual_roughness: 0.25,
                    metallic: 0.05,
                    ..default()
                })
            })
            .collect();

        let splatter_textures: Vec<Handle<Image>> = (0..SPLATTER_VARIANTS)
            .map(|variant| images.add(build_paint_splatter_texture(variant as u32 + 1)))
            .collect();

        let splatter_materials = CHROMA_PALETTE
            .iter()
            .map(|&color| {
                let lin = color.to_linear();
                splatter_textures
                    .iter()
                    .map(|tex| {
                        materials.add(StandardMaterial {
                            base_color: color,
                            base_color_texture: Some(tex.clone()),
                            emissive: LinearRgba::new(
                                lin.red * 0.28,
                                lin.green * 0.28,
                                lin.blue * 0.28,
                                1.0,
                            ),
                            perceptual_roughness: 0.22,
                            metallic: 0.04,
                            alpha_mode: AlphaMode::Blend,
                            ..default()
                        })
                    })
                    .collect()
            })
            .collect();

        Self {
            confetti_cube: meshes.add(Cuboid::new(0.18, 0.07, 0.18)),
            bubble_sphere: meshes.add(Sphere::new(0.16).mesh().ico(2).unwrap()),
            star_diamond: meshes.add(Sphere::new(0.19).mesh().ico(0).unwrap()),
            shockwave_sphere: meshes.add(Sphere::new(1.0).mesh().ico(3).unwrap()),
            splatter_quad: meshes.add(Rectangle::new(2.0, 2.0)),
            palette_materials,
            splatter_materials,
            splatter_seq: AtomicU32::new(0),
        }
    }

    pub fn random_material(&self, rng: &mut impl Rng) -> Handle<StandardMaterial> {
        let idx = rng.gen_range(0..self.palette_materials.len());
        self.palette_materials[idx].clone()
    }
}

/// Génère une texture procédurale RGBA de tâche de peinture organique (centre irrégulier,
/// éclaboussures radiales et gouttelettes satellites) teintée par `StandardMaterial::base_color`.
fn build_paint_splatter_texture(seed: u32) -> Image {
    const SIZE: usize = 128;
    let mut state = seed.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let mut next_f32 = || -> f32 {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((state >> 8) as f32) / ((1u32 << 24) as f32)
    };

    let p1 = next_f32() * std::f32::consts::TAU;
    let p2 = next_f32() * std::f32::consts::TAU;
    let p3 = next_f32() * std::f32::consts::TAU;
    let p4 = next_f32() * std::f32::consts::TAU;

    // Traînées / lobes d'éclaboussure rayonnant autour du centre
    let streak_count = 6;
    let mut streaks: Vec<(Vec2, f32, f32, f32)> = Vec::with_capacity(streak_count);
    for i in 0..streak_count {
        let base_angle = (i as f32 / streak_count as f32) * std::f32::consts::TAU;
        let angle = base_angle + (next_f32() - 0.5) * 0.55;
        let dir = Vec2::new(angle.cos(), angle.sin());
        let length = 0.50 + next_f32() * 0.34;
        let base_w = 0.085 + next_f32() * 0.055;
        let tip_w = 0.045 + next_f32() * 0.04;
        streaks.push((dir, length, base_w, tip_w));
    }

    // Petites gouttelettes satellites autour de la tâche principale
    let drop_count = 12;
    let mut drops: Vec<(Vec2, f32)> = Vec::with_capacity(drop_count);
    for _ in 0..drop_count {
        let angle = next_f32() * std::f32::consts::TAU;
        let dist = 0.54 + next_f32() * 0.36;
        let radius = 0.028 + next_f32() * 0.052;
        drops.push((Vec2::new(angle.cos() * dist, angle.sin() * dist), radius));
    }

    let mut pixels = vec![0u8; SIZE * SIZE * 4];
    for py in 0..SIZE {
        let v = ((py as f32 + 0.5) / SIZE as f32) * 2.0 - 1.0;
        for px in 0..SIZE {
            let u = ((px as f32 + 0.5) / SIZE as f32) * 2.0 - 1.0;
            let p = Vec2::new(u, v);
            let r = p.length();
            let theta = v.atan2(u);

            // Distance signée au noyau organique (négative = à l'intérieur)
            let wobble = 0.42
                + 0.08 * (3.0 * theta + p1).sin()
                + 0.06 * (5.0 * theta + p2).cos()
                + 0.04 * (7.0 * theta + p3).sin()
                + 0.025 * (11.0 * theta + p4).cos();
            let mut sdf = r - wobble;

            // Union avec les éclaboussures radiales (capsules effilées + bout arrondi)
            for &(dir, length, base_w, tip_w) in &streaks {
                let proj = p.dot(dir).clamp(0.0, length);
                let frac = proj / length;
                let w = base_w * (1.0 - frac) + tip_w * frac;
                let d_seg = (p - dir * proj).length() - w;
                let d_tip = (p - dir * length).length() - (tip_w * 1.25);
                sdf = sdf.min(d_seg).min(d_tip);
            }

            // Union avec les gouttelettes satellites
            for &(center, radius) in &drops {
                let d_drop = (p - center).length() - radius;
                sdf = sdf.min(d_drop);
            }

            // Anti-aliasing doux sur le contour
            let alpha = ((0.018 - sdf) / 0.038).clamp(0.0, 1.0);
            let alpha_smooth = alpha * alpha * (3.0 - 2.0 * alpha);

            // Légère nuance peinture fraîche (bord légèrement plus dense, reflet doux)
            let rim = ((-sdf) / 0.09).clamp(0.0, 1.0);
            let highlight = (1.0 - (p - Vec2::new(-0.14, -0.14)).length() / 0.45).clamp(0.0, 1.0);
            let shade = (224.0 + rim * 22.0 + highlight * 14.0).clamp(0.0, 255.0) as u8;

            let idx = (py * SIZE + px) * 4;
            pixels[idx] = shade;
            pixels[idx + 1] = shade;
            pixels[idx + 2] = shade;
            pixels[idx + 3] = (alpha_smooth * 245.0).round() as u8;
        }
    }

    let mut image = Image::new(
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
    image.sampler = ImageSampler::linear();
    image
}

#[derive(Component)]
pub struct ConfettiParticle {
    pub velocity: Vec3,
    pub spin: Vec3,
    pub gravity: f32,
    pub age: f32,
    pub lifetime: f32,
    pub base_scale: f32,
    pub bouncy: bool,
}

#[derive(Component)]
pub struct RainbowShockwave {
    pub age: f32,
    pub lifetime: f32,
    pub max_radius: f32,
    pub material: Handle<StandardMaterial>,
    pub base_color: Color,
}

#[derive(Component)]
pub struct FlashLight {
    pub age: f32,
    pub lifetime: f32,
    pub initial_intensity: f32,
}

/// Tâche de peinture plaquée sur un mur, un obstacle ou le sol après un impact de projectile.
#[derive(Component)]
pub struct PaintSplatter {
    pub age: f32,
    pub lifetime: f32,
    pub target_scale: f32,
    pub seq: u32,
}

/// Plaque une tâche de peinture colorée directement sur la surface touchée (`position`, `normal`).
pub fn spawn_paint_splatter(
    commands: &mut Commands,
    assets: &EffectAssets,
    position: Vec3,
    normal: Vec3,
    color_index: usize,
    max_radius: f32,
) {
    let normal = normal.normalize_or_zero();
    if normal.length_squared() < 0.5 {
        return;
    }

    let mut rng = rand::thread_rng();
    let seq = assets.splatter_seq.fetch_add(1, Ordering::Relaxed);
    let color_slot = color_index % assets.splatter_materials.len();
    let variant = rng.gen_range(0..assets.splatter_materials[color_slot].len());
    let mat = assets.splatter_materials[color_slot][variant].clone();

    let desired_radius: f32 = rng.gen_range(0.52..0.88);
    let radius = desired_radius.min(max_radius.max(0.18));

    // Léger décalage croissant selon l'ordre d'arrivée pour éviter tout z-fighting avec le mur et les tâches précédentes
    let layer_offset = 0.012 + (seq % 128) as f32 * 0.00035;
    let align = if normal.z < -0.999 {
        Quat::from_rotation_y(std::f32::consts::PI)
    } else {
        Quat::from_rotation_arc(Vec3::Z, normal)
    };
    let roll = Quat::from_rotation_z(rng.gen_range(0.0..std::f32::consts::TAU));

    commands.spawn((
        Mesh3d(assets.splatter_quad.clone()),
        MeshMaterial3d(mat),
        Transform::from_translation(position + normal * layer_offset)
            .with_rotation(align * roll)
            .with_scale(Vec3::splat(radius * 0.25)),
        PaintSplatter {
            age: 0.0,
            lifetime: 35.0,
            target_scale: radius,
            seq,
        },
        MapEntity,
    ));
}

/// Petite éclaboussure colorée (confettis + bulles) lors d'un impact sur un obstacle ou un robot.
pub fn spawn_paint_burst(
    commands: &mut Commands,
    assets: &EffectAssets,
    position: Vec3,
    color_index: usize,
) {
    let mut rng = rand::thread_rng();
    let main_mat = assets.palette_materials[color_index % assets.palette_materials.len()].clone();

    for i in 0..10 {
        let dir = Vec3::new(
            rng.gen_range(-1.0..1.0),
            rng.gen_range(0.2..1.2),
            rng.gen_range(-1.0..1.0),
        )
        .normalize_or_zero();
        let speed = rng.gen_range(2.5..6.8);
        let mesh = if i % 2 == 0 {
            assets.bubble_sphere.clone()
        } else {
            assets.confetti_cube.clone()
        };
        let mat = if i % 3 == 0 {
            assets.random_material(&mut rng)
        } else {
            main_mat.clone()
        };
        let scale = rng.gen_range(0.6..1.25);

        commands.spawn((
            Mesh3d(mesh),
            MeshMaterial3d(mat),
            Transform::from_translation(position).with_scale(Vec3::splat(scale)),
            ConfettiParticle {
                velocity: dir * speed,
                spin: Vec3::new(
                    rng.gen_range(-9.0..9.0),
                    rng.gen_range(-9.0..9.0),
                    rng.gen_range(-9.0..9.0),
                ),
                gravity: 11.0,
                age: 0.0,
                lifetime: rng.gen_range(0.38..0.72),
                base_scale: scale,
                bouncy: true,
            },
        ));
    }
}

/// Grande explosion colorée non réaliste : onde arc-en-ciel, étoiles, bulles flottantes
/// et pluie de confettis bondissants !
pub fn spawn_colorful_explosion(
    commands: &mut Commands,
    assets: &EffectAssets,
    materials: &mut Assets<StandardMaterial>,
    position: Vec3,
) {
    let mut rng = rand::thread_rng();

    // 1. Deux ondes de choc translucides multicolores (bulle festive qui grandit et disparaît)
    for ring_idx in 0..2 {
        let color = CHROMA_PALETTE[rng.gen_range(0..CHROMA_PALETTE.len())];
        let lin = color.to_linear();
        let wave_mat = materials.add(StandardMaterial {
            base_color: color.with_alpha(0.55),
            emissive: LinearRgba::new(lin.red * 2.2, lin.green * 2.2, lin.blue * 2.2, 1.0),
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            cull_mode: None,
            ..default()
        });

        commands.spawn((
            Mesh3d(assets.shockwave_sphere.clone()),
            MeshMaterial3d(wave_mat.clone()),
            Transform::from_translation(position).with_scale(Vec3::splat(0.2)),
            RainbowShockwave {
                age: 0.0,
                lifetime: 0.36 + ring_idx as f32 * 0.14,
                max_radius: 2.6 + ring_idx as f32 * 1.1,
                material: wave_mat,
                base_color: color,
            },
        ));
    }

    // 2. Pluie généreuse de 40 confettis, étoiles et bulles arc-en-ciel
    for i in 0..40 {
        let theta = rng.gen_range(0.0..std::f32::consts::TAU);
        let y_bias = rng.gen_range(0.15..1.35);
        let dir = Vec3::new(theta.cos(), y_bias, theta.sin()).normalize();
        let speed = rng.gen_range(4.0..12.5);

        let (mesh, gravity, bouncy) = match i % 3 {
            0 => (assets.confetti_cube.clone(), 13.5, true),
            1 => (assets.star_diamond.clone(), 9.0, true),
            // Les bulles flottent doucement vers le haut !
            _ => (assets.bubble_sphere.clone(), -2.4, false),
        };

        let scale = rng.gen_range(0.85..1.85);
        let mat = assets.random_material(&mut rng);

        commands.spawn((
            Mesh3d(mesh),
            MeshMaterial3d(mat),
            Transform::from_translation(position + dir * 0.25).with_scale(Vec3::splat(scale)),
            ConfettiParticle {
                velocity: dir * speed,
                spin: Vec3::new(
                    rng.gen_range(-12.0..12.0),
                    rng.gen_range(-12.0..12.0),
                    rng.gen_range(-12.0..12.0),
                ),
                gravity,
                age: 0.0,
                lifetime: rng.gen_range(0.75..1.55),
                base_scale: scale,
                bouncy,
            },
        ));
    }

    // 3. Flash lumineux coloré éphémère
    let flash_color = CHROMA_PALETTE[rng.gen_range(0..CHROMA_PALETTE.len())];
    commands.spawn((
        PointLight {
            color: flash_color,
            intensity: 420_000.0,
            range: 14.0,
            shadows_enabled: false,
            ..default()
        },
        Transform::from_translation(position + Vec3::Y * 0.4),
        FlashLight {
            age: 0.0,
            lifetime: 0.32,
            initial_intensity: 420_000.0,
        },
    ));
}

/// Effet d'apparition lumineuse lorsqu'un robot entre dans l'arène.
pub fn spawn_arrival_sparkles(
    commands: &mut Commands,
    assets: &EffectAssets,
    position: Vec3,
) {
    let mut rng = rand::thread_rng();
    for i in 0..12 {
        let angle = (i as f32 / 12.0) * std::f32::consts::TAU;
        let offset = Vec3::new(angle.cos() * 0.9, 0.2, angle.sin() * 0.9);
        let scale = rng.gen_range(0.6..1.1);
        commands.spawn((
            Mesh3d(assets.star_diamond.clone()),
            MeshMaterial3d(assets.random_material(&mut rng)),
            Transform::from_translation(position + offset).with_scale(Vec3::splat(scale)),
            ConfettiParticle {
                velocity: Vec3::new(angle.cos() * 1.4, rng.gen_range(2.8..5.0), angle.sin() * 1.4),
                spin: Vec3::new(4.0, 9.0, 4.0),
                gravity: 2.0,
                age: 0.0,
                lifetime: 0.65,
                base_scale: scale,
                bouncy: false,
            },
        ));
    }
}

pub fn update_effects(
    mut commands: Commands,
    time: Res<Time>,
    effect_assets: Res<EffectAssets>,
    mut particles: Query<(Entity, &mut Transform, &mut ConfettiParticle)>,
    mut shockwaves: Query<
        (Entity, &mut Transform, &mut RainbowShockwave),
        (Without<ConfettiParticle>, Without<PaintSplatter>),
    >,
    mut splatters: Query<
        (Entity, &mut Transform, &mut PaintSplatter),
        (Without<ConfettiParticle>, Without<RainbowShockwave>),
    >,
    mut lights: Query<(Entity, &mut PointLight, &mut FlashLight)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let dt = time.delta_secs();

    for (entity, mut transform, mut p) in &mut particles {
        p.age += dt;
        if p.age >= p.lifetime {
            commands.entity(entity).despawn();
            continue;
        }
        p.velocity.y -= p.gravity * dt;
        p.velocity *= (1.0 - 1.4 * dt).max(0.0);
        transform.translation += p.velocity * dt;

        if p.bouncy && transform.translation.y < 0.12 {
            transform.translation.y = 0.12;
            p.velocity.y = p.velocity.y.abs() * 0.58;
            p.velocity.x *= 0.82;
            p.velocity.z *= 0.82;
        }

        transform.rotate_x(p.spin.x * dt);
        transform.rotate_y(p.spin.y * dt);
        transform.rotate_z(p.spin.z * dt);

        let progress = p.age / p.lifetime;
        let shrink = if progress < 0.7 {
            1.0
        } else {
            ((1.0 - progress) / 0.3).max(0.0)
        };
        transform.scale = Vec3::splat(p.base_scale * shrink);
    }

    for (entity, mut transform, mut wave) in &mut shockwaves {
        wave.age += dt;
        if wave.age >= wave.lifetime {
            commands.entity(entity).despawn();
            continue;
        }
        let progress = (wave.age / wave.lifetime).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - progress).powi(3);
        let radius = 0.25 + eased * wave.max_radius;
        transform.scale = Vec3::splat(radius);

        if let Some(mat) = materials.get_mut(&wave.material) {
            mat.base_color = wave.base_color.with_alpha((1.0 - progress).powi(2) * 0.52);
        }
    }

    for (entity, mut light, mut flash) in &mut lights {
        flash.age += dt;
        if flash.age >= flash.lifetime {
            commands.entity(entity).despawn();
            continue;
        }
        let progress = flash.age / flash.lifetime;
        light.intensity = flash.initial_intensity * (1.0 - progress).powi(2);
    }

    let latest_seq = effect_assets.splatter_seq.load(Ordering::Relaxed);
    let min_keep_seq = latest_seq.saturating_sub(MAX_PAINT_SPLATTERS);

    for (entity, mut transform, mut splat) in &mut splatters {
        if splat.seq < min_keep_seq {
            splat.age = splat.age.max(splat.lifetime - 0.35);
        }
        splat.age += dt;
        if splat.age >= splat.lifetime {
            commands.entity(entity).despawn();
            continue;
        }

        let scale_factor = if splat.age < 0.08 {
            // Effet "splat" vif à l'impact avec léger dépassement
            let t = splat.age / 0.08;
            let eased = 1.0 - (1.0 - t).powi(3);
            0.25 + 0.83 * eased
        } else if splat.age < 0.14 {
            let t = (splat.age - 0.08) / 0.06;
            1.08 - 0.08 * t
        } else {
            let remaining = splat.lifetime - splat.age;
            if remaining < 0.35 {
                (remaining / 0.35).clamp(0.0, 1.0)
            } else {
                1.0
            }
        };

        transform.scale = Vec3::splat(splat.target_scale * scale_factor);
    }
}
