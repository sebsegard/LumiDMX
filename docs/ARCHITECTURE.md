# LumiDMX — Architecture

Ce document explique le principe de LumiDMX et la façon dont les morceaux s'emboîtent. Il complète
le `README.md` (installation, fonctions) et les commentaires du code (détail de chaque fichier).

---

## 1. Vue d'ensemble

LumiDMX est **un seul programme** (`lumidmx.exe`) écrit en Rust, qui contient :

- le **moteur** : l'état de la console et le calcul de la sortie DMX, 30 fois par seconde ;
- un **serveur web** qui sert l'interface (Svelte, compilée et embarquée dans l'exécutable) et
  parle aux navigateurs par **WebSocket** ;
- les **entrées / sorties** : interface USB OpenDMX, Art-Net, contrôleurs MIDI, carte son.

L'interface n'est qu'une **vue** : elle n'a aucune logique de calcul de la lumière. Elle envoie des
commandes et affiche ce que le moteur lui renvoie. On peut donc ouvrir plusieurs interfaces en même
temps (PC, tablette, téléphone, 2ᵉ écran 3D) : elles voient toutes le même état, et le show continue
même si on les ferme toutes.

```mermaid
flowchart LR
  subgraph Clients["Navigateurs (même interface web)"]
    PC["Console PC<br/>onglets"]
    TAB["Télécommande<br/>tablette / téléphone (/?remote)"]
    VIZ["Fenêtre 3D<br/>(/?viz)"]
  end
  subgraph Exe["lumidmx.exe"]
    SRV["Serveur HTTP / HTTPS<br/>+ WebSocket (axum)"]
    ENG["Moteur<br/>état + calcul des trames"]
    OUT["Thread sortie DMX<br/>30 trames/s"]
    MIDI["Thread MIDI"]
    AUD["Thread audio<br/>(musique des timelines)"]
  end
  PC & TAB & VIZ <-->|"commandes JSON / événements JSON"| SRV
  SRV <--> ENG
  ENG --> OUT
  OUT -->|"USB (D2XX ou série)"| USB["OpenDMX<br/>→ projecteurs"]
  OUT -->|"UDP 6454"| AN["Nœuds Art-Net"]
  MIDI <-->|"CoreMIDI / WinMM / ALSA"| CTL["BCF2000, MPD218"]
  MIDI <--> ENG
  AUD --> SPK["Carte son"]
  ENG <--> AUD
  ENG <--> DATA[("data/<br/>projets, fixtures,<br/>audio, réglages")]
```

### Arborescence

| Dossier / fichier | Rôle |
|---|---|
| `src/main.rs` | démarrage : options, moteur, threads, serveurs HTTP (8080) et HTTPS (8443) |
| `src/engine.rs` | **cœur** : état, commandes, événements, calcul des trames, timeline, MIDI |
| `src/show.rs` | contenu d'un projet (patch, groupes, scènes…) et résolution des fixtures |
| `src/playback.rs` | lecture des scènes / chasers / listes de cues (niveaux, fondus, flash, GO) |
| `src/atmos.rs` | machines à fumée / brouillard : canaux réservés, hors de l'éclairage (cycle, jet, ventilation) |
| `src/sound.rs` | son en direct : entrée audio analysée (bandes, kick, tempo, phase) |
| `src/ai/`, `src/mcp.rs` | assistants IA : analyse audio, composition générique, serveur MCP |
| `src/fx.rs` | effets (mouvements, intensité, couleurs), tempo |
| `src/timeline.rs` | shows timecodés : timelines, clips, enchaînement |
| `src/audio.rs` | lecteur MP3 / WAV / FLAC (horloge des timelines) |
| `src/dmx/` | sortie : thread temps réel, OpenDMX (D2XX, série), Art-Net |
| `src/midi.rs`, `src/midimap.rs` | contrôleurs MIDI, mappings, raccourcis clavier |
| `src/fixture/` | bibliothèque de définitions (QLC+ `.qxf`, Open Fixture Library `.json`) |
| `src/server.rs` | interface embarquée, API HTTP, WebSocket |
| `src/project.rs` | fichiers de projet, sauvegarde automatique |
| `src/package.rs` | paquet `.lumidmx` : export et import d'un projet avec ses fixtures, musiques, gobos et formes 3D |
| `src/connect.rs` | « Connecter une IA » : réglages de Claude et ChatGPT, présence des assistants |
| `src/shapes.rs` | formes 3D de l'utilisateur (`data/shapes/` : modèles `.glb` et recettes de pièces) |
| `src/stage.rs` | plateau 3D (salle, décor, emplacement des projecteurs) |
| `src/tls.rs` | certificat local pour la télécommande installable (HTTPS) |
| `web/src/` | interface Svelte 5 + TypeScript ; `web/src/lib/viz/` : visualiseur Three.js |
| `data/` | données de la machine (voir §8) |

