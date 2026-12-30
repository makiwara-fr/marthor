use std::fs;
use std::path::Path;

use bevy::prelude::*;
use bevy::window::{MonitorSelection, PresentMode, VideoModeSelection, WindowMode};
use serde::{Deserialize, Serialize};

pub const VIDEO_AUDIO_CONFIG_PATH: &str = "config/video_audio.toml";

/// Résolutions supportées par le jeu : 1080p (Full HD) ou 2160p (4K UHD).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ResolutionPreset {
    #[serde(rename = "1080p")]
    #[default]
    R1080p,
    #[serde(rename = "2160p")]
    R2160p,
}

impl ResolutionPreset {
    pub fn dimensions(self) -> (f32, f32) {
        match self {
            Self::R1080p => (1920.0, 1080.0),
            Self::R2160p => (3840.0, 2160.0),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::R1080p => "1920x1080 (1080p)",
            Self::R2160p => "3840x2160 (2160p)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WindowModeSetting {
    #[default]
    Windowed,
    BorderlessFullscreen,
    Fullscreen,
}

impl WindowModeSetting {
    pub fn to_bevy(self) -> WindowMode {
        match self {
            Self::Windowed => WindowMode::Windowed,
            Self::BorderlessFullscreen => {
                WindowMode::BorderlessFullscreen(MonitorSelection::Current)
            }
            Self::Fullscreen => {
                WindowMode::Fullscreen(MonitorSelection::Current, VideoModeSelection::Current)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum MsaaSetting {
    #[serde(rename = "off")]
    Off,
    #[serde(rename = "2x")]
    Sample2,
    #[serde(rename = "4x")]
    #[default]
    Sample4,
}

impl MsaaSetting {
    pub fn to_bevy(self) -> Msaa {
        match self {
            Self::Off => Msaa::Off,
            Self::Sample2 => Msaa::Sample2,
            Self::Sample4 => Msaa::Sample4,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoSettings {
    #[serde(default)]
    pub resolution: ResolutionPreset,
    #[serde(default)]
    pub window_mode: WindowModeSetting,
    #[serde(default = "default_true")]
    pub vsync: bool,
    #[serde(default = "default_fov")]
    pub fov_degrees: f32,
    #[serde(default)]
    pub msaa: MsaaSetting,
    #[serde(default = "default_true")]
    pub shadows: bool,
}

impl Default for VideoSettings {
    fn default() -> Self {
        Self {
            resolution: ResolutionPreset::R1080p,
            window_mode: WindowModeSetting::Windowed,
            vsync: true,
            fov_degrees: default_fov(),
            msaa: MsaaSetting::Sample4,
            shadows: true,
        }
    }
}

impl VideoSettings {
    pub fn present_mode(&self) -> PresentMode {
        if self.vsync {
            PresentMode::AutoVsync
        } else {
            PresentMode::AutoNoVsync
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioSettings {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_master")]
    pub master_volume: f32,
    #[serde(default = "default_sfx")]
    pub sfx_volume: f32,
    #[serde(default = "default_music")]
    pub music_volume: f32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            master_volume: default_master(),
            sfx_volume: default_sfx(),
            music_volume: default_music(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneralSettings {
    /// Langue de l'interface : `"auto"` (locale de l'ordinateur, anglais si non prise en charge)
    /// ou le code d'un fichier de `locales/` (`"en"`, `"fr"`…).
    #[serde(default = "default_language")]
    pub language: String,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self { language: default_language() }
    }
}

fn default_language() -> String {
    "auto".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, Resource)]
pub struct VideoAudioConfig {
    #[serde(default)]
    pub general: GeneralSettings,
    #[serde(default)]
    pub video: VideoSettings,
    #[serde(default)]
    pub audio: AudioSettings,
}

impl VideoAudioConfig {
    /// Charge `config/video_audio.toml` ou crée un fichier par défaut s'il n'existe pas.
    pub fn load_or_create() -> Self {
        let path = Path::new(VIDEO_AUDIO_CONFIG_PATH);
        if path.exists() {
            match fs::read_to_string(path) {
                Ok(content) => match toml::from_str::<VideoAudioConfig>(&content) {
                    Ok(mut cfg) => {
                        cfg.sanitize();
                        return cfg;
                    }
                    Err(err) => {
                        eprintln!(
                            "[Config] Erreur de lecture dans {}: {}. Valeurs par défaut (1080p) utilisées.",
                            VIDEO_AUDIO_CONFIG_PATH, err
                        );
                    }
                },
                Err(err) => {
                    eprintln!(
                        "[Config] Impossible d'ouvrir {}: {}. Valeurs par défaut (1080p) utilisées.",
                        VIDEO_AUDIO_CONFIG_PATH, err
                    );
                }
            }
        } else {
            let default_cfg = Self::default();
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(serialized) = toml::to_string_pretty(&default_cfg) {
                let header = "# Marthor - Configuration Vidéo (1080p / 2160p) & Son\n\n";
                let _ = fs::write(path, format!("{header}{serialized}"));
            }
            return default_cfg;
        }
        Self::default()
    }

    fn sanitize(&mut self) {
        self.video.fov_degrees = self.video.fov_degrees.clamp(60.0, 110.0);
        self.audio.master_volume = self.audio.master_volume.clamp(0.0, 1.0);
        self.audio.sfx_volume = self.audio.sfx_volume.clamp(0.0, 1.0);
        self.audio.music_volume = self.audio.music_volume.clamp(0.0, 1.0);
    }
}

fn default_true() -> bool {
    true
}
fn default_fov() -> f32 {
    75.0
}
fn default_master() -> f32 {
    0.80
}
fn default_sfx() -> f32 {
    0.90
}
fn default_music() -> f32 {
    0.30
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_project_video_audio_toml() {
        let content = fs::read_to_string(VIDEO_AUDIO_CONFIG_PATH)
            .expect("config/video_audio.toml doit exister");
        let cfg: VideoAudioConfig = toml::from_str(&content).expect("TOML valide");
        assert_eq!(cfg.video.resolution, ResolutionPreset::R1080p);
        assert_eq!(cfg.video.resolution.dimensions(), (1920.0, 1080.0));
        assert!(cfg.audio.enabled);
    }

    #[test]
    fn supports_2160p_resolution() {
        let raw = r#"
[video]
resolution = "2160p"
window_mode = "borderless_fullscreen"
vsync = false
fov_degrees = 85.0
msaa = "2x"
shadows = true

[audio]
enabled = true
master_volume = 0.5
sfx_volume = 0.8
music_volume = 0.2
"#;
        let cfg: VideoAudioConfig = toml::from_str(raw).expect("2160p TOML valide");
        assert_eq!(cfg.video.resolution, ResolutionPreset::R2160p);
        assert_eq!(cfg.video.resolution.dimensions(), (3840.0, 2160.0));
        assert_eq!(cfg.video.window_mode, WindowModeSetting::BorderlessFullscreen);
        assert_eq!(cfg.video.msaa, MsaaSetting::Sample2);
    }
}
