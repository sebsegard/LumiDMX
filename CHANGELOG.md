# Historique des versions

Les nouveautés de LumiDMX, de la plus récente à la plus ancienne. Le [README](README.md) donne
la synthèse des fonctions ; ce fichier détaille ce qui change d'une version à l'autre.

## 0.7.0 (2 janvier 2027)

- **Effets couleur** : nouvelle forme « 1/2 », comme en Beam. Un appareil sur deux prend la première couleur, les
  autres la seconde, puis ils échangent.
- **Ajouter un effet à la scène en cours** (onglet FX) : quand une scène est allumée, chaque effet live a un bouton
  « ＋ Ajouter à « … » » qui le transfère dans la scène avec ses réglages. « Enregistrer dans la scène » le garde,
  « Annuler » revient en arrière. Un effet de scène peut aussi être retiré (« ✕ Retirer »).
- **Tempo** (en-tête) : sa valeur est un simple affichage, elle n'ouvre plus l'onglet FX.
- **Chasers calés sur le tempo** : un pas dure ¼, ½, 1, 2, 4… temps, sur la même horloge que les effets (TAP, musique
  ou timeline), avec un fondu en part du pas. La vitesse se change pendant que le chaser joue : onglet FX, ÷2 / ×2
  dans le Live, télécommande. Les durées en millisecondes restent possibles, et les chasers existants les gardent.
- **Machines à fumée et à brouillard** : reconnues dès qu'elles sont patchées, et hors de l'éclairage. Scènes, effets,
  masters, Blackout et Reset ne les touchent pas. Bouton ☁ dans l'en-tête (et dans les Masters de la télécommande) :
  marche / arrêt, en continu ou par cycle (un jet de 3 s toutes les 60 s…), jet manuel, débit, ventilation. Deux
  actions MIDI / clavier. Elles sont toujours à l'arrêt au lancement de LumiDMX et à l'ouverture d'un projet.

## 0.6.2 (1er janvier 2027)

- **Onglet Projet** : il réunit les réglages des boutons Strobe / Magic / Blinder et la télécommande (QR codes), qui
  quittent l'en-tête, et une option pour masquer la vue 3D sur un poste.
- **Fenêtre 3D** : bouton « ⧉ 3D » dans l'en-tête, pour l'ouvrir depuis n'importe quel onglet.
- **Vue 3D, blinders** : boîtier rectangulaire et une optique par COB (« 2 Eyes »…), chacune avec sa propre
  intensité ; leur faisceau est plus large (60°). Un projecteur orienté vers une cible reste d'aplomb.
- **Vue 3D, plateau** : clavier, batterie et micros sont tournés vers les musiciens, et l'escalier du plateau par
  défaut monte vers la scène. Un micro déjà placé garde son orientation : le tourner de 180° si besoin.
- **Vue 3D, correction** : avec beaucoup de projecteurs, une barre LED éteinte pouvait éclairer la salle en blanc.

## 0.6.1 (31 décembre 2026)

