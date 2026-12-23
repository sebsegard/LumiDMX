# Piloter LumiDMX avec une IA (serveur MCP)

LumiDMX embarque un serveur **MCP** (Model Context Protocol), le standard ouvert qui permet à un
assistant IA (Claude Desktop, ChatGPT, Gemini CLI, Copilot dans VS Code, Cursor, LM Studio…) de
lire et de modifier le projet : comprendre le matériel, analyser une musique, créer des scènes et
caler un show sur une timeline. L'utilisateur n'a pas à toucher au code.

Ce document est la spécification de la version 1. État d'avancement en fin de document.

## Principes

### Adapté à n'importe quel patch

Aucun matériel n'est codé en dur : l'IA découvre le patch de l'utilisateur.

- **Capacités déduites des définitions de fixtures** (QLC+ / Open Fixture Library) : intensité,
  couleur (mélange RGB, roue avec la liste de ses couleurs), gobos (liste), prisme, pan / tilt,
  zoom, strobe, cellules (barres LED à pixels). L'IA ne voit jamais un numéro de canal, sauf demande
  explicite (`raw`).
- **Rôle proposé** pour chaque fixture d'après ses capacités : *lyre spot* (pan / tilt + gobos),
  *lyre wash* (pan / tilt sans gobo), *barre à cellules*, *PAR / wash fixe*, *blinder* (blancs
  seuls), *stroboscope*, *autre*. Les guides de style parlent de rôles (« les lyres spot dessinent
  dans l'air, les PAR font le fond »), jamais de modèles précis.
- **Noms de l'utilisateur** : groupes et fixtures sont désignés par leur nom (ou id), tels qu'ils
  sont dans son projet.
- **Positions nommées** : « public », « plafond », « scène »… n'ont de sens que pour une salle et un
  accrochage donnés (une lyre accrochée tête en bas inverse le tilt). Elles sont donc **enregistrées
  dans le projet** (outil `save_position`), après vérification avec l'utilisateur. À défaut, les
  positions sont des fractions de la zone de sécurité de chaque fixture (0..1).
- **Valeurs normalisées** : intensités et positions entre 0 et 1, couleurs en RGB ou par nom
  (« ambre », « rouge »…) ; sur une roue de couleurs, le moteur choisit la couleur la plus proche et
  le signale.

### Sûr pendant un spectacle

- **Mode spectacle** (onglet Projet de l'interface, jamais par l'IA ; mémorisé dans
  `data/mcp.json`, propre au PC) : tous les outils qui modifient quelque chose sont refusés, ainsi
  que `preview` et `transport`. Les essais `dry_run` restent possibles.
- **Validation** par le moteur : bornes, 4 effets au plus par catégorie, zones de sécurité
  respectées. Les erreurs et avertissements sont en français et expliquent quoi corriger.
- **`dry_run`** sur les outils qui modifient : l'IA voit le résultat sans rien changer.
- **Point de retour** avant chaque modification (30 au plus, en mémoire) : `undo` revient en
  arrière. Si le projet a été modifié entre-temps dans l'interface, `undo` refuse (il annulerait
  aussi ces changements) sauf `force: true`.
- **Modification atomique** : la demande est traduite sur une copie du projet, qui remplace
  l'original d'un coup ; en cas d'erreur, rien n'est modifié.
- **Accès** : localhost uniquement par défaut, jeton d'accès pour le point HTTP.
- **Annotations MCP** (`readOnlyHint`, `destructiveHint`) : le client sait ce qui est sans risque.

### Pensé pour une IA

- Temps de la timeline en **mesures et temps** (`{"bar": 13, "beat": 1}`) ou en secondes : l'IA
  raisonne en musique, le moteur convertit avec le tempo de la timeline.
- Retours **lisibles** : « Lyres : 100 %, blanc, gobo 2 en rotation lente, tilt 0,25 » plutôt que
  des valeurs DMX.
- `preview` renvoie ce qui est réellement allumé, pour que l'IA vérifie son travail.

## Connexion

