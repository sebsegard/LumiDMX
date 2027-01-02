# LumiDMX

Console lumière DMX pour le spectacle vivant : jeu en direct, scènes et effets préparés, shows
calés sur la musique, contrôleurs MIDI, télécommande tactile et visualiseur 3D.

Un **seul exécutable** (moteur Rust + interface web embarquée) : on le lance, on ouvre
http://localhost:8080 dans un navigateur, et on peut piloter depuis le PC, une tablette ou un
téléphone en même temps. Le show tourne dans le moteur, indépendamment des écrans.

- **Sorties** : interface USB Open DMX (FTDI) et **Art-Net**, jusqu'à **8 univers**.
- **Jeu** : programmer, presets, scènes, chasers, listes de cues, playbacks, effets au tempo,
  boutons Strobe / Magic / Blinder, bouton Reset.
- **Son en direct** : tempo et bandes d'une entrée audio, qui pilotent effets et actions.
- **Shows timecodés** : timelines sur une musique (MP3), enregistrement en live, enchaînement de morceaux.
- **IA** : serveur MCP pour préparer un show avec un assistant (Claude, ChatGPT, Gemini…).
- **Contrôle** : MIDI (Behringer BCF2000, Akai MPD218 fournis en modèles), raccourcis clavier,
  télécommande Android installable.
- **3D** : rendu photométrique en temps réel (faisceaux dans la fumée, gobos, ombres, vue en lux),
  éditeur de plateau, enregistrement vidéo MP4.

