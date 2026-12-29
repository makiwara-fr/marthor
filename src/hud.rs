use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::audio::SoundEngine;
use crate::config::{InputMode, ResolvedControls, VideoAudioConfig};
use crate::effects::CHROMA_PALETTE;
use crate::map::MapCatalog;
use crate::player::{
    GameState, MatchOutcome, MatchSession, PLAYER_MAX_HP, Player, ReturnToMapSelectEvent,
    StartMapMatchEvent, ToastMessage, grab_cursor, release_cursor,
};
use crate::weapon::{BlasterState, HitZone, WeaponCatalog};

#[derive(Component)]
pub struct InGameHudElement;

#[derive(Component)]
pub struct ScoreText;

#[derive(Component)]
pub struct TimerText;

#[derive(Component)]
pub struct HpText;

#[derive(Component)]
pub struct HpBarFill;

#[derive(Component)]
pub struct WeaponInfoText;

#[derive(Component)]
pub struct AmmoText;

#[derive(Component)]
pub struct AmmoBarFill;

#[derive(Component)]
pub struct ToastText;

#[derive(Component)]
pub struct CrosshairDot;

#[derive(Component)]
pub struct RedDotSpreadRing;

#[derive(Component)]
pub struct HitFeedbackText;

#[derive(Component)]
pub struct DamageFlashOverlay;

// --- Écran de choix de carte au lancement ---
#[derive(Component)]
pub struct MapSelectOverlay;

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

/// Polices Unicode complètes (accents français, guillemets, tirets cadratins, puces, symboles)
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