- **stdio** : `lumidmx --mcp` (applications de bureau qui lancent le serveur elles-mêmes). Ce
  processus n'est qu'une passerelle vers le moteur qui tourne sur `--port` (8080 par défaut) ; si
  LumiDMX ne tourne pas, il le démarre dans sa propre fenêtre (options `--port` et `--data`
  transmises). Le journal va sur la sortie d'erreur, la sortie standard est réservée au protocole.
- **HTTP** : `POST http://localhost:8080/mcp` (JSON-RPC, réponse JSON). Accepté uniquement depuis la
  machine elle-même (adresse de boucle) et sans en-tête `Origin` étranger (protection contre une
  page web qui viserait le serveur local). Un jeton d'accès viendra avec l'accès depuis le réseau.

### Claude Desktop

Fichier de configuration (menu Réglages › Développeur › Modifier la configuration) :

```json
{
  "mcpServers": {
    "lumidmx": {
      "command": "C:\\Program Files\\LumiDMX\\lumidmx.exe",
      "args": ["--mcp"]
    }
  }
}
```

Linux : `"command": "/usr/bin/lumidmx"`. macOS : chemin du binaire dans l'application,
`/Applications/LumiDMX.app/Contents/MacOS/lumidmx`. Avec un dossier de données particulier
(version portable, développement) : `"args": ["--mcp", "--data", "D:\\LumiDMX\\data"]`.
Les autres assistants (Gemini CLI, Copilot dans VS Code, Cursor, LM Studio) se configurent de la
même façon : une commande, `lumidmx`, et l'argument `--mcp`.

## Outils

### 1. Comprendre (lecture seule)

