use bevy::asset::RenderAssetUsages;
use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::audio::SoundEngine;
use crate::config::{InputMode, ResolvedControls, VideoAudioConfig};
use crate::effects::CHROMA_PALETTE;
use crate::loader::{LoadingTracker, StartupSplash};
use crate::map::MapCatalog;
use crate::player::{
    GameMode, GameState, MatchOutcome, MatchSession, PLAYER_MAX_HP, Player,
    ReturnToMapSelectEvent, SelectedGameMode, StartMapMatchEvent, ToastMessage, UnfreezeProgress,
    grab_cursor, release_cursor,
};
use crate::weapon::{BlasterState, HitZone, WeaponCatalog};

#[derive(Component)]
pub struct InGameHudElement;

#[derive(Component)]
pub struct LoadingOverlay;

#[derive(Component)]
pub struct StartupSplashOverlay;

#[derive(Component)]
pub struct StartupSplashLogo {
    pub slide_index: usize,
}

#[derive(Component)]
pub struct LoadingMapText;

#[derive(Component)]
pub struct LoadingStageText;

#[derive(Component)]
pub struct LoadingPercentText;

#[derive(Component)]
pub struct LoadingProgressFill;

#[derive(Component)]
pub struct LoadingPulseDot {
    pub index: usize,
}

#[derive(Component)]
pub struct ScoreText;

#[derive(Component)]
pub struct TimerText;

/// Ligne discrète « Son • Résolution » (panneau haut gauche).
#[derive(Component)]
pub struct HudStatusText;

// --- Bloc Santé (bas gauche, style FPS moderne) ---
#[derive(Component)]
pub struct HealthPanel;

#[derive(Component)]
pub struct HpValueText;

#[derive(Component)]
pub struct HpMaxText;

#[derive(Component)]
pub struct HpCrossPart;

#[derive(Component)]
pub struct HpBarFill;

/// Traînée claire qui « rattrape » la jauge après une perte de PV.
#[derive(Component)]
pub struct HpBarTrail;

// --- Bloc Arme & Munitions (bas droite, style FPS moderne) ---
#[derive(Component)]
pub struct WeaponPanel;

#[derive(Component)]
pub struct WeaponSlotsRow;

#[derive(Component)]
pub struct WeaponSlotChip {
    pub index: usize,
}

#[derive(Component)]
pub struct WeaponSlotChipText {
    pub index: usize,
}

#[derive(Component)]
pub struct WeaponNameText;

#[derive(Component)]
pub struct WeaponStatsText;

#[derive(Component)]
pub struct AmmoCountText;

#[derive(Component)]
pub struct AmmoCapacityText;

/// Une « balle » de la rangée de chargeur (index 0 = la plus à gauche).
#[derive(Component)]
pub struct AmmoPip {
    pub index: usize,
}

#[derive(Component)]
pub struct AmmoHintText;

const HP_BAR_WIDTH: f32 = 280.0;
const HP_BAR_SEGMENTS: usize = 10;
const MAX_AMMO_PIPS: usize = 40;
const AMMO_PIP_ROW_WIDTH: f32 = 250.0;
const AMMO_PIP_GAP: f32 = 2.0;
const MAX_WEAPON_SLOTS: usize = 9;

fn hud_panel_bg() -> Color {
    Color::srgba(0.03, 0.04, 0.08, 0.58)
}

fn hud_label_color() -> Color {
    Color::srgba(0.82, 0.88, 1.0, 0.62)
}

fn hud_text_shadow() -> TextShadow {
    TextShadow {
        offset: Vec2::new(0.0, 2.0),
        color: Color::srgba(0.0, 0.0, 0.0, 0.55),
    }
}

fn hud_panel_shadow() -> BoxShadow {
    BoxShadow::new(
        Color::srgba(0.0, 0.0, 0.0, 0.40),
        Val::Px(0.0),
        Val::Px(4.0),
        Val::Px(0.0),
        Val::Px(16.0),
    )
}

const HUD_WHITE: Color = Color::srgb(0.97, 0.98, 1.0);
const HUD_CYAN: Color = Color::srgb(0.45, 0.94, 1.0);
const HUD_AMBER: Color = Color::srgb(1.0, 0.82, 0.28);
const HUD_CRITICAL: Color = Color::srgb(1.0, 0.38, 0.52);

#[derive(Component)]
pub struct ToastText;

#[derive(Component)]
pub struct CrosshairDot;

#[derive(Component)]
pub struct RedDotSpreadRing;

#[derive(Component)]
pub struct HitFeedbackText;

#[derive(Component)]
pub struct FrozenBannerText;

#[derive(Component)]
pub struct UnfreezeHudPanel;

#[derive(Component)]
pub struct UnfreezeLabelText;

#[derive(Component)]
pub struct UnfreezePercentText;

#[derive(Component)]
pub struct UnfreezeBarTrack;

#[derive(Component)]
pub struct UnfreezeBarFill;

#[derive(Component)]
pub struct DamageFlashOverlay;

// --- Écran de choix de carte au lancement ---
#[derive(Component)]
pub struct MapSelectOverlay;

#[derive(Component)]
pub struct MapSelectObjectiveText;

#[derive(Component)]
pub struct GameModeSwitchButton {
    pub mode: GameMode,
}

#[derive(Component)]
pub struct GameModeSwitchText {
    pub mode: GameMode,
}

#[derive(Component)]
pub struct MapCardsContainer;

#[derive(Component)]
pub struct MapCardButton {
    pub map_index: usize,
}

#[derive(Component)]
pub struct LaunchMapButton;

#[derive(Component)]
pub struct MapSelectFooterText;

// --- Écran Pause & Fin de partie ---
#[derive(Component)]
pub struct PauseOverlay;

#[derive(Component)]
pub struct OverlayTitleText;

#[derive(Component)]
pub struct OverlaySubtitleText;

#[derive(Component)]
pub struct PrimaryActionButton;

#[derive(Component)]
pub struct PrimaryActionButtonText;

#[derive(Component)]
pub struct ChangeMapButton;

#[derive(Component)]
pub struct PauseControlsText;

const UI_FONT_REGULAR_BYTES: &[u8] = include_bytes!("../assets/fonts/Lato-Medium.ttf");
const UI_FONT_BOLD_BYTES: &[u8] = include_bytes!("../assets/fonts/Lato-Bold.ttf");

const CJK_FONT_JP_REGULAR_PATH: &str = "assets/fonts/NotoSansJP-Medium.otf";
const CJK_FONT_JP_BOLD_PATH: &str = "assets/fonts/NotoSansJP-Bold.otf";
const CJK_FONT_SC_REGULAR_PATH: &str = "assets/fonts/NotoSansSC-Medium.otf";
const CJK_FONT_SC_BOLD_PATH: &str = "assets/fonts/NotoSansSC-Bold.otf";
const STARTUP_LOGO_DISK_PATH: &str = "assets/pics/makiwara_soft.jpeg";
const STARTUP_LOGO_ASSET_PATH: &str = "pics/makiwara_soft.jpeg";
const BEVY_LOGO_DISK_PATH: &str = "assets/pics/bevy_logo_dark.png";
const BEVY_LOGO_ASSET_PATH: &str = "pics/bevy_logo_dark.png";

/// Polices Unicode complètes (accents latins, CJK pour japonais/chinois, guillemets, tirets, symboles)
/// remplaçant la police par défaut de Bevy (`FiraMono-subset.ttf`, limitée à l'ASCII `0x20..=0x7E`).
#[derive(Resource, Clone)]
pub struct UiFonts {
    pub regular: Handle<Font>,
    pub bold: Handle<Font>,
}

impl UiFonts {
    pub fn font(&self, font_size: f32) -> TextFont {
        TextFont {
            font: self.regular.clone(),
            font_size,
            ..default()
        }
    }

    pub fn bold_font(&self, font_size: f32) -> TextFont {
        TextFont {
            font: self.bold.clone(),
            font_size,
            ..default()
        }
    }
}

fn load_font_from_disk(relative_path: &str) -> Result<Font, String> {
    let candidate = std::path::Path::new(relative_path);
    let path = if candidate.is_file() {
        candidate.to_path_buf()
    } else if let Some(exe_rel) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(relative_path)))
        .filter(|p| p.is_file())
    {
        exe_rel
    } else {
        return Err(format!("fichier introuvable : {relative_path}"));
    };

    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Font::try_from_bytes(bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn load_ui_fonts_for_language(language: &str) -> (Font, Font) {
    let cjk_pair = match language {
        "ja" => Some((CJK_FONT_JP_REGULAR_PATH, CJK_FONT_JP_BOLD_PATH)),
        "zh" => Some((CJK_FONT_SC_REGULAR_PATH, CJK_FONT_SC_BOLD_PATH)),
        _ => None,
    };

    if let Some((regular_path, bold_path)) = cjk_pair {
        match (load_font_from_disk(regular_path), load_font_from_disk(bold_path)) {
            (Ok(regular), Ok(bold)) => return (regular, bold),
            (Err(err), _) | (_, Err(err)) => {
                eprintln!("[fonts] Impossible de charger la police CJK ({err}) — repli sur Lato.");
            }
        }
    }

    let regular_font = Font::try_from_bytes(UI_FONT_REGULAR_BYTES.to_vec())
        .expect("assets/fonts/Lato-Medium.ttf doit être une police TTF valide");
    let bold_font = Font::try_from_bytes(UI_FONT_BOLD_BYTES.to_vec())
        .expect("assets/fonts/Lato-Bold.ttf doit être une police TTF valide");
    (regular_font, bold_font)
}

/// Remplace `Handle::<Font>::default()` (`FiraMono-subset.ttf`, ASCII uniquement) par une
/// police Unicode complète (Lato pour les langues latines, Noto Sans JP/SC pour japonais et chinois),
/// et enregistre la ressource [`UiFonts`] (graisses Medium et Bold).
pub fn install_ui_fonts(app: &mut App) {
    let lang = crate::i18n::translations().language.clone();
    install_ui_fonts_for_language(app, &lang);
}

pub fn install_ui_fonts_for_language(app: &mut App, language: &str) {
    let (regular_font, bold_font) = load_ui_fonts_for_language(language);

    let default_handle = Handle::<Font>::default();
    let bold_handle = {
        let mut fonts = app.world_mut().resource_mut::<Assets<Font>>();
        fonts.insert(default_handle.id(), regular_font);
        fonts.add(bold_font)
    };

    app.insert_resource(UiFonts {
        regular: default_handle,
        bold: bold_handle,
    });
}

fn load_startup_logo_image(
    images: &mut Assets<Image>,
    asset_server: &AssetServer,
    disk_path: &str,
    asset_path: &str,
    extension: &'static str,
) -> Handle<Image> {
    let candidate = std::path::Path::new(disk_path);
    let path = if candidate.is_file() {
        Some(candidate.to_path_buf())
    } else {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join(disk_path)))
            .filter(|p| p.is_file())
    };

    if let Some(path) = path {
        if let Ok(bytes) = std::fs::read(&path) {
            if let Ok(image) = Image::from_buffer(
                &bytes,
                ImageType::Extension(extension),
                CompressedImageFormats::NONE,
                true,
                ImageSampler::default(),
                RenderAssetUsages::RENDER_WORLD,
            ) {
                return images.add(image);
            }
        }
    }

    asset_server.load(asset_path.to_string())
}