- **Sorties DMX** : l'interface USB peut être désactivée, comme l'Art-Net (cliquer sur les voyants de
  l'en-tête). Un voyant par sortie : gris = désactivée, vert = envoie, rouge = activée mais en défaut.
- **Scènes** : boutons « Jouer », « Attente » et « Arrêter » sur les scènes, chasers et listes de cues ;
  « Charger » devient « Modifier ». Un élément absent du Live y est ajouté au premier emplacement libre.
- **Live** : deux petits boutons sous chaque pad, « Flash » et « Attente » (plus besoin du clic droit).
- **Tempo** (en-tête) : trois boutons séparés, TAP, musique (♫) et valeur du tempo. TAP reprend la main ;
  ♫ revient au tempo de « Son en direct » (grisé s'il est arrêté).
- **Tempo de la musique** : la valeur de l'en-tête suit celle de « Son en direct » (elle restait figée), et la
  détection est plus sûre et plus stable. Un morceau très rapide (plus de 160 BPM) peut être donné à la moitié.
- **Effets calés sur la musique** : leur vitesse reste régulière. Ils accéléraient ou ralentissaient par moments,
  quand le temps entendu était recalculé ; le rattrapage est maintenant progressif (5 % au plus).
- **Programmer** : fixtures rangées en blocs repliables, par groupe, modèle ou univers, avec recherche.
- **Programmer, position** : quatre flèches pour un réglage fin (0,1°, 0,5° ou 2°, maintenir pour répéter) ;
  avec plusieurs lyres, chacune bouge depuis sa position. L'angle affiché tient compte de la zone.
- **Son en direct** : LumiDMX peut écouter une sortie audio du PC, donc la musique qu'il joue. Windows
  directement ; Linux avec `pulseaudio-utils` (pas encore essayé sur un vrai PC) ; Mac avec un périphérique
  audio virtuel (BlackHole…), choisi comme entrée.

## 0.6.0 (31 décembre 2026)

- **Application Android (prototype)** : LumiDMX complet sur une tablette, sans PC, avec sortie **Art-Net**
  par le Wi-Fi. Live, scènes, effets, timelines avec musique, vue 3D, import et export des projets. La
  lumière et la musique continuent écran éteint. Sans USB, MIDI, son en direct, télécommande ni assistant IA.
  Essayée seulement sur une tablette simulée ; il faut désinstaller l'ancienne version pour installer la suivante.
- La **télécommande** installable s'appelle maintenant **LumiRemote**, pour la distinguer de l'application
  « Console LumiDMX ». Une télécommande déjà installée peut garder son ancien nom : la réinstaller.

## 0.5.0 (31 décembre 2026)

- **macOS** (jamais testé sur un vrai Mac) : l'Open DMX est cherché tout seul, sans pilote FTDI D2XX ni
  option ; un contrôleur MIDI branché après le démarrage est vu ; signature locale de l'application. L'image
  disque est essayée automatiquement à chaque fabrication. Les autorisations demandées par le Mac sont
  expliquées dans le [README](README.md#autorisations-sur-mac).
- **Numéro de version** affiché au démarrage dans la console, et en bas de l'onglet Projet.

## 0.4.2 (31 décembre 2026)

- **Linux, MIDI** : LumiDMX se connectait à ses propres ports toutes les 2 secondes, jusqu'à saturer le
  système (« open /dev/snd/seq failed: Cannot allocate memory »). Corrigé.
- **Linux, Open DMX** : l'installateur `.deb` donne l'accès à l'interface USB, sans commande à taper. LumiDMX
  ne réclame plus le pilote FTDI D2XX, inutile sous Linux, et explique quoi faire si l'accès est refusé.
- **Windows, Open DMX** : messages plus clairs, et distincts, pour « pilote FTDI absent » et « aucune
  interface branchée ».
- Le paquet `.deb` est installé et démarré automatiquement à chaque fabrication.
- **macOS** : pas de nouvelle version avant la 0.5 ; la 0.4.1 reste disponible.

## 0.4.1 (31 décembre 2026)

- **Paquet de projet complet** (onglet Projet) : l'export donne un seul fichier `.lumidmx` avec le projet,
  les fixtures qu'il utilise, les musiques de ses timelines, ses gobos et ses formes 3D. L'import remet
  tout en place sur un autre PC. Ce qui manque est signalé à l'export et à l'import.
- À l'import, rien n'est écrasé sans accord : si une fixture du PC est différente, LumiDMX demande laquelle
  garder ; une musique différente de même nom est ajoutée à côté.
- Import : la limite de 2 Mo par fichier passe à 1 Go. Les projets seuls (`.json`) restent acceptés.

## 0.4.0 (30 décembre 2026)

### Assistants IA

- **Connecter une IA** (onglet Projet) : un clic ajoute LumiDMX aux réglages de Claude ou de ChatGPT
  (application de bureau), un voyant dit si l'assistant est relié, et des demandes toutes prêtes sont à
  copier. Les autres réglages de l'application sont conservés.
- **Mode d'emploi pour débutant** : brancher Claude ou ChatGPT à LumiDMX, pas à pas
  (`docs/ASSISTANT-IA.md`).
- **Assistants IA : du plan de feu à la vue 3D**. L'assistant patche aux adresses du plan, puis construit
  la salle, la scène et les ponts et y place les projecteurs (outils `get_stage`, `set_stage`,
  `place_fixtures`, guide et demande toute prête « Partir d'un plan de feu »).
- **Assistants IA : grille Live**. L'assistant peut poser les scènes sur les boutons de la vue Live, choisir
  la disposition et nommer les pages (outil `set_live`).

### Live et scènes

- Live : un **nom par page** (« ✎ Éditer », ou double-clic sur la page), repris sur la télécommande.
- Live : **clic droit** sur une ou plusieurs scènes pour les mettre en attente, puis « ▶ Lancer » dans
  l'en-tête (ou une touche / commande MIDI, action « Lancer les scènes en attente ») : tout ce qui joue
  s'éteint et les scènes en attente s'allument ensemble, avec leurs fondus.
- Une scène lancée prend la main sur le programmer et les dimmers de groupe, pour ce qu'elle pilote
  (intensité, couleur, position…) ; le reste du programmer est conservé. Ce qu'on règle pendant la
  scène passe toujours devant elle.
- « Enregistrer dans « … » » (vues Scènes et Programmer, et bouton MàJ d'une scène allumée) : la scène
  en cours garde son contenu et prend ce qui joue par-dessus (programmer, dimmers de groupe, réglages
  FX, effets live). « Copie… » en fait une nouvelle scène.
- Bouton **Blinder** : fondu de sortie réglable (0 à 5 s, menu ⚙ du bandeau), du plein feu vers la scène
  en cours. Les clips Blinder des timelines gardent leur coupure nette.
- Programmer : l'intensité, la couleur, la position et les autres canaux montrent les valeurs de la
  scène en cours (étiquette « scène ») tant qu'on ne les a pas réglés.

### Vue 3D

- Vue 3D : **import de formes**. Un nouveau type d'élément s'ajoute depuis l'onglet 3D (« Importer une
  forme… », modèle `.glb`), sans mise à jour de LumiDMX ; un assistant IA peut aussi en fabriquer un à
  partir de pièces simples (outil `save_shape`). Les formes sont rangées dans `data/shapes/`.
- Vue 3D : nouveaux éléments **pendrillon**, chorale, musiciens assis (violon, violoncelle, flûte,
  clarinette, trompette), marimba, grosse caisse et timbales. Les vues prédéfinies (Public, Face…) se
  calent sur la scène, où qu'elle soit dans la salle.
- Vue 3D : les **barres LED fixes** (sans moteur) sont dessinées comme des barres, avec la couleur de chaque
  section.

### Patch, MIDI et interface

- Patch : la **bibliothèque est rangée par fabricant**, en dossiers à ouvrir ou fermer.
- Patch : des appareils **identiques** (modèle et mode) peuvent partager la même adresse ; ils se règlent
  ensemble et sont signalés « ⧉ partagée ».
- Dimmer de groupe MIDI : descendu à 0 pendant une scène, il garde le groupe éteint (la scène
  reprenait la main à pleine intensité).
- Faders motorisés : un fader réglé sur le dimmer d'un groupe suit l'intensité de la scène lancée.
- Lyres : sans scène ni réglage, elles se placent au centre de leur course (ou de leur zone) au lieu
  de partir en butée.
- Clavier : la touche Échap peut être affectée (au Reset, par exemple) ; l'apprentissage s'annule par le
  bouton « Annuler ».
- L'interface ouverte se **recharge seule** quand le moteur redémarre avec une version plus récente.

## 0.3.0 (25 décembre 2026)

### Interface

- Bandeau sur une seule ligne. Le fader du grand master y est remplacé par un bouton **TAP**
  (tempo des effets, avec le voyant du temps et le BPM). Le grand master reste réglable depuis la
  télécommande et en MIDI ; s'il est baissé, un témoin « Master xx % » apparaît dans le bandeau
  (clic : retour à 100 %).
- Live : la page de playbacks affichée est retenue quand on change d'onglet.

### Effets

- L'onglet **FX** montre les effets des scènes allumées par les playbacks, réglables pendant
  qu'elles jouent (niveau, forme, cycle, profondeur, décalage, sens). Ces réglages sont
  temporaires, oubliés quand la scène s'éteint, sauf avec « Enregistrer dans la scène »
  (« Annuler » revient aux réglages de la scène). Chaque effet de scène a un bouton **ON/OFF**
  pour le couper un moment.
- Une **couleur par type d'effet** (Move bleu, Beam ambre, Couleur rose) : onglets de la page FX,
  médaillons et cartes d'effets de scène.
- Nouvel effet Beam **« 1/2 »** : appareils 1, 3, 5… allumés sur un temps, 2, 4, 6… sur le
  suivant (cycle de 2 temps par défaut ; sur une barre, les cellules alternent). Suit l'ordre de
  l'effet (liste, numéro FX ou groupe). Disponible aussi pour les assistants IA (`alternate`).

### Timeline

- La forme d'onde garde la longueur du show : sur un morceau court, elle n'est plus étirée sur
  toute la largeur de l'écran (on croyait voir de la musique après la fin).
- En chargeant une musique, la durée du show s'arrête à la fin réelle du son, sans le silence qui
  termine souvent les MP3 : la lecture s'arrête avec la musique (de même avec l'outil MCP
  `save_timeline`).

### Installateurs

- macOS : l'image disque `.dmg` contient bien l'application (elle était vide en 0.1.1 et 0.2.0 :
  sur un disque insensible à la casse, le lanceur `LumiDMX` écrasait le programme `lumidmx`,
  renommé `lumidmx-engine`). L'image est maintenant vérifiée à la fabrication.

## 0.2.0 (24 décembre 2026)

### Programmer
- Couleur **Ambre** dans le nuancier : elle allume la vraie LED ambre des fixtures qui en ont une
  (les autres émetteurs éteints), et le mélange RGB équivalent sur les autres.

### Presets (palettes)
- Presets de **couleur, position, faisceau et intensité**, dans les panneaux du Programmer (et de
  la télécommande) : toucher un preset l'applique aux fixtures sélectionnées, « + » en enregistre
  un depuis le programmer.
- Un preset enregistré sur une fixture vaut pour toutes les fixtures **du même modèle et du même
  mode** (un « rouge » fait sur un PAR sert à tous les PAR identiques).
- Les scènes **suivent leurs presets** : corriger un preset (⟳ en mode édition) met à jour toutes
  les scènes qui l'utilisent. Une retouche à la main dans le programmer rompt le lien pour cette
  fixture.

### Son en direct
- Entrée audio (micro, entrée ligne, sortie de la table) analysée en temps réel : **niveau,
  graves, médiums, aigus**, coups de **grosse caisse**, **tempo** et position dans le temps.
- **Suivre le tempo** : les effets se calent sur la musique jouée (sauf pendant une timeline qui
  a son propre tempo).
- Les bandes, le kick et le temps forment un contrôleur virtuel « Son (entrée audio) », affectable
  aux mêmes actions que le MIDI (onglet MIDI, panneau « Son en direct ») : un master de groupe qui
  suit les graves, le Blinder sur chaque kick, le pas suivant d'un chaser sur chaque temps…
- Réglages propres au PC (`data/sound.json`) : entrée, sensibilité, suivi du tempo.

### Listes de cues (conduites)
- Une liste de cues joue des scènes **pas à pas** : chaque GO de son playback passe à la cue
  suivante (la première l'allume), avec pour chaque cue un **fondu**, un **délai** et, au choix,
  un **enchaînement automatique**.
- Option **suivi (tracking)** : ce qu'une cue ne règle pas garde la valeur laissée par les cues
  précédentes. Option **rebouclage** après la dernière cue.
- Éditeur dans l'onglet Scènes, cue courante affichée sur les playbacks (Live, télécommande),
  bouton ◀ (cue précédente), actions MIDI et clavier (GO, cue précédente).

### Pilotage par une IA (serveur MCP)
- Serveur **MCP** intégré : un assistant IA (Claude, ChatGPT, Gemini, Copilot…) lit et modifie le
  projet sans rien supposer du matériel (tout se déduit du patch). 25 outils : analyse d'une
  musique, scènes à partir de « looks » génériques, presets et positions, timelines en mesures et
  temps, listes de cues, patch et définitions de fixtures, aperçu, lecture.
- Essai (`dry_run`), retour arrière (`undo`), et **mode spectacle** (onglet Projet) qui interdit
  toute modification par l'IA. Guides de style et d'effets, prompts tout prêts.
- Détails : [docs/MCP.md](docs/MCP.md).

### Bouton Reset
- Dans le bandeau et sur la télécommande (deux appuis) : arrête playbacks, programmer, effets,
  boutons rapides, timeline, faders, masters et blackout, puis joue la **scène de départ** choisie
  dans l'onglet Projet. Aussi en action MIDI et clavier.

### Corrections
- Le moteur (sortie DMX comprise) ne se fige plus quand la carte son disparaît pendant la lecture
  d'une timeline.

## 0.1.1
- Installateurs : Windows (assistant d'installation), Linux (`.deb`), macOS (`.dmg` universel).

## 0.1.0
- Première version publique : patch et bibliothèque (QLC+, Open Fixture Library), programmer,
  scènes, chasers, playbacks, effets au tempo, boutons Strobe / Magic / Blinder, timelines sur une
  musique et enchaînement, MIDI et clavier, Open DMX et Art-Net (8 univers), télécommande
  tactile, visualiseur 3D.
