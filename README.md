# Marthor — A Colorful, Non-Violent FPS in Rust

**Marthor** is a first-person shooter (FPS) built in **Rust** with the **Bevy** engine. Its cheerful, colorful art direction keeps the violence low:

- **Colorful design**: a sunlit arena in pastel tones, playful toy-block obstacles, floating clouds in an azure sky, and a rounded UI with a **health bar (100 HP)**.
- **Colorful combat & unrealistic explosions**: Orcs carry a whimsical toy blaster (`assets/models/whimsical_blaster.glb`, *Kenney Blaster Kit*, CC0) and fire colorful Chroma-Orbs that drain your HP when they have a clear line of sight. Each Orc you hit bounces with a *boing*, and bursts at 0 energy into a shower of confetti, stars, floating bubbles and rainbow shockwaves!
- **Hit zones**: damage depends on where you hit — a **headshot** is an instant elimination, a body shot deals the weapon's full damage, and limbs and extremities deal 20 %.
- **Weapons** (`weapons/*.toml`, switch with `1`–`9` or the mouse wheel):
  - **Chromatic Rifle** (`weapons/01_fusil_chromatique.toml` + `assets/models/chroma_blaster.glb`): a plasma accelerator whose glowing parts take the color of the next shot. **Strong** power (`40` damage / 3 body shots per Orc), **medium** fire rate (`4.5` shots/s), **25-round** magazine, **good** accuracy (`88 %` with a dynamic spread cone).
  - **HK416F** (`weapons/02_hk416f.toml` + `assets/models/hk416f.glb`): an assault rifle with a red-dot sight and a 30-round magazine (`42` damage, `5.8` shots/s). Very accurate when aiming down sights (right mouse button), but accuracy degrades under sustained fire.
  - Full 3D animations (equip, walk/sprint, recoil, spinning reload with `R`).
  - The `chroma_blaster.glb` and `hk416f.glb` models can be regenerated with Blender: `blender -b --factory-startup -P tools/build_chroma_blaster.py` (or `tools/build_hk416f.py`).
- **Loot** (`config/loot.toml`): defeated Orcs can drop health packs (`+20 HP`, 45 % chance) or a weapon (25 % chance).
- **Free 3D models (Quaternius & Kenney)**:
  - Animated, dressed Orc enemies: `assets/models/orc_male.glb` & `assets/models/orc_female.glb`, with 3 outfit silhouettes (*Peasant*, *Ranger*, hooded *Ranger*), 3 skin colors and 3 color variants per outfit (*Characters - Fantasy Races*, *Modular Character Outfits - Fantasy* CC0 & *Universal Animation Library* by Quaternius).
  - Sky decoration: `assets/models/cloud.glb` (*Kenney*, CC0).