pub fn setup_hud(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    asset_server: Res<AssetServer>,
    ui_fonts: Res<UiFonts>,
    controls: Res<ResolvedControls>,
    video_cfg: Res<VideoAudioConfig>,
    catalog: Res<MapCatalog>,
    selected_mode: Res<SelectedGameMode>,
) {
    // 0. Voile pastel doux en cas de perte de PV (non violent)
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        },
        BackgroundColor(Color::srgba(1.0, 0.36, 0.62, 0.0)),
        ZIndex(1),
        DamageFlashOverlay,
    ));

    // 1. Panneau Carte, Chrono & Kills (en haut à gauche)
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(20.0),
                left: Val::Px(20.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(4.0),
                padding: UiRect::axes(Val::Px(18.0), Val::Px(12.0)),
                border: UiRect::all(Val::Px(3.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.12, 0.16, 0.28, 0.82)),
            BorderColor(Color::srgb(0.28, 0.88, 0.96)),
            BorderRadius::all(Val::Px(16.0)),
            Visibility::Hidden,
            ZIndex(2),
            InGameHudElement,
        ))
        .with_children(|parent| {
            parent.spawn((
                Text::new(crate::i18n::tf("hud.timer", &[("map", &catalog.maps[catalog.selected_index.min(catalog.maps.len() - 1)].display_name()), ("time", "03:00")])),
                ui_fonts.bold_font(22.0),
                TextColor(Color::srgb(1.0, 0.92, 0.44)),
                TimerText,
            ));
            parent.spawn((
                Text::new(crate::i18n::tf("hud.score", &[("team", "0"), ("enemy", "0"), ("left", "10"), ("total", "10")])),
                ui_fonts.font(19.0),
                TextColor(Color::srgb(0.95, 0.97, 1.0)),
                ScoreText,
            ));
            parent.spawn((
                Text::new(""),
                ui_fonts.font(13.0),
                TextColor(hud_label_color()),
                HudStatusText,
            ));
        });

    // 2. Bloc Santé façon FPS moderne (en bas à gauche) :
    //    icône croix, valeur XXL, jauge segmentée + traînée de dégâts qui rattrape la jauge.
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(28.0),
                left: Val::Px(28.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                padding: UiRect::new(Val::Px(16.0), Val::Px(18.0), Val::Px(10.0), Val::Px(14.0)),
                border: UiRect::left(Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(hud_panel_bg()),
            BorderColor(Color::srgb(0.36, 0.96, 0.62)),
            BorderRadius::all(Val::Px(6.0)),
            hud_panel_shadow(),
            Visibility::Hidden,
            ZIndex(2),
            InGameHudElement,
            HealthPanel,
        ))
        .with_children(|panel| {
            panel.spawn((
                Text::new(crate::i18n::t("hud.health")),
                ui_fonts.bold_font(12.0),
                TextColor(hud_label_color()),
            ));

            panel
                .spawn(Node {
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(12.0),
                    ..default()
                })
                .with_children(|row| {
                    // Icône « croix de soin » construite à partir de deux barres
                    row.spawn(Node {
                        width: Val::Px(30.0),
                        height: Val::Px(30.0),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..default()
                    })
                    .with_children(|icon| {
                        for (w, h) in [(9.0, 28.0), (28.0, 9.0)] {
                            icon.spawn((
                                Node {
                                    position_type: PositionType::Absolute,
                                    width: Val::Px(w),
                                    height: Val::Px(h),
                                    ..default()
                                },
                                BackgroundColor(Color::srgb(0.36, 0.96, 0.62)),
                                BorderRadius::all(Val::Px(2.0)),
                                HpCrossPart,
                            ));
                        }
                    });

                    row.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        align_items: AlignItems::FlexEnd,
                        column_gap: Val::Px(6.0),
                        ..default()
                    })
                    .with_children(|nums| {
                        nums.spawn((
                            Text::new("100"),
                            ui_fonts.bold_font(46.0),
                            TextColor(HUD_WHITE),
                            hud_text_shadow(),
                            HpValueText,
                        ));
                        nums.spawn((
                            Node {
                                margin: UiRect::bottom(Val::Px(9.0)),
                                ..default()
                            },
                            Text::new("/ 100"),
                            ui_fonts.bold_font(18.0),
                            TextColor(Color::srgba(1.0, 1.0, 1.0, 0.45)),
                            HpMaxText,
                        ));
                    });
                });

            // Jauge segmentée (10 segments = 10 % des PV max chacun)
            panel
                .spawn((
                    Node {
                        width: Val::Px(HP_BAR_WIDTH),
                        height: Val::Px(10.0),
                        overflow: Overflow::clip(),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.10)),
                    BorderRadius::all(Val::Px(2.0)),
                ))
                .with_children(|bar| {
                    let full = Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(0.0),
                        top: Val::Px(0.0),
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        ..default()
                    };
                    bar.spawn((
                        full.clone(),
                        BackgroundColor(Color::srgba(1.0, 0.94, 0.90, 0.85)),
                        HpBarTrail,
                    ));
                    bar.spawn((full, BackgroundColor(Color::srgb(0.36, 0.96, 0.62)), HpBarFill));
                    for k in 1..HP_BAR_SEGMENTS {
                        bar.spawn((
                            Node {
                                position_type: PositionType::Absolute,
                                left: Val::Percent(k as f32 * 100.0 / HP_BAR_SEGMENTS as f32),
                                top: Val::Px(0.0),
                                width: Val::Px(3.0),
                                height: Val::Percent(100.0),
                                margin: UiRect::left(Val::Px(-1.5)),
                                ..default()
                            },
                            BackgroundColor(Color::srgba(0.03, 0.04, 0.08, 0.92)),
                        ));
                    }
                });
        });

    // 2b. Bloc Arme & Munitions façon FPS moderne (en bas à droite) :
    //     emplacements d'armes, nom, statistiques, compteur XXL, rangée de balles et indice de rechargement.
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(28.0),
                right: Val::Px(28.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexEnd,
                row_gap: Val::Px(5.0),
                padding: UiRect::new(Val::Px(18.0), Val::Px(16.0), Val::Px(10.0), Val::Px(10.0)),
                border: UiRect::right(Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(hud_panel_bg()),
            BorderColor(HUD_CYAN),
            BorderRadius::all(Val::Px(6.0)),
            hud_panel_shadow(),
            Visibility::Hidden,
            ZIndex(2),
            InGameHudElement,
            WeaponPanel,
        ))
        .with_children(|panel| {
            // Emplacements d'armes (touches 1..N), masqués s'il n'y a qu'une arme
            panel
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Row,
                        column_gap: Val::Px(6.0),
                        margin: UiRect::bottom(Val::Px(2.0)),
                        ..default()
                    },
                    WeaponSlotsRow,
                ))
                .with_children(|slots| {
                    for index in 0..MAX_WEAPON_SLOTS {
                        slots
                            .spawn((
                                Node {
                                    min_width: Val::Px(24.0),
                                    padding: UiRect::axes(Val::Px(7.0), Val::Px(1.0)),
                                    border: UiRect::all(Val::Px(1.5)),
                                    justify_content: JustifyContent::Center,
                                    display: Display::None,
                                    ..default()
                                },
                                BackgroundColor(Color::NONE),
                                BorderColor(Color::srgba(1.0, 1.0, 1.0, 0.22)),
                                BorderRadius::all(Val::Px(3.0)),
                                WeaponSlotChip { index },
                            ))
                            .with_children(|chip| {
                                chip.spawn((
                                    Text::new(format!("{}", index + 1)),
                                    ui_fonts.bold_font(13.0),
                                    TextColor(Color::srgba(1.0, 1.0, 1.0, 0.6)),
                                    WeaponSlotChipText { index },
                                ));
                            });
                    }
                });

            panel.spawn((
                Text::new(crate::i18n::t("weapon.fusil_chromatique.name").to_uppercase()),
                ui_fonts.bold_font(17.0),
                TextColor(HUD_WHITE),
                hud_text_shadow(),
                WeaponNameText,
            ));

            panel.spawn((
                Text::new(crate::i18n::tf("hud.weapon_stats", &[("power", &crate::i18n::rating("Forte")), ("rate", &crate::i18n::rating("Moyenne")), ("accuracy", &crate::i18n::rating("Bonne")), ("sight", ""), ("crouch", "")])),
                ui_fonts.font(13.0),
                TextColor(hud_label_color()),
                WeaponStatsText,
            ));

            panel
                .spawn(Node {
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::FlexEnd,
                    column_gap: Val::Px(6.0),
                    ..default()
                })
                .with_children(|row| {
                    row.spawn((
                        Text::new("25"),
                        ui_fonts.bold_font(52.0),
                        TextColor(HUD_WHITE),
                        hud_text_shadow(),
                        AmmoCountText,
                    ));
                    row.spawn((
                        Node {
                            margin: UiRect::bottom(Val::Px(10.0)),
                            ..default()
                        },
                        Text::new("/ 25"),
                        ui_fonts.bold_font(20.0),
                        TextColor(Color::srgba(1.0, 1.0, 1.0, 0.45)),
                        AmmoCapacityText,
                    ));
                });

            // Rangée de balles : une balle par cartouche (regroupées au-delà de MAX_AMMO_PIPS)
            panel
                .spawn(Node {
                    width: Val::Px(AMMO_PIP_ROW_WIDTH),
                    height: Val::Px(12.0),
                    flex_direction: FlexDirection::Row,
                    justify_content: JustifyContent::FlexEnd,
                    column_gap: Val::Px(AMMO_PIP_GAP),
                    ..default()
                })
                .with_children(|pips| {
                    for index in 0..MAX_AMMO_PIPS {
                        pips.spawn((
                            Node {
                                width: Val::Px(6.0),
                                height: Val::Percent(100.0),
                                flex_shrink: 0.0,
                                display: Display::None,
                                ..default()
                            },
                            BackgroundColor(HUD_CYAN),
                            BorderRadius::all(Val::Px(1.0)),
                            AmmoPip { index },
                        ));
                    }
                });

            panel
                .spawn(Node {
                    height: Val::Px(18.0),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::FlexEnd,
                    ..default()
                })
                .with_children(|hint| {
                    hint.spawn((
                        Text::new(crate::i18n::tf("hud.reload_hint", &[("key", "R")])),
                        ui_fonts.bold_font(13.0),
                        TextColor(Color::NONE),
                        AmmoHintText,
                    ));
                });
        });

    // 3. Viseur coloré centré + halo de dispersion Red Dot en cas de cadence de tir trop élevée
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            Visibility::Hidden,
            ZIndex(2),
            InGameHudElement,
        ))
        .with_children(|parent| {
            parent.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    width: Val::Px(12.0),
                    height: Val::Px(12.0),
                    border: UiRect::all(Val::Px(2.0)),
                    ..default()
                },
                BackgroundColor(CHROMA_PALETTE[0]),
                BorderColor(Color::WHITE),
                BorderRadius::all(Val::Px(99.0)),
                CrosshairDot,
            ));

            parent.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    width: Val::Px(32.0),
                    height: Val::Px(32.0),
                    border: UiRect::all(Val::Px(1.8)),
                    ..default()
                },
                BackgroundColor(Color::NONE),
                BorderColor(Color::srgba(1.0, 0.18, 0.14, 0.0)),
                BorderRadius::all(Val::Px(999.0)),
                RedDotSpreadRing,
            ));

            parent.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    margin: UiRect::top(Val::Px(64.0)),
                    ..default()
                },
                Text::new(""),
                ui_fonts.bold_font(17.0),
                TextColor(Color::srgba(1.0, 0.88, 0.24, 0.0)),
                HitFeedbackText,
            ));

            parent.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    margin: UiRect::bottom(Val::Px(140.0)),
                    ..default()
                },
                Text::new(""),
                ui_fonts.bold_font(24.0),
                TextColor(Color::srgba(0.45, 0.90, 1.0, 0.0)),
                hud_text_shadow(),
                FrozenBannerText,
            ));
        });

    // 3b. Panneau & barre de progression haute visibilité pour le déblocage d'un coéquipier (mode Chat)
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(130.0),
                width: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            Visibility::Hidden,
            ZIndex(3),
            InGameHudElement,
        ))
        .with_children(|wrapper| {
            wrapper
                .spawn((
                    Node {
                        display: Display::None,
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Stretch,
                        row_gap: Val::Px(10.0),
                        min_width: Val::Px(360.0),
                        padding: UiRect::axes(Val::Px(20.0), Val::Px(14.0)),
                        border: UiRect::all(Val::Px(2.5)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.02, 0.03, 0.06, 0.94)),
                    BorderColor(Color::srgb(1.0, 0.88, 0.18)),
                    BorderRadius::all(Val::Px(12.0)),
                    BoxShadow::new(
                        Color::srgba(0.0, 0.0, 0.0, 0.78),
                        Val::Px(0.0),
                        Val::Px(6.0),
                        Val::Px(0.0),
                        Val::Px(20.0),
                    ),
                    UnfreezeHudPanel,
                ))
                .with_children(|card| {
                    card.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(16.0),
                        ..default()
                    })
                    .with_children(|header| {
                        header.spawn((
                            Text::new(""),
                            ui_fonts.bold_font(17.0),
                            TextColor(Color::WHITE),
                            hud_text_shadow(),
                            UnfreezeLabelText,
                        ));
                        header.spawn((
                            Text::new(""),
                            ui_fonts.bold_font(17.0),
                            TextColor(Color::srgb(1.0, 0.92, 0.22)),
                            hud_text_shadow(),
                            UnfreezePercentText,
                        ));
                    });

                    card.spawn((
                        Node {
                            display: Display::None,
                            width: Val::Percent(100.0),
                            height: Val::Px(20.0),
                            border: UiRect::all(Val::Px(2.0)),
                            overflow: Overflow::clip(),
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.06, 0.08, 0.12)),
                        BorderColor(Color::WHITE),
                        BorderRadius::all(Val::Px(10.0)),
                        UnfreezeBarTrack,
                    ))
                    .with_children(|track| {
                        track.spawn((
                            Node {
                                width: Val::Percent(0.0),
                                height: Val::Percent(100.0),
                                ..default()
                            },
                            BackgroundColor(Color::srgb(1.0, 0.84, 0.10)),
                            BorderRadius::all(Val::Px(8.0)),
                            UnfreezeBarFill,
                        ));
                    });
                });
        });

    // 4. Bannière de notification en bas de l'écran
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(30.0),
                width: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
            ZIndex(4),
        ))
        .with_children(|parent| {
            parent.spawn((
                Text::new(""),
                ui_fonts.bold_font(23.0),
                TextColor(Color::srgb(1.0, 0.96, 0.62)),
                ToastText,
            ));
        });

    // 5. ÉCRAN DE CHOIX DES CARTES AU DÉMARRAGE (`GameState::MapSelect`)
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.08, 0.12, 0.24, 0.56)),
            Visibility::Hidden,
            ZIndex(12),
            MapSelectOverlay,
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    padding: UiRect::all(Val::Px(32.0)),
                    border: UiRect::all(Val::Px(4.0)),
                    row_gap: Val::Px(14.0),
                    width: Val::Px(780.0),
                    max_width: Val::Percent(92.0),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.12, 0.16, 0.29, 0.94)),
                BorderColor(Color::srgb(0.30, 0.90, 0.96)),
                BorderRadius::all(Val::Px(24.0)),
            ))
            .with_children(|card| {
                card.spawn((
                    Text::new(crate::i18n::t("mapselect.title")),
                    ui_fonts.bold_font(36.0),
                    TextColor(Color::srgb(1.0, 0.86, 0.28)),
                ));

                // Switch de mode de jeu : Battle Royal (par défaut) / Chat
                card.spawn(Node {
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    column_gap: Val::Px(12.0),
                    margin: UiRect::vertical(Val::Px(2.0)),
                    ..default()
                })
                .with_children(|row| {
                    row.spawn((
                        Text::new(crate::i18n::t("gamemode.label")),
                        ui_fonts.bold_font(17.0),
                        TextColor(Color::srgb(0.86, 0.92, 1.0)),
                    ));

                    row.spawn((
                        Node {
                            flex_direction: FlexDirection::Row,
                            padding: UiRect::all(Val::Px(4.0)),
                            column_gap: Val::Px(6.0),
                            border: UiRect::all(Val::Px(2.0)),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(0.06, 0.09, 0.18, 0.95)),
                        BorderColor(Color::srgba(0.32, 0.82, 0.96, 0.70)),
                        BorderRadius::all(Val::Px(99.0)),
                    ))
                    .with_children(|track| {
                        for mode in [GameMode::BattleRoyale, GameMode::FreezeTag] {
                            let active = selected_mode.0 == mode;
                            let bg = if active {
                                Color::srgb(0.24, 0.84, 0.96)
                            } else {
                                Color::NONE
                            };
                            let text_col = if active {
                                Color::srgb(0.06, 0.10, 0.18)
                            } else {
                                Color::srgb(0.82, 0.90, 0.98)
                            };
                            track
                                .spawn((
                                    Button,
                                    Node {
                                        padding: UiRect::axes(Val::Px(20.0), Val::Px(8.0)),
                                        ..default()
                                    },
                                    BackgroundColor(bg),
                                    BorderRadius::all(Val::Px(99.0)),
                                    GameModeSwitchButton { mode },
                                ))
                                .with_children(|btn| {
                                    btn.spawn((
                                        Text::new(mode.display_name()),
                                        ui_fonts.bold_font(16.5),
                                        TextColor(text_col),
                                        GameModeSwitchText { mode },
                                    ));
                                });
                        }
                    });
                });

                card.spawn((
                    Text::new(crate::i18n::t(match selected_mode.0 {
                        GameMode::BattleRoyale => "mapselect.objective",
                        GameMode::FreezeTag => "mapselect.objective_tag",
                    })),
                    ui_fonts.font(17.0),
                    TextColor(Color::srgb(0.72, 0.95, 0.99)),
                    MapSelectObjectiveText,
                ));

                // Liste interactive des cartes disponibles dans `maps/*.toml`
                card.spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        width: Val::Percent(100.0),
                        row_gap: Val::Px(10.0),
                        margin: UiRect::vertical(Val::Px(6.0)),
                        ..default()
                    },
                    MapCardsContainer,
                ))
                .with_children(|list| {
                    spawn_map_card_children(list, &catalog, selected_mode.0, &ui_fonts);
                });

                // Bouton principal de lancement
                card.spawn((
                    Button,
                    Node {
                        margin: UiRect::top(Val::Px(6.0)),
                        padding: UiRect::axes(Val::Px(32.0), Val::Px(14.0)),
                        border: UiRect::all(Val::Px(3.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgb(1.0, 0.38, 0.64)),
                    BorderColor(Color::WHITE),
                    BorderRadius::all(Val::Px(99.0)),
                    LaunchMapButton,
                ))
                .with_children(|btn| {
                    btn.spawn((
                        Text::new(crate::i18n::t("mapselect.launch")),
                        ui_fonts.bold_font(20.0),
                        TextColor(Color::WHITE),
                    ));
                });

                card.spawn((
                    Text::new(format_short_controls(&controls, &video_cfg)),
                    ui_fonts.font(15.5),
                    TextColor(Color::srgb(0.84, 0.88, 0.96)),
                    MapSelectFooterText,
                ));
            });
        });

    // 6. ÉCRAN DE PAUSE & FIN DE PARTIE (`Paused` / `MatchEnded`)
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.10, 0.14, 0.26, 0.65)),
            Visibility::Hidden,
            ZIndex(10),
            PauseOverlay,
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    padding: UiRect::all(Val::Px(34.0)),
                    border: UiRect::all(Val::Px(4.0)),
                    row_gap: Val::Px(14.0),
                    max_width: Val::Px(740.0),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.13, 0.17, 0.30, 0.95)),
                BorderColor(Color::srgb(0.32, 0.90, 0.96)),
                BorderRadius::all(Val::Px(24.0)),
            ))
            .with_children(|card| {
                card.spawn((
                    Text::new(crate::i18n::t("pause.title")),
                    ui_fonts.bold_font(44.0),
                    TextColor(Color::srgb(1.0, 0.85, 0.28)),
                    OverlayTitleText,
                ));

                card.spawn((
                    Text::new(""),
                    ui_fonts.font(20.0),
                    TextColor(Color::srgb(0.75, 0.96, 0.99)),
                    OverlaySubtitleText,
                ));

                card.spawn((
                    Text::new(format_pause_summary(&controls, &video_cfg)),
                    ui_fonts.font(17.0),
                    TextColor(Color::srgb(0.93, 0.94, 0.98)),
                    PauseControlsText,
                ));

                // Ligne de boutons d'action (Reprendre/Rejouer + Changer de carte)
                card.spawn(Node {
                    flex_direction: FlexDirection::Row,
                    column_gap: Val::Px(16.0),
                    margin: UiRect::top(Val::Px(10.0)),
                    ..default()
                })
                .with_children(|row| {
                    row.spawn((
                        Button,
                        Node {
                            padding: UiRect::axes(Val::Px(26.0), Val::Px(13.0)),
                            border: UiRect::all(Val::Px(3.0)),
                            ..default()
                        },
                        BackgroundColor(Color::srgb(1.0, 0.38, 0.64)),
                        BorderColor(Color::WHITE),
                        BorderRadius::all(Val::Px(99.0)),
                        PrimaryActionButton,
                    ))
                    .with_children(|btn| {
                        btn.spawn((
                            Text::new(crate::i18n::t("pause.resume")),
                            ui_fonts.bold_font(19.0),
                            TextColor(Color::WHITE),
                            PrimaryActionButtonText,
                        ));
                    });

                    row.spawn((
                        Button,
                        Node {
                            padding: UiRect::axes(Val::Px(24.0), Val::Px(13.0)),
                            border: UiRect::all(Val::Px(3.0)),
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.20, 0.68, 0.92)),
                        BorderColor(Color::WHITE),
                        BorderRadius::all(Val::Px(99.0)),
                        ChangeMapButton,
                    ))
                    .with_children(|btn| {
                        btn.spawn((
                            Text::new(crate::i18n::t("pause.change_map")),
                            ui_fonts.bold_font(19.0),
                            TextColor(Color::WHITE),
                        ));
                    });
                });
            });
        });

    // 7. ÉCRAN DE CHARGEMENT DES ÉLÉMENTS GRAPHIQUES (`GameState::Loading`)
    let initial_map_name = catalog
        .maps
        .get(catalog.selected_index)
        .map(|m| m.display_name())
        .unwrap_or_default();

    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.05, 0.08, 0.16, 0.98)),
            Visibility::Hidden,
            ZIndex(30),
            LoadingOverlay,
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    padding: UiRect::all(Val::Px(36.0)),
                    border: UiRect::all(Val::Px(3.5)),
                    row_gap: Val::Px(16.0),
                    width: Val::Px(620.0),
                    max_width: Val::Percent(90.0),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.10, 0.14, 0.26, 0.96)),
                BorderColor(Color::srgb(0.30, 0.90, 0.96)),
                BorderRadius::all(Val::Px(24.0)),
            ))
            .with_children(|card| {
                // Pastilles chromatiques animées
                card.spawn(Node {
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    column_gap: Val::Px(12.0),
                    height: Val::Px(22.0),
                    ..default()
                })
                .with_children(|dots| {
                    for i in 0..5 {
                        let base_col = CHROMA_PALETTE[i % CHROMA_PALETTE.len()];
                        dots.spawn((
                            Node {
                                width: Val::Px(14.0),
                                height: Val::Px(14.0),
                                ..default()
                            },
                            BackgroundColor(base_col),
                            BorderRadius::all(Val::Px(99.0)),
                            LoadingPulseDot { index: i },
                        ));
                    }
                });

                card.spawn((
                    Text::new(crate::i18n::t("loading.title")),
                    ui_fonts.bold_font(26.0),
                    TextColor(Color::srgb(1.0, 0.86, 0.28)),
                ));

                card.spawn((
                    Text::new(crate::i18n::tf(
                        "loading.map_subtitle",
                        &[("map", &initial_map_name)],
                    )),
                    ui_fonts.font(18.0),
                    TextColor(Color::srgb(0.76, 0.95, 1.0)),
                    LoadingMapText,
                ));

                // Barre de progression
                card.spawn((
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Px(16.0),
                        padding: UiRect::all(Val::Px(2.5)),
                        border: UiRect::all(Val::Px(2.0)),
                        margin: UiRect::top(Val::Px(4.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.05, 0.08, 0.16, 0.95)),
                    BorderColor(Color::srgba(0.32, 0.86, 0.96, 0.72)),
                    BorderRadius::all(Val::Px(99.0)),
                ))
                .with_children(|track| {
                    track.spawn((
                        Node {
                            width: Val::Percent(4.0),
                            height: Val::Percent(100.0),
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.30, 0.92, 0.98)),
                        BorderRadius::all(Val::Px(99.0)),
                        LoadingProgressFill,
                    ));
                });

                // Ligne d'état détaillé + pourcentage
                card.spawn(Node {
                    width: Val::Percent(100.0),
                    flex_direction: FlexDirection::Row,
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    ..default()
                })
                .with_children(|row| {
                    row.spawn((
                        Text::new(crate::i18n::t("loading.stage_geometry")),
                        ui_fonts.font(15.0),
                        TextColor(Color::srgb(0.84, 0.90, 0.98)),
                        LoadingStageText,
                    ));
                    row.spawn((
                        Text::new("4 %"),
                        ui_fonts.bold_font(16.0),
                        TextColor(Color::srgb(1.0, 0.86, 0.28)),
                        LoadingPercentText,
                    ));
                });
            });
        });

    // 8. ÉCRAN SPLASH DE DÉMARRAGE (logo Makiwara Software puis logo Bevy centrés sur fond noir
    //    pendant 1 s chacun avec fondu au noir, pendant le chargement parallèle des ressources)
    let makiwara_logo_handle = load_startup_logo_image(
        &mut images,
        &asset_server,
        STARTUP_LOGO_DISK_PATH,
        STARTUP_LOGO_ASSET_PATH,
        "jpeg",
    );
    let bevy_logo_handle = load_startup_logo_image(
        &mut images,
        &asset_server,
        BEVY_LOGO_DISK_PATH,
        BEVY_LOGO_ASSET_PATH,
        "png",
    );
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::BLACK),
            ZIndex(50),
            StartupSplashOverlay,
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    height: Val::Percent(60.0),
                    max_width: Val::Percent(80.0),
                    aspect_ratio: Some(1.0),
                    ..default()
                },
                ImageNode {
                    image: makiwara_logo_handle,
                    color: Color::WHITE,
                    ..default()
                },
                StartupSplashLogo { slide_index: 0 },
            ));

            root.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    width: Val::Percent(45.0),
                    max_width: Val::Px(520.0),
                    max_height: Val::Percent(30.0),
                    aspect_ratio: Some(4.0),
                    ..default()
                },
                ImageNode {
                    image: bevy_logo_handle,
                    color: Color::srgba(1.0, 1.0, 1.0, 0.0),
                    ..default()
                },
                Visibility::Hidden,
                StartupSplashLogo { slide_index: 1 },
            ));
        });
}

