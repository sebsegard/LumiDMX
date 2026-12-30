# Piloter LumiDMX avec une IA (serveur MCP)

> Vous voulez simplement brancher Claude ou ChatGPT ? Suivez le
> [mode d'emploi pas à pas](ASSISTANT-IA.md). Cette page est la référence technique.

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

### Bouton « Connecter une IA »

Onglet Projet (`src/connect.rs`, route `/api/assistants` réservée à la machine elle-même) : ajoute ou
retire l'entrée `lumidmx` dans `claude_desktop_config.json` (Claude) ou `config.toml` du dossier
`.codex` (ChatGPT et Codex). La passerelle stdio se signale toutes les 10 s avec le nom du client
(`x-lumidmx-client`) : c'est le voyant « en ligne ».

### Claude Desktop, à la main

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
`/Applications/LumiDMX.app/Contents/MacOS/lumidmx-engine`. Avec un dossier de données particulier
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
| `get_guide` | `topic` : `style`, `effets`, `fixtures`, `plan` | Guide à lire avant de composer ou de créer une fixture |
| `get_stage` | — | Vue 3D : repère, salle, décor, projecteurs placés ou non (`not_placed`), types d'éléments et tailles |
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
| `patch_fixtures` | `model`, `mode` (obligatoire si plusieurs), `count`, `name`, `universe?` (à partir de 1, ajouté au projet au besoin), `address?`, `group?` ; plan de feu : `addresses[]` (« 2.37 ») et `names[]`, un par appareil | Ajoute des fixtures (première adresse libre par défaut), les range dans un groupe (créé au besoin) ; renvoie les adresses à régler sur les appareils |
| `save_group` | `name`, `fixtures`, `id?`, `mode` : `replace`, `add`, `remove` | Crée ou modifie un groupe (l'ordre compte pour les effets) |
| `set_zone` | `fixtures`, `pan: [min, max]`, `tilt: [min, max]` (null = course complète, absent = inchangé) | Zone de sécurité des têtes mobiles ; les fixtures sans pan / tilt sont ignorées |
| `set_stage` | `room?` {`width`, `depth`, `height`}, `haze?`, `objects[]` (`kind`, `name`, `pos`, `size?`, `rot?` ; `id` pour modifier), `remove?`, `replace?` | Salle et décor de la vue 3D : scène, ponts, tours, pieds, public… |
| `save_shape` | `name`, `size`, `parts[]` (`form`, `pos`, `size`, `rot?`, `color?`, `metal?`, `taper?`), `group?`, `color?`, `overwrite?`, `dry_run?` | Crée un nouveau type d'élément 3D par assemblage de pièces simples (`data/shapes`), utilisable ensuite avec `set_stage` |
| `place_fixtures` | `placements[]` (`fixtures`, `on` + `positions?`, ou `at`, ou `from` + `to` ; `mount?`, `aim?`, `beam?`), `remove?` | Place les projecteurs sur un élément ou à des coordonnées ; orientation déduite de l'accrochage et de la cible |
| `save_position` | `name`, `fixtures`, `pan`, `tilt` (0..1, ou `[début, fin]` en éventail) | Position nommée (« public »…), enregistrée dans le projet et complétée fixture par fixture ; s'utilise ensuite par son nom dans `save_scene` (`"position": "public"`) |

| `get_fixture_def` | `model` | Définition complète d'un modèle (canaux, fonctions, plages nommées, modes, cellules), au format de `save_fixture_def`, avec le rôle et les capacités déduits par mode |
| `save_fixture_def` | `definition`, `overwrite?`, `dry_run?` | Crée (ou remplace, avec `overwrite`) une définition dans la bibliothèque de l'utilisateur (`data/fixtures`, format QLC+) |

**Créer un modèle absent de la bibliothèque** : l'utilisateur donne la notice (tableau DMX) à
l'IA, qui écrit la définition au format de l'éditeur de fixtures :
- `manufacturer`, `model`, `kind` (type QLC+), `pan_max` / `tilt_max` en degrés ;
- `channels` : `name`, `attr` (fonction : nom du moteur ou alias français : « intensité »,
  « roue de couleurs », « obturateur »…), `fine`, `default`, `caps` (plages `min`, `max`,
  `name`, `color`) ;
- `modes` : canaux par nom dans l'ordre des adresses, `heads` pour les cellules (absent : un
  mode avec tous les canaux).

L'IA l'essaie avec `dry_run` : LumiDMX relit la définition comme la bibliothèque le fera et
renvoie, pour chaque mode, le rôle et les capacités qu'il en comprend. Il signale aussi ce qui
fonctionnerait mal :
- roue de couleurs sans `#rrggbb` (pas de couleur la plus proche) ;
- obturateur sans plage « Ouvert » alors que le repos est en strobe ;
- pan / tilt sans amplitude ;
- gobos sans noms ;
- remplacement qui ferait disparaître un mode utilisé dans le patch.

Une définition existante n'est remplacée qu'avec `overwrite` (et l'accord de l'utilisateur), et
il n'y a pas d'`undo` pour les définitions. Refusé en mode spectacle.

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

Un look peut aussi citer des **presets** du projet (`"preset": "Ambre"` ou une liste), appliqués
en premier : la scène les **suit** ensuite (modifier le preset met la scène à jour).

`save_preset(name, kind, fixtures, …réglages du look)` crée ou complète un preset de couleur,
position, faisceau ou intensité (limité à sa famille). Enregistré sur une fixture, il vaut pour
les fixtures du même modèle et du même mode. Les positions nommées (`save_position`) sont des
presets de position.

`save_cuelist(name, cues[], tracking?, wrap?, folder?)` crée une liste de cues (conduite au GO) :
chaque cue = `scene`, `fade`, `delay`, `follow` (secondes).

`set_live(pads[], rows?, cols?, faders?, page_names?, clear_pages?, overwrite?)` pose des scènes, chasers ou listes
de cues sur la grille Live, par page, ligne et colonne (à partir de 1 ; sans ligne ni colonne : premier
bouton libre de la page), avec fondus et mode du bouton. Un bouton occupé n'est remplacé qu'avec
`overwrite`, un bouton allumé jamais. `get_show` décrit la grille dans `live`.

`delete_items(kind, items)` supprime scènes, chasers, timelines, dossiers, groupes, presets ou
fixtures.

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

## Guides, ressources et prompts

Quatre guides en Markdown, embarqués dans l'exécutable (`src/ai/guides/`), rédigés en rôles pour
valoir avec n'importe quel parc :
- **style** : méthode (écouter, palette, une scène par idée, couches sur la timeline, vérifier) et
  règles par genre (rock : tableaux fixes, mouvements sur 8 à 16 temps, impacts blancs sur les
  accents ; électro : `chase` sur le kick, mouvements sur 2 à 4 temps, montées et drops ; ballade :
  fondus longs ; hip-hop, funk) ;
- **effets** : catégories, le look comme base, réglages, formes d'intensité, valeurs de départ,
  boutons rapides en clips ;
- **fixtures** : écrire une définition à partir d'une notice ;
- **plan** : du plan de feu au patch et à la vue 3D (relevé validé, conventions, ce qui est supposé).

Ils sont servis de deux façons, car tous les assistants ne lisent pas les ressources MCP :
l'outil `get_guide(topic)` et les ressources `lumidmx://guide/style`, `…/effets`, `…/fixtures`, `…/plan`.
Ressources aussi : `lumidmx://rig` et `lumidmx://show` (comme `get_rig`, `get_show`).

Prompts (demandes toutes prêtes, menu « / » de certains assistants) :
- `creer_show_musique(audio, style?)` ;
- `configurer_materiel` ;
- `plan_de_feu` ;
- `retoucher_scene(scene, demande)` ;
- `creer_fixture(modele)`.

Chacun décrit les étapes à suivre et les outils à utiliser, avec validation par l'utilisateur
aux moments clés (structure du morceau, noms des groupes, positions).

## Hors version 1

Mappings MIDI et clavier, réglages Art-Net, import / export de projet, capture d'image
de la vue 3D, pilotage live en direct.

## Architecture

- `src/ai/` : couche d'actions de haut niveau, indépendante du protocole. Chaque outil se traduit
  en commandes existantes du moteur (`Command` → `Engine::apply`).
  - `audio.rs` : analyse d'un fichier audio (décodage symphonia, enveloppes par bande, tempo par
    peigne de phase, énergie par mesure, sections, accents).
  - `rig.rs` : capacités et rôle de chaque fixture déduits de sa définition ; description lisible.
  - `plateau.rs` : vue 3D (salle, décor, placement et orientation des projecteurs).
  - `fixtures.rs` : définitions de fixtures (lecture, création, examen avant enregistrement).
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
- [x] Définitions de fixtures (`get_fixture_def`, `save_fixture_def`) : tests du moteur
      (création, patch, scène, remplacement), relecture des définitions réelles de l'utilisateur
- [x] Guides (style, effets, fixtures), outil `get_guide`, ressources et prompts : tests, essai
      complet par la passerelle stdio

**Version 1 terminée** : 23 outils, 5 ressources, 4 prompts.

- [x] Presets (`save_preset`, `preset` dans les looks, positions = presets de position) et listes
      de cues (`save_cuelist`) : 25 outils.
- [x] Plan de feu (`get_stage`, `set_stage`, `place_fixtures`) et formes 3D (`save_shape`) : 29 outils.
- [x] Grille Live (`set_live`, `live` dans `get_show`) : 30 outils.
