# Guide : écrire une définition de fixture

À faire quand `search_fixtures` ne trouve pas le modèle. La source est la **notice du fabricant**
(tableau des canaux DMX) fournie par l'utilisateur : ne rien inventer, demander en cas de doute.

## Étapes

1. Demander la notice (PDF, photo du tableau DMX) et le **mode DMX réglé sur l'appareil**.
2. Chercher un modèle proche (`search_fixtures`, `get_fixture_def`) pour imiter sa structure.
3. Écrire la définition, l'essayer avec `save_fixture_def` + `dry_run`, lire le rôle, les
   capacités et les avertissements, corriger.
4. Enregistrer, puis `patch_fixtures` (avec le mode), puis, pour une tête mobile, `set_zone`.

## Canaux

- Un canal par ligne du tableau, chacun **une seule fois** (noms uniques) même s'il sert dans
  plusieurs modes ; les modes le citent par son nom.
- `attr` : la fonction.
  - Intensité : `dimmer`.
  - Émetteurs : `red`, `green`, `blue`, `white`, `warmWhite`, `coldWhite`, `amber`, `uv`, `lime`,
    `indigo` ; trichromie soustractive : `cyan`, `magenta`, `yellow`.
  - Mouvement : `pan`, `tilt`, et leurs canaux fins avec `fine: true` (« Pan fin ») ;
    `panTiltSpeed`.
  - Faisceau : `colorWheel`, `gobo` (une entrée par roue), `goboRotation`, `prism`, `zoom`,
    `focus`, `iris`, `frost`.
  - `shutter` : obturateur **et** strobe (même canal sur la plupart des appareils).
  - `speed` (vitesse d'un programme), `effect` (macros, programmes automatiques, anneaux LED),
    `maintenance` (reset, mode son), `nothing` (canal sans fonction), `generic` (autre).
- `default` : valeur au repos. Important pour l'obturateur (souvent ouvert à 255 ou à une plage
  « Ouvert ») et pour les canaux de programme (0 = programme arrêté).

## Plages nommées (`caps`)

Elles permettent à LumiDMX de choisir une couleur, un gobo ou un réglage **par son nom** :
- **Roue de couleurs** : une plage par couleur avec `color` en `#rrggbb` (sinon la couleur la plus
  proche ne peut pas être choisie), plus les plages de demi-couleurs et de rotation.
- **Gobos** : « Ouvert », puis un nom par gobo (« Gobo 1 », ou une description : « Étoile »),
  « Gobo 1 secoué »…, rotation de roue.
- **Obturateur** : « Fermé », « Ouvert », « Strobe lent → rapide » (le sens de la plage se lit
  dans le nom : « rapide → lent » est compris).
- **Rotation de gobo** : « Rotation horaire », « Rotation anti-horaire », « Indexation ».
- **Prisme** : « Sans prisme », « Prisme 3 facettes », « Prisme en rotation ».
- Les plages ne se chevauchent pas ; reprendre les bornes exactes de la notice.

## Modes et cellules

- Un mode par mode DMX de la notice, nommé comme sur l'appareil (« 16 canaux »), canaux dans
  l'ordre des adresses.
- **Barres à cellules** (pixels) : dans le mode concerné, `heads` liste les canaux de chaque
  cellule, dans l'ordre physique (cellule 1 = la première). Chaque cellule devient pilotable
  séparément (`cells` dans les looks, effets par cellule).

## Type et amplitude

- `kind` : type QLC+ (Moving Head, Color Changer, LED Bar (Pixels), LED Bar (Beams), Dimmer,
  Strobe, Scanner, Smoke, Hazer, Laser, Effect, Other).
- `pan_max` / `tilt_max` : amplitude en degrés (souvent 540 / 270 pour une lyre), indispensable
  pour les mouvements et la vue 3D.