---

## 2. Le moteur : un état, des commandes, des événements

Tout l'état vit dans **une seule structure** (`State`, dans `engine.rs`), protégée par un verrou
(`Mutex`) dans l'objet `Engine`, partagé entre les threads (`Arc<Engine>`).

```mermaid
flowchart LR
  C1["Interface<br/>(WebSocket)"] -->|Command| A
  C2["MIDI / clavier"] -->|"action → Command"| A
  A["Engine::apply(cmd)<br/>prend le verrou,<br/>modifie State"] --> S[("State")]
  A -->|"Event (broadcast)"| E["Tous les clients"]
  A -->|"si le show a changé"| AS["autosave.json"]
  T["Thread sortie<br/>render() 30×/s"] -->|"lit State"| S
  T -->|"Levels, PlaybackState,<br/>Transport… (10×/s)"| E
```

- **Commandes** (`enum Command`) : tout ce qu'une interface peut demander — patcher une fixture,
  régler le programmer, lancer un playback, démarrer un effet, jouer une timeline… Elles arrivent
  en JSON sur le WebSocket (`{"t":"progColor","r":255,"g":0,"b":0}`) et sont toutes traitées par
  `Engine::apply`. Les actions MIDI et les raccourcis clavier sont traduits en commandes
  (`action_commands`), donc tout passe par le même chemin.
- **Événements** (`enum Event`) : ce que le moteur diffuse à **tous** les clients (canal
  `broadcast`) quand quelque chose change — patch, scènes, programmer, état des playbacks, niveaux
  de sortie, lecture de la timeline… Un client qui se connecte reçoit d'abord un **instantané**
  complet (`snapshot`), puis les événements au fil de l'eau. Une erreur (`Event::Error`) n'est
  envoyée qu'au client dont la commande a échoué.
- **Sauvegarde** : toute modification du show écrit `data/autosave.json` (on reprend exactement là
  où on en était, même sans avoir enregistré) et marque le projet « modifié » (point orange). Ctrl+S
  enregistre dans `data/projects/<nom>.json`.

Ce qui est enregistré **dans le projet** (`Show`) : patch, groupes, scènes, chasers, playbacks,
dossiers, disposition Live, plateau 3D, boutons rapides, mappings MIDI et clavier, timelines,
enchaînement, nombre d'univers.
Ce qui est **propre au PC** : réglages de sortie (Art-Net, univers USB : `data/artnet.json`),
bibliothèque de fixtures, musiques, gobos, certificat.
Ce qui n'est **pas enregistré** (état de jeu) : programmer, niveaux des playbacks, effets live,
masters de groupe, boutons rapides appuyés, position de la timeline.

---

## 3. Patch et adresses : de la fixture aux canaux

Une fixture patchée (`Patched`) = une définition de la bibliothèque + un mode + un univers + une
adresse. À chaque modification du patch, le moteur la **résout** (`show::resolve` → `Resolved`) :
la liste de ses canaux avec, pour chacun, son **attribut** (dimmer, rouge, pan, gobo…), sa valeur
par défaut (pan et tilt d’une lyre : le centre), son **adresse absolue** et s'il est un canal « master ».

- **Adresse absolue** = `univers × 512 + adresse − 1`. Tous les univers sont mis bout à bout dans
  un seul tableau de `CHANNELS = 8 × 512` canaux ; seuls les univers du projet sont envoyés aux
  interfaces et aux sorties.
- **Canal master** : celui que le grand master et le blackout baissent. Si la fixture a un dimmer,
  c'est le dimmer ; sinon (PAR RGB, barres LED), ce sont ses couleurs.