/// Remplace `Handle::<Font>::default()` (`FiraMono-subset.ttf`, ASCII uniquement) par une
/// police Unicode complète supportant tous les caractères accentués français et symboles de l'interface,
/// et enregistre la ressource [`UiFonts`] (graisses Medium et Bold).
pub fn install_ui_fonts(app: &mut App) {
    let regular_font = Font::try_from_bytes(UI_FONT_REGULAR_BYTES.to_vec())
        .expect("assets/fonts/Lato-Medium.ttf doit être une police TTF valide");
    let bold_font = Font::try_from_bytes(UI_FONT_BOLD_BYTES.to_vec())
        .expect("assets/fonts/Lato-Bold.ttf doit être une police TTF valide");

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

pub fn setup_hud(
    mut commands: Commands,
    ui_fonts: Res<UiFonts>,
    controls: Res<ResolvedControls>,
    video_cfg: Res<VideoAudioConfig>,
    catalog: Res<MapCatalog>,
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
                Text::new("Carte : Cour Chromatique  |  Temps : 03:00"),
                ui_fonts.bold_font(22.0),
                TextColor(Color::srgb(1.0, 0.92, 0.44)),
                TimerText,
            ));
            parent.spawn((
                Text::new("Kills Équipe : 0  vs  Ennemis : 0  |  Orcs restants : 10 / 10"),
                ui_fonts.font(19.0),
                TextColor(Color::srgb(0.95, 0.97, 1.0)),
                ScoreText,
            ));
        });

    // 2. Panneau PV (Points de Vie) avec jauge colorée (en haut à droite)
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(20.0),
                right: Val::Px(20.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                padding: UiRect::axes(Val::Px(18.0), Val::Px(12.0)),
                border: UiRect::all(Val::Px(3.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.12, 0.16, 0.28, 0.82)),
            BorderColor(Color::srgb(1.0, 0.56, 0.76)),
            BorderRadius::all(Val::Px(16.0)),
            Visibility::Hidden,
            ZIndex(2),
            InGameHudElement,
        ))
        .with_children(|parent| {
            parent.spawn((
                Text::new("PV : 100 / 100"),
                ui_fonts.bold_font(21.0),
                TextColor(Color::srgb(0.45, 0.98, 0.68)),
                HpText,
            ));

            parent
                .spawn((
                    Node {
                        width: Val::Px(250.0),
                        height: Val::Px(12.0),
                        border: UiRect::all(Val::Px(1.5)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.06, 0.08, 0.15, 0.9)),
                    BorderColor(Color::srgba(1.0, 1.0, 1.0, 0.5)),
                    BorderRadius::all(Val::Px(8.0)),
                ))
                .with_children(|bar| {
                    bar.spawn((
                        Node {
                            width: Val::Percent(100.0),
                            height: Val::Percent(100.0),
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.30, 0.94, 0.58)),
                        BorderRadius::all(Val::Px(6.0)),
                        HpBarFill,
                    ));
                });
        });

    // 2b. Panneau Arme, Statistiques & Chargeur 25 coups (en bas à droite)
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(22.0),
                right: Val::Px(20.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                padding: UiRect::axes(Val::Px(18.0), Val::Px(12.0)),
                border: UiRect::all(Val::Px(3.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.12, 0.16, 0.28, 0.84)),
            BorderColor(Color::srgb(1.0, 0.84, 0.28)),
            BorderRadius::all(Val::Px(16.0)),
            Visibility::Hidden,
            ZIndex(2),
            InGameHudElement,
        ))
        .with_children(|parent| {
            parent.spawn((
                Text::new(
                    "Fusil Chromatique  [Puissance : Forte • Cadence : Moyenne • Précision : Bonne]",
                ),
                ui_fonts.font(16.5),
                TextColor(Color::srgb(0.76, 0.94, 1.0)),
                WeaponInfoText,
            ));

            parent.spawn((
                Text::new("Chargeur : 25 / 25   [R : Recharger]"),
                ui_fonts.bold_font(21.0),
                TextColor(Color::srgb(1.0, 0.94, 0.62)),
                AmmoText,
            ));

            parent
                .spawn((
                    Node {
                        width: Val::Px(270.0),
                        height: Val::Px(11.0),
                        border: UiRect::all(Val::Px(1.5)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.06, 0.08, 0.15, 0.9)),
                    BorderColor(Color::srgba(1.0, 1.0, 1.0, 0.5)),
                    BorderRadius::all(Val::Px(8.0)),
                ))
                .with_children(|bar| {
                    bar.spawn((
                        Node {
                            width: Val::Percent(100.0),
                            height: Val::Percent(100.0),
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.28, 0.88, 0.98)),
                        BorderRadius::all(Val::Px(6.0)),
                        AmmoBarFill,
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
                    Text::new("MARTHOR — CHOIX DE LA CARTE"),
                    ui_fonts.bold_font(36.0),
                    TextColor(Color::srgb(1.0, 0.86, 0.28)),
                ));

                card.spawn((
                    Text::new(
                        "Objectif : éliminez tous les Orcs avant la fin du temps imparti !\n\
                         Si le temps est dépassé, votre équipe gagne si elle a plus de kills que les ennemis.",
                    ),
                    ui_fonts.font(17.5),
                    TextColor(Color::srgb(0.72, 0.95, 0.99)),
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
                    spawn_map_card_children(list, &catalog, &ui_fonts);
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
                        Text::new("LANCER LA CARTE SÉLECTIONNÉE (ENTRÉE)"),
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
                    Text::new("PAUSE"),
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
                            Text::new("REPRENDRE (ENTRÉE)"),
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
                            Text::new("CHOISIR UNE CARTE (TAB)"),
                            ui_fonts.bold_font(19.0),
                            TextColor(Color::WHITE),
                        ));
                    });
                });
            });
        });
}