- **Map-driven structure (`maps/*.toml`) & map selection at launch**:
  - Each map defines a **3D environment**, a **respawn point for the player and their team**, a set of **enemy spawn points** (the map's enemies are randomly distributed across them at every launch) and a **match duration**.
  - A **map selection screen** appears when the game opens (mouse or keyboard navigation).
  - Included maps:
    - **Cour Chromatique** (`maps/01_cour_chromatique.toml`) — a `64 m × 64 m` arena with **10 Orcs** randomly placed among 16 spawn points and a **3-minute (`03:00`)** match. A sunlit walled garden: volumetric cumulus sky, painted brick walls, stone paths, a terrazzo plaza, and scenery re-scattered at random every match (flowering trees, ivy, flower beds, hills, petals, butterflies), tunable via `[environment.garden]`.
    - **Rustik** (`maps/02_rustik.toml`) — a realistic medieval fortified town, `128 m × 128 m`, with PBR textures and open-source 3D models (CC0 Poly Haven: cobblestones, ramparts, keep, half-timbered houses, covered market, gothic statue, barrels, crates, tables and lanterns), **16 Orcs** among 24 spawn points and a **4-minute (`04:00`)** match. Late autumn afternoon: cumulus clouds and a low sun, randomly generated half-timbered facades (windows, shutters, planters), russet trees, ivy, moss, fallen leaves, banners, birds and smoking chimneys.
    - **Pic du Givre** (`maps/03_pic_du_givre.toml`) — a snowy alpine resort, `144 m × 144 m`, ringed by a 360° panorama of rocky peaks, with an atmospheric sky and sun halo, fine PBR textures, frosted thickets, snow-covered grass, random snow patches, a central crystal sanctuary, a summit lodge, alpine chalets, rocky viewpoints, a forest of snowy firs, smoking chimneys and animated snowfall. **19 Orcs** among 26 spawn points and a **4 minute 30 (`04:30`)** match.
- **Victory rules & team score**:
  - **Instant victory** as soon as all of the map's enemies are eliminated.
  - If your HP drops to `0`, the enemies score `+1 kill` and you respawn at your team's respawn point with `100 HP`.
  - When the countdown ends, the match stops: **victory** if your team has strictly more kills than the enemies (`Team Kills > Enemy Kills`), otherwise **defeat**.
  - On the pause or end-of-match screen, `Enter` resumes or restarts the map and `Tab` returns to map selection.
- **Translations (`locales/*.toml`)**: every on-screen text (HUD, menus, toasts, map and weapon names/descriptions) comes from `locales/en.toml` (English) or `locales/fr.toml` (French). The language follows the computer's locale and falls back to **English** when the locale isn't supported. Force one with `language` in `config/video_audio.toml`, or add a language by copying `locales/en.toml` to `locales/<code>.toml`.
- **Modern international keyboard/mouse handling**: supports the **W3C / physical scancode** standard (ZQSD on AZERTY = WASD on QWERTY, automatically), a **logical** mode, layout presets (`auto` — picked from the computer's locale: France/Belgium → AZERTY, Germany/Austria/Switzerland… → QWERTZ, otherwise QWERTY — `azerty`, `qwerty`, `qwertz`, `colemak`, `custom`) and arrow keys.
- **Supported resolutions**: `1080p` (`1920x1080`) and `2160p` (`3840x2160`).
- **TOML configuration files** (hot-reload in game with `F5`):
  - `config/controls.toml` (keyboard & mouse)
  - `config/video_audio.toml` (video & audio)
  - `config/loot.toml` (item drop probabilities)

## Run the game

```bash
cargo run
```

*(Note: the `dev` profile automatically builds dependencies with `opt-level = 3`, so the game runs smoothly from the very first launch.)*

## TOML configuration

### 1. Keyboard & Mouse (`config/controls.toml`)

```toml
[general]
input_mode = "physical"      # "physical" (recommended, international standard) or "logical"
layout_preset = "auto"       # "auto" (from the computer's locale), "azerty", "qwerty", "qwertz", "colemak" or "custom"
allow_arrow_keys = true

[mouse]
sensitivity = 0.16
invert_y = false
fire_button = "Left"         # "Left", "Right" or "Middle"
aim_button = "Right"         # Red-dot / ADS aiming: "Right", "Left" or "Middle"

[bindings]
move_forward = "Z"
move_backward = "S"
move_left = "Q"
move_right = "D"
jump = "Space"
sprint = "ShiftLeft"
crouch = "ControlLeft"
reload_weapon = "R"
pause = "Escape"
toggle_fullscreen = "F11"
toggle_mute = "M"
reload_config = "F5"
```

### 2. Video & Audio (`config/video_audio.toml`)

```toml
[general]
language = "auto"            # "auto" (computer's locale, English if unsupported), "en", "fr"…

[video]
resolution = "1080p"         # "1080p" (1920x1080) or "2160p" (3840x2160)
window_mode = "windowed"     # "windowed", "borderless_fullscreen" or "fullscreen"
vsync = true
fov_degrees = 75.0
msaa = "4x"                  # "off", "2x" or "4x"
shadows = true

[audio]
enabled = true
master_volume = 0.80
sfx_volume = 0.90
music_volume = 0.30
```

### 3. Loot (`config/loot.toml`)

```toml
health_pack_chance = 0.45    # probability (0.0–1.0) that a defeated Orc drops a health pack
weapon_drop_chance = 0.25    # probability (0.0–1.0) that it drops a weapon
health_restore_amount = 20   # HP restored by a health pack
```

## Default controls (AZERTY layout shown; the movement keys follow your layout)

| Action | Key |
|---|---|
| Move | `Z` `Q` `S` `D` (or arrow keys) |
| Aim | Mouse |
| Fire Chroma-Orbs | Left click |
| Aim down sights (red dot) | Right click |
| Switch weapon | `1`–`9` or mouse wheel |
| Reload | `R` (or automatic at `0` rounds) |
| Jump | `Space` |
| Sprint | Left `Shift` |
| Crouch (+30 % accuracy) | Left `Ctrl` |
| Pause / Release the cursor | `Esc` |
| Resume / restart (pause & end screens) | `Enter` |
| Back to map selection (pause & end screens) | `Tab` |
| Fullscreen | `F11` |
| Mute / unmute | `M` |
| Reload TOML files | `F5` |

## Open-source asset credits

See [assets/CREDITS.md](assets/CREDITS.md).

## License

The source code, configuration files, maps, weapon definitions, translations, and build tools (`src/`, `config/`, `maps/`, `weapons/`, `locales/`, `tools/`) are licensed under the **MIT License** — see [LICENSE](LICENSE).

Third-party assets under `assets/` remain under their respective licenses (CC0 1.0, SIL OFL 1.1, QAL v1.0) as listed in [assets/CREDITS.md](assets/CREDITS.md). Brand logos (`assets/pics/makiwara_soft.jpeg`, `assets/pics/bevy_logo_dark.png`) are excluded from the MIT License and remain the property of their respective owners.