| Outil | Paramètres | Renvoie |
|---|---|---|
| `get_status` | — | Mode spectacle, sorties (Open DMX, Art-Net), timeline en cours et position, programmer non vide, effets live, BPM, grand master, blackout |
| `get_rig` | — | Univers ; fixtures (nom, modèle, adresse « 1.29 », groupes, **rôle**, **capacités en clair**, zone de sécurité, nombre de cellules) ; groupes ; positions nommées |
| `get_show` | — | Dossiers, scènes (id, nom, dossier, nombre de fixtures et d'effets), chasers, timelines (musique, durée, BPM, nombre de clips), enchaînement |
| `get_scene` | `scene` | Contenu lisible par groupe et par fixture, effets compris |
| `get_timeline` | `timeline` | Propriétés et clips (nom de scène, piste, début et fin en secondes et en mesures) |

### 2. Musique

| Outil | Paramètres | Renvoie |
|---|---|---|
| `list_audio` | — | Fichiers de `data/audio` et leur durée |
| `analyze_audio` | `file`, `bpm_min?`, `bpm_max?` | `bpm`, `first_beat`, stabilité du tempo ; énergie par mesure (globale, graves, aigus) ; sections proposées (début, fin, niveau, type deviné) ; accents (instant, force, bande) |

### 3. Matériel

| Outil | Paramètres | Effet |
|---|---|---|
| `search_fixtures` | `query`, `limit?` | Modèles de la bibliothèque (tous les mots, sans accents), clé et modes. Rien trouvé : l'utilisateur importe la définition (.qxf QLC+ ou .json OFL) dans l'onglet Patch |
| `patch_fixtures` | `model`, `mode` (obligatoire si plusieurs), `count`, `name`, `universe?` (à partir de 1, ajouté au projet au besoin), `address?`, `group?` | Ajoute des fixtures (première adresse libre par défaut), les range dans un groupe (créé au besoin) ; renvoie les adresses à régler sur les appareils |
| `save_group` | `name`, `fixtures`, `id?`, `mode` : `replace`, `add`, `remove` | Crée ou modifie un groupe (l'ordre compte pour les effets) |
| `set_zone` | `fixtures`, `pan: [min, max]`, `tilt: [min, max]` (null = course complète, absent = inchangé) | Zone de sécurité des têtes mobiles ; les fixtures sans pan / tilt sont ignorées |
| `save_position` | `name`, `fixtures`, `pan`, `tilt` (0..1, ou `[début, fin]` en éventail) | Position nommée (« public »…), enregistrée dans le projet et complétée fixture par fixture ; s'utilise ensuite par son nom dans `save_scene` (`"position": "public"`) |

Les positions nommées figurent dans `get_rig`. `delete_items` supprime aussi groupes
(`group`), positions (`position`) et fixtures (`fixture` : dé-patch, retirées partout).

### 4. Composer

`save_scene(name, folder, looks[], effects[], id?, dry_run?)` crée une scène, ou remplace celle
de même nom dans le même dossier (ou celle d'`id` donné) :

- **look** (appliqués dans l'ordre) :
  - `target` : nom de groupe, nom de fixture, rôle (« lyre spot », « lyres spot », « PAR / wash
    fixe »…), id, « tout », ou une liste ;
  - `dimmer` 0..1 : défaut 1 dès qu'une couleur est donnée ; sur une fixture sans dimmer, il dose
    les émetteurs ;
  - `color` : nom, `#rrggbb` ou `{r,g,b}`. Mélange RGB(W) ou CMY, sinon la couleur la plus proche
    de la roue (signalée) ; une fixture à blancs seuls s'allume en blanc ;
  - `cells` : `[{cells, color}]`, avec `cells` = `toutes`, `paires`, `impaires`, `gauche`,
    `droite`, `centre`, `bords`, une liste `[1, 3…]` ou `{from, to}` ;
  - `position` : `{pan, tilt}` en fractions 0..1 de la zone de sécurité, ou le nom d'une position
    enregistrée (`save_position`) ;
  - `gobo` : nom de l'emplacement tel que donné par `get_rig`, ou `{wheel, slot}` pour une autre
    roue ;
  - `gobo_rotation` : de −1 à 1 (signe = sens, valeur = vitesse ; « rapide → lent » est compris) ;
  - `prism` : `true`, `false` ou le nom d'une plage ;
  - `shutter` : `"ouvert"`, `"fermé"` ou vitesse de strobe 0..1 ; ouvert automatiquement si la
    fixture est allumée ;
  - `zoom`, `focus`, `frost`, `iris` (0..1) ;
  - `raw` : `[{channel: position ou nom du canal, value}]`, en dernier recours ;
- **effet** : `shape` (nom du moteur, en snake_case ou en français : cercle, chenillard…),
  `target`, `beats`, `size`, `spread`, `order` (`liste`, `numero`, `groupe`), `reverse`,
  `colors`, `level`. Il ne vise que les fixtures capables de le jouer.

Une capacité absente (pas de gobo sur un PAR, pas de rotation anti-horaire…) donne un
**avertissement** regroupé par fixtures, jamais une erreur : une même scène vise souvent des
appareils variés. Le résultat contient la scène relue en clair (`content`, comme `get_scene`).

`delete_items(kind, items)` supprime scènes, chasers, timelines ou dossiers.

```json
{ "name": "Refrain", "folder": "TimeLine/Mon morceau",
  "looks": [
    { "target": "Lyres", "dimmer": 1, "color": "blanc", "position": { "pan": 0.5, "tilt": 0.2 },
      "gobo": "Gobo 2", "gobo_rotation": 0.3 },
    { "target": "Barres", "cells": [ { "cells": "impaires", "color": "rouge" },
                                     { "cells": "paires", "color": "blanc" } ] } ],
  "effects": [ { "shape": "circle", "target": "Lyres", "beats": 16, "size": 0.3 } ] }
```

### 5. Timeline et enchaînement

| Outil | Paramètres | Effet |
|---|---|---|
| `save_timeline` | `name`, `audio?`, `bpm?`, `first_beat?`, `duration?`, `id?` | Crée ou modifie une timeline (tempo, premier temps et durée repris de l'analyse si absents) |
| `set_clips` | `timeline`, `clips[]`, `mode` : `add`, `replace_all`, `replace_range` (`from`, `to`), `remove_ids?` | Clip : `lane`, `start`, `end` ou `len`, `scene`, `chaser` ou `quick`, `fade_in`, `fade_out`, `level`. Signale les recouvrements |
| `set_setlist` | `items`, `gap`, `auto` | Enchaînement des morceaux |

Dates : secondes (nombre), `"13.1"` (mesure 13, temps 1 ; `"13.2.5"` = temps 2 et demi), ou
`{bar, beat}`. Durées : secondes, `{beats: n}` ou `{bars: n}`. 4 temps par mesure, mesure 1 au
premier temps (`first_beat`), comme la règle de la timeline.

### 6. Prévisualiser et lire

| Outil | Paramètres | Effet |
|---|---|---|
| `preview` | `scene`, ou `timeline` + `at`, ou `off` | Montre l'état sur la sortie (scène chargée dans le programmer, ou timeline arrêtée à cette date) ; renvoie ce qui est réellement allumé, regroupé par réglages. Refuse de remplacer un programmer en cours d'utilisation sans `force` |
| `transport` | `action` (`play`, `pause`, `stop`, `seek`), `timeline?`, `at?` | Lecture |
| `undo` | `steps?`, `list?`, `force?` | Revient à un point de retour précédent |

## Ressources et prompts

- `lumidmx://guide/effets` : formes d'effets, paramètres, limites.
- `lumidmx://guide/style` : règles par genre, exprimées en rôles (rock : tableaux fixes, mouvements
  sur 8 à 16 temps, flashs sur les accents ; électro : chenillards sur le kick, mouvements sur 2 à
  4 temps ; ballade : fondus longs, peu de mouvement).
- `lumidmx://rig` : le patch en clair.
- Prompts : `creer_show_musique(audio, style?)`, `configurer_materiel`,
  `retoucher_scene(scene, demande)`.

## Hors version 1

Mappings MIDI et clavier, plateau 3D, réglages Art-Net, import / export de projet, capture d'image
de la vue 3D, pilotage live en direct.

## Architecture

- `src/ai/` : couche d'actions de haut niveau, indépendante du protocole. Chaque outil se traduit
  en commandes existantes du moteur (`Command` → `Engine::apply`).
  - `audio.rs` : analyse d'un fichier audio (décodage symphonia, enveloppes par bande, tempo par
    peigne de phase, énergie par mesure, sections, accents).
  - `rig.rs` : capacités et rôle de chaque fixture déduits de sa définition ; description lisible.
  - `compose.rs` : looks génériques → valeurs de canaux (fonction des canaux, plages nommées),
    effets, description lisible d'une scène ou de la sortie, dates en mesures et temps.
  - `mod.rs` : les actions (lecture, modifications par `Engine::edit_show`, points de retour,
    aperçu et lecture par des `Command`).
- `src/mcp.rs` : protocole MCP (JSON-RPC) en stdio et en HTTP, liste des outils et schémas.
- Moteur : `Engine::edit_show` (modification atomique, refusée en mode spectacle),
  `read_show`, `levels_pre` ; commande et événement `aiLock`.

## État d'avancement

- [x] Spécification
- [x] `analyze_audio`, `list_audio` : vérifié sur 4 morceaux réels (rock à tempo humain, électro,
      orchestral). Tempo exact sur les morceaux rythmés ; premier temps à quelques centièmes près ;
      sections fidèles au découpage fait à la main. Les accents de l'intro d'« Eye of the Tiger » et
      les « boum boum clap » de « We Will Rock You » sont retrouvés.
- [x] `get_rig` (capacités, rôles), `get_show`, `get_status`
- [x] Serveur MCP : stdio (`--mcp`, avec démarrage du moteur) et HTTP (`/mcp`, local
      uniquement), outils en lecture
- [x] `get_scene`, `get_timeline` (description lisible des valeurs)
- [x] `save_scene`, `save_timeline`, `set_clips`, `set_setlist`, `delete_items`, `dry_run`,
      `undo`, mode spectacle (onglet Projet), `preview`, `transport` : tests du moteur sur des
      fixtures génériques, et essai réel sur un parc complet (lyres à deux roues de gobos, wash,
      PAR, barres à cellules, blinders)
- [x] Positions nommées (`save_position`, `Show::positions`), outils de matériel
      (`search_fixtures`, `patch_fixtures`, `save_group`, `set_zone`) : tests du moteur, essai
      réel (position en éventail sur 4 lyres, patch de barres à la première place libre)
- [ ] Ressources (guides de style et d'effets) et prompts