Fonctionnement interne : [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Nouveautés de chaque
version : [CHANGELOG.md](CHANGELOG.md).

---

## Fonctions

### Patch et bibliothèque de fixtures
- Fixtures génériques intégrées, import des définitions **QLC+** (`.qxf`) et **Open Fixture Library**
  (`.json`), ou copie des fichiers dans `data/fixtures/` (sous-dossiers acceptés).
- **Éditeur de fixtures** : canaux, plages, couleurs de roue, images de gobos (16 fournis, import
  d'images), modes, **têtes** (cellules des barres LED) ; enregistrement au format QLC+.
- Patch automatique ou manuel, plusieurs fixtures d'un coup, détection des conflits, carte par
  univers, jusqu'à 8 univers (adresses affichées « 2.37 » = univers 2, adresse 37).
- **Groupes**, **numéros FX** (ordre des effets), **zones de sécurité** pan / tilt par lyre (rien ne
  sort de la zone, quelle que soit la source), avec aperçu des limites sur les vrais projecteurs.

### Programmer
- Sélection de fixtures et de groupes, intensité, couleur (roue de couleur, nuancier avec ambre ;
  adaptée à RGB, RGBW, CMY, LED ambre ou roue de couleurs), pan / tilt 16 bits sur pad XY, autres canaux avec leurs plages
  (strobe, gobos avec vignettes, prisme…).
- **Cellules** des barres LED : couleur par cellule ou par motif (paires, impaires, moitiés…).
- **Presets** de couleur, position, faisceau et intensité, valables pour les fixtures du même
  modèle ; les scènes qui les utilisent suivent leurs modifications.
- Le programmer passe devant les scènes en cours ; une scène lancée ensuite reprend les canaux qu’elle
  pilote. « Nouvelle scène » transforme le programmer en scène ; « Enregistrer dans … » met à jour la
  scène en cours avec tout ce qui joue par-dessus, effets compris.

### Scènes, chasers, Live
- **Scènes** (valeurs + effets éventuels) rangées en dossiers, **chasers** (pas calés sur le
  tempo ou en ms, fondu enchaîné, boucle / aller-retour / aléatoire / une fois), **listes de cues** (GO pas à pas, fondu, délai et
  enchaînement par cue, suivi).
- **Reset** (bandeau, télécommande) : tout arrêter et revenir à la scène de départ du projet.
- **Page Live** : jusqu'à 8 pages de 8 × 16 playbacks, faders ou boutons, GO avec fondus, flash,
  pas suivant, « Tout relâcher » ; **masters de groupe**.
- Fusion des couches : intensités en HTP (le plus fort gagne), autres paramètres en LTP (le dernier
  gagne) ; un fader dose l'intensité sans fausser la couleur.
- **Mise en attente** : bouton « Attente » ou clic droit sur des scènes du Live, puis un bouton, une touche ou une commande
  MIDI les lance toutes ensemble en éteignant les autres.

- **Machines à fumée et à brouillard** : hors de l'éclairage (ni Blackout ni Reset ne les arrêtent), en
  continu ou par cycle, avec jet manuel.

### Effets au tempo
- **Move** (cercle, huit, balayages, vague, carré), **Beam** (pulsation, chenillard, rampe, on/off,
  flashs aléatoires, strobe, 1/2), **Couleur** (arc-en-ciel, deux couleurs, palette, palette fondue,
  aléatoire) ; 4 effets par catégorie, préparés éteints puis allumés.
- Durée en temps, amplitude, décalage entre fixtures, sens, niveau, couleurs ; ordre par sélection,
  par numéro FX ou par groupe ; Beam et Couleur agissent cellule par cellule sur les barres LED.
- Tempo par saisie, **TAP** (aussi dans le bandeau) ou **son en direct** (entrée audio) ; effets
  enregistrables dans une scène, puis **réglables pendant que la scène joue** (ON/OFF, niveau,
  cycle…), temporairement ou enregistrés dans la scène.
- **Boutons rapides** Strobe, Magic (show automatique au tempo) et Blinder, avec groupes, mode
  maintenu ou bascule, vitesse (Strobe) et fondu de sortie (Blinder) réglables.

### Shows timecodés (onglet Timeline)
- Une timeline par morceau : **musique MP3 / WAV / FLAC** jouée par le moteur, forme d'onde, BPM et
  premier temps (grille en mesures, effets calés sur le morceau).
- **Clips** sur des pistes : scène, chaser ou bouton rapide, avec fondus d'entrée / sortie et niveau ;
  glisser-déposer, aimantation au temps, rembobinage exact.
- **● Rec** : les playbacks et boutons rapides joués en live pendant la lecture deviennent des clips.
- **Enchaînement** : liste de morceaux joués à la suite, automatiquement après une pause ou sur GO.
- Au lancement, la timeline relâche ce qui joue en live ; pendant le show, le live passe par-dessus.

### MIDI et clavier
- Contrôleurs détectés et reconnectés automatiquement ; **apprentissage** (choisir l'action, toucher
  la commande), plusieurs actions par commande, moniteur des messages.
- Actions : playbacks (par page MIDI), scènes et chasers, effets, dimmers et masters de groupe,
  canaux DMX, boutons rapides, timeline, enchaînement, master, blackout, TAP…
- **Retour d'état** vers les faders motorisés et les LED, sans écho.
- **Raccourcis clavier** avec les mêmes actions. Mappings enregistrés dans le projet.
- **Son en direct** : niveau, graves, médiums, aigus, kick et temps d'une entrée audio, ou de la musique
  jouée par le PC (Windows ; Linux avec `pulseaudio-utils` ; Mac par un périphérique virtuel), affectables
  aux mêmes actions ; suivi automatique du tempo.

### Assistants IA (MCP)
- Serveur MCP intégré (`lumidmx --mcp`, ou `POST /mcp` en local) : un assistant analyse une
  musique, crée scènes, presets, timelines et listes de cues, configure le patch, d'après le
  matériel réel de l'utilisateur ; à partir d'un plan de feu, il patche et construit la vue 3D. Essai, retour arrière et **mode spectacle** (lecture seule).
  **Pour commencer : [mode d'emploi pas à pas](docs/ASSISTANT-IA.md)**.

### Sorties DMX
- **Open DMX USB** (puce FTDI FT232R) par le pilote FTDI **D2XX** ou un **port série**, 30 trames/s
  (1 à 40), reconnexion automatique ; sans interface, le moteur continue de calculer (simulation).
- **Art-Net** : tous les univers du projet, en broadcast ou vers l'IP d'un nœud ; **recherche des
  nœuds** (ArtPoll). Clic sur le témoin DMX du bandeau → « Sorties DMX ».

### Télécommande tablette et téléphone (`/?remote`)
- Interface tactile : Live (pads : toucher = GO, glisser = niveau), Programmer, effets, masters,
  boutons rapides, blackout, vue 3D.
- **Installable comme application** sur Android (HTTPS local) : onglet Projet → Télécommande → QR codes.

### Visualiseur 3D (onglet 3D, fenêtre `/?viz`)
- Rendu en direct d'après la trame DMX : photométrie (lumens, candelas, éclairement en 1/d²),
  faisceaux volumétriques dans la fumée, gobos et prismes projetés, ombres, halo, barres LED cellule
  par cellule, mouvements à vitesse réaliste.
- **Éditeur de plateau** : salle, scène, structures, pieds, public, instruments, décor ; projecteurs
  placés et orientés à la souris ; modes Édition / Live.
- **Vue lux** (éclairement en fausses couleurs, relevés au clic), **zones** pan / tilt des lyres.
- **⏺ Vidéo** : enregistrement MP4 de la vue, avec la musique de la timeline.
- **Import de formes** `.glb` (Blender, bibliothèques 3D) pour ajouter ses propres éléments. Elles
  partent avec le projet dans le paquet d'export.
- Qualité réglable par appareil (haute / moyenne / basse) ; la 3D est chargée à la demande et ne
  ralentit pas le moteur.

### Projets
- Nouveau, ouvrir, enregistrer (Ctrl+S), enregistrer sous (Ctrl+Maj+S).
- **Paquet complet** (`.lumidmx`) : l'export réunit le projet, ses fixtures, les musiques de ses
  timelines, ses gobos et ses formes 3D ; l'import remet tout en place sur un autre PC.
- **Sauvegarde automatique** permanente : au redémarrage, on reprend exactement où on en était.
- Un projet contient patch, groupes, scènes, chasers, playbacks, plateau 3D, boutons rapides,
  mappings MIDI, timelines et enchaînement.

---

## Installation

### Installateurs (recommandé)
Dans les **Releases** du dépôt :

| Système | Fichier | Installation |
|---|---|---|
| Windows | `lumidmx-X.Y.Z-windows-x64-setup.exe` | assistant : menu Démarrer, raccourci bureau, règle de pare-feu (réseau privé) |
| Linux (Debian, Ubuntu…) | `lumidmx_X.Y.Z_amd64.deb` | `sudo apt install ./lumidmx_X.Y.Z_amd64.deb`, puis « LumiDMX » dans le menu des applications |
| macOS (Apple Silicon et Intel) | `lumidmx-X.Y.Z-macos-universal.dmg` | glisser LumiDMX dans Applications ; à la 1re ouverture, macOS refuse : Réglages › Confidentialité et sécurité › « Ouvrir quand même » |
| Android 8+ (tablette), **prototype** | `lumidmx-X.Y.Z-android.apk` | ouvrir le fichier sur la tablette et accepter l'installation depuis cette source ; voir [Sur tablette Android](#sur-tablette-android-sans-pc) |

> **macOS : jamais testé sur un vrai Mac.** Le programme est compilé et ses tests passent sur les Mac de
> GitHub, mais personne ne l'a encore essayé avec un Open DMX ou un vrai contrôleur MIDI. Vos retours sont
> bienvenus dans les [issues](https://github.com/sebsegard/LumiDMX/issues).

Le raccourci lance LumiDMX dans une fenêtre de console (le journal ; la fermer arrête LumiDMX) et
ouvre l'interface dans le navigateur. Un second lancement ouvre simplement l'interface.

Les **données** (projets, fixtures ajoutées, musiques, réglages) vont dans le dossier utilisateur :
`%LOCALAPPDATA%\LumiDMX` (Windows), `~/.local/share/lumidmx` (Linux),
`~/Library/Application Support/LumiDMX` (macOS). Une désinstallation ne les supprime pas.

Selon le système :
- **Windows** : pour l'Open DMX, installer le pilote FTDI **D2XX** (CDM).
- **Linux** : Open DMX par le port série `/dev/ttyUSB0`, sans pilote à installer. Le `.deb` donne l'accès
  à l'interface ; avec l'archive portable, lancer une fois `sudo usermod -aG dialout $USER` puis
  redémarrer. Le message d'`apt` « Download is performed unsandboxed as root » est sans conséquence.
- **macOS** (jamais testé sur un vrai Mac) : l'Open DMX est cherché tout seul, sans pilote à installer.
  Voir les autorisations ci-dessous.

#### Autorisations sur Mac
| Quand | Ce que macOS demande | Quoi faire |
|---|---|---|
| 1re ouverture | refuse d'ouvrir l'application, qui n'a pas de signature Apple | Réglages Système › Confidentialité et sécurité › Sécurité › « Ouvrir quand même », puis le mot de passe du Mac. Le bouton reste environ une heure ; ensuite, rouvrir LumiDMX pour le retrouver |
| 1er lancement | « LumiDMX » veut contrôler « Terminal » | **accepter** : le moteur tourne dans une fenêtre Terminal, et sans cet accord rien ne s'ouvre. En cas de refus : Réglages Système › Confidentialité et sécurité › Automatisation, cocher Terminal sous LumiDMX |
| Téléphone ou tablette, si le coupe-feu du Mac est activé | connexions entrantes pour `lumidmx-engine` | **autoriser**, sinon la télécommande ne se connecte pas. À changer dans Réglages Système › Réseau › Coupe-feu › Options |
| « Son en direct » (panneau à activer) | accès au micro, sans doute au nom de « Terminal » | accepter pour caler les effets sur la musique ; sinon l'entrée reste muette. À changer dans Réglages Système › Confidentialité et sécurité › Micro, puis relancer LumiDMX |

L'accès au « réseau local » (Art-Net) ne devrait pas être
demandé, car macOS l'accorde aux programmes lancés dans le Terminal ; s'il l'est, accepter.

#### Sur tablette Android, sans PC
« Console LumiDMX » est LumiDMX complet dans une application. À ne pas confondre avec LumiRemote, la
télécommande, qui commande un PC.
- **Sortie** : Art-Net par le Wi-Fi, vers un boîtier Art-Net du même réseau. À activer en touchant l'état de la
  sortie, dans le bandeau. Pas d'interface USB, de MIDI, de son en direct ni d'assistant IA.
- **Projets** : sur le PC, « Exporter le paquet complet » ; sur la tablette, onglet Projet › « Importer… ».
- **Arrêt** : bouton « Arrêter » de la notification. Le bouton retour laisse la lumière tourner.
- **Prototype** : essayé sur une tablette simulée, pas encore avec un vrai boîtier. Pour passer à une version
  suivante, il faut désinstaller l'ancienne, **ce qui efface ses projets** : les exporter avant.

### Archives portables
Les releases contiennent aussi des archives (`.zip`, `.tar.gz`) : décompresser, lancer `lumidmx`
(`lumidmx.exe`), puis ouvrir http://localhost:8080. Pour garder les données à côté de l'exécutable
(clé USB…), créer un dossier `data/` à côté de lui : il est alors utilisé à la place du dossier
utilisateur.

### Options de lancement
```text
lumidmx --list                     interfaces DMX détectées
lumidmx                            sortie automatique, interface sur http://localhost:8080
lumidmx --output none              sans interface (simulation, Art-Net seul)
lumidmx --output ftd2xx:0 --rate 40
lumidmx --output /dev/ttyUSB0      port série (Linux)
lumidmx --port 8080 --https-port 8443 --no-https
lumidmx --data D:\Shows\concert    autre dossier de données
lumidmx --open                     ouvre l'interface dans le navigateur au démarrage
```
Depuis un téléphone ou une tablette du même réseau : l'adresse `http://<ip-du-pc>:8080` est affichée
au démarrage (`https://…:8443/?remote` pour la télécommande installable).

---

## Compiler depuis les sources

Prérequis : [Rust](https://rustup.rs) (stable) et [Node.js](https://nodejs.org) 20 ou plus ; sous
Linux, `libasound2-dev` et `pkg-config`.

```powershell
cd web
npm install
npm run build      # interface → web/dist (embarquée dans l'exécutable)
cd ..
cargo build --release
cargo test --release
```

L'exécutable est dans `target/release/`. L'interface doit être compilée **avant** le moteur.
Développement de l'interface : lancer le moteur, puis `npm run dev` dans `web/` (rechargement à chaud).
Sous Windows, si le chemin du projet est très long, l'édition des liens peut échouer (LNK1104) :
utiliser un dossier cible court, par exemple `$env:CARGO_TARGET_DIR = "C:\build\lumidmx"`.

Archives et installateurs sont produits par GitHub Actions (`.github/workflows/release.yml`) : à
chaque push sur `main` qui touche le code (téléchargeables dans l'onglet Actions), et publiés dans
une release quand on pousse une étiquette `vX.Y.Z`. Fichiers d'empaquetage : `packaging/`
(Inno Setup pour Windows, `.desktop` pour Linux, script `.app` / `.dmg` pour macOS ; le `.deb` est
décrit dans `Cargo.toml`).

---

## Documentation

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) : principe du moteur, calcul des trames couche par
  couche, effets, timeline, entrées / sorties, interface et 3D, avec schémas.
- [docs/ASSISTANT-IA.md](docs/ASSISTANT-IA.md) : brancher Claude ou ChatGPT à LumiDMX, pas à pas.
- [docs/MCP.md](docs/MCP.md) : référence technique du serveur MCP (outils, principes).
- [CHANGELOG.md](CHANGELOG.md) : nouveautés de chaque version.
- [CLAUDE.md](CLAUDE.md) : contexte de travail pour Claude Code (commandes, conventions, pièges).
- Le code est commenté en français.

## Contribuer

Bugs, idées et pull requests sont les bienvenus : voir [CONTRIBUTING.md](CONTRIBUTING.md). Chaque
contribution est relue et validée par le mainteneur avant d'être intégrée.

## Licence

LumiDMX est un logiciel libre, distribué sous licence **GNU GPL v3 ou ultérieure** (voir
[`LICENSE`](LICENSE)) : chacun peut l'utiliser, l'étudier, le modifier et le redistribuer, à condition
que les versions redistribuées restent sous la même licence.