fn spawn_map_card_children(
    parent: &mut ChildSpawnerCommands,
    catalog: &MapCatalog,
    ui_fonts: &UiFonts,
) {
    for (idx, map) in catalog.maps.iter().enumerate() {
        let selected = idx == catalog.selected_index;
        let span = (map.environment.half_size * 2.0).round() as u32;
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
                    Text::new(format!(
                        "{}. {}   [Durée : {}  •  {} ennemis]",
                        idx + 1,
                        map.name,
                        map.formatted_duration(),
                        map.enemy_count
                    )),
                    ui_fonts.bold_font(22.0),
                    TextColor(Color::srgb(1.0, 0.95, 0.72)),
                ));

                item.spawn((
                    Text::new(map.description.clone()),
                    ui_fonts.font(16.5),
                    TextColor(Color::srgb(0.90, 0.94, 0.99)),
                ));

                item.spawn((
                    Text::new(format!(
                        "Environnement : {}m × {}m ({} obstacles)  |  {} points de spawn ennemis  |  Cliquez pour jouer",
                        span,
                        span,
                        map.environment.obstacles.len(),
                        map.enemy_spawn_points.len()
                    )),
                    ui_fonts.font(15.0),
                    TextColor(Color::srgb(0.60, 0.92, 0.84)),
                ));
            });
    }
}

