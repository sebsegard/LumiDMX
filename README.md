# LumiDMX

Console lumière DMX : live + pré-enregistré, MIDI, télécommande web (PC et Android).

Fonctionnement interne (moteur, calcul des trames, interface, 3D) : voir
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

- Moteur : Rust (`src/`) — sortie DMX temps réel, serveur HTTP + WebSocket
- Interface : Svelte 5 + TypeScript (`web/`), embarquée dans l'exécutable

## Télécommande Android (`/?remote`)

- Interface tactile dédiée : Live (pads ; toucher = GO ou flash, glisser vertical = niveau ; pages
  utilisées seulement), Effets (ON/OFF, niveau, BPM ± et TAP), Masters (grand master, masters de
  groupe), Blackout et « Tout relâcher » ; vibration au toucher, écran maintenu allumé (HTTPS)
- Application installable (manifeste, icônes, service worker « réseau d'abord ») : il faut le HTTPS
- HTTPS local sur le port 8443 (`--https-port`, `--no-https`) : autorité de certification propre à la
  machine créée dans `data/tls/` (à installer une fois sur le téléphone : `/lumidmx-ca.crt`),
  certificat serveur refait à chaque démarrage pour les adresses IP du moment
- Tablette en largeur (≥ 900 px) : Live à gauche, panneau 3D / Effets / Masters à droite ;
  téléphone et tablette en hauteur : onglet 3D (chargé seulement quand on l'ouvre)
- Qualité 3D par appareil (Haute, Moyenne, Basse ; Basse par défaut sur écran tactile :
  résolution réduite, faisceaux allégés, 3 projecteurs avec ombres, 30 images/s)
- Bouton 📱 de l'en-tête (PC) : QR codes (certificat, télécommande HTTPS, ou simple lien HTTP)
- Pare-feu Windows : autoriser lumidmx.exe sur le réseau privé (ports 8080 et 8443)

## Visualiseur 3D (onglet 3D, fenêtre `/?viz`)

- Three.js, chargé à la demande (la télécommande Android ne le télécharge pas)
- Rendu en direct depuis la trame DMX de sortie (abonnement `{"t":"frames","on":true}`, ~30 trames/s) ;
  marche aussi sans interface OpenDMX (le moteur continue de calculer en simulation)
- Photométrie : lumens → candelas selon l'angle, éclairement en 1/d², exposition réglable,
  faisceaux volumétriques dans la fumée (marche de rayon, coupés par les objets), gobos et prisme
  projetés sur les surfaces et visibles dans la fumée, ombres portées (12 projecteurs), halo des lentilles
- Lecture des plages des fixtures : dimmers (produit), RGBW/ambre/UV, roue de couleurs (et rotation),
  strobe (fréquence lue dans le nom « 0-10 Hz »), gobos superposés (images de l'éditeur, défilement,
  secousse), rotation de gobo, prisme (facettes, rotation), zoom, iris, focus, frost ; pan/tilt avec
  vitesse limitée comme un moteur
- Éditeur de plateau : plateau de départ (scène 6 × 4 m, ponts de face et de contre, tours, public,
  instruments, projecteurs accrochés), catalogue (praticables, escalier, truss, tours, pieds, public,
  musiciens, batterie, amplis, clavier, micros, guitare, régie DJ, son, écran, murs…), déplacement /
  rotation à la souris avec magnétisme, propriétés numériques, angle et flux par projecteur
- **Vue lux** (bouton « ◑ Lux ») : éclairement reçu en fausses couleurs (échelle logarithmique 0 → 5 000 lux),
  projecteurs seuls, motifs et ombres compris ; clic = relevé (jusqu'à 8), valeur lue sur la carte
  graphique et mise à jour 5 fois par seconde pendant le show
- Plateau enregistré dans le projet (`show.stage`) ; exposition, halo, ombres propres au poste
- Diagnostic dans la console du navigateur : `lumidmx3d.bench()` (ms par image)

## MIDI (onglet MIDI)

- Contrôleurs détectés et reconnectés automatiquement (toutes les 2 s) ; Linux : paquet
  `libasound2-dev` nécessaire à la compilation (ALSA)
- Mappings commande (CC/note, canal, numéro, contrôleur) → action : niveau / GO / Flash / pas
  suivant d'un playback, master, blackout, TAP, pages, effet ON/OFF ou niveau, tout relâcher…
- Les playbacks n°1, 2… d'un contrôleur suivent la **page MIDI** (même taille que la page Live)
- **Apprendre** : choisir l'action, puis toucher la commande ; moniteur des messages reçus
- Modèles de départ **BCF2000** (preset d'usine 1) et **MPD218** (preset d'usine), à vérifier
- Retour d'état vers les contrôleurs (faders motorisés, LED des boutons), sans écho
- Mappings globaux à la machine : `data/midi.json`
- **Plusieurs actions par commande** (et par touche) : l'apprentissage ajoute l'action, « + » ajoute
  l'action construite à une commande existante, ✕ en retire une
- Actions « Lancer une scène / un chaser (GO) » et « Flash d'une scène / d'un chaser » : visent la
  scène elle-même (placée sur le premier emplacement Live libre si besoin)
- **Canaux et groupes** : « Canaux DMX » (valeur directe sur une liste d'adresses, ex. `1-4, 10`),
  « Dimmer d'un groupe » (niveau direct des canaux dimmer du groupe, HTP) et « Master d'un groupe »
  (proportion de l'intensité du groupe, appliquée à tout ce qui est joué ; aussi réglable dans
  Live › « Groupes » ; non enregistré dans le projet)
- **Raccourcis clavier** (onglet « MIDI ⌨ ») : mêmes actions que le MIDI, actifs sur tous les onglets,
  sauf pendant la saisie dans un champ et avec Ctrl / Alt / Cmd (Ctrl+S reste « Enregistrer »)

## Nouveautés (22/12)

- **FX créés éteints** : toucher une forme prépare l'effet (réglages, ordre…) ; il part avec ON. Les FX
  rappelés depuis une scène démarrent allumés.
- **Plusieurs groupes** : dans FX et Programmer, chaque groupe s'ajoute à / se retire de la sélection.
- **N° FX** (colonne du Patch, boutons « Numéroter 1…n » / « Effacer ») : sur un effet réglé sur
  « Ordre : N° FX du patch », le décalage suit ces numéros, quels que soient les groupes sélectionnés.
  Même numéro = en phase ; un trou laisse un vide dans la vague ; une fixture à têtes répartit ses
  cellules entre son numéro et le suivant ; les fixtures sans numéro passent après les autres.
- **Ordre « Groupe »** : toutes les fixtures d'un même groupe font le même motif (deux barres
  identiques), l'effet passe d'un groupe à l'autre dans l'ordre de sélection. Une fixture membre de
  plusieurs groupes prend le plus petit groupe entièrement sélectionné. « Fixture » = comportement
  d'origine (d'un projecteur ou d'une tête au suivant).
- **Éditeur de zone** : attraper une bordure ou un coin l'ajuste, l'intérieur déplace la zone entière.
- **Beam + Couleur sur les barres** : la modulation Beam des éléments sans dimmer s'applique après
  la couleur ; les deux effets se combinent.
- **3D : modes Édition / Live** : en Live, la vue occupe tout l'écran (panneaux masqués, pas de
  sélection ni de grille). Mémorisé sur le poste.
- **Programmer : cellules des barres LED** : panneau « Cellules » (numéros cliquables, Toutes,
  Impaires, Paires, 1re / 2e moitié, Inverser) ; la couleur ne va qu'aux cellules choisies.
- **Dimmer de groupe (MIDI)** : sur les fixtures sans canal dimmer (barres), il dose l'intensité
  des couleurs (comme un dimmer ; 100 % = sans effet).
- **Boutons rapides Strobe / Magic / Blinder** (bandeau, à côté du Blackout, et télécommande) :
  ⚙ pour choisir les groupes de chaque bouton (aucun = toutes), maintenu ou marche/arrêt, vitesse et
  blanc / couleurs du strobe. Magic : show automatique calé sur le tempo (motif tiré au sort toutes
  les 8 temps, mouvements doux), ignore les fixtures sans couleur (blinders). Priorité : Blinder >
  Strobe > Magic > programmer et effets. Affectables au clavier / MIDI (« Boutons rapides »).
- **Voir les limites de zone** (Programmer → Position → Zone…) : ↖ ↗ ⊙ ↙ ↘ envoient les lyres
  sélectionnées sur un coin de la zone (course brute, hors zone actuelle), « Faire le tour » parcourt
  les 4 coins, « Suivre le tracé » suit le doigt ou la souris et les bornes saisies ; 💡 Allumer met le
  dimmer à 100 %. L'aperçu s'arrête en fermant l'éditeur.
- **Têtes / pixels** : l'éditeur de fixtures enregistre les têtes d'un mode (`<Head>` QLC+). Beam FX et
  Color FX agissent tête par tête (chaque cellule est un élément de l'effet, placée dans l'espace).
  Betopper L1015 : mode « 43 canaux (pixels) », 10 cellules RGBW ; barres repatchées en 214 et 257.
- **Zones en 3D** (bouton « ⌖ Zones », onglet 3D et fenêtre /?viz) : contour de la zone pan/tilt de
  chaque lyre projeté sur le sol, les murs et le décor, avec les rayons des 4 coins.
- **Art-Net** : cliquer sur le témoin DMX du bandeau → « Sorties DMX ». Activé, l'univers part aussi
  sur le réseau (UDP 6454, en même temps que l'interface USB, ou seul sans interface), en broadcast
  ou vers l'IP d'un nœud ; univers Art-Net réglable (Port-Address 0..32767). « Rechercher les nœuds »
  (ArtPoll) liste les boîtiers du réseau et leurs univers ; « Utiliser » les règle d'un clic.
  Réglages propres au PC, dans `data/artnet.json`. Pare-feu : autoriser LumiDMX (UDP 6454).
- **Shows timecodés (onglet Timeline)** : une timeline par morceau. « 🎵 Charger une musique » (MP3,
  WAV ou FLAC, rangés dans `data/audio/`) : la musique sort de la carte son du PC qui fait tourner le
  moteur, et c'est elle qui donne l'heure du show (sans musique : horloge interne). Clips sur des
  pistes : scène (avec ses effets), chaser (pas calés sur le temps : rembobinable) ou bouton rapide
  (Strobe, Blinder, Magic) ; fondus d'entrée / de sortie et niveau dans l'inspecteur ; glisser pour
  déplacer, bords pour raccourcir, aimant au temps / ½ temps / mesure. BPM + « 1er temps ici » : grille
  en mesures et effets des scènes calés sur les temps du morceau. Règle ou forme d'onde : cliquer pour
  aller à une date (la sortie montre la timeline à cette date). **● Rec** + ▶ : les playbacks (GO,
  flash, faders) et boutons rapides joués en live deviennent des clips. Espace : lecture / pause ;
  actions MIDI / clavier « Timeline : lecture / pause » et « arrêt ». Au lancement (▶, enchaînement, morceau suivant), tout ce qui joue en live est relâché : playbacks, programmer (et dimmers de groupe), effets live (éteints, pas supprimés), boutons rapides ; restent les masters et les faders bruts. Priorité : piste du haut pour
  les couleurs / positions, intensités HTP ; les playbacks joués en live passent par-dessus.
- **Vidéo de la vue 3D** : bouton « ⏺ Vidéo » (onglet 3D et fenêtre /?viz). « Enregistrer maintenant »
  (⏹ pour arrêter) ou « Tout le morceau » (part du début de la timeline choisie, s'arrête seul à la
  fin). MP4 (H.264 + AAC) si le navigateur sait l'encoder (Chrome / Edge récents), sinon WebM. « Avec
  le son » : la musique de la timeline est mixée dans le fichier, calée sur la position du moteur
  (elle n'est pas rejouée sur les haut-parleurs). La vidéo a la taille de la vue : passer en ▶ Live
  ou en plein écran (fenêtre /?viz) pour une grande image sans sélection ; garder la vue visible.
- **Enchaînement (setlist)** : onglet Timeline → « 📜 Enchaînement ». Liste des timelines dans l'ordre
  de passage (↑ ↓ ✕, « ▶ d'ici »), « ▶ Jouer l'enchaînement », ⏮ / ⏭. « Enchaîner automatiquement » :
  le morceau suivant démarre seul après la pause réglée (compte à rebours affiché ; ▶ pendant la pause
  le lance tout de suite). Décoché : le suivant est chargé et attend ▶ (ou l'action MIDI « Timeline :
  lecture / pause »). Action MIDI / clavier « Enchaînement : morceau suivant ». Choisir une autre
  timeline à la main ou ⏹ arrête l'enchaînement. Enregistré dans le projet.
- **Plusieurs univers DMX** (jusqu'à 8) : Patch → « + Univers » / « − Univers » (un univers occupé ne
  peut pas être retiré), univers de chaque fixture dans la colonne « Univ. », carte par univers. Les
  adresses s'affichent « 2.37 » (univers 2, adresse 37) dès qu'il y a plus d'un univers. Vue Canaux :
  choix de l'univers. MIDI « Canaux DMX » : « 2.1-8 » = univers 2, adresses 1 à 8. Sorties : l'interface
  USB envoie un univers (choisi dans « Sorties DMX ») ; Art-Net envoie tous les univers, DMX n → univers
  Art-Net de départ + n − 1. Nombre d'univers enregistré dans le projet.
- **Mappings MIDI et raccourcis clavier dans le projet** (ils visent les scènes, groupes et effets du
  projet) : un nouveau projet démarre sans mappings (modèles BCF2000 / MPD218 dans l'onglet MIDI).
  L'ancien `data/midi.json` a été recopié dans les projets qui n'en avaient pas, puis renommé
  `midi.json.bak`. Le plateau 3D était déjà enregistré dans le projet.
- **Télécommande tablette : Programmer** : sélecteur Live / Programmer en haut de la colonne de
  gauche (la 3D reste à droite) ; onglet « Prog. » sur téléphone.

## Nouveautés (21/12)

- **FX** : Move réservé aux fixtures à pan/tilt, Couleur aux fixtures à mélange RGB ou CMY (une lyre à
  roue de couleurs n'a pas d'effet couleur), Beam à celles qui ont une intensité ; les fixtures non
  concernées sont barrées, une sélection mixte n'applique l'effet qu'aux compatibles
- **Live** : disposition réglable (« ▦ Disposition ») jusqu'à 8 lignes × 16 colonnes par page, avec ou
  sans faders ; en mode boutons, chaque pad est GO (bascule) ou Flash ; « ✎ Éditer » pour affecter
- **Scènes** : dossiers et sous-dossiers (2 niveaux) partagés par scènes et chasers
- **Programmer** : roue de couleur (teinte, saturation, luminosité) pour les fixtures RGB ;
  **zone d'intervention** pan/tilt par fixture (« Zone… »), appliquée en dernier : rien n'en sort ;
  vignettes des gobos
- **Éditeur de fixtures** (Patch → « + Nouvelle », « Modifier », « Dupliquer ») : canaux, plages,
  couleurs de roue, images de gobos (16 gobos génériques fournis + import d'images dans
  `data/gobos/`), modes ; enregistrement au format QLC+ dans `data/fixtures/`
- **Shehds LED Spot 100W 6 Prisme** (16 canaux, d'après le manuel du fabricant) dans
  `data/fixtures/` ; couleurs de roue 7-8 et images de gobos à ajuster dans l'éditeur

- **Scènes avec effets** : à l'enregistrement d'une scène, les effets allumés peuvent être inclus
  (une scène sans valeurs = preset d'effets). Un playback joue ces effets, dosés par son niveau ;
  « Charger » les remet dans les effets live pour les retoucher
- **Move FX** : case « Canaux fins » (décochée : pan/tilt principaux seulement)
- **BoomToneDJ Robo Wash 7x12W** : modes 8 et 13 canaux (le manuel n'en prévoit pas d'autre),
  plages du canal « Dimmer & strobe » non précisées par le fabricant

## Effets live (onglet FX)

- Trois pages : **Move** (cercle, huit, balayages pan/tilt, vague, carré), **Beam** (pulsation,
  chenillard, rampe, on/off, flashs aléatoires, strobe) et **Couleur** (arc-en-ciel, 2 couleurs,
  palette, palette fondue, couleurs aléatoires)
- **Vue d'ensemble** (page par défaut) : les 3 catégories côte à côte, 4 médaillons chacune, avec
  bouton **ON/OFF**, niveau et accès aux réglages
- Jusqu'à **4 effets par catégorie**, gardés en mémoire même éteints (réglages et synchronisation
  conservés). Allumer un effet éteint les autres effets de la même catégorie qui partagent des
  fixtures avec lui ; les catégories se cumulent
- Sur une page de catégorie : sélectionner des fixtures ou un groupe, puis toucher une forme ;
  avec la même sélection qu'un effet existant, sa forme change sur place
- Réglages par effet : cycle en temps (¼ à 32), taille/profondeur, décalage entre fixtures
  (0 = ensemble, 100 % = vague sur un cycle), niveau, sens, couleurs de la palette
- Tempo global : saisie, ± 1, **TAP** (recale aussi le temps) ; témoin de temps
- Les Move FX tournent autour de la position réglée (programmer ou scène), sinon autour du centre ;
  les effets passent au-dessus du programmer. Effets non sauvegardés dans le projet (état live)

## Étape 3

- **Scènes** (onglet Scènes, ou bouton « Enregistrer scène » du Programmer) : enregistrent les
  valeurs touchées du programmer, qui est ensuite vidé ; charger, mettre à jour, renommer, supprimer
- **Chasers** : suite de scènes, temps de maintien et de fondu enchaîné, modes boucle,
  aller-retour, aléatoire, une fois
- **Live** : 8 pages de 8 playbacks ; fader de niveau, GO (fondus d'entrée et de sortie réglables),
  Flash, pas suivant pour les chasers, « Tout relâcher »
- **Fusion** : défauts des fixtures → playbacks (par ordre d'activation) → programmer → faders
  bruts → master. Sur un playback, le fader dose l'intensité (HTP) ; couleurs d'une fixture à
  dimmer, position, gobo… prennent la valeur de la scène dès que le fader dépasse 0 (LTP)

## Étape 2

- Sortie Open DMX (FT232R) via le pilote FTDI D2XX (Windows, Linux) ou un port série (`/dev/ttyUSB0`)
- Reconnexion automatique si l'interface est débranchée
- **Bibliothèque de fixtures** : fixtures génériques intégrées + import QLC+ (`.qxf`) et
  Open Fixture Library (`.json`, hors fixtures matricielles) depuis l'onglet Patch,
  ou en copiant les fichiers dans `data/fixtures/` (sous-dossiers acceptés, ex. le dossier
  `fixtures` de QLC+ en entier)
- **Patch** : adressage auto ou manuel, plusieurs fixtures d'un coup, détection des conflits,
  changement de mode, carte de l'univers ; sauvegarde automatique dans `data/show.json`
- **Groupes** de fixtures
- **Programmer** : intensité, couleur (adaptée à RGB, RGBW, CMY ou roue de couleurs),
  pan/tilt 16 bits sur pad XY, autres canaux avec leurs plages (strobe, gobo, prisme…)
- **Fusion** : valeurs par défaut des fixtures → programmer ; faders bruts en HTP sur les
  intensités ; master et blackout seulement sur les intensités
- Vue « Canaux » : 512 faders qui suivent la valeur réelle de chaque canal ; sur un canal patché,
  le fader écrit dans le programmer de la fixture, sur un canal libre dans la couche brute
- **Projets** (onglet Projet) : nouveau, ouvrir, enregistrer (Ctrl+S), enregistrer sous
  (Ctrl+Maj+S), supprimer, exporter/importer un fichier `.lumidmx.json` ; projets dans
  `data/projects/`, sauvegarde automatique de secours dans `data/autosave.json` (reprise exacte
  au redémarrage, même sans avoir enregistré)

## Tests

```powershell
cargo test
```

## Compiler

```powershell
cd web
npm install
npm run build
cd ..
cargo build --release
```

Sous Windows, si le chemin du projet est très long, l'édition des liens échoue (LNK1104) :
compiler avec un dossier cible court, par exemple `$env:CARGO_TARGET_DIR = "C:\build\lumidmx"`.

## Lancer

```powershell
lumidmx --list                 # interfaces DMX détectées
lumidmx                        # sortie auto, interface sur http://localhost:8080
lumidmx --output none          # sans interface (simulation)
lumidmx --output ftd2xx:0 --rate 40 --port 8080
lumidmx --output /dev/ttyUSB0  # Linux, pilote ftdi_sio
lumidmx --data D:\Shows\concert   # autre dossier de show et de fixtures
```

Depuis le téléphone (même Wi-Fi) : l'adresse `http://<ip-du-pc>:8080` est affichée au démarrage.
Sous Windows, autoriser l'application dans le pare-feu au premier lancement.

## Développement de l'interface

Lancer le moteur, puis `npm run dev` dans `web/` (rechargement à chaud, WebSocket relayé vers le port 8080).

## Linux

- Port série : ajouter l'utilisateur au groupe `dialout`.
- D2XX : installer `libftd2xx` et détacher le pilote `ftdi_sio` (règle udev à venir).
- Musique des timelines (ALSA) : `sudo apt install libasound2-dev pkg-config` pour compiler ; à
  l'exécution, la sortie son par défaut du système est utilisée.

## Licence

LumiDMX est un logiciel libre, distribué sous licence **GNU GPL v3 ou ultérieure** (voir
`LICENSE`) : chacun peut l'utiliser, l'étudier, le modifier et le redistribuer, à condition que les
versions redistribuées restent sous la même licence.