- **Têtes / cellules** : une barre LED en mode pixels a 10 têtes ; les effets Beam et Couleur
  traitent chaque cellule comme un élément.
- Une `addr_map` (adresse → fixture, position du canal) permet de retrouver la fixture d'un canal.

---

## 4. Le calcul d'une trame (`Engine::render`)

C'est le cœur du moteur. Le thread de sortie l'appelle **30 fois par seconde** (réglable de 1 à
40 Hz). Le calcul part de zéro à chaque fois et empile des **couches**, dans cet ordre :

```mermaid
flowchart TD
  D["1. Valeurs par défaut des fixtures"] --> TL["2. Timeline<br/>clips actifs à la date courante"]
  TL --> PB["3. Playbacks<br/>scènes et chasers joués en live"]
  PB --> SFX["4. Effets des scènes jouées<br/>(timeline + playbacks)"]
  SFX --> PRG["5. Programmer"]
  PRG --> FX["6. Effets live (onglet FX)"]
  FX --> Q["7. Boutons rapides<br/>Magic → Strobe → Blinder"]
  Q --> RAW["8. Faders bruts (vue Canaux)"]
  RAW --> Z["9. Zones pan / tilt des lyres<br/>(+ aperçu de zone)"]
  Z --> V["10. Dimmer virtuel des fixtures sans dimmer<br/>(dimmer de groupe MIDI)"]
  V --> GM["11. Masters de groupe"]
  GM --> M["12. Grand master / blackout<br/>(canaux master et canaux non patchés)"]
  M --> OUTB["Trame : 8 × 512 octets"]
```

Règles de fusion entre couches :

- **HTP** (*Highest Takes Precedence*) pour les canaux master (intensités) : le plus fort gagne.
  Deux scènes à 50 % et 80 % sur un même dimmer donnent 80 %.
- **LTP** (*Latest Takes Precedence*) pour le reste (couleurs d'une fixture à dimmer, position,
  gobo…) : la dernière couche qui écrit le canal gagne. Entre playbacks, c'est le dernier activé ;
  entre pistes de timeline, la piste du haut.
- Un **playback** à niveau `l` multiplie ses intensités par `l` (HTP) et applique ses autres valeurs
  dès que `l > 0` : le fader dose l'intensité sans fausser la couleur.
- Une **scène lancée prend la main** (`scene_takes_over`) : le programmer et les dimmers de groupe
  lâchent les canaux qu'elle règle ou que ses effets animent, et gardent les autres. Cela vaut pour un
  GO, un flash, un fader de playback qui quitte 0 et une cue ; pas pour les clips d'une timeline.
- **`Event::Base`** diffuse ce que donnent les scènes avant leurs effets (un dimmer animé vaut sa
  crête) : l'onglet Programmer l'affiche pour les canaux non réglés.
- **`SceneCapture`** réenregistre une scène en cours avec ce qui joue par-dessus (`captured_scene`) :
  l'image reste la même une fois le programmer, les dimmers de groupe et les effets live relâchés.
- Ce qu'on règle ensuite dans le **programmer** passe devant les scènes ; le live (playbacks, programmer, effets live) passe
  devant la timeline. Au **lancement d'une timeline**, le live est relâché (`release_live`) pour
  qu'elle se voie.
- **Faders bruts** : HTP sur les intensités ; ailleurs, ils s'appliquent seulement si ni le
  programmer, ni un effet, ni un bouton rapide n'a écrit le canal (canaux non patchés…).
