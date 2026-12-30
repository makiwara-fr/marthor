use std::collections::HashSet;
use std::fs;
use std::path::Path;

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput};
use bevy::prelude::*;
use serde::{Deserialize, Serialize};

pub const CONTROLS_CONFIG_PATH: &str = "config/controls.toml";

/// Mode de gestion clavier conforme aux standards internationaux modernes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InputMode {
    /// Standard W3C / SDL3 : position physique des touches (ZQSD sur AZERTY = WASD sur QWERTY).
    #[default]
    Physical,
    /// Interprétation logique selon la disposition OS (lettre produite par le clavier).
    Logical,
}

/// Pré-réglage de disposition internationale (labels HUD + bindings par défaut).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LayoutPreset {
    /// Déduit de la locale de l'ordinateur (France/Belgique → AZERTY, pays germaniques → QWERTZ,
    /// sinon QWERTY).
    #[default]
    Auto,
    Azerty,
    Qwerty,
    Qwertz,
    Colemak,
    Custom,
}

impl LayoutPreset {
    /// Remplace `Auto` par la disposition correspondant à la locale du système.
    pub fn effective(self) -> Self {
        if self != Self::Auto {
            return self;
        }
        match crate::i18n::keyboard_layout_for(&crate::i18n::detect_system_locale()) {
            "azerty" => Self::Azerty,
            "qwertz" => Self::Qwertz,
            _ => Self::Qwerty,
        }
    }

