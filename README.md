# Marthor — FPS Coloré & Non Violent en Rust

**Marthor** est un jeu de tir à la première personne (FPS) développé en **Rust** avec le moteur **Bevy**, pensé pour limiter la violence grâce à une direction artistique joyeuse et colorée :

- **Designs colorés** : arène ensoleillée aux tons pastel, obstacles ludiques façon blocs de jeu, nuages flottants dans un ciel azur et interface arrondie avec jauge de **PV (100 PV)**.
- **Combats colorés & explosions non réalistes** : les Orcs portent un blaster-jouet fantaisiste (`assets/models/whimsical_blaster.glb`, *Kenney Blaster Kit*, CC0) et tirent des Chroma-Orbs colorés faisant perdre des PV lorsqu'ils ont une ligne de vue dégagée ; chaque Orc touché rebondit avec un *boing* et éclate à 0 énergie en une pluie de confettis, d'étoiles, de bulles flottantes et d'ondes arc-en-ciel !
- **Modèles 3D libres (Quaternius & Kenney)** :
  - Ennemis Orcs animés et habillés : `assets/models/orc_male.glb` & `assets/models/orc_female.glb` avec 3 silhouettes vestimentaires (*Peasant*, *Ranger*, *Ranger* encapuchonné), 3 couleurs de peau et 3 variantes de couleurs par tenue (*Characters - Fantasy Races*, *Modular Character Outfits - Fantasy* CC0 & *Universal Animation Library* par Quaternius)
  - Arme futuriste : **Fusil Chromatique** (`weapons/01_fusil_chromatique.toml` + `assets/models/chroma_blaster.glb`, accélérateur à plasma dont les pièces lumineuses prennent la couleur du prochain tir) — puissance **forte** (`40` dégâts / 3 tirs par Orc), cadence **moyenne** (`4.5` tirs/s), chargeur de **25 coups**, précision **bonne** (`88 %` avec cône dynamique) et animations 3D complètes (équipement, marche/sprint, recul, rechargement à pirouette `R`)
  - Les modèles `chroma_blaster.glb` et `hk416f.glb` se régénèrent avec Blender : `blender -b --factory-startup -P tools/build_chroma_blaster.py` (ou `tools/build_hk416f.py`)
  - Décor aérien : `assets/models/cloud.glb` (*Kenney*, CC0)
- **Structure orientée Cartes (`maps/*.toml`) & choix de carte au lancement** :
  - Chaque carte définit un **environnement 3D**, un **point de respawn pour le joueur et son équipe**, des **points définis de respawn ennemi** (sur lesquels les ennemis de la carte sont répartis aléatoirement à chaque lancement) et une **durée de partie**.
  - Écran de **sélection de carte** dès l'ouverture du jeu (navigation souris ou clavier).
  - Cartes incluses :
    - **Cour Chromatique** (`maps/01_cour_chromatique.toml`) — arène `64 m × 64 m` avec **10 Orcs** répartis aléatoirement parmi 16 points de spawn et une durée de **3 minutes (`03:00`)**. Jardin clos ensoleillé : ciel de cumulus volumétriques, murs de brique peinte, allées de pierre, place en terrazzo, et décor replacé aléatoirement à chaque partie (arbres en fleurs, lierre, massifs fleuris, collines, pétales, papillons) réglable via `[environment.garden]`.
    - **Rustik** (`maps/02_rustik.toml`) — bourg fortifié médiéval réaliste `128 m × 128 m` avec textures PBR et modèles 3D open-source (CC0 Poly Haven : pavés, remparts, donjon, maisons à colombages, marché couvert, statue gothique, tonneaux, caisses, tables et lanternes), **16 Orcs** parmi 24 points de spawn et une durée de **4 minutes (`04:00`)**. Fin d'après-midi d'automne : cumulus et soleil bas, façades à colombages générées aléatoirement (fenêtres, volets, jardinières), arbres roux, lierre, mousse, feuilles mortes, bannières, oiseaux et cheminées fumantes.
    - **Pic du Givre** (`maps/03_pic_du_givre.toml`) — station alpine enneigée `96 m × 96 m` cernée d'un panorama 360° de sommets glacés, avec sanctuaire de cristal central, refuge du sommet, chalets alpins, belvédères rocheux, forêt de sapins enneigés, toits enneigés, cheminées fumantes, cumulus et chute de neige animée, **14 Orcs** parmi 20 points de spawn et une durée de **3 minutes 30 (`03:30`)**.