- **Machines à fumée** (`atmos.rs`) : leurs canaux de débit et de ventilation sont réservés
  (`Resolved::claimed`, sans fonction d'éclairage ni master). `render_at` les écrit en dernier : aucune
  couche, ni le blackout, ni le Reset ne les change. Marche / arrêt non enregistré (à l'arrêt au lancement).
- Le **programmer** ne réécrit pas un dimmer déjà animé par un effet Beam d'une scène jouée (cet effet
  est lui-même plafonné par le dimmer du programmer).
- **Dimmer de groupe MIDI à 0** : le programmer ne garde pas de valeur, mais les fixtures sont tenues
  éteintes (`dim_zero`), scènes et effets compris, jusqu'à ce que le fader remonte ou qu'une scène qui
  pilote leur intensité soit lancée (`scene_takes_over`). « Effacer le programmer » les libère aussi.
  Le retour vers un fader motorisé (`group_dimmer_level`) donne la valeur tenue par le fader, sinon
  l'intensité des scènes en cours : niveau visé, sans fondu ni battement d'effet. Les clips d'une
  timeline ne déplacent pas les faders.
- Les **zones** remappent la course pan / tilt de chaque lyre dans les limites réglées (sécurité :
  ne jamais éblouir le public), quelle que soit la couche qui a écrit la position.

Le moteur garde aussi la trame **avant master** (`pre`) : c'est ce qu'affichent les faders de la
vue Canaux. Puis `publish_levels` envoie les niveaux aux interfaces au plus 10 fois par seconde, et
seulement s'ils ont changé ; les visualiseurs 3D abonnés reçoivent, eux, chaque trame.

---

## 5. Effets

Un effet (`fx.rs`) = une **forme** (cercle, huit, balayage ; pulse, chase, on/off, strobe ;
arc-en-ciel, deux couleurs, palette…), une **catégorie** (Move, Beam, Couleur), une liste de
fixtures et des paramètres : durée en **battements**, amplitude, décalage entre éléments (*spread*),
sens, niveau, couleurs, ordre.

- **Tempo** : le moteur tient un compteur de battements (BPM, TAP). La phase d'un effet est
  `battements écoulés / durée`, donc tous les effets restent calés entre eux. Pendant une timeline
  qui a un BPM, le compteur suit les temps du morceau : les effets tombent sur le kick et sont
  identiques à chaque passage (on peut rembobiner).
- **Éléments** : une fixture, ou une cellule de barre LED (Beam et Couleur). Le décalage de phase
  entre éléments dépend de l'**ordre** : ordre de sélection (Fixture), numéro FX du patch (Number),
  ou par groupe (Group : les groupes jouent le même motif l'un après l'autre).
- **Move** écrit pan / tilt autour de la position courante ; **Couleur** écrit les canaux de couleur ;
  **Beam** module l'intensité : sur le dimmer s'il existe (plafonné par le dimmer du programmer ou du
  groupe : `dim_limit`), sinon par un multiplicateur appliqué aux couleurs à la fin de la couche
  (`FxLayer.mul`), ce qui permet de combiner Beam et Couleur sur une barre LED.
- Allumer un effet éteint les effets de la même catégorie qui visent les mêmes fixtures.
- Un effet peut être **enregistré dans une scène** (`FxSpec`) : il joue alors quand la scène joue,
  dosé par son niveau.
- **Réglages en cours de scène** : l'onglet FX affiche les effets des scènes jouées par les
  playbacks (événement `SceneFx`, calculé par `scene_fx_views`). `SceneFxAdjust` modifie une copie
  (`State.scene_fx`, par scène) que le rendu utilise à la place de `scene.effects`
  (`scene_effects`) ; elle est oubliée quand la scène s'éteint (`publish_levels`), ou écrite dans
  la scène par `SceneFxSave` (`SceneFxReset` l'abandonne). `SceneFxAdd` y transfère un effet live (il prend ses fixtures aux
  effets de même catégorie), `SceneFxRemove` en retire un. Une copie qui ne correspond plus aux
  effets de la scène (réenregistrée entre-temps) est ignorée (`scene_override`).
- **« 1/2 »** (`Alternate`, et `AlternateColors` en couleur) : le rang de chaque élément dans l'ordre de l'effet (rang dense, calculé
  dans `apply_effect`) décide de la moitié du cycle où il est allumé, ou sa couleur (pairs, puis impairs).

---

## 6. Playbacks, scènes, chasers

- Une **scène** = des valeurs par fixture et par canal (`None` = canal non touché), plus
  éventuellement des effets.
- Un **chaser** = une suite de scènes avec un temps de maintien, un fondu et un mode (boucle,
  aller-retour, aléatoire, une fois). **Calé sur le tempo** (`beats`, temps par pas), il suit la grille
  des effets (`grid_step` : un pas par case de `beat / beats`) ; dans une timeline, ses temps
  partent du début du clip.
- Une **liste de cues** = une conduite : chaque cue joue une scène, avec un fondu depuis la cue
  précédente, un délai et un enchaînement automatique facultatif. Avec le **suivi** (tracking),
  l'état d'une cue est la superposition des scènes des cues 0 à n (`cue_state`) ; sinon sa scène
  seule. La transition est un fondu enchaîné entre ces deux états (`cue_values`).
- Un **playback** = un emplacement de la page Live qui joue une scène, un chaser ou une liste de
  cues : fader (niveau direct), bouton GO (fondu d'entrée / de sortie ; cue suivante pour une liste)
  ou flash (100 % tant qu'on appuie). `playback.rs` tient le niveau, les fondus et le pas / la cue
  courante de chaque emplacement.
- Un **preset** = des valeurs d'une famille (couleur, position, faisceau, intensité) par fixture,
  valables aussi pour les fixtures du même modèle et mode. Les scènes gardent leurs valeurs et
  notent les presets utilisés (`Scene::refs`) : modifier un preset réécrit ces valeurs
  (`Show::preset_propagate`), la lecture n'a rien à résoudre. Le programmer suit les presets
  appliqués (`prog_refs`), vérifiés par comparaison des valeurs (`valid_refs`).
- **Ambre** : la teinte (255, 170, 0) allume la vraie LED ambre d'une fixture qui en a une
  (`color_targets_in`), sinon le mélange RGB ou l'emplacement le plus proche d'une roue.
- **Reset** : relâche tout le live (comme le lancement d'une timeline) plus la timeline, les faders
  bruts et les masters, puis allume la scène de départ du projet par son playback.

---

## 7. Shows timecodés (timeline)

```mermaid
flowchart LR
  MP3["Musique<br/>(data/audio)"] --> AUD["Lecteur audio<br/>(thread, rodio)"]
  AUD -->|"position = horloge"| ENG["Moteur"]
  TL["Timeline<br/>clips sur des pistes"] --> ENG
  ENG -->|"clips actifs à t<br/>→ couche 2 du calcul"| OUT["Trame DMX"]
  ENG -->|"Transport (10×/s)"| UI["Onglet Timeline"]
  SET["Enchaînement<br/>(setlist)"] -->|"fin du morceau"| ENG
```

- Une **timeline** par morceau : musique facultative, durée, BPM et date du premier temps, clips.
- Un **clip** joue une scène, un chaser ou un bouton rapide entre deux dates, avec fondus d'entrée /
  de sortie et un niveau. Son niveau à la date `t` vient de l'enveloppe des fondus
  (`Clip::level_at`). Les pas d'un chaser sont calculés **à partir de la date** (`chaser_at`) : la
  même date donne toujours la même image.
- **Horloge** : c'est la **musique** (position de lecture sur la carte son du PC qui fait tourner le
  moteur) qui donne l'heure du show. Sans musique ou après sa fin, une horloge interne prend le
  relais sans saut. L'interface ne fait qu'afficher la position (et l'interpole entre deux messages).
- **Enregistrement live** (● Rec) : pendant la lecture, chaque playback ou bouton rapide allumé
  ouvre un clip, refermé à l'extinction (`record_timeline`).
- **Enchaînement** : en fin de morceau, `timeline_tick` programme le suivant (pause réglable) ou le
  prépare en attendant ▶ ; `setlist_go` charge sa musique et le lance.
- **Verrous** : le lecteur audio a son propre verrou. `render` lit l'horloge audio *avant* de prendre
  le verrou d'état ; `apply` peut appeler le lecteur en tenant le verrou d'état. Le lecteur ne prend
  jamais le verrou d'état : pas d'interblocage.

---

## 8. Entrées / sorties

### Sortie DMX (`src/dmx/`)

Un **thread dédié** (`dmx-output`), indépendant de l'interface et du réseau, boucle à cadence fixe :
`render()` → envoi → `publish_levels()`.

- **OpenDMX (USB)** : l'interface Electroconcept est une simple puce FTDI ; c'est le PC qui fabrique
  le signal DMX : *break* (≥ 88 µs), *mark after break*, code de départ 0, puis 512 octets à
  250 kbaud. Deux pilotes possibles : **D2XX** (bibliothèque FTDI chargée dynamiquement, le plus
  précis) ou **port série** (`/dev/ttyUSB0`, `COM3`). L'USB transmet **un** univers (choisi dans
  « Sorties DMX »).
- **Art-Net** : chaque univers du projet part en UDP (port 6454, paquet ArtDmx) vers une IP ou en
  broadcast, en même temps que l'USB. ArtPoll permet de découvrir les nœuds du réseau.
- Sans interface, le thread continue de calculer (simulation) et retente la connexion toutes les
  2 s : la console et la 3D fonctionnent sans matériel.

### MIDI (`midi.rs`, `midimap.rs`)

Un thread ouvre les contrôleurs (midir) et les rouvre s'ils sont rebranchés. Un message reçu
(CC ou note) est comparé aux **mappings** du projet (contrôleur, canal, numéro → action) ; l'action
devient une ou plusieurs commandes. Dans l'autre sens, `midi_feedback` renvoie l'état aux
contrôleurs motorisés (faders de la BCF2000, LED des boutons) sans écho de la valeur qui vient
d'arriver. La page MIDI permet d'apprendre une commande, d'empiler plusieurs actions et de charger
des modèles (BCF2000, MPD218). Les raccourcis clavier utilisent les mêmes actions.

### Son en direct (`sound.rs`)

Un thread `audio-in` capture l'entrée choisie (cpal, via rodio) et nourrit l'analyseur : trames de
~12 ms (ou une sortie du PC : WASAPI « loopback » sous Windows, source moniteur lue par `parec` sous
Linux ; une sortie muette est complétée par du silence), énergie par bande (graves < 150 Hz, médiums, aigus > 3 kHz, filtres biquad), enveloppe des
attaques, kick (attaque des graves au-dessus de la moyenne récente), tempo par autocorrélation sur
8 s (note de chaque tempo à 1, 2, 3 et 4 temps d'écart, moyenne glissante, préférence pour les tempos
moyens et pour celui déjà trouvé ; essai sur de vrais morceaux : test ignoré `tempo_vrais_morceaux`), phase par un peigne
aligné sur les attaques. À chaque image, `Engine::sound_tick` cale si besoin le tempo des effets
(et rapproche doucement leur phase), puis traduit bandes, kick et temps en messages d'un
contrôleur virtuel « Son (entrée audio) » traités comme du MIDI (`midi_msg`, sans apprentissage
ni moniteur) : toutes les actions MIDI sont disponibles.

### Assistants IA (`src/ai/`, `mcp.rs`)

Serveur MCP (JSON-RPC) sur `POST /mcp` (local uniquement) et en stdio (`lumidmx --mcp`, passerelle
vers le moteur). La couche `src/ai/` traduit des demandes génériques (looks, dates en mesures,
presets…) en contenu du projet, modifié d'un coup par `Engine::edit_show` (copie du show, essai
possible, point de retour pour `undo`). Rien ne tourne tant qu'aucun assistant n'appelle le
serveur. Détails : [MCP.md](MCP.md).

### Serveur (`server.rs`, `tls.rs`)

- **HTTP 8080** : interface embarquée, API (bibliothèque de fixtures, gobos, import/export de
  projet, envoi des musiques), WebSocket `/ws`.
- **HTTPS 8443** : même chose, avec un certificat signé par une autorité générée sur la machine,
  pour installer la télécommande comme application sur Android (PWA).
- Le WebSocket gère un abonnement optionnel aux **trames** (`{"t":"frames","on":true}`) pour les
  visualiseurs 3D, et renvoie un instantané complet si un client lent a raté des événements.

### Données (`data/`)

| Fichier | Contenu |
|---|---|
| `autosave.json` | sauvegarde automatique du projet courant (reprise au démarrage) |
| `projects/*.json` | projets enregistrés |
| `fixtures/` | définitions ajoutées ou modifiées (QLC+ / OFL) |
| `audio/` | musiques des timelines |
| `gobos/` | images de gobos ajoutées |
| `shapes/` | formes 3D ajoutées (communes à tous les projets, jointes au paquet d'export) |
| `artnet.json` | réglages de sortie de ce PC (Art-Net, univers USB) |
| `sound.json` | son en direct de ce PC (entrée audio, sensibilité, suivi du tempo) |
| `mcp.json` | mode spectacle (assistants IA en lecture seule) |
| `tls/` | autorité et certificat HTTPS locaux |

---

## 9. L'interface web (`web/src`)

- **`dmx.svelte.ts`** : connexion WebSocket et **état partagé réactif** (`$state` de Svelte 5).
  Chaque événement du moteur met à jour une partie de `dmx` ; les vues se redessinent seules.
  `cmd()` envoie une commande ; `live()` regroupe les commandes très fréquentes (faders) pour ne pas
  saturer le réseau.
- **`App.svelte`** : bandeau (projet, master, boutons rapides, blackout, sorties DMX) et onglets :
  Projet, Live, FX, Programmer, Scènes, Timeline, Patch, Canaux, 3D, MIDI.
- **Télécommande** (`/?remote`, `RemoteApp.svelte`) : interface tactile pour téléphone et tablette
  (Live, Programmer, effets, masters, 3D), installable en HTTPS.
- **Visualiseur 3D** (`lib/viz/`, Three.js), chargé à la demande : salle, décor et projecteurs
  construits d'après le patch et le plateau, puis animés à chaque image d'après la trame DMX
  (`fixtureState.ts` traduit les canaux en intensité, couleur, position, gobo…). Unités physiques
  (lumens → candelas, éclairement en 1/d²), faisceaux volumétriques dans la fumée, gobos projetés via
  les ombres, vue lux, enregistrement vidéo MP4. La 3D est un client comme un autre : elle ne
  ralentit pas le moteur et peut tourner sur un autre écran ou une tablette.
  - `Stage3D` est une classe Three.js impérative ; les composants Svelte lui passent le patch et le
    plateau. La reconstruction est **incrémentale** : seuls les éléments dont la signature change
    (définition, mode, adresse, taille…) sont reconstruits.
  - Chaîne de rendu : scène HDR avec profondeur → faisceaux volumétriques (raymarching en
    demi-résolution, coupés par la profondeur) → halo (bloom) → sortie.
  - Les motifs (gobos, prismes, disques des barres LED) sont dessinés dans un **atlas** 4 × 4 lu à la
    fois par les faisceaux et par les surfaces. Les surfaces réutilisent les coordonnées de la carte
    d'ombre de chaque spot : seuls les spots qui ont une ombre projettent un motif, et leur nombre
    dépend de la qualité (12 / 6 / 3). Ils sont attribués en priorité aux projecteurs allumés avec
    un gobo ou un prisme, puis aux lyres.

---

## 10. Suivre une action de bout en bout

**Exemple : on monte le fader 1 de la BCF2000, réglé sur « Dimmer du groupe Lyres ».**

1. Le thread MIDI reçoit `CC 81 = 64` de « bcf2000 » et appelle `Engine::midi_in`.
2. Le mapping correspondant donne l'action `GroupDimmer { group: Lyres }` ; `action_commands` la
   traduit en `Command::GroupDimmer { v: 128 }`.
3. `Engine::apply` écrit 128 dans le dimmer du **programmer** des 4 lyres et diffuse
   `Event::Programmer` : le fader Intensité de l'onglet Programmer bouge sur tous les écrans.
4. À la trame suivante (≤ 33 ms), `render` applique le programmer (couche 5) : les lyres sont à 50 %
   dans la trame, puis le grand master s'applique.
5. Le thread de sortie envoie la trame sur l'OpenDMX et en Art-Net ; `publish_levels` envoie les
   niveaux aux interfaces (vue Canaux, 3D) et `midi_feedback` ne renvoie rien au fader 1 (pas
   d'écho), mais met à jour les autres contrôleurs concernés.

**Exemple : on lance « We Are Free » dans l'enchaînement.**

1. `Command::SetlistPlay` → `setlist_go` : le live est relâché, la musique est chargée et démarre.
2. À chaque trame, `render` lit la position de la musique, prend les clips actifs (couche 2), cale le
   tempo des effets sur les temps du morceau et calcule la trame.
3. `timeline_tick` envoie la position à l'onglet Timeline 10 fois par seconde ; à la fin du morceau,
   il programme le suivant.

---

## 11. Tests

`cargo test --release` lance une quarantaine de tests du moteur (patch, programmer, playbacks,
effets, timeline, enchaînement, multi-univers, MIDI, Art-Net…). Ils construisent un moteur dans un
dossier temporaire, envoient des commandes et vérifient les trames calculées.