/// Gère les clics souris sur les cartes disponibles et sur les boutons de menu.
pub fn handle_hud_buttons(
    state: Res<State<GameState>>,
    mut next_state: ResMut<NextState<GameState>>,
    mut catalog: ResMut<MapCatalog>,
    session: Res<MatchSession>,
    mut start_events: EventWriter<StartMapMatchEvent>,
    mut return_events: EventWriter<ReturnToMapSelectEvent>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
    mut map_cards: Query<
        (&Interaction, &MapCardButton, &mut BackgroundColor, &mut BorderColor),
        (Without<LaunchMapButton>, Without<PrimaryActionButton>, Without<ChangeMapButton>),
    >,
    mut launch_btn: Query<
        (&Interaction, &mut BackgroundColor),
        (With<LaunchMapButton>, Without<MapCardButton>, Without<PrimaryActionButton>, Without<ChangeMapButton>),
    >,
    mut primary_btn: Query<
        (&Interaction, &mut BackgroundColor),
        (With<PrimaryActionButton>, Without<MapCardButton>, Without<LaunchMapButton>, Without<ChangeMapButton>),
    >,
    mut change_map_btn: Query<
        (&Interaction, &mut BackgroundColor),
        (With<ChangeMapButton>, Without<MapCardButton>, Without<LaunchMapButton>, Without<PrimaryActionButton>),
    >,
) {
    let current_state = *state.get();

    if current_state == GameState::MapSelect {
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
            if let Ok(mut w) = windows.single_mut() {
                grab_cursor(&mut w);
            }
        }

        if let Ok((interaction, mut bg)) = launch_btn.single_mut() {
            match *interaction {
                Interaction::Pressed => {
                    start_events.write(StartMapMatchEvent {
                        map_index: catalog.selected_index,
                    });
                    if let Ok(mut w) = windows.single_mut() {
                        grab_cursor(&mut w);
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
    }

    if matches!(current_state, GameState::Paused | GameState::MatchEnded) {
        if let Ok((interaction, mut bg)) = primary_btn.single_mut() {
            match *interaction {
                Interaction::Pressed => {
                    if current_state == GameState::Paused {
                        next_state.set(GameState::Playing);
                    } else {
                        start_events.write(StartMapMatchEvent {
                            map_index: session.map_index,
                        });
                    }
                    if let Ok(mut w) = windows.single_mut() {
                        grab_cursor(&mut w);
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
    format!(
        "Contrôles : {} ({})  |  Saut : {}  |  Tir : Clic {:?}  |  Viser : Clic {:?}  |  Arme : 1-2 / Molette  |  Recharger : {}  |  Vidéo : {}",
        controls.move_label,
        controls.layout_preset.display_name(),
        controls.jump_label,
        controls.fire_button,
        controls.aim_button,
        controls.reload_weapon_label,
        video_cfg.video.resolution.label()
    )
}

fn format_pause_summary(controls: &ResolvedControls, video_cfg: &VideoAudioConfig) -> String {
    let mode_label = match controls.input_mode {
        InputMode::Physical => "Physique (standard international W3C/scancodes)",
        InputMode::Logical => "Logique (disposition système)",
    };
    format!(
        "Clavier ({}) : {}  |  Flèches : {}  |  Mode : {}\n\
         Sauter : {}  |  Sprinter : {}  |  Tirer : Clic {:?}  |  Visée Red Dot : Clic {:?}  |  Arme : 1-2 / Molette  |  Recharger : {}\n\
         Pause : {}  |  Son : {}  |  Plein écran : F11  |  Recharger TOML : {}\n\
         Vidéo : {}",
        controls.layout_preset.display_name(),
        controls.move_label,
        if controls.allow_arrow_keys { "Oui" } else { "Non" },
        mode_label,
        controls.jump_label,
        controls.sprint_label,
        controls.fire_button,
        controls.aim_button,
        controls.reload_weapon_label,
        controls.pause_label,
        controls.mute_label,
        controls.reload_label,
        video_cfg.video.resolution.label(),
    )
}

pub fn update_hud_gameplay(
    time: Res<Time>,
    state: Res<State<GameState>>,
    session: Res<MatchSession>,
    mut toast: ResMut<ToastMessage>,
    (controls, video_cfg, sound): (Res<ResolvedControls>, Res<VideoAudioConfig>, Res<SoundEngine>),
    (weapon_catalog, blaster): (Res<WeaponCatalog>, Option<Res<BlasterState>>),
    player_q: Query<&Player>,
    mut text_set: ParamSet<(
        Query<(&mut Text, &mut TextColor), With<TimerText>>,
        Query<&mut Text, With<ScoreText>>,
        Query<(&mut Text, &mut TextColor), With<HpText>>,
        Query<&mut Text, With<ToastText>>,
        Query<(&mut Text, &mut TextColor), With<WeaponInfoText>>,
        Query<(&mut Text, &mut TextColor), With<AmmoText>>,
        Query<(&mut Text, &mut TextColor), With<HitFeedbackText>>,
    )>,
    mut bars_set: ParamSet<(
        Query<(&mut Node, &mut BackgroundColor), With<HpBarFill>>,
        Query<(&mut Node, &mut BackgroundColor), With<AmmoBarFill>>,
        Query<(&mut Node, &mut BackgroundColor, &mut BorderColor), With<CrosshairDot>>,
        Query<(&mut Node, &mut BorderColor), With<RedDotSpreadRing>>,
        Query<&mut BackgroundColor, With<DamageFlashOverlay>>,
    )>,
) {
    let dt = time.delta_secs();
    let current_state = *state.get();

    let (hp, max_hp, hit_flash) = player_q
        .single()
        .map(|p| (p.hp, p.max_hp, p.hit_flash))
        .unwrap_or((PLAYER_MAX_HP, PLAYER_MAX_HP, 0.0));
    let hp_ratio = (hp as f32 / max_hp.max(1) as f32).clamp(0.0, 1.0);

    let hp_color = if hp_ratio > 0.6 {
        Color::srgb(0.32, 0.95, 0.60)
    } else if hp_ratio > 0.3 {
        Color::srgb(1.0, 0.84, 0.25)
    } else {
        Color::srgb(1.0, 0.40, 0.60)
    };

    if let Ok(mut flash_bg) = bars_set.p4().single_mut() {
        let alpha = if current_state == GameState::Playing {
            hit_flash * 0.28
        } else {
            0.0
        };
        *flash_bg = BackgroundColor(Color::srgba(1.0, 0.34, 0.60, alpha));
    }

    if let Ok((mut text, mut color)) = text_set.p0().single_mut() {
        **text = format!(
            "Carte : {}   |   Chrono : {}",
            session.map_name,
            session.format_time_remaining()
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
        **text = format!(
            "Kills Équipe : {}  vs  Ennemis : {}   |   Orcs restants : {} / {}",
            session.team_kills, session.enemy_kills, session.enemies_remaining, session.total_enemies
        );
    }

    if let Ok((mut text, mut color)) = text_set.p2().single_mut() {
        let audio_tag = if sound.is_muted() {
            "Son : MUET"
        } else if sound.is_backend_active() {
            "Son : ON"
        } else {
            "Son : AUTO"
        };
        **text = format!(
            "PV : {} / {}  |  {}  |  {}",
            hp,
            max_hp,
            audio_tag,
            video_cfg.video.resolution.label()
        );
        color.0 = hp_color;
    }

    if let Ok((mut bar_node, mut bar_bg)) = bars_set.p0().single_mut() {
        bar_node.width = Val::Percent(hp_ratio * 100.0);
        *bar_bg = BackgroundColor(hp_color);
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
        let live_acc_label = wdef
            .accuracy
            .effective_label(blaster.ads_blend, blaster.dynamic_bloom_deg);
        let max_bloom = (wdef.accuracy.max_spread_at(blaster.ads_blend)
            - wdef.accuracy.base_spread_at(blaster.ads_blend))
        .max(0.25);
        let bloom_ratio = (blaster.dynamic_bloom_deg / max_bloom).clamp(0.0, 1.0);

        if let Ok((mut w_text, mut w_col)) = text_set.p4().single_mut() {
            let sight_tag = if wdef.ads.red_dot_reticle && blaster.ads_blend >= 0.5 {
                "  •  RED DOT"
            } else if wdef.ads.enabled {
                "  •  [Clic Droit : Red Dot]"
            } else {
                ""
            };
            **w_text = format!(
                "{}  [Puissance : {} • Cadence : {} • Précision : {}]{}",
                wdef.name, wdef.firepower.label, wdef.fire_rate.label, live_acc_label, sight_tag
            );
            w_col.0 = if bloom_ratio > 0.60 {
                Color::srgb(1.0, 0.58, 0.44)
            } else if wdef.ads.red_dot_reticle && blaster.ads_blend >= 0.5 {
                Color::srgb(0.56, 0.98, 0.78)
            } else {
                Color::srgb(0.76, 0.94, 1.0)
            };
        }

        let switch_hint = if weapon_catalog.weapons.len() > 1 {
            format!("   [1-{} / Molette : Arme]", weapon_catalog.weapons.len())
        } else {
            String::new()
        };

        let (ammo_label, ammo_color, bar_pct) = if blaster.is_reloading {
            let pct = blaster.reload_progress() * 100.0;
            (
                format!("RECHARGEMENT... ({:.0}%)", pct),
                Color::srgb(1.0, 0.84, 0.28),
                pct,
            )
        } else {
            let ratio =
                (blaster.ammo_in_mag as f32 / blaster.magazine_capacity.max(1) as f32).clamp(0.0, 1.0);
            let col = if blaster.ammo_in_mag <= 5 {
                Color::srgb(1.0, 0.42, 0.62)
            } else if blaster.ammo_in_mag <= 10 {
                Color::srgb(1.0, 0.86, 0.30)
            } else {
                Color::srgb(0.45, 0.94, 1.0)
            };
            (
                format!(
                    "Chargeur : {} / {}   [{} : Recharger]{}",
                    blaster.ammo_in_mag,
                    blaster.magazine_capacity,
                    controls.reload_weapon_label,
                    switch_hint
                ),
                col,
                ratio * 100.0,
            )
        };

        if let Ok((mut a_text, mut a_col)) = text_set.p5().single_mut() {
            **a_text = ammo_label;
            a_col.0 = ammo_color;
        }

        if let Ok((mut bar_node, mut bar_bg)) = bars_set.p1().single_mut() {
            bar_node.width = Val::Percent(bar_pct);
            *bar_bg = BackgroundColor(ammo_color);
        }

        let in_red_dot = wdef.ads.red_dot_reticle && blaster.ads_blend > 0.02;
        if let Ok((mut node, mut bg, mut border)) = bars_set.p2().single_mut() {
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

        if let Ok((mut hit_text, mut hit_col)) = text_set.p6().single_mut() {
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
                        "TÊTE !  -100% PV".to_string(),
                        Color::srgba(1.0, 0.88, 0.22, alpha),
                    ),
                    HitZone::Body => (
                        format!("{}  -{} PV", zone.label_fr(), dmg_str),
                        Color::srgba(0.50, 0.96, 1.0, alpha),
                    ),
                    HitZone::Other => (
                        format!("{}  -{} PV (20%)", zone.label_fr(), dmg_str),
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

        if let Ok((mut ring_node, mut ring_border)) = bars_set.p3().single_mut() {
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

pub fn update_hud_overlays(
    mut commands: Commands,
    ui_fonts: Res<UiFonts>,
    state: Res<State<GameState>>,
    catalog: Res<MapCatalog>,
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
    )>,
    mut vis_set: ParamSet<(
        Query<&mut Visibility, With<MapSelectOverlay>>,
        Query<&mut Visibility, With<PauseOverlay>>,
        Query<&mut Visibility, With<InGameHudElement>>,
    )>,
) {
    let current_state = *state.get();

    if catalog.is_changed() {
        if let Ok((container, children)) = cards_container_q.single() {
            if let Some(children) = children {
                for child in children.iter() {
                    commands.entity(child).despawn();
                }
            }
            commands.entity(container).with_children(|list| {
                spawn_map_card_children(list, &catalog, &ui_fonts);
            });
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
        *vis = if current_state == GameState::MapSelect {
            Visibility::Hidden
        } else {
            Visibility::Visible
        };
    }

    if matches!(current_state, GameState::Paused | GameState::MatchEnded) {
        match current_state {
            GameState::Paused => {
                if let Ok((mut title, mut color)) = text_set.p1().single_mut() {
                    **title = "PAUSE".to_string();
                    color.0 = Color::srgb(1.0, 0.85, 0.28);
                }
                if let Ok(mut sub) = text_set.p2().single_mut() {
                    **sub = format!(
                        "Carte : {}  |  Temps restant : {}\nKills Équipe : {} — Kills Ennemis : {}  |  Orcs restants : {} / {}",
                        session.map_name,
                        session.format_time_remaining(),
                        session.team_kills,
                        session.enemy_kills,
                        session.enemies_remaining,
                        session.total_enemies
                    );
                }
                if let Ok(mut btn) = text_set.p3().single_mut() {
                    **btn = "REPRENDRE (ENTRÉE)".to_string();
                }
            }
            GameState::MatchEnded => {
                let outcome = session.outcome.unwrap_or(MatchOutcome::DefeatByScore);
                if let Ok((mut title, mut color)) = text_set.p1().single_mut() {
                    **title = outcome.headline().to_string();
                    color.0 = if outcome.is_victory() {
                        Color::srgb(0.36, 0.98, 0.64)
                    } else {
                        Color::srgb(1.0, 0.46, 0.68)
                    };
                }
                if let Ok(mut sub) = text_set.p2().single_mut() {
                    **sub = format!(
                        "{}\nCarte : {}  |  Kills Équipe : {} — Kills Ennemis : {}  |  Orcs restants : {} / {}  |  Durée : {}",
                        outcome.reason_text(),
                        session.map_name,
                        session.team_kills,
                        session.enemy_kills,
                        session.enemies_remaining,
                        session.total_enemies,
                        session.format_time_elapsed()
                    );
                }
                if let Ok(mut btn) = text_set.p3().single_mut() {
                    **btn = "REJOUER CETTE CARTE (ENTRÉE)".to_string();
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

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::text::{
        ComputedTextBlock, CosmicFontSystem, JustifyText, LineBreak, SwashCache, TextBounds,
        TextPipeline, cosmic_text,
    };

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
}