fn spawn_map_card_children(
    parent: &mut ChildSpawnerCommands,
    catalog: &MapCatalog,
    mode: GameMode,
    ui_fonts: &UiFonts,
) {
    for (idx, map) in catalog.maps.iter().enumerate() {
        let selected = idx == catalog.selected_index;
        let bg = if selected {
            Color::srgba(0.20, 0.32, 0.54, 0.95)
        } else {
            Color::srgba(0.15, 0.21, 0.36, 0.88)
        };
        let border = if selected {
            Color::srgb(1.0, 0.86, 0.28)
        } else {
            Color::srgb(0.32, 0.72, 0.90)
        };
        let card_title = match mode {
            GameMode::BattleRoyale => crate::i18n::tf(
                "mapselect.card_title",
                &[
                    ("index", &(idx + 1).to_string()),
                    ("name", &map.display_name()),
                    ("duration", &map.formatted_duration()),
                    ("enemies", &map.enemy_count.to_string()),
                ],
            ),
            GameMode::FreezeTag => {
                let team_size = ((map.enemy_count + 1) / 2).max(1);
                crate::i18n::tf(
                    "mapselect.card_title_tag",
                    &[
                        ("index", &(idx + 1).to_string()),
                        ("name", &map.display_name()),
                        ("duration", &map.formatted_duration()),
                        ("team_size", &team_size.to_string()),
                    ],
                )
            }
        };

        parent
            .spawn((
                Button,
                Node {
                    flex_direction: FlexDirection::Column,
                    width: Val::Percent(100.0),
                    padding: UiRect::axes(Val::Px(20.0), Val::Px(14.0)),
                    border: UiRect::all(Val::Px(3.0)),
                    row_gap: Val::Px(5.0),
                    ..default()
                },
                BackgroundColor(bg),
                BorderColor(border),
                BorderRadius::all(Val::Px(16.0)),
                MapCardButton { map_index: idx },
            ))
            .with_children(|item| {
                item.spawn((
                    Text::new(card_title),
                    ui_fonts.bold_font(22.0),
                    TextColor(Color::srgb(1.0, 0.95, 0.72)),
                ));

                item.spawn((
                    Text::new(map.display_description()),
                    ui_fonts.font(16.5),
                    TextColor(Color::srgb(0.90, 0.94, 0.99)),
                ));
            });
    }
}