- **Règles de victoire & score d'équipe** :
  - **Victoire immédiate** dès que tous les ennemis de la carte sont éliminés.
  - Si vos PV tombent à `0`, les ennemis marquent `+1 kill` et vous réapparaissez au point de respawn de votre équipe avec `100 PV`.
  - À la fin du compte à rebours, la partie s'arrête : **victoire** si votre équipe a strictement plus de kills que les ennemis (`Kills Équipe > Kills Ennemis`), sinon **défaite**.
- **Gestion clavier/souris internationale moderne** : supporte le standard **W3C / scancodes physiques** (ZQSD en AZERTY = WASD en QWERTY automatiquement), le mode **logique**, les pré-réglages (`azerty`, `qwerty`, `qwertz`, `colemak`, `custom`) ainsi que les touches fléchées.
- **Résolutions supportées** : `1080p` (`1920x1080`) et `2160p` (`3840x2160`).
- **Configuration par fichiers TOML** (rechargement à chaud en jeu via `F5`) :
  - `config/controls.toml` (clavier & souris)
  - `config/video_audio.toml` (vidéo & son)

## Lancer le jeu

```bash
cargo run
```

*(Note : le profil `dev` compile automatiquement les dépendances en mode optimisé `opt-level = 3` pour assurer une excellente fluidité dès le premier lancement.)*

## Configuration TOML

### 1. Clavier & Souris (`config/controls.toml`)

```toml
[general]
input_mode = "physical"      # "physical" (recommandé, standard international) ou "logical"
layout_preset = "azerty"     # "azerty", "qwerty", "qwertz", "colemak" ou "custom"
allow_arrow_keys = true

[mouse]
sensitivity = 0.16
invert_y = false
fire_button = "Left"         # "Left", "Right" ou "Middle"

[bindings]
move_forward = "Z"
move_backward = "S"
move_left = "Q"
move_right = "D"
jump = "Space"
sprint = "ShiftLeft"
crouch = "ControlLeft"
pause = "Escape"
toggle_fullscreen = "F11"
toggle_mute = "M"
reload_config = "F5"
```

### 2. Vidéo & Son (`config/video_audio.toml`)

```toml
[video]
resolution = "1080p"         # "1080p" (1920x1080) ou "2160p" (3840x2160)
window_mode = "windowed"     # "windowed", "borderless_fullscreen" ou "fullscreen"
vsync = true
fov_degrees = 75.0
msaa = "4x"                  # "off", "2x" ou "4x"
shadows = true

[audio]
enabled = true
master_volume = 0.80
sfx_volume = 0.90
music_volume = 0.30
```

## Contrôles par défaut (AZERTY)

| Action | Touche |
|---|---|
| Se déplacer | `Z` `Q` `S` `D` (ou flèches directionnelles) |
| Viser | Souris |
| Tirer des Chroma-Orbs | Clic gauche |
| Recharger le chargeur (25 coups) | `R` (ou automatique à `0/25`) |
| Sauter | `Espace` |
| Sprinter | `Shift` gauche |
| S'accroupir (+30 % précision) | `Ctrl` gauche |
| Pause / Libérer le curseur | `Échap` |
| Plein écran | `F11` |
| Couper / activer le son | `M` |
| Recharger les fichiers TOML | `F5` |

## Crédits des assets open-source

Voir [assets/CREDITS.md](assets/CREDITS.md).
