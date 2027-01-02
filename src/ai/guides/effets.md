# Guide des effets LumiDMX

Les effets sont calculés par le moteur, calés sur le tempo (celui de la timeline pendant la
lecture). Ils se déclarent dans `save_scene` (`effects`) et jouent avec la scène, dosés par son
niveau.

## Trois catégories

| Catégorie | Formes | Agit sur | Fixtures concernées |
|---|---|---|---|
| Mouvement | `circle`, `eight`, `panSweep`, `tiltSweep`, `wave`, `square` | pan / tilt | têtes mobiles, barres motorisées |
| Intensité | `pulse`, `chase`, `ramp`, `onOff`, `randomFlash`, `strobe`, `alternate` | intensité | toutes celles qui émettent |
| Couleur | `rainbow`, `twoColors`, `palette`, `paletteFade`, `randomColor`, `alternateColors` | couleur | mélange RGB ou CMY seulement (pas les roues) |

- **4 effets au plus par catégorie** dans une scène.
- Deux effets de **même catégorie sur les mêmes fixtures** se gênent : un seul joue. Répartir par
  groupe (un cercle sur les lyres spot, un balayage sur les wash).
- Une fixture incapable de jouer la forme est ignorée (avertissement), sans erreur.

## Le look sert de base

- **Mouvement** : l'effet décale autour de la position du look. Toujours donner une `position`
  (ex. `{pan: 0.5, tilt: 0.3}` ou une position nommée), sinon le mouvement part de la position de
  repos.
- **Intensité** : l'effet module l'intensité du look. Il faut un `dimmer` (ou une couleur) dans le
  look ; avec `size` 1, l'intensité va de 0 au niveau du look.
- **Couleur** : l'effet remplace la couleur du look par sa palette (`colors`).

## Réglages

- `beats` : durée d'un cycle en temps (0,125 à 64). 1 = un cycle par temps.
- `size` : mouvement = amplitude (1 = toute la course de la zone ; 0,2 à 0,35 reste élégant) ;
  intensité = profondeur (1 = jusqu'au noir, 0,5 = respiration légère).
- `spread` : décalage entre fixtures, de 0 (toutes ensemble) à 1 (réparties sur le cycle : vague,
  chenillard qui court).
- `order` : `liste` (ordre de la cible, celui du groupe), `numero` (numéro FX réglé dans le
  patch), `groupe` (les fixtures d'un même groupe restent ensemble).
- `reverse` : sens inverse. `level` : dosage de l'effet (0 à 1).
- `colors` : palette des effets de couleur (noms ou `#rrggbb`).

## Formes d'intensité

- `chase` : éclair au début du cycle puis décroissance rapide. **La pulsation sur le temps** (kick)
  avec `beats` 1. Avec `spread` 1 : chenillard qui court d'une fixture à l'autre.
- `pulse` : respiration douce, maximum au **milieu** du cycle (à contretemps si `beats` 1).
- `ramp` : montée progressive puis coupure.
- `onOff` : allumé la moitié du cycle, éteint l'autre.
- `randomFlash` : flashs au hasard (fixtures et cycles différents).
- `alternate` (« 1/2 ») : appareils 1, 3, 5… allumés pendant la première moitié du cycle, 2, 4, 6…
  pendant la seconde. Avec `beats` 2 (défaut) : un temps chacun. Sur une barre à cellules, les
  cellules alternent. Laisser `spread` à 0.
- `strobe` : flash bref (20 % du cycle). Pour un vrai strobe rapide, préférer le bouton rapide
  Strobe en clip (`quick: "strobe"`), réglé par l'utilisateur.

`alternateColors` est le « 1/2 » en **couleur** : appareils 1, 3, 5… dans la première couleur et 2, 4, 6…
dans la seconde, puis l'inverse à mi-cycle. Mêmes conseils : `beats` 2, `spread` 0, deux `colors`.

## Valeurs de départ

| Usage | Forme | beats | size | spread |
|---|---|---|---|---|
| Lyres, rock, refrain | circle ou eight | 16 | 0,25 | 0,3 |
| Lyres, électro, drop | circle | 2 à 4 | 0,4 | 0,5 |
| Balayage lent de wash | panSweep | 8 | 0,3 | 0,5 |
| Kick électro, tout ensemble | chase | 1 | 1 | 0 |
| Chenillard de PAR / cellules | chase | 1 à 4 | 1 | 1 |
| Respiration d'ambiance | pulse | 8 | 0,4 | 0,5 |
| Couleurs qui tournent | paletteFade | 8 à 16 | — | 0,5 |

## Boutons rapides en clips

`set_clips` accepte `quick: "strobe" | "blinder" | "magic"` : le bouton de la console est actif
pendant le clip, sur les groupes que l'utilisateur lui a choisis. Utile pour un climax ou un
impact sans créer de scène.