/// Gère les clics souris sur les cartes disponibles et sur les boutons de menu.
pub fn handle_hud_buttons(
    state: Res<State<GameState>>,
    mut next_state: ResMut<NextState<GameState>>,
    mut catalog: ResMut<MapCatalog>,
    mut selected_mode: ResMut<SelectedGameMode>,
    session: Res<MatchSession>,
    mut start_events: EventWriter<StartMapMatchEvent>,
    mut return_events: EventWriter<ReturnToMapSelectEvent>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
    mut mode_buttons: Query<
        (&Interaction, &GameModeSwitchButton, &mut BackgroundColor),
        (
            Without<MapCardButton>,
            Without<LaunchMapButton>,
            Without<PrimaryActionButton>,
            Without<ChangeMapButton>,
        ),
    >,
    mut mode_texts: Query<(&GameModeSwitchText, &mut TextColor)>,
    mut map_cards: Query<
        (&Interaction, &MapCardButton, &mut BackgroundColor, &mut BorderColor),
        (
            Without<GameModeSwitchButton>,
            Without<LaunchMapButton>,
            Without<PrimaryActionButton>,
            Without<ChangeMapButton>,
        ),
    >,
    mut launch_btn: Query<
        (&Interaction, &mut BackgroundColor),
        (
            With<LaunchMapButton>,
            Without<GameModeSwitchButton>,
            Without<MapCardButton>,
            Without<PrimaryActionButton>,
            Without<ChangeMapButton>,
        ),
    >,
    mut primary_btn: Query<
        (&Interaction, &mut BackgroundColor),
        (
            With<PrimaryActionButton>,
            Without<GameModeSwitchButton>,
            Without<MapCardButton>,
            Without<LaunchMapButton>,
            Without<ChangeMapButton>,
        ),
    >,
    mut change_map_btn: Query<
        (&Interaction, &mut BackgroundColor),
        (
            With<ChangeMapButton>,
            Without<GameModeSwitchButton>,
            Without<MapCardButton>,
            Without<LaunchMapButton>,
            Without<PrimaryActionButton>,
        ),
    >,
) {
    let current_state = *state.get();

    if current_state == GameState::MapSelect {
        let mut clicked_mode: Option<GameMode> = None;
        for (interaction, switch_btn, _) in &mode_buttons {
            if *interaction == Interaction::Pressed {
                clicked_mode = Some(switch_btn.mode);
            }
        }
        if let Some(new_mode) = clicked_mode
            && selected_mode.0 != new_mode
        {
            selected_mode.0 = new_mode;
        }

        for (interaction, switch_btn, mut bg) in &mut mode_buttons {
            let active = selected_mode.0 == switch_btn.mode;
            *bg = BackgroundColor(if active {
                match switch_btn.mode {
                    GameMode::BattleRoyale => Color::srgb(0.24, 0.84, 0.96),
                    GameMode::FreezeTag => Color::srgb(0.32, 0.72, 1.0),
                }
            } else if *interaction == Interaction::Hovered {
                Color::srgba(0.26, 0.40, 0.62, 0.75)
            } else {
                Color::NONE
            });
        }
        for (switch_text, mut color) in &mut mode_texts {
            color.0 = if selected_mode.0 == switch_text.mode {
                Color::srgb(0.06, 0.10, 0.18)
            } else {
                Color::srgb(0.82, 0.90, 0.98)
            };
        }

        let mut clicked_map: Option<usize> = None;
        for (interaction, card, mut bg, mut border) in &mut map_cards {
            let is_selected = card.map_index == catalog.selected_index;
            match *interaction {
                Interaction::Pressed => {
                    clicked_map = Some(card.map_index);
                }
                Interaction::Hovered => {
                    *bg = BackgroundColor(Color::srgba(0.25, 0.40, 0.65, 0.98));
                    *border = BorderColor(Color::WHITE);
                }
                Interaction::None => {
                    *bg = BackgroundColor(if is_selected {
                        Color::srgba(0.20, 0.32, 0.54, 0.95)
                    } else {
                        Color::srgba(0.15, 0.21, 0.36, 0.88)
                    });
                    *border = BorderColor(if is_selected {
                        Color::srgb(1.0, 0.86, 0.28)
                    } else {
                        Color::srgb(0.32, 0.72, 0.90)
                    });
                }
            }
        }
        if let Some(idx) = clicked_map {
            catalog.selected_index = idx;
            start_events.write(StartMapMatchEvent { map_index: idx });
        }

        if let Ok((interaction, mut bg)) = launch_btn.single_mut() {
            match *interaction {
                Interaction::Pressed => {
                    start_events.write(StartMapMatchEvent {
                        map_index: catalog.selected_index,
                    });
                }
                Interaction::Hovered => {
                    *bg = BackgroundColor(Color::srgb(1.0, 0.50, 0.74));
                }
                Interaction::None => {
                    *bg = BackgroundColor(Color::srgb(1.0, 0.38, 0.64));
                }
            }
        }
    }

    if matches!(current_state, GameState::Paused | GameState::MatchEnded) {
        if let Ok((interaction, mut bg)) = primary_btn.single_mut() {
            match *interaction {
                Interaction::Pressed => {
                    if current_state == GameState::Paused {
                        next_state.set(GameState::Playing);
                        if let Ok(mut w) = windows.single_mut() {
                            grab_cursor(&mut w);
                        }
                    } else {
                        start_events.write(StartMapMatchEvent {
                            map_index: session.map_index,
                        });
                    }
                }
                Interaction::Hovered => {
                    *bg = BackgroundColor(Color::srgb(1.0, 0.50, 0.74));
                }
                Interaction::None => {
                    *bg = BackgroundColor(Color::srgb(1.0, 0.38, 0.64));
                }
            }
        }

        if let Ok((interaction, mut bg)) = change_map_btn.single_mut() {
            match *interaction {
                Interaction::Pressed => {
                    return_events.write(ReturnToMapSelectEvent);
                    if let Ok(mut w) = windows.single_mut() {
                        release_cursor(&mut w);
                    }
                }
                Interaction::Hovered => {
                    *bg = BackgroundColor(Color::srgb(0.32, 0.78, 0.98));
                }
                Interaction::None => {
                    *bg = BackgroundColor(Color::srgb(0.20, 0.68, 0.92));
                }
            }
        }
    }
}

