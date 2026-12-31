//! Ajoute une chaîne de mipmaps aux textures photographiques (JPG) des cartes, que Bevy charge
//! sans mipmaps : sans elles, pavés et tuiles scintillent dès quelques mètres.

use std::collections::HashSet;

use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;

use crate::alpine_scenery::{MipKind, build_mipmapped_rgba_image};

/// Ensemble des images photographiques déjà enrichies en mipmaps.
/// Indispensable car `build_mipmapped_rgba_image` utilise `RenderAssetUsages::RENDER_WORLD`,
/// ce qui fait retirer l'image de `Assets<Image>` côté CPU dès son upload GPU.
#[derive(Resource, Default)]
pub struct MipmapReadySet(pub HashSet<AssetId<Image>>);

pub fn generate_loaded_texture_mipmaps(
    mut events: EventReader<AssetEvent<Image>>,
    asset_server: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut mipmap_ready: Option<ResMut<MipmapReadySet>>,
) {
    let mut jobs = Vec::new();
    for event in events.read() {
        let AssetEvent::Added { id } = event else {
            continue;
        };
        if mipmap_ready.as_ref().is_some_and(|r| r.0.contains(id)) {
            continue;
        }
        let Some(path) = asset_server.get_path(*id) else {
            continue;
        };
        let path = path.path().to_string_lossy();
        if !path.starts_with("textures/medieval/") {
            continue;
        }
        let Some(image) = images.get(*id) else {
            continue;
        };
        let is_srgb = match image.texture_descriptor.format {
            TextureFormat::Rgba8UnormSrgb => true,
            TextureFormat::Rgba8Unorm => false,
            _ => continue,
        };
        let kind = if path.contains("/nor_") {
            MipKind::NormalMap
        } else {
            MipKind::Color
        };
        if let (1, Some(data)) = (image.texture_descriptor.mip_level_count, &image.data) {
            jobs.push((*id, image.width(), image.height(), data.clone(), is_srgb, kind));
        } else if image.texture_descriptor.mip_level_count > 1 {
            if let Some(ref mut ready) = mipmap_ready {
                ready.0.insert(*id);
            }
        }
    }
    if jobs.is_empty() {
        return;
    }

    let done: Vec<_> = std::thread::scope(|scope| {
        let workers: Vec<_> = jobs
            .into_iter()
            .map(|(id, w, h, data, srgb, kind)| {
                scope.spawn(move || {
                    (id, build_mipmapped_rgba_image(w, h, data, srgb, true, true, kind))
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap()).collect()
    });
    let changed: Vec<AssetId<Image>> = done.iter().map(|(id, _)| *id).collect();
    for (id, image) in done {
        images.insert(id, image);
        if let Some(ref mut ready) = mipmap_ready {
            ready.0.insert(id);
        }
    }

    // Un matériau garde l'ancienne texture GPU tant qu'il n'est pas lui-même marqué modifié
    let stale: Vec<_> = materials
        .iter()
        .filter(|(_, m)| {
            [
                &m.base_color_texture,
                &m.normal_map_texture,
                &m.metallic_roughness_texture,
                &m.occlusion_texture,
            ]
            .into_iter()
            .flatten()
            .any(|h| changed.contains(&h.id()))
        })
        .map(|(id, _)| id)
        .collect();
    for id in stale {
        materials.get_mut(id);
    }
}
