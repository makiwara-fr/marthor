# Logique d'apparition des loots

Ce document récapitule le fonctionnement du système de loot et de déblocage des armes dans **Marthor**.

---

## 1. Configuration de base (`config/loot.toml`)

Les probabilités de base sont chargées depuis `config/loot.toml` (créé automatiquement s'il n'existe pas) :

| Paramètre | Valeur par défaut | Rôle |
| --- | --- | --- |
| `health_pack_chance` | `0.45` (45 %) | Probabilité de base d'apparition d'un health pack |
| `weapon_drop_chance` | `0.25` (25 %) | Probabilité de base d'apparition d'une arme |
| `health_restore_amount` | `20` | Points de vie restaurés par un health pack |

- Le complément `1.0 - (health_pack_chance + weapon_drop_chance)` correspond à **aucun drop** (`0.30` soit 30 % par défaut).
- Si la somme `health_pack_chance + weapon_drop_chance > 1.0`, les deux probabilités sont normalisées proportionnellement pour que leur somme vaille `1.0` (0 % de chance de ne rien obtenir).

---

## 2. Inventaire d'armes au démarrage

- Le joueur commence chaque nouvelle partie avec **uniquement l'arme 01** (index `0` dans `WeaponCatalog`, correspondant à `weapons/01_fusil_chromatique.toml`).
- L'inventaire des armes possédées est stocké dans `BlasterState::unlocked_weapons` (initialisé à `[0]` et réinitialisé à `[0]` à chaque début de carte via `reset_inventory_to_starter`).
- Les touches numériques (`1..9`) et la molette de souris ne permettent de sélectionner que les armes déjà possédées.
- Le HUD n'affiche les emplacements d'armes que pour les armes débloquées (et masque la barre tant que le joueur ne possède qu'une seule arme).

---

## 3. Calcul des probabilités ajustées à la mort d'un ennemi

Lorsqu'un ennemi est éliminé (`handle_projectile_enemy_hits` → `try_spawn_enemy_loot`), le tirage suit les règles suivantes :

1. **Pool d'armes lootables** : toutes les armes du catalogue sauf l'arme 01 de départ (`1..N`, soit $M = N - 1$ armes).
2. **Armes indisponibles** (`unavailable_weapons`) : une arme est considérée comme déjà existante si :
   - le joueur la possède déjà (`BlasterState::unlocked_weapons`), **ou**
   - un loot de cette arme est déjà présent au sol dans l'arène (`LootItem`), **ou**
   - un autre ennemi éliminé dans la **même frame** vient de la faire apparaître.
3. **Transfert de probabilité vers le health pack** (`LootDropProbabilities::adjusted_probabilities`) :
   - Chaque arme lootable dispose d'une part égale de `weapon_drop_chance` : $\frac{p_{\text{weapon}}}{M}$.
   - Si $R$ armes lootables restent disponibles (ni possédées ni au sol) :
     - $p_{\text{weapon}}^{\text{eff}} = p_{\text{weapon}} \times \frac{R}{M}$
     - $p_{\text{health}}^{\text{eff}} = p_{\text{health}} + \left(p_{\text{weapon}} - p_{\text{weapon}}^{\text{eff}}\right)$
   - Si le catalogue ne contient que l'arme 01 ($M = 0$), toute la probabilité d'arme est transférée au health pack :
     - $p_{\text{weapon}}^{\text{eff}} = 0$, $p_{\text{health}}^{\text{eff}} = p_{\text{health}} + p_{\text{weapon}}$.
   - La probabilité de ne rien faire apparaître ($1 - (p_{\text{health}} + p_{\text{weapon}})$) reste **inchangée**.

### Exemples numériques (valeurs par défaut : `0.45` soin, `0.25` arme, `0.30` rien)

| Configuration du catalogue | Armes déjà possédées ou au sol | Health pack | Arme | Rien |
| --- | --- | --- | --- | --- |
| 2 armes (`01`, `02`) | `[01]` (début de partie) | **45 %** | **25 %** (arme `02`) | 30 % |
| 2 armes (`01`, `02`) | `[01, 02]` | **70 %** | **0 %** | 30 % |
| 3 armes (`01`, `02`, `03`) | `[01]` | **45 %** | **25 %** (12,5 % `02` / 12,5 % `03`) | 30 % |
| 3 armes (`01`, `02`, `03`) | `[01, 02]` | **57,5 %** | **12,5 %** (arme `03`) | 30 % |
| 3 armes (`01`, `02`, `03`) | `[01, 02, 03]` | **70 %** | **0 %** | 30 % |
| 1 arme (`01` uniquement) | `[01]` | **70 %** | **0 %** | 30 % |

---

## 4. Tirage et comportement au sol

Lors d'un tirage aléatoire $r \in [0, 1[$ (`LootDropProbabilities::roll_drop`) :

- Si $r < p_{\text{health}}^{\text{eff}}$ : apparition d'un **Health Pack** (`+health_restore_amount` PV).
- Sinon si $r < p_{\text{health}}^{\text{eff}} + p_{\text{weapon}}^{\text{eff}}$ : tirage uniforme parmi les armes lootables disponibles et apparition de cette **Arme**.
- Sinon : aucun loot n'apparaît.

### Cycle de vie et ramassage (`update_loot_items`)

- **Durée de vie au sol** : `28.0` secondes (`LOOT_LIFETIME_SECS`) avec animation d'apparition, flottement, rotation et rétrécissement en fin de vie.
- **Délai avant ramassage** : `0.25` seconde après l'apparition.
- **Zone de ramassage** : distance horizontale $\le \text{PLAYER\_RADIUS} + 1.15$, écart vertical $\le 1.9$.
- **Health Pack** : n'est pas consommé si le joueur a déjà tous ses PV (`player.hp >= player.max_hp`) ; sinon restaure jusqu'à `player.max_hp`.
- **Arme** : débloque l'arme dans `unlocked_weapons` (`unlock_weapon`), l'équipe immédiatement, réinitialise le chargeur et met à jour le skin 3D (`skin_dirty = true`).

---

## 5. Fichiers concernés

- `config/loot.toml` : configuration des probabilités et du montant de soin.
- `src/loot.rs` : `LootDropProbabilities`, `adjusted_probabilities`, `roll_drop`, `try_spawn_enemy_loot`, `update_loot_items` et tests unitaires.
- `src/enemy.rs` : réinitialisation de l'inventaire en début de partie (`handle_start_map_match`) et déclenchement du loot à la mort d'un ennemi (`handle_projectile_enemy_hits`).
- `src/weapon.rs` : gestion de `BlasterState::unlocked_weapons`, sélection/changement d'arme restreint aux armes possédées.
- `src/hud.rs` : affichage des emplacements d'armes uniquement pour les armes possédées.
- `src/player.rs` : nettoyage de `unlocked_weapons` lors du rechargement à chaud (`F5`).