    pub fn display_name(self) -> String {
        match self {
            Self::Auto => self.effective().display_name(),
            Self::Azerty => "AZERTY (ZQSD)".to_string(),
            Self::Qwerty => "QWERTY (WASD)".to_string(),
            Self::Qwertz => "QWERTZ (WASD)".to_string(),
            Self::Colemak => "COLEMAK (WARS)".to_string(),
            Self::Custom => crate::i18n::t("layout.custom"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneralControls {
    #[serde(default)]
    pub input_mode: InputMode,
    #[serde(default)]
    pub layout_preset: LayoutPreset,
    #[serde(default = "default_true")]
    pub allow_arrow_keys: bool,
}

impl Default for GeneralControls {
    fn default() -> Self {
        Self {
            input_mode: InputMode::Physical,
            layout_preset: LayoutPreset::Auto,
            allow_arrow_keys: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MouseControls {
    #[serde(default = "default_sensitivity")]
    pub sensitivity: f32,
    #[serde(default)]
    pub invert_y: bool,
    #[serde(default = "default_fire_button")]
    pub fire_button: String,
    #[serde(default = "default_aim_button")]
    pub aim_button: String,
}

impl Default for MouseControls {
    fn default() -> Self {
        Self {
            sensitivity: default_sensitivity(),
            invert_y: false,
            fire_button: default_fire_button(),
            aim_button: default_aim_button(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyBindingsConfig {
    #[serde(default = "default_forward")]
    pub move_forward: String,
    #[serde(default = "default_backward")]
    pub move_backward: String,
    #[serde(default = "default_left")]
    pub move_left: String,
    #[serde(default = "default_right")]
    pub move_right: String,
    #[serde(default = "default_jump")]
    pub jump: String,
    #[serde(default = "default_sprint")]
    pub sprint: String,
    #[serde(default = "default_crouch")]
    pub crouch: String,
    #[serde(default = "default_reload_weapon")]
    pub reload_weapon: String,
    #[serde(default = "default_interact")]
    pub interact: String,
    #[serde(default = "default_pause")]
    pub pause: String,
    #[serde(default = "default_fullscreen")]
    pub toggle_fullscreen: String,
    #[serde(default = "default_mute")]
    pub toggle_mute: String,
    #[serde(default = "default_reload")]
    pub reload_config: String,
}

impl Default for KeyBindingsConfig {
    fn default() -> Self {
        Self {
            move_forward: default_forward(),
            move_backward: default_backward(),
            move_left: default_left(),
            move_right: default_right(),
            jump: default_jump(),
            sprint: default_sprint(),
            crouch: default_crouch(),
            reload_weapon: default_reload_weapon(),
            interact: default_interact(),
            pause: default_pause(),
            toggle_fullscreen: default_fullscreen(),
            toggle_mute: default_mute(),
            reload_config: default_reload(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, Resource)]
pub struct ControlsConfig {
    #[serde(default)]
    pub general: GeneralControls,
    #[serde(default)]
    pub mouse: MouseControls,
    #[serde(default)]
    pub bindings: KeyBindingsConfig,
}

impl ControlsConfig {
    /// Charge `config/controls.toml` ou crée le fichier par défaut s'il n'existe pas.
    pub fn load_or_create() -> Self {
        let path = Path::new(CONTROLS_CONFIG_PATH);
        if path.exists() {
            match fs::read_to_string(path) {
                Ok(content) => match toml::from_str::<ControlsConfig>(&content) {
                    Ok(mut cfg) => {
                        cfg.sanitize();
                        return cfg;
                    }
                    Err(err) => {
                        eprintln!(
                            "[Config] Erreur de lecture dans {}: {}. Valeurs par défaut utilisées.",
                            CONTROLS_CONFIG_PATH, err
                        );
                    }
                },
                Err(err) => {
                    eprintln!(
                        "[Config] Impossible d'ouvrir {}: {}. Valeurs par défaut utilisées.",
                        CONTROLS_CONFIG_PATH, err
                    );
                }
            }
        } else {
            let default_cfg = Self::default();
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(serialized) = toml::to_string_pretty(&default_cfg) {
                let header = "# Marthor - Configuration Clavier & Souris\n\n";
                let _ = fs::write(path, format!("{header}{serialized}"));
            }
            return default_cfg;
        }
        Self::default()
    }

    fn sanitize(&mut self) {
        self.mouse.sensitivity = self.mouse.sensitivity.clamp(0.02, 2.0);
    }

    pub fn resolve(&self) -> ResolvedControls {
        let preset = self.general.layout_preset.effective();
        let mode = self.general.input_mode;

        let (forward, backward, left, right, move_label) = match (mode, preset) {
            // Mode physique avec pré-réglage international :
            // Le bloc inversé en T (W/A/S/D physique) correspond toujours aux 4 touches ergonomiques
            // (ZQSD en AZERTY, WASD en QWERTY/QWERTZ, WARS en Colemak).
            (InputMode::Physical, LayoutPreset::Azerty) => (
                KeyBinding::Physical(KeyCode::KeyW),
                KeyBinding::Physical(KeyCode::KeyS),
                KeyBinding::Physical(KeyCode::KeyA),
                KeyBinding::Physical(KeyCode::KeyD),
                "Z Q S D".to_string(),
            ),
            (InputMode::Physical, LayoutPreset::Qwerty | LayoutPreset::Qwertz | LayoutPreset::Auto) => (
                KeyBinding::Physical(KeyCode::KeyW),
                KeyBinding::Physical(KeyCode::KeyS),
                KeyBinding::Physical(KeyCode::KeyA),
                KeyBinding::Physical(KeyCode::KeyD),
                "W A S D".to_string(),
            ),
            (InputMode::Physical, LayoutPreset::Colemak) => (
                KeyBinding::Physical(KeyCode::KeyW),
                KeyBinding::Physical(KeyCode::KeyS),
                KeyBinding::Physical(KeyCode::KeyA),
                KeyBinding::Physical(KeyCode::KeyD),
                "W A R S".to_string(),
            ),
            (InputMode::Logical, LayoutPreset::Azerty) => (
                KeyBinding::Logical("z".into()),
                KeyBinding::Logical("s".into()),
                KeyBinding::Logical("q".into()),
                KeyBinding::Logical("d".into()),
                "Z Q S D".to_string(),
            ),
            (InputMode::Logical, LayoutPreset::Qwerty | LayoutPreset::Qwertz | LayoutPreset::Auto) => (
                KeyBinding::Logical("w".into()),
                KeyBinding::Logical("s".into()),
                KeyBinding::Logical("a".into()),
                KeyBinding::Logical("d".into()),
                "W A S D".to_string(),
            ),
            (InputMode::Logical, LayoutPreset::Colemak) => (
                KeyBinding::Logical("w".into()),
                KeyBinding::Logical("r".into()),
                KeyBinding::Logical("a".into()),
                KeyBinding::Logical("s".into()),
                "W A R S".to_string(),
            ),
            (_, LayoutPreset::Custom) => {
                let fwd = parse_binding(&self.bindings.move_forward, mode, preset, KeyCode::KeyW);
                let bwd = parse_binding(&self.bindings.move_backward, mode, preset, KeyCode::KeyS);
                let lft = parse_binding(&self.bindings.move_left, mode, preset, KeyCode::KeyA);
                let rgt = parse_binding(&self.bindings.move_right, mode, preset, KeyCode::KeyD);
                let lbl = format!(
                    "{} {} {} {}",
                    self.bindings.move_forward.to_uppercase(),
                    self.bindings.move_left.to_uppercase(),
                    self.bindings.move_backward.to_uppercase(),
                    self.bindings.move_right.to_uppercase()
                );
                (fwd, bwd, lft, rgt, lbl)
            }
        };

        ResolvedControls {
            input_mode: mode,
            layout_preset: preset,
            allow_arrow_keys: self.general.allow_arrow_keys,
            mouse_sensitivity: self.mouse.sensitivity,
            invert_y: self.mouse.invert_y,
            fire_button: parse_mouse_button(&self.mouse.fire_button),
            aim_button: parse_mouse_button(&self.mouse.aim_button),
            move_forward: forward,
            move_backward: backward,
            move_left: left,
            move_right: right,
            jump: parse_binding(&self.bindings.jump, mode, preset, KeyCode::Space),
            sprint: parse_binding(&self.bindings.sprint, mode, preset, KeyCode::ShiftLeft),
            crouch: parse_binding(&self.bindings.crouch, mode, preset, KeyCode::ControlLeft),
            reload_weapon: parse_binding(
                &self.bindings.reload_weapon,
                mode,
                preset,
                KeyCode::KeyR,
            ),
            interact: parse_binding(
                &self.bindings.interact,
                mode,
                preset,
                KeyCode::KeyE,
            ),
            pause: parse_binding(&self.bindings.pause, mode, preset, KeyCode::Escape),
            toggle_fullscreen: parse_binding(
                &self.bindings.toggle_fullscreen,
                mode,
                preset,
                KeyCode::F11,
            ),
            toggle_mute: parse_binding(&self.bindings.toggle_mute, mode, preset, KeyCode::KeyM),
            reload_config: parse_binding(&self.bindings.reload_config, mode, preset, KeyCode::F5),
            move_label,
            jump_label: self.bindings.jump.clone(),
            sprint_label: self.bindings.sprint.clone(),
            crouch_label: self.bindings.crouch.clone(),
            reload_weapon_label: self.bindings.reload_weapon.clone(),
            interact_label: self.bindings.interact.clone(),
            pause_label: self.bindings.pause.clone(),
            mute_label: self.bindings.toggle_mute.clone(),
            reload_label: self.bindings.reload_config.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum KeyBinding {
    Physical(KeyCode),
    Logical(String),
}

/// Contrôles résolus prêts à l'emploi par les systèmes de gameplay.
#[derive(Debug, Clone, Resource)]
pub struct ResolvedControls {
    pub input_mode: InputMode,
    pub layout_preset: LayoutPreset,
    pub allow_arrow_keys: bool,
    pub mouse_sensitivity: f32,
    pub invert_y: bool,
    pub fire_button: MouseButton,
    pub aim_button: MouseButton,
    pub move_forward: KeyBinding,
    pub move_backward: KeyBinding,
    pub move_left: KeyBinding,
    pub move_right: KeyBinding,
    pub jump: KeyBinding,
    pub sprint: KeyBinding,
    pub crouch: KeyBinding,
    pub reload_weapon: KeyBinding,
    pub interact: KeyBinding,
    pub pause: KeyBinding,
    pub toggle_fullscreen: KeyBinding,
    pub toggle_mute: KeyBinding,
    pub reload_config: KeyBinding,
    pub move_label: String,
    pub jump_label: String,
    pub sprint_label: String,
    pub crouch_label: String,
    pub reload_weapon_label: String,
    pub interact_label: String,
    pub pause_label: String,
    pub mute_label: String,
    pub reload_label: String,
}

impl ResolvedControls {
    pub fn pressed(
        &self,
        binding: &KeyBinding,
        physical: &ButtonInput<KeyCode>,
        logical: &LogicalKeyState,
    ) -> bool {
        match binding {
            KeyBinding::Physical(code) => physical.pressed(*code),
            KeyBinding::Logical(name) => logical.pressed(name),
        }
    }

    pub fn just_pressed(
        &self,
        binding: &KeyBinding,
        physical: &ButtonInput<KeyCode>,
        logical: &LogicalKeyState,
    ) -> bool {
        match binding {
            KeyBinding::Physical(code) => physical.just_pressed(*code),
            KeyBinding::Logical(name) => logical.just_pressed(name),
        }
    }

    pub fn moving_forward(&self, physical: &ButtonInput<KeyCode>, logical: &LogicalKeyState) -> bool {
        self.pressed(&self.move_forward, physical, logical)
            || (self.allow_arrow_keys && physical.pressed(KeyCode::ArrowUp))
    }

    pub fn moving_backward(&self, physical: &ButtonInput<KeyCode>, logical: &LogicalKeyState) -> bool {
        self.pressed(&self.move_backward, physical, logical)
            || (self.allow_arrow_keys && physical.pressed(KeyCode::ArrowDown))
    }

    pub fn moving_left(&self, physical: &ButtonInput<KeyCode>, logical: &LogicalKeyState) -> bool {
        self.pressed(&self.move_left, physical, logical)
            || (self.allow_arrow_keys && physical.pressed(KeyCode::ArrowLeft))
    }

    pub fn moving_right(&self, physical: &ButtonInput<KeyCode>, logical: &LogicalKeyState) -> bool {
        self.pressed(&self.move_right, physical, logical)
            || (self.allow_arrow_keys && physical.pressed(KeyCode::ArrowRight))
    }
}

/// Suit l'état logique des touches (indépendant des scancodes physiques) pour le mode `logical`.
#[derive(Debug, Default, Resource)]
pub struct LogicalKeyState {
    pressed: HashSet<String>,
    just_pressed: HashSet<String>,
}

impl LogicalKeyState {
    pub fn pressed(&self, token: &str) -> bool {
        self.pressed.contains(&token.to_lowercase())
    }

    pub fn just_pressed(&self, token: &str) -> bool {
        self.just_pressed.contains(&token.to_lowercase())
    }
}

pub fn update_logical_key_state(
    mut events: EventReader<KeyboardInput>,
    mut state: ResMut<LogicalKeyState>,
) {
    state.just_pressed.clear();
    for event in events.read() {
        let Some(token) = logical_key_to_token(&event.logical_key) else {
            continue;
        };
        match event.state {
            ButtonState::Pressed => {
                if state.pressed.insert(token.clone()) {
                    state.just_pressed.insert(token);
                }
            }
            ButtonState::Released => {
                state.pressed.remove(&token);
            }
        }
    }
}

fn logical_key_to_token(key: &Key) -> Option<String> {
    match key {
        Key::Character(s) => Some(s.to_lowercase()),
        Key::Space => Some("space".to_string()),
        Key::Shift => Some("shift".to_string()),
        Key::Control => Some("control".to_string()),
        Key::Alt => Some("alt".to_string()),
        Key::Escape => Some("escape".to_string()),
        Key::Enter => Some("enter".to_string()),
        Key::Tab => Some("tab".to_string()),
        Key::ArrowUp => Some("arrowup".to_string()),
        Key::ArrowDown => Some("arrowdown".to_string()),
        Key::ArrowLeft => Some("arrowleft".to_string()),
        Key::ArrowRight => Some("arrowright".to_string()),
        Key::F1 => Some("f1".to_string()),
        Key::F2 => Some("f2".to_string()),
        Key::F3 => Some("f3".to_string()),
        Key::F4 => Some("f4".to_string()),
        Key::F5 => Some("f5".to_string()),
        Key::F6 => Some("f6".to_string()),
        Key::F7 => Some("f7".to_string()),
        Key::F8 => Some("f8".to_string()),
        Key::F9 => Some("f9".to_string()),
        Key::F10 => Some("f10".to_string()),
        Key::F11 => Some("f11".to_string()),
        Key::F12 => Some("f12".to_string()),
        _ => None,
    }
}

fn parse_binding(raw: &str, mode: InputMode, preset: LayoutPreset, fallback: KeyCode) -> KeyBinding {
    let trimmed = raw.trim();
    match mode {
        InputMode::Logical => {
            let lower = trimmed.to_lowercase();
            let normalized = match lower.as_str() {
                "shiftleft" | "shiftright" | "lshift" | "rshift" => "shift".to_string(),
                "controlleft" | "controlright" | "ctrl" => "control".to_string(),
                "esc" => "escape".to_string(),
                other => other.strip_prefix("key").unwrap_or(other).to_string(),
            };
            KeyBinding::Logical(normalized)
        }
        InputMode::Physical => {
            let code = parse_key_code(trimmed, preset).unwrap_or(fallback);
            KeyBinding::Physical(code)
        }
    }
}

/// Convertit un nom de touche lisible ("Z", "KeyW", "Space", "ShiftLeft", "Échap", "Entrée", "F11"...)
/// en `KeyCode` physique. Pour les lettres uniques, respecte le pré-réglage AZERTY si besoin.
pub fn parse_key_code(raw: &str, preset: LayoutPreset) -> Option<KeyCode> {
    let norm = raw.trim().to_lowercase();
    match norm.as_str() {
        "space" | "espace" => return Some(KeyCode::Space),
        "escape" | "esc" | "echap" | "échap" => return Some(KeyCode::Escape),
        "enter" | "return" | "entree" | "entrée" => return Some(KeyCode::Enter),
        "tab" => return Some(KeyCode::Tab),
        "shift" | "shiftleft" | "lshift" => return Some(KeyCode::ShiftLeft),
        "shiftright" | "rshift" => return Some(KeyCode::ShiftRight),
        "ctrl" | "control" | "controlleft" | "lctrl" => return Some(KeyCode::ControlLeft),
        "controlright" | "rctrl" => return Some(KeyCode::ControlRight),
        "alt" | "altleft" => return Some(KeyCode::AltLeft),
        "altright" | "altgr" => return Some(KeyCode::AltRight),
        "arrowup" | "up" => return Some(KeyCode::ArrowUp),
        "arrowdown" | "down" => return Some(KeyCode::ArrowDown),
        "arrowleft" | "left" => return Some(KeyCode::ArrowLeft),
        "arrowright" | "right" => return Some(KeyCode::ArrowRight),
        "f1" => return Some(KeyCode::F1),
        "f2" => return Some(KeyCode::F2),
        "f3" => return Some(KeyCode::F3),
        "f4" => return Some(KeyCode::F4),
        "f5" => return Some(KeyCode::F5),
        "f6" => return Some(KeyCode::F6),
        "f7" => return Some(KeyCode::F7),
        "f8" => return Some(KeyCode::F8),
        "f9" => return Some(KeyCode::F9),
        "f10" => return Some(KeyCode::F10),
        "f11" => return Some(KeyCode::F11),
        "f12" => return Some(KeyCode::F12),
        _ => {}
    }

    // Si l'utilisateur écrit explicitement "KeyW", "KeyA", etc. -> scancode W3C direct
    if let Some(letter) = norm.strip_prefix("key") {
        if letter.len() == 1 {
            return ascii_letter_to_qwerty_keycode(letter.chars().next()?);
        }
    }

    // Lettre unique (ex: "Z", "Q", "M") : tient compte du layout AZERTY/QWERTZ si demandé
    if norm.len() == 1 {
        let ch = norm.chars().next()?;
        let mapped = match preset {
            LayoutPreset::Azerty => match ch {
                'z' => 'w',
                'w' => 'z',
                'q' => 'a',
                'a' => 'q',
                'm' => return Some(KeyCode::Semicolon),
                other => other,
            },
            LayoutPreset::Qwertz => match ch {
                'z' => 'y',
                'y' => 'z',
                other => other,
            },
            _ => ch,
        };
        return ascii_letter_to_qwerty_keycode(mapped);
    }

    None
}

fn ascii_letter_to_qwerty_keycode(c: char) -> Option<KeyCode> {
    Some(match c {
        'a' => KeyCode::KeyA,
        'b' => KeyCode::KeyB,
        'c' => KeyCode::KeyC,
        'd' => KeyCode::KeyD,
        'e' => KeyCode::KeyE,
        'f' => KeyCode::KeyF,
        'g' => KeyCode::KeyG,
        'h' => KeyCode::KeyH,
        'i' => KeyCode::KeyI,
        'j' => KeyCode::KeyJ,
        'k' => KeyCode::KeyK,
        'l' => KeyCode::KeyL,
        'm' => KeyCode::KeyM,
        'n' => KeyCode::KeyN,
        'o' => KeyCode::KeyO,
        'p' => KeyCode::KeyP,
        'q' => KeyCode::KeyQ,
        'r' => KeyCode::KeyR,
        's' => KeyCode::KeyS,
        't' => KeyCode::KeyT,
        'u' => KeyCode::KeyU,
        'v' => KeyCode::KeyV,
        'w' => KeyCode::KeyW,
        'x' => KeyCode::KeyX,
        'y' => KeyCode::KeyY,
        'z' => KeyCode::KeyZ,
        _ => return None,
    })
}

fn parse_mouse_button(raw: &str) -> MouseButton {
    match raw.trim().to_ascii_lowercase().as_str() {
        "right" | "droite" => MouseButton::Right,
        "middle" | "milieu" => MouseButton::Middle,
        _ => MouseButton::Left,
    }
}

fn default_true() -> bool {
    true
}
fn default_sensitivity() -> f32 {
    0.16
}
fn default_fire_button() -> String {
    "Left".to_string()
}
fn default_aim_button() -> String {
    "Right".to_string()
}
fn default_forward() -> String {
    "Z".to_string()
}
fn default_backward() -> String {
    "S".to_string()
}
fn default_left() -> String {
    "Q".to_string()
}
fn default_right() -> String {
    "D".to_string()
}
fn default_jump() -> String {
    "Space".to_string()
}
fn default_sprint() -> String {
    "ShiftLeft".to_string()
}
fn default_crouch() -> String {
    "ControlLeft".to_string()
}
fn default_reload_weapon() -> String {
    "R".to_string()
}
fn default_interact() -> String {
    "E".to_string()
}
fn default_pause() -> String {
    "Escape".to_string()
}
fn default_fullscreen() -> String {
    "F11".to_string()
}
fn default_mute() -> String {
    "M".to_string()
}
fn default_reload() -> String {
    "F5".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_project_controls_toml() {
        let content = fs::read_to_string(CONTROLS_CONFIG_PATH)
            .expect("config/controls.toml doit exister");
        let cfg: ControlsConfig = toml::from_str(&content).expect("TOML valide");
        assert_eq!(cfg.general.input_mode, InputMode::Physical);
        assert_eq!(cfg.general.layout_preset, LayoutPreset::Auto);
        let mut cfg = cfg;
        cfg.general.layout_preset = LayoutPreset::Azerty;
        let resolved = cfg.resolve();
        assert_eq!(resolved.move_label, "Z Q S D");
        assert!(matches!(resolved.move_forward, KeyBinding::Physical(KeyCode::KeyW)));
        assert!(matches!(resolved.move_left, KeyBinding::Physical(KeyCode::KeyA)));
        assert!(matches!(resolved.crouch, KeyBinding::Physical(KeyCode::ControlLeft)));
    }

    #[test]
    fn auto_preset_resolves_to_a_concrete_layout() {
        assert_ne!(LayoutPreset::Auto.effective(), LayoutPreset::Auto);
        assert_eq!(LayoutPreset::Colemak.effective(), LayoutPreset::Colemak);
    }

    #[test]
    fn supports_logical_azerty_and_qwerty_presets() {
        let mut cfg = ControlsConfig::default();
        cfg.general.input_mode = InputMode::Logical;
        cfg.general.layout_preset = LayoutPreset::Azerty;
        let azerty = cfg.resolve();
        assert!(matches!(azerty.move_forward, KeyBinding::Logical(ref s) if s == "z"));
        assert!(matches!(azerty.move_left, KeyBinding::Logical(ref s) if s == "q"));

        cfg.general.layout_preset = LayoutPreset::Qwerty;
        let qwerty = cfg.resolve();
        assert!(matches!(qwerty.move_forward, KeyBinding::Logical(ref s) if s == "w"));
        assert!(matches!(qwerty.move_left, KeyBinding::Logical(ref s) if s == "a"));
    }

    #[test]
    fn parses_azerty_letter_to_physical_keycode() {
        assert_eq!(parse_key_code("Z", LayoutPreset::Azerty), Some(KeyCode::KeyW));
        assert_eq!(parse_key_code("Q", LayoutPreset::Azerty), Some(KeyCode::KeyA));
        assert_eq!(parse_key_code("KeyW", LayoutPreset::Azerty), Some(KeyCode::KeyW));
        assert_eq!(parse_key_code("Space", LayoutPreset::Azerty), Some(KeyCode::Space));
        assert_eq!(parse_key_code("Échap", LayoutPreset::Azerty), Some(KeyCode::Escape));
        assert_eq!(parse_key_code("Entrée", LayoutPreset::Azerty), Some(KeyCode::Enter));
    }
}