fn format_short_controls(controls: &ResolvedControls, video_cfg: &VideoAudioConfig) -> String {
    crate::i18n::tf(
        "controls.short",
        &[
            ("move_keys", &controls.move_label),
            ("layout", &controls.layout_preset.display_name()),
            ("jump", &controls.jump_label),
            ("crouch", &controls.crouch_label),
            ("fire", &format!("{:?}", controls.fire_button)),
            ("aim", &format!("{:?}", controls.aim_button)),
            ("reload", &controls.reload_weapon_label),
            ("video", video_cfg.video.resolution.label()),
        ],
    )
}

fn format_pause_summary(controls: &ResolvedControls, video_cfg: &VideoAudioConfig) -> String {
    let mode_label = crate::i18n::t(match controls.input_mode {
        InputMode::Physical => "input_mode.physical",
        InputMode::Logical => "input_mode.logical",
    });
    crate::i18n::tf(
        "controls.summary",
        &[
            ("layout", &controls.layout_preset.display_name()),
            ("move_keys", &controls.move_label),
            (
                "arrows",
                &crate::i18n::t(if controls.allow_arrow_keys { "layout.yes" } else { "layout.no" }),
            ),
            ("mode", &mode_label),
            ("jump", &controls.jump_label),
            ("sprint", &controls.sprint_label),
            ("crouch", &controls.crouch_label),
            ("fire", &format!("{:?}", controls.fire_button)),
            ("aim", &format!("{:?}", controls.aim_button)),
            ("reload", &controls.reload_weapon_label),
            ("pause", &controls.pause_label),
            ("mute", &controls.mute_label),
            ("reload_config", &controls.reload_label),
            ("video", video_cfg.video.resolution.label()),
        ],
    )
}

pub fn update_hud_gameplay(
    time: Res<Time>,
    state: Res<State<GameState>>,
    session: Res<MatchSession>,
    mut toast: ResMut<ToastMessage>,
    (video_cfg, sound): (Res<VideoAudioConfig>, Res<SoundEngine>),
    (weapon_catalog, blaster): (Res<WeaponCatalog>, Option<Res<BlasterState>>),
    player_q: Query<&Player>,
    mut text_set: ParamSet<(
        Query<(&mut Text, &mut TextColor), With<TimerText>>,
        Query<&mut Text, With<ScoreText>>,
        Query<&mut Text, With<HudStatusText>>,
        Query<&mut Text, With<ToastText>>,
        Query<(&mut Text, &mut TextColor), With<HitFeedbackText>>,
        Query<(&mut Text, &mut TextColor), With<FrozenBannerText>>,
    )>,
    mut bars_set: ParamSet<(
        Query<(&mut Node, &mut BackgroundColor, &mut BorderColor), With<CrosshairDot>>,
        Query<(&mut Node, &mut BorderColor), With<RedDotSpreadRing>>,
        Query<&mut BackgroundColor, With<DamageFlashOverlay>>,
    )>,
) {
    let dt = time.delta_secs();
    let current_state = *state.get();

    let (hit_flash, player_frozen) = player_q
        .single()
        .map(|p| (p.hit_flash, p.frozen))
        .unwrap_or((0.0, false));

    if let Ok(mut flash_bg) = bars_set.p2().single_mut() {
        if current_state == GameState::Playing && player_frozen {
            let pulse = 0.24 + 0.06 * (time.elapsed_secs() * 3.0).sin();
            *flash_bg = BackgroundColor(Color::srgba(0.20, 0.66, 1.0, pulse));
        } else {
            let alpha = if current_state == GameState::Playing {
                hit_flash * 0.28
            } else {
                0.0
            };
            *flash_bg = BackgroundColor(Color::srgba(1.0, 0.34, 0.60, alpha));
        }
    }

    if let Ok((mut banner_text, mut banner_col)) = text_set.p5().single_mut() {
        if current_state == GameState::Playing && player_frozen {
            set_text(&mut banner_text, crate::i18n::t("hud.frozen_banner"));
            let pulse = 0.80 + 0.20 * (time.elapsed_secs() * 4.5).sin().abs();
            banner_col.0 = Color::srgba(0.55, 0.92, 1.0, pulse);
        } else if !banner_text.is_empty() {
            banner_text.clear();
            banner_col.0 = Color::NONE;
        }
    }

    if let Ok((mut text, mut color)) = text_set.p0().single_mut() {
        **text = crate::i18n::tf(
            "hud.timer",
            &[("map", &session.map_name), ("time", &session.format_time_remaining())],
        );
        color.0 = if session.time_remaining <= 15.0 {
            Color::srgb(1.0, 0.44, 0.62)
        } else if session.time_remaining <= 45.0 {
            Color::srgb(1.0, 0.86, 0.28)
        } else {
            Color::srgb(0.62, 0.96, 1.0)
        };
    }

    if let Ok(mut text) = text_set.p1().single_mut() {
        let value = match session.game_mode {
            GameMode::BattleRoyale => crate::i18n::tf(
                "hud.score",
                &[
                    ("team", &session.team_kills.to_string()),
                    ("enemy", &session.enemy_kills.to_string()),
                    ("left", &session.enemies_remaining.to_string()),
                    ("total", &session.total_enemies.to_string()),
                ],
            ),
            GameMode::FreezeTag => crate::i18n::tf(
                "hud.tag_score",
                &[
                    ("team", &session.team_kills.to_string()),
                    ("enemy", &session.enemy_kills.to_string()),
                    ("allies_active", &session.allies_active.to_string()),
                    ("allies_total", &session.allies_total.to_string()),
                    ("enemies_active", &session.enemies_remaining.to_string()),
                    ("enemies_total", &session.total_enemies.to_string()),
                ],
            ),
        };
        set_text(&mut text, value);
    }

    if let Ok(mut text) = text_set.p2().single_mut() {
        let audio_tag = crate::i18n::t(if sound.is_muted() {
            "hud.audio_muted"
        } else if sound.is_backend_active() {
            "hud.audio_on"
        } else {
            "hud.audio_auto"
        });
        set_text(
            &mut text,
            format!("{}  •  {}", audio_tag, video_cfg.video.resolution.label()),
        );
    }

    if let Ok(mut text) = text_set.p3().single_mut() {
        if toast.timer > 0.0 {
            toast.timer = (toast.timer - dt).max(0.0);
            **text = toast.text.clone();
        } else if !text.is_empty() {
            text.clear();
        }
    }

    if let Some(blaster) = blaster {
        let wdef = weapon_catalog.get(blaster.weapon_index);
        let max_bloom = (wdef.accuracy.max_spread_at(blaster.ads_blend)
            - wdef.accuracy.base_spread_at(blaster.ads_blend))
        .max(0.25);
        let bloom_ratio = (blaster.dynamic_bloom_deg / max_bloom).clamp(0.0, 1.0);

        let in_red_dot = wdef.ads.red_dot_reticle && blaster.ads_blend > 0.02;
        if let Ok((mut node, mut bg, mut border)) = bars_set.p0().single_mut() {
            // En visée Red Dot, le viseur 2D s'efface en douceur au profit du réticule holographique 3D centré
            let hip_alpha = if in_red_dot {
                (1.0 - blaster.ads_blend / 0.75).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let size = (8.5 + blaster.effective_spread_deg * 4.2 + blaster.crosshair_pulse * 6.5)
                * (1.0 - 0.45 * blaster.ads_blend);
            node.width = Val::Px(size);
            node.height = Val::Px(size);
            let base_col = CHROMA_PALETTE[blaster.color_index % CHROMA_PALETTE.len()];
            let border_col = if blaster.hit_feedback_timer > 0.25
                && blaster.last_hit_zone == Some(HitZone::Head)
            {
                Color::srgb(1.0, 0.88, 0.22)
            } else {
                Color::WHITE
            };
            *bg = BackgroundColor(base_col.with_alpha(hip_alpha));
            *border = BorderColor(border_col.with_alpha(hip_alpha));
        }

        if let Ok((mut hit_text, mut hit_col)) = text_set.p4().single_mut() {
            if current_state == GameState::Playing
                && blaster.hit_feedback_timer > 0.0
                && let Some(zone) = blaster.last_hit_zone
            {
                let alpha = (blaster.hit_feedback_timer / 0.24).clamp(0.0, 1.0);
                let dmg = blaster.last_hit_damage;
                let dmg_str = if (dmg - dmg.round()).abs() < 0.05 {
                    format!("{:.0}", dmg)
                } else {
                    format!("{:.1}", dmg)
                };
                let (label, col) = match zone {
                    HitZone::Head => (
                        crate::i18n::t("hit.head"),
                        Color::srgba(1.0, 0.88, 0.22, alpha),
                    ),
                    HitZone::Body => (
                        crate::i18n::tf(
                            "hit.body",
                            &[("zone", &zone.label()), ("damage", &dmg_str)],
                        ),
                        Color::srgba(0.50, 0.96, 1.0, alpha),
                    ),
                    HitZone::Other => (
                        crate::i18n::tf(
                            "hit.other",
                            &[("zone", &zone.label()), ("damage", &dmg_str)],
                        ),
                        Color::srgba(0.84, 0.86, 0.96, alpha * 0.92),
                    ),
                };
                **hit_text = label;
                hit_col.0 = col;
            } else if !hit_text.is_empty() {
                hit_text.clear();
                hit_col.0 = Color::NONE;
            }
        }

        if let Ok((mut ring_node, mut ring_border)) = bars_set.p1().single_mut() {
            if in_red_dot && bloom_ratio > 0.06 {
                let ring_diam = 26.0 + blaster.effective_spread_deg * 22.0;
                let ring_alpha = (blaster.ads_blend * bloom_ratio * 0.78).clamp(0.0, 0.78);
                ring_node.width = Val::Px(ring_diam);
                ring_node.height = Val::Px(ring_diam);
                *ring_border = BorderColor(Color::srgba(1.0, 0.22, 0.16, ring_alpha));
            } else {
                *ring_border = BorderColor(Color::srgba(1.0, 0.22, 0.16, 0.0));
            }
        }
    }
}

/// Met à jour l'invite et la barre de progression contrastée de déblocage en mode « Chat ».
pub fn update_hud_unfreeze(
    state: Res<State<GameState>>,
    controls: Res<ResolvedControls>,
    unfreeze: Res<UnfreezeProgress>,
    mut panel_q: Query<(&mut Node, &mut BorderColor), With<UnfreezeHudPanel>>,
    mut track_q: Query<&mut Node, (With<UnfreezeBarTrack>, Without<UnfreezeHudPanel>, Without<UnfreezeBarFill>)>,
    mut fill_q: Query<(&mut Node, &mut BackgroundColor), (With<UnfreezeBarFill>, Without<UnfreezeHudPanel>, Without<UnfreezeBarTrack>)>,
    mut label_q: Query<&mut Text, (With<UnfreezeLabelText>, Without<UnfreezePercentText>)>,
    mut percent_q: Query<&mut Text, (With<UnfreezePercentText>, Without<UnfreezeLabelText>)>,
) {
    let show = *state.get() == GameState::Playing && unfreeze.in_range;
    if let Ok((mut panel_node, mut panel_border)) = panel_q.single_mut() {
        panel_node.display = if show { Display::Flex } else { Display::None };
        if show {
            *panel_border = if unfreeze.active {
                BorderColor(Color::srgb(1.0, 0.88, 0.18))
            } else {
                BorderColor(HUD_CYAN)
            };
        }
    }
    if !show {
        return;
    }

    if unfreeze.active {
        let ratio = unfreeze.ratio();
        let pct = (ratio * 100.0).round() as u32;
        let rem = format!("{:.1}", unfreeze.remaining_secs());

        if let Ok(mut label) = label_q.single_mut() {
            set_text(&mut label, crate::i18n::t("hud.unfreeze_progress"));
        }
        if let Ok(mut pct_text) = percent_q.single_mut() {
            set_text(&mut pct_text, format!("{pct} %  •  {rem} s"));
        }
        if let Ok(mut track_node) = track_q.single_mut() {
            track_node.display = Display::Flex;
        }
        if let Ok((mut fill_node, mut fill_bg)) = fill_q.single_mut() {
            fill_node.width = Val::Percent(ratio * 100.0);
            *fill_bg = BackgroundColor(lerp_color(
                Color::srgb(1.0, 0.84, 0.10),
                Color::srgb(0.16, 0.98, 0.44),
                ratio,
            ));
        }
    } else {
        if let Ok(mut label) = label_q.single_mut() {
            let key = controls.interact_label.to_uppercase();
            set_text(
                &mut label,
                crate::i18n::tf("hud.unfreeze_prompt", &[("key", &key)]),
            );
        }
        if let Ok(mut pct_text) = percent_q.single_mut() {
            if !pct_text.is_empty() {
                pct_text.clear();
            }
        }
        if let Ok(mut track_node) = track_q.single_mut() {
            track_node.display = Display::None;
        }
        if let Ok((mut fill_node, _)) = fill_q.single_mut() {
            fill_node.width = Val::Percent(0.0);
        }
    }
}

/// Remplace le texte uniquement s'il a changé (évite un re-layout du texte à chaque frame).
fn set_text(text: &mut Mut<'_, Text>, value: String) {
    if text.0 != value {
        text.0 = value;
    }
}

fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let (a, b, t) = (a.to_srgba(), b.to_srgba(), t.clamp(0.0, 1.0));
    Color::srgba(
        a.red + (b.red - a.red) * t,
        a.green + (b.green - a.green) * t,
        a.blue + (b.blue - a.blue) * t,
        a.alpha + (b.alpha - a.alpha) * t,
    )
}

fn hp_state_color(ratio: f32) -> Color {
    if ratio > 0.6 {
        Color::srgb(0.36, 0.96, 0.62)
    } else if ratio > 0.3 {
        HUD_AMBER
    } else {
        HUD_CRITICAL
    }
}

/// État d'animation local du HUD Santé / Munitions.
#[derive(Default)]
pub struct HudVitalsAnim {
    initialized: bool,
    clock: f32,
    hp_display: f32,
    hp_trail: f32,
    trail_hold: f32,
    last_hp: i32,
    last_weapon: Option<usize>,
    weapon_switch_flash: f32,
    last_ammo: u32,
    ammo_kick: f32,
}

/// Met à jour les blocs Santé (bas gauche) et Arme / Munitions (bas droite) :
/// jauge segmentée avec traînée de dégâts, pulsation en PV critiques, compteur XXL,
/// rangée de balles, emplacements d'armes et indice de rechargement contextuel.
pub fn update_hud_vitals(
    time: Res<Time>,
    controls: Res<ResolvedControls>,
    weapon_catalog: Res<WeaponCatalog>,
    blaster: Option<Res<BlasterState>>,
    player_q: Query<&Player>,
    mut anim: Local<HudVitalsAnim>,
    mut texts: ParamSet<(
        Query<(&mut Text, &mut TextColor), With<HpValueText>>,
        Query<&mut Text, With<HpMaxText>>,
        Query<(&mut Text, &mut TextColor), With<WeaponNameText>>,
        Query<(&mut Text, &mut TextColor), With<WeaponStatsText>>,
        Query<(&mut Text, &mut TextColor), With<AmmoCountText>>,
        Query<&mut Text, With<AmmoCapacityText>>,
        Query<(&mut Text, &mut TextColor), With<AmmoHintText>>,
        Query<(&WeaponSlotChipText, &mut TextColor)>,
    )>,
    mut nodes: ParamSet<(
        Query<(&mut Node, &mut BackgroundColor), With<HpBarFill>>,
        Query<&mut Node, With<HpBarTrail>>,
        Query<&mut BackgroundColor, With<HpCrossPart>>,
        Query<(&mut BackgroundColor, &mut BorderColor), With<HealthPanel>>,
        Query<(&mut BackgroundColor, &mut BorderColor), With<WeaponPanel>>,
        Query<(&AmmoPip, &mut Node, &mut BackgroundColor)>,
        Query<(&WeaponSlotChip, &mut Node, &mut BackgroundColor, &mut BorderColor)>,
        Query<&mut Node, With<WeaponSlotsRow>>,
    )>,
) {
    let dt = time.delta_secs();
    anim.clock += dt;
    let clock = anim.clock;

    // ---------------------------------------------------------------- Santé
    let (hp, max_hp, hit_flash, is_crouching) = player_q
        .single()
        .map(|p| (p.hp, p.max_hp, p.hit_flash, p.is_crouching || p.crouch_blend > 0.5))
        .unwrap_or((PLAYER_MAX_HP, PLAYER_MAX_HP, 0.0, false));
    let hp_ratio = (hp as f32 / max_hp.max(1) as f32).clamp(0.0, 1.0);

    if !anim.initialized {
        anim.initialized = true;
        anim.hp_display = hp_ratio;
        anim.hp_trail = hp_ratio;
        anim.last_hp = hp;
    }
    if hp < anim.last_hp {
        // Perte de PV : la traînée reste figée un court instant avant de rattraper la jauge
        anim.trail_hold = 0.45;
    }
    anim.last_hp = hp;

    // Baisse instantanée, remontée (soin / réapparition) animée
    if hp_ratio < anim.hp_display {
        anim.hp_display = hp_ratio;
    } else {
        anim.hp_display = (anim.hp_display + dt * 1.6).min(hp_ratio);
    }
    if anim.hp_trail <= anim.hp_display {
        anim.hp_trail = anim.hp_display;
    } else if anim.trail_hold > 0.0 {
        anim.trail_hold -= dt;
    } else {
        let step = ((anim.hp_trail - anim.hp_display) * 5.0).max(0.35) * dt;
        anim.hp_trail = (anim.hp_trail - step).max(anim.hp_display);
    }

    let critical = hp > 0 && hp_ratio <= 0.3;
    let pulse = if critical {
        0.5 + 0.5 * (clock * 7.0).sin()
    } else {
        0.0
    };
    let flash = hit_flash.clamp(0.0, 1.0);
    let hp_col = hp_state_color(hp_ratio);
    let hp_col_live = lerp_color(hp_col, Color::WHITE, pulse * 0.35);

    if let Ok((mut text, mut color)) = texts.p0().single_mut() {
        set_text(&mut text, format!("{}", hp.max(0)));
        let base = if hp_ratio > 0.6 { HUD_WHITE } else { hp_col_live };
        color.0 = lerp_color(base, HUD_CRITICAL, flash * 0.8);
    }
    if let Ok(mut text) = texts.p1().single_mut() {
        set_text(&mut text, format!("/ {}", max_hp));
    }

    if let Ok((mut node, mut bg)) = nodes.p0().single_mut() {
        let w = Val::Percent(anim.hp_display * 100.0);
        if node.width != w {
            node.width = w;
        }
        bg.0 = hp_col_live;
    }
    if let Ok(mut node) = nodes.p1().single_mut() {
        let w = Val::Percent(anim.hp_trail * 100.0);
        if node.width != w {
            node.width = w;
        }
    }
    for mut bg in nodes.p2().iter_mut() {
        bg.0 = hp_col_live;
    }
    if let Ok((mut bg, mut border)) = nodes.p3().single_mut() {
        bg.0 = lerp_color(
            hud_panel_bg(),
            Color::srgba(0.42, 0.05, 0.14, 0.66),
            (flash * 0.7 + pulse * 0.45).min(1.0),
        );
        border.0 = hp_col_live;
    }

    // ---------------------------------------------------- Arme & munitions
    let Some(blaster) = blaster else {
        return;
    };
    let n_weapons = weapon_catalog.weapons.len();
    let wdef = weapon_catalog.get(blaster.weapon_index);

    if anim.last_weapon != Some(blaster.weapon_index) {
        if anim.last_weapon.is_some() {
            anim.weapon_switch_flash = 1.0;
        }
        anim.last_weapon = Some(blaster.weapon_index);
        anim.last_ammo = blaster.ammo_in_mag;
    }
    anim.weapon_switch_flash = (anim.weapon_switch_flash - dt * 2.5).max(0.0);
    if blaster.ammo_in_mag < anim.last_ammo {
        anim.ammo_kick = 1.0;
    }
    anim.last_ammo = blaster.ammo_in_mag;
    anim.ammo_kick = (anim.ammo_kick - dt * 8.0).max(0.0);
    let switch_flash = anim.weapon_switch_flash;
    let kick = anim.ammo_kick;

    let cap = blaster.magazine_capacity.max(1);
    let ammo = blaster.ammo_in_mag.min(cap);
    let ammo_ratio = ammo as f32 / cap as f32;
    let reload_pct = blaster.reload_progress().clamp(0.0, 1.0);
    let empty = ammo == 0 && !blaster.is_reloading;
    let low = ammo_ratio <= 0.4;

    let accent = if blaster.is_reloading {
        HUD_AMBER
    } else if empty || ammo_ratio <= 0.2 {
        HUD_CRITICAL
    } else if low {
        HUD_AMBER
    } else {
        HUD_CYAN
    };

    // Nom de l'arme (flash de couleur lors d'un changement d'arme)
    if let Ok((mut text, mut color)) = texts.p2().single_mut() {
        set_text(&mut text, wdef.display_name().to_uppercase());
        color.0 = lerp_color(HUD_WHITE, accent, switch_flash);
    }

    // Statistiques compactes + état de visée
    let max_bloom = (wdef.accuracy.max_spread_at(blaster.ads_blend)
        - wdef.accuracy.base_spread_at(blaster.ads_blend))
    .max(0.25);
    let bloom_ratio = (blaster.dynamic_bloom_deg / max_bloom).clamp(0.0, 1.0);
    let in_red_dot = wdef.ads.red_dot_reticle && blaster.ads_blend >= 0.5;
    if let Ok((mut text, mut color)) = texts.p3().single_mut() {
        let live_acc_label = wdef
            .accuracy
            .effective_label(blaster.ads_blend, blaster.dynamic_bloom_deg);
        let sight_tag = if in_red_dot {
            crate::i18n::t("hud.sight_active")
        } else if wdef.ads.enabled {
            crate::i18n::t("hud.sight_hint")
        } else {
            String::new()
        };
        let crouch_tag = if is_crouching {
            crate::i18n::t("hud.crouched")
        } else {
            String::new()
        };
        set_text(
            &mut text,
            crate::i18n::tf(
                "hud.weapon_stats",
                &[
                    ("power", &crate::i18n::rating(&wdef.firepower.label)),
                    ("rate", &crate::i18n::rating(&wdef.fire_rate.label)),
                    ("accuracy", &crate::i18n::rating(live_acc_label)),
                    ("sight", &sight_tag),
                    ("crouch", &crouch_tag),
                ],
            ),
        );
        color.0 = if bloom_ratio > 0.60 {
            Color::srgb(1.0, 0.62, 0.46)
        } else if in_red_dot || is_crouching {
            Color::srgb(0.56, 0.98, 0.78)
        } else {
            hud_label_color()
        };
    }

    // Compteur XXL
    if let Ok((mut text, mut color)) = texts.p4().single_mut() {
        set_text(&mut text, format!("{}", ammo));
        let base = if low || blaster.is_reloading {
            accent
        } else {
            HUD_WHITE
        };
        let base = if empty {
            lerp_color(HUD_CRITICAL, Color::WHITE, 0.25 + 0.25 * (clock * 8.0).sin())
        } else {
            base
        };
        color.0 = lerp_color(base, HUD_CYAN, kick * 0.5);
    }
    if let Ok(mut text) = texts.p5().single_mut() {
        set_text(&mut text, format!("/ {}", cap));
    }

    // Indice de rechargement contextuel (place réservée pour éviter tout saut de mise en page)
    if let Ok((mut text, mut color)) = texts.p6().single_mut() {
        let key = &controls.reload_weapon_label;
        let (label, col) = if blaster.is_reloading {
            (
                crate::i18n::tf(
                    "hud.reloading",
                    &[("percent", &format!("{:.0}", reload_pct * 100.0))],
                ),
                HUD_AMBER,
            )
        } else if empty {
            (
                crate::i18n::tf("hud.reload_hint", &[("key", key)]),
                HUD_CRITICAL.with_alpha(0.55 + 0.45 * (clock * 8.0).sin().abs()),
            )
        } else if low {
            (crate::i18n::tf("hud.reload_hint", &[("key", key)]), HUD_AMBER.with_alpha(0.9))
        } else {
            (crate::i18n::tf("hud.reload_hint", &[("key", key)]), Color::NONE)
        };
        set_text(&mut text, label);
        color.0 = col;
    }

    // Rangée de balles : les cartouches restantes sont regroupées à droite,
    // pendant le rechargement la rangée se remplit progressivement.
    let pip_count = (cap as usize).clamp(1, MAX_AMMO_PIPS);
    let filled = if blaster.is_reloading {
        (reload_pct * pip_count as f32).floor() as usize
    } else if cap as usize <= MAX_AMMO_PIPS {
        ammo as usize
    } else {
        (ammo_ratio * pip_count as f32).ceil() as usize
    }
    .min(pip_count);
    let pip_w = ((AMMO_PIP_ROW_WIDTH - AMMO_PIP_GAP * (pip_count as f32 - 1.0)) / pip_count as f32)
        .clamp(2.0, 14.0);
    let empty_pip = Color::srgba(1.0, 1.0, 1.0, 0.12);
    let filled_pip = if blaster.is_reloading {
        HUD_AMBER.with_alpha(0.85)
    } else {
        accent
    };
    for (pip, mut node, mut bg) in nodes.p5().iter_mut() {
        let display = if pip.index < pip_count {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        if node.width != Val::Px(pip_w) {
            node.width = Val::Px(pip_w);
        }
        bg.0 = if pip.index >= pip_count - filled {
            filled_pip
        } else {
            empty_pip
        };
    }

    if let Ok((mut bg, mut border)) = nodes.p4().single_mut() {
        bg.0 = lerp_color(
            hud_panel_bg(),
            accent.with_alpha(0.30),
            switch_flash * 0.8,
        );
        border.0 = accent;
    }

    // Emplacements d'armes (uniquement les armes possédées par le joueur)
    let show_slots = blaster.unlocked_weapons.len() > 1;
    if let Ok(mut node) = nodes.p7().single_mut() {
        let display = if show_slots {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    for (chip, mut node, mut bg, mut border) in nodes.p6().iter_mut() {
        let display = if chip.index < n_weapons && blaster.owns_weapon(chip.index) {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        let active = chip.index == blaster.weapon_index;
        bg.0 = if active {
            accent.with_alpha(0.92)
        } else {
            Color::srgba(1.0, 1.0, 1.0, 0.04)
        };
        border.0 = if active {
            accent
        } else {
            Color::srgba(1.0, 1.0, 1.0, 0.22)
        };
    }
    for (chip_text, mut color) in texts.p7().iter_mut() {
        color.0 = if chip_text.index == blaster.weapon_index {
            Color::srgb(0.04, 0.05, 0.10)
        } else {
            Color::srgba(1.0, 1.0, 1.0, 0.6)
        };
    }
}

pub fn update_hud_overlays(
    mut commands: Commands,
    ui_fonts: Res<UiFonts>,
    state: Res<State<GameState>>,
    catalog: Res<MapCatalog>,
    selected_mode: Res<SelectedGameMode>,
    session: Res<MatchSession>,
    controls: Res<ResolvedControls>,
    video_cfg: Res<VideoAudioConfig>,
    cards_container_q: Query<(Entity, Option<&Children>), With<MapCardsContainer>>,
    mut text_set: ParamSet<(
        Query<&mut Text, With<PauseControlsText>>,
        Query<(&mut Text, &mut TextColor), With<OverlayTitleText>>,
        Query<&mut Text, With<OverlaySubtitleText>>,
        Query<&mut Text, With<PrimaryActionButtonText>>,
        Query<&mut Text, With<MapSelectFooterText>>,
        Query<&mut Text, With<MapSelectObjectiveText>>,
    )>,
    mut vis_set: ParamSet<(
        Query<&mut Visibility, With<MapSelectOverlay>>,
        Query<&mut Visibility, With<PauseOverlay>>,
        Query<&mut Visibility, With<InGameHudElement>>,
    )>,
) {
    let current_state = *state.get();

    if catalog.is_changed() || selected_mode.is_changed() {
        if let Ok((container, children)) = cards_container_q.single() {
            if let Some(children) = children {
                for child in children.iter() {
                    commands.entity(child).despawn();
                }
            }
            commands.entity(container).with_children(|list| {
                spawn_map_card_children(list, &catalog, selected_mode.0, &ui_fonts);
            });
        }
        if let Ok(mut obj_text) = text_set.p5().single_mut() {
            set_text(
                &mut obj_text,
                crate::i18n::t(match selected_mode.0 {
                    GameMode::BattleRoyale => "mapselect.objective",
                    GameMode::FreezeTag => "mapselect.objective_tag",
                }),
            );
        }
    }

    if let Ok(mut vis) = vis_set.p0().single_mut() {
        *vis = if current_state == GameState::MapSelect {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
    }
    if let Ok(mut vis) = vis_set.p1().single_mut() {
        *vis = if matches!(current_state, GameState::Paused | GameState::MatchEnded) {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
    }
    for mut vis in &mut vis_set.p2() {
        *vis = if matches!(current_state, GameState::MapSelect | GameState::Loading) {
            Visibility::Hidden
        } else {
            Visibility::Visible
        };
    }

    if matches!(current_state, GameState::Paused | GameState::MatchEnded) {
        match current_state {
            GameState::Paused => {
                if let Ok((mut title, mut color)) = text_set.p1().single_mut() {
                    **title = crate::i18n::t("pause.title");
                    color.0 = Color::srgb(1.0, 0.85, 0.28);
                }
                if let Ok(mut sub) = text_set.p2().single_mut() {
                    **sub = match session.game_mode {
                        GameMode::BattleRoyale => crate::i18n::tf(
                            "pause.subtitle",
                            &[
                                ("map", &session.map_name),
                                ("time", &session.format_time_remaining()),
                                ("team", &session.team_kills.to_string()),
                                ("enemy", &session.enemy_kills.to_string()),
                                ("left", &session.enemies_remaining.to_string()),
                                ("total", &session.total_enemies.to_string()),
                            ],
                        ),
                        GameMode::FreezeTag => crate::i18n::tf(
                            "pause.tag_subtitle",
                            &[
                                ("map", &session.map_name),
                                ("time", &session.format_time_remaining()),
                                ("team", &session.team_kills.to_string()),
                                ("enemy", &session.enemy_kills.to_string()),
                                ("allies_active", &session.allies_active.to_string()),
                                ("allies_total", &session.allies_total.to_string()),
                                ("enemies_active", &session.enemies_remaining.to_string()),
                                ("enemies_total", &session.total_enemies.to_string()),
                            ],
                        ),
                    };
                }
                if let Ok(mut btn) = text_set.p3().single_mut() {
                    **btn = crate::i18n::t("pause.resume");
                }
            }
            GameState::MatchEnded => {
                let outcome = session.outcome.unwrap_or(MatchOutcome::DefeatByScore);
                if let Ok((mut title, mut color)) = text_set.p1().single_mut() {
                    **title = outcome.headline();
                    color.0 = match outcome {
                        MatchOutcome::DrawByScore => Color::srgb(1.0, 0.86, 0.28),
                        _ if outcome.is_victory() => Color::srgb(0.36, 0.98, 0.64),
                        _ => Color::srgb(1.0, 0.46, 0.68),
                    };
                }
                if let Ok(mut sub) = text_set.p2().single_mut() {
                    let reason = outcome.reason_text(session.game_mode);
                    **sub = match session.game_mode {
                        GameMode::BattleRoyale => crate::i18n::tf(
                            "outcome.summary",
                            &[
                                ("reason", &reason),
                                ("map", &session.map_name),
                                ("team", &session.team_kills.to_string()),
                                ("enemy", &session.enemy_kills.to_string()),
                                ("left", &session.enemies_remaining.to_string()),
                                ("total", &session.total_enemies.to_string()),
                                ("duration", &session.format_time_elapsed()),
                            ],
                        ),
                        GameMode::FreezeTag => crate::i18n::tf(
                            "outcome.tag_summary",
                            &[
                                ("reason", &reason),
                                ("map", &session.map_name),
                                ("team", &session.team_kills.to_string()),
                                ("enemy", &session.enemy_kills.to_string()),
                                ("allies_active", &session.allies_active.to_string()),
                                ("allies_total", &session.allies_total.to_string()),
                                ("enemies_active", &session.enemies_remaining.to_string()),
                                ("enemies_total", &session.total_enemies.to_string()),
                                ("duration", &session.format_time_elapsed()),
                            ],
                        ),
                    };
                }
                if let Ok(mut btn) = text_set.p3().single_mut() {
                    **btn = crate::i18n::t("pause.replay");
                }
            }
            _ => {}
        }
    }

    if controls.is_changed() || video_cfg.is_changed() {
        if let Ok(mut text) = text_set.p0().single_mut() {
            **text = format_pause_summary(&controls, &video_cfg);
        }
        if let Ok(mut footer) = text_set.p4().single_mut() {
            **footer = format_short_controls(&controls, &video_cfg);
        }
    }
}

/// Met à jour l'écran de chargement (`GameState::Loading`) : barre de progression lissée,
/// pourcentage, étape courante et animation des pastilles chromatiques.
pub fn update_loading_overlay(
    time: Res<Time>,
    state: Res<State<GameState>>,
    loading: Option<Res<LoadingTracker>>,
    splash: Option<Res<StartupSplash>>,
    mut overlay_q: Query<&mut Visibility, With<LoadingOverlay>>,
    mut fill_q: Query<(&mut Node, &mut BackgroundColor), With<LoadingProgressFill>>,
    mut dots_q: Query<
        (&LoadingPulseDot, &mut Node, &mut BackgroundColor),
        Without<LoadingProgressFill>,
    >,
    mut text_set: ParamSet<(
        Query<&mut Text, With<LoadingMapText>>,
        Query<&mut Text, With<LoadingStageText>>,
        Query<&mut Text, With<LoadingPercentText>>,
    )>,
) {
    let covered_by_splash = splash.as_ref().is_some_and(|s| s.covers_loading_overlay());
    let is_loading = *state.get() == GameState::Loading && !covered_by_splash;

    if let Ok(mut vis) = overlay_q.single_mut() {
        *vis = if is_loading {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
    }

    if !is_loading {
        return;
    }
    let Some(loading) = loading else {
        return;
    };

    let pct_f = (loading.visual_progress * 100.0).clamp(0.0, 100.0);
    let pct_int = pct_f.round() as u32;

    if let Ok((mut node, mut bg)) = fill_q.single_mut() {
        node.width = Val::Percent(pct_f.max(3.0));
        // Transition fluide cyan -> vert émeraude à l'approche de 100 %
        let k = (loading.visual_progress).clamp(0.0, 1.0);
        *bg = BackgroundColor(Color::srgb(
            0.28 + 0.08 * k,
            0.88 + 0.10 * k,
            0.98 - 0.34 * k,
        ));
    }

    if let Ok(mut map_text) = text_set.p0().single_mut() {
        **map_text = crate::i18n::tf("loading.map_subtitle", &[("map", &loading.map_name)]);
    }

    if let Ok(mut stage_text) = text_set.p1().single_mut() {
        **stage_text = crate::i18n::tf(
            loading.stage_key,
            &[
                ("loaded", &loading.loaded_count.to_string()),
                ("total", &loading.total_count.to_string()),
            ],
        );
    }

    if let Ok(mut pct_text) = text_set.p2().single_mut() {
        **pct_text = crate::i18n::tf("loading.percent", &[("percent", &pct_int.to_string())]);
    }

    let t = time.elapsed_secs();
    for (dot, mut node, mut bg) in &mut dots_q {
        let wave = ((t * 5.2 - dot.index as f32 * 0.55).sin() * 0.5 + 0.5).powf(1.6);
        let size = 10.0 + wave * 9.0;
        node.width = Val::Px(size);
        node.height = Val::Px(size);
        let base = CHROMA_PALETTE[dot.index % CHROMA_PALETTE.len()].to_srgba();
        *bg = BackgroundColor(Color::srgba(
            base.red,
            base.green,
            base.blue,
            0.45 + wave * 0.55,
        ));
    }
}

/// Met à jour l'écran de démarrage (logos centrés sur fond noir puis fondu au noir).
pub fn update_startup_splash_overlay(
    splash: Res<StartupSplash>,
    mut overlay_q: Query<
        (&mut Visibility, &mut Node, &mut BackgroundColor),
        With<StartupSplashOverlay>,
    >,
    mut logo_q: Query<
        (&StartupSplashLogo, &mut Visibility, &mut ImageNode),
        Without<StartupSplashOverlay>,
    >,
) {
    if let Ok((mut vis, mut node, mut bg)) = overlay_q.single_mut() {
        if splash.is_visible() {
            *vis = Visibility::Visible;
            node.display = Display::Flex;
            *bg = BackgroundColor(Color::srgba(0.0, 0.0, 0.0, splash.backdrop_alpha()));
        } else {
            *vis = Visibility::Hidden;
            node.display = Display::None;
        }
    }

    for (logo, mut vis, mut image_node) in &mut logo_q {
        let alpha = splash.logo_alpha_for(logo.slide_index);
        *vis = if alpha > 0.0 {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        image_node.color = Color::srgba(1.0, 1.0, 1.0, alpha);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::text::{
        ComputedTextBlock, CosmicFontSystem, JustifyText, LineBreak, SwashCache, TextBounds,
        TextPipeline, cosmic_text,
    };

    #[test]
    fn startup_logos_decode_synchronously_from_assets() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>();

        let asset_server = app.world().resource::<AssetServer>().clone();
        let (makiwara_handle, bevy_handle) = {
            let mut images = app.world_mut().resource_mut::<Assets<Image>>();
            (
                load_startup_logo_image(
                    &mut images,
                    &asset_server,
                    STARTUP_LOGO_DISK_PATH,
                    STARTUP_LOGO_ASSET_PATH,
                    "jpeg",
                ),
                load_startup_logo_image(
                    &mut images,
                    &asset_server,
                    BEVY_LOGO_DISK_PATH,
                    BEVY_LOGO_ASSET_PATH,
                    "png",
                ),
            )
        };

        let images = app.world().resource::<Assets<Image>>();
        let makiwara = images
            .get(&makiwara_handle)
            .expect("assets/pics/makiwara_soft.jpeg doit être décodé immédiatement au démarrage");
        assert!(makiwara.width() > 0 && makiwara.height() > 0);
        assert_eq!(makiwara.width(), makiwara.height());

        let bevy = images
            .get(&bevy_handle)
            .expect("assets/pics/bevy_logo_dark.png doit être décodé immédiatement au démarrage");
        assert!(bevy.width() > 0 && bevy.height() > 0);
        assert_eq!(bevy.width(), bevy.height() * 4);
    }

    #[test]
    fn ui_fonts_shape_and_rasterize_all_french_accents_and_ui_symbols() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<TextureAtlasLayout>()
            .add_plugins(bevy::text::TextPlugin);
        install_ui_fonts(&mut app);

        let ui_fonts = app.world().resource::<UiFonts>().clone();
        let fonts = app.world().resource::<Assets<Font>>();

        let sample = "àâäæçéèêëîïôöœùûüÿÀÂÄÆÇÉÈÊËÎÏÔÖŒÙÛÜŸ«»°×—–•…’€ \
                      MARTHOR — LANCER LA CARTE SÉLECTIONNÉE (ENTRÉE) \
                      [Puissance : Forte • Cadence : Moyenne • Précision : Bonne] \
                      Environnement : 64m × 64m | Contrôles : Personnalisé | Flèches | Vidéo";

        let mut pipeline = TextPipeline::default();
        let mut font_system = CosmicFontSystem::default();
        let mut swash_cache = SwashCache::default();

        let mut check_font = |text_font: TextFont| -> cosmic_text::fontdb::ID {
            let mut computed = ComputedTextBlock::default();
            pipeline
                .update_buffer(
                    fonts,
                    std::iter::once((Entity::PLACEHOLDER, 0, sample, &text_font, Color::WHITE)),
                    LineBreak::NoWrap,
                    JustifyText::Left,
                    TextBounds::UNBOUNDED,
                    1.0,
                    &mut computed,
                    &mut font_system,
                )
                .expect("la mise en forme Unicode doit réussir");

            let mut glyph_count = 0usize;
            let mut first_font_id = None;

            for run in computed.buffer().layout_runs() {
                for glyph in run.glyphs.iter() {
                    let slice = &sample[glyph.start..glyph.end];
                    assert_ne!(
                        glyph.glyph_id, 0,
                        "glyphe manquant (.notdef) dans la police UI pour {:?}",
                        slice
                    );
                    first_font_id.get_or_insert(glyph.font_id);
                    if !slice.trim().is_empty() {
                        let physical = glyph.physical((0.0, 0.0), 1.0);
                        let img = swash_cache
                            .0
                            .get_image_uncached(&mut font_system.0, physical.cache_key)
                            .unwrap_or_else(|| {
                                panic!("échec de rastérisation du glyphe pour {:?}", slice)
                            });
                        assert!(
                            img.placement.width > 0 && img.placement.height > 0,
                            "bitmap vide lors de la rastérisation de {:?}",
                            slice
                        );
                    }
                    glyph_count += 1;
                }
            }

            assert!(glyph_count > 50, "tous les caractères de test doivent produire des glyphes");
            first_font_id.expect("au moins un glyphe attendu")
        };

        // Vérifie aussi que TextFont::default() (Handle::<Font>::default()) utilise bien la police Unicode
        let default_face = check_font(TextFont::from_font_size(20.0));
        let regular_face = check_font(ui_fonts.font(20.0));
        let bold_face = check_font(ui_fonts.bold_font(20.0));

        assert_eq!(default_face, regular_face);
        assert_ne!(
            regular_face, bold_face,
            "les variantes Regular/Medium et Bold doivent résoudre vers deux faces distinctes"
        );
    }

    #[test]
    fn cjk_ui_fonts_shape_and_rasterize_japanese_and_chinese() {
        let cases = [
            (
                "ja",
                "MARTHOR — マップ選択 「クロマティック中庭」 64m × 64m • 威力 高い — 氷鬼モード（2チーム）！ 100% HP",
            ),
            (
                "zh",
                "MARTHOR — 选择地图 「色彩庭院」 64m × 64m • 威力 强 — 冰冻抓人模式（2 支队伍）！ 100% 生命",
            ),
        ];

        for (lang, sample) in cases {
            let mut app = App::new();
            app.add_plugins((MinimalPlugins, AssetPlugin::default()))
                .init_asset::<Image>()
                .init_asset::<TextureAtlasLayout>()
                .add_plugins(bevy::text::TextPlugin);
            install_ui_fonts_for_language(&mut app, lang);

            let ui_fonts = app.world().resource::<UiFonts>().clone();
            let fonts = app.world().resource::<Assets<Font>>();

            let mut pipeline = TextPipeline::default();
            let mut font_system = CosmicFontSystem::default();
            let mut swash_cache = SwashCache::default();

            let mut check_font = |text_font: TextFont| -> cosmic_text::fontdb::ID {
                let mut computed = ComputedTextBlock::default();
                pipeline
                    .update_buffer(
                        fonts,
                        std::iter::once((Entity::PLACEHOLDER, 0, sample, &text_font, Color::WHITE)),
                        LineBreak::NoWrap,
                        JustifyText::Left,
                        TextBounds::UNBOUNDED,
                        1.0,
                        &mut computed,
                        &mut font_system,
                    )
                    .expect("la mise en forme CJK doit réussir");

                let mut first_font_id = None;
                for run in computed.buffer().layout_runs() {
                    for glyph in run.glyphs.iter() {
                        let slice = &sample[glyph.start..glyph.end];
                        assert_ne!(
                            glyph.glyph_id, 0,
                            "glyphe CJK manquant (.notdef) pour {lang} sur {:?}",
                            slice
                        );
                        first_font_id.get_or_insert(glyph.font_id);
                        if !slice.trim().is_empty() {
                            let physical = glyph.physical((0.0, 0.0), 1.0);
                            let img = swash_cache
                                .0
                                .get_image_uncached(&mut font_system.0, physical.cache_key)
                                .unwrap_or_else(|| {
                                    panic!("échec de rastérisation CJK ({lang}) pour {:?}", slice)
                                });
                            assert!(
                                img.placement.width > 0 && img.placement.height > 0,
                                "bitmap vide lors de la rastérisation CJK ({lang}) de {:?}",
                                slice
                            );
                        }
                    }
                }
                first_font_id.expect("au moins un glyphe attendu")
            };

            let default_face = check_font(TextFont::from_font_size(20.0));
            let regular_face = check_font(ui_fonts.font(20.0));
            let bold_face = check_font(ui_fonts.bold_font(20.0));

            assert_eq!(default_face, regular_face);
            assert_ne!(
                regular_face, bold_face,
                "les variantes Medium et Bold CJK ({lang}) doivent résoudre vers deux faces distinctes"
            );
        }
    }
}
