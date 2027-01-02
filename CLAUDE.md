# CLAUDE.md — contexte pour travailler sur LumiDMX

Ce fichier est lu par Claude Code à l'ouverture du projet. Il résume ce qu'il faut savoir pour
modifier, corriger ou étendre LumiDMX rapidement. Détails : `docs/ARCHITECTURE.md` (fonctionnement
interne) et `README.md` (fonctions, installation). Le code est commenté en français.

## Le projet en bref

Console lumière DMX personnelle : **un seul exécutable Rust** (moteur temps réel + serveur web) qui
embarque une **interface Svelte 5** (navigateur PC, télécommande tablette / téléphone, fenêtre 3D).
Le moteur détient tout l'état ; l'interface envoie des commandes et affiche les événements.

- `src/engine.rs` : cœur (état `State`, `Command` → `Engine::apply`, `Event` diffusés, calcul des
  trames `render_at`, timeline, enchaînement, MIDI). Gros fichier : chercher par nom de fonction.
- `src/show.rs` (contenu d'un projet), `playback.rs`, `fx.rs`, `timeline.rs`, `audio.rs`,
  `dmx/` (sortie OpenDMX D2XX / série, Art-Net), `midi.rs` + `midimap.rs`, `fixture/` (QLC+ / OFL),
  `server.rs` (HTTP, WebSocket, API), `project.rs`, `package.rs` (paquet d'export `.lumidmx`),
  `stage.rs`, `tls.rs`.
- `src/sound.rs` : son en direct (entrée audio via `rodio::cpal`, analyse : bandes, kick, tempo,
  phase), contrôleur virtuel « Son (entrée audio) » injecté dans les mappings MIDI
  (`Engine::sound_tick`, `midi_msg` sans apprentissage). Presets : `show::Preset` + `Scene::refs`
  (valeurs réécrites dans les scènes quand le preset change). Listes de cues : `show::CueList`,
  `Target::CueList`, lecture dans `playback.rs` (`cue_go`, `cue_values`, suivi).
- `src/atmos.rs` : machines à fumée / brouillard (`Show::atmos`), canaux réservés retirés de l'éclairage à chaque
  `rebuild` et écrits en dernier par `render_at`. Panneau `AtmosPanel.svelte`.
- `src/ai/` : couche d'actions pour les assistants IA (analyse audio `audio.rs`, description
  générique du matériel `rig.rs`), et `src/mcp.rs` : serveur MCP (`POST /mcp` local, passerelle
  stdio `lumidmx --mcp`). Spécification et avancement : `docs/MCP.md`. Rien n'y est propre au parc
  de l'utilisateur : tout se déduit du patch et des définitions de fixtures.
- `web/src/lib/dmx.svelte.ts` : WebSocket + état réactif partagé `dmx`, `cmd()`, `live()`.
  Une vue par onglet (`*View.svelte`), `RemoteApp.svelte` (télécommande), `lib/viz/` (Three.js).

## Commandes

PowerShell (Windows). Rafraîchir le PATH si cargo / node introuvables :
`$env:Path = [Environment]::GetEnvironmentVariable('Path','Machine') + ';' + [Environment]::GetEnvironmentVariable('Path','User')`

- Interface : `cd web; npm install` (une fois), puis `npm run build` → `web/dist/` (embarqué).
- Moteur : `cargo build --release` (~2 min, LTO) → `target/release/lumidmx.exe`.
  **L'interface doit être compilée avant le moteur** (rust-embed lit `web/dist/` à la compilation).
- Tests : `cargo test --release` (~60 tests : patch, programmer, presets, playbacks, listes de
  cues, effets, timeline, enchaînement, multi-univers, MIDI, son en direct, Art-Net, MCP). Toujours
  les relancer après un changement du moteur ; ajouter un test pour toute nouvelle logique moteur.
  Pour essayer sans toucher au moteur de l'utilisateur : `--target-dir target-mcp`, copie de
  `data/` dans un dossier temporaire, `--port 8091 --no-https --output none --data <copie>`.
- Lancer : `.\target\release\lumidmx.exe` (depuis la racine : données dans `data/`), interface sur
  http://localhost:8080 (HTTPS 8443 pour la télécommande installable).
- `svelte-check` n'est pas utilisable ici (TypeScript 7) : `npm run build` sert de vérification.

## Pièges connus

- **Arrêter le moteur avant `cargo build --release`** : sous Windows, l'exécutable en cours est
  verrouillé. Si l'utilisateur fait un test DMX réel, ne pas recompiler l'exécutable ni charger le
  processeur (utiliser `cargo check` en priorité basse si besoin).
- Après recompilation, **recharger la page** dans le navigateur (l'ancienne interface reste en cache).
- PowerShell : dans une chaîne `@" … "@`, `` ` `` et `${…}` sont interprétés (ça a déjà corrompu du
  code : `${x}` JS vidé, `` `f `` devenu un caractère de contrôle). Préférer l'outil Edit, ou `@' … '@`.
- Fichiers en LF : attention aux remplacements avec `\r\n`.
- Les boîtes `confirm()` / `prompt()` sont bloquées dans le panneau navigateur de test : piloter par
  WebSocket (`new WebSocket('ws://localhost:8080/ws')`, commandes `{"t":"…"}`) pour tester.
- Le programmer est vidé à chaque redémarrage du moteur ; le projet courant est rechargé depuis
  `data/autosave.json`.

## Conventions

- **Français** partout : interface, messages d'erreur, commentaires, documentation. L'utilisateur
  parle français : lui répondre en français.
- Commandes / événements : enum Rust `#[serde(tag = "t", rename_all = "camelCase")]` → le nom de la
  variante est en camelCase (`{"t":"progColor"}`) mais **les champs restent en snake_case**
  (`usb_universe`, `fade_in_ms`) sauf structs marquées `rename_all = "camelCase"` (Clip, Timeline,
  Transport…). Un champ nommé `t` est interdit dans une commande (conflit avec l'étiquette).
- Svelte 5 (runes : `$state`, `$derived`, `$effect`, `$props`) : **pas de `class:`** (utiliser
  `class={[…, { sel: x }]}`), **pas de `{@const}`**. Copier un objet réactif avec
  `JSON.parse(JSON.stringify(x))`, jamais `structuredClone` sur un proxy.
- Une nouvelle fonction moteur = une `Command` (+ traitement dans `apply`), éventuellement un
  `Event`, un champ dans `dmx` côté interface, et l'action MIDI correspondante si utile
  (`MidiAction` + `action_commands` + liste `ACTIONS` de `MidiView.svelte`).
- Ce qui fait partie du projet va dans `Show` (avec `#[serde(default)]` pour lire les anciens
  fichiers) ; ce qui est propre au PC va dans un fichier de `data/` (ex. `artnet.json`).
- Adresses : absolues sur tous les univers (`univers × 512 + adresse − 1`, `CHANNELS = 8 × 512`) ;
  côté interface `startOf(f)`, affichage `fmtAddr(f)` (« 2.37 »).
- Vérifier visuellement les changements d'interface (navigateur, onglet concerné) et faire un essai
  réel par WebSocket quand c'est possible ; remettre l'état comme avant après un test (programmer
  vidé, effets de test supprimés, timeline arrêtée, volume remis).

## Configuration réelle de l'utilisateur (projet « Test soirée »)

- Interface DMX : Electroconcept OpenDMX (FT232R, pilote D2XX). Contrôleurs : Behringer BCF2000
  (faders CC 81–86 → dimmers des groupes 16, 21, 38, 36, 37, 35), Akai MPD218. Tablette Android
  (télécommande), PC Windows pour les essais ; le PC du live est un portable moins puissant
  (Linux visé à terme, macOS envisagé).
- Groupes (id) : Lyres Shehds 16 (fixtures 12–15, 16 canaux, accrochées tête en bas), Robo Wash 21
  (17–20, 8 canaux, adresse 122…), Blinders 35 (45, 46 ; adresses 198 / 206), Tripar Profile 36
  (23–26), PAR Betopper 37 (41–44), Barres L1015 38 (29, 30 ; 43 canaux, 10 cellules RGBW, sans
  dimmer, moteur de tilt ; adresses 214 / 257).
- Les 8 lyres ont une zone de sécurité pan [0,4 ; 0,6], tilt [0 ; 0,5] (tête en bas : tilt plus
  faible = faisceau plus haut, vers le public).
- Boutons rapides : Blinder → groupe 35 ; Strobe → groupes 16 et 21 ; Magic → tout.
- Timelines : « Intro Fox » (21,9 s, 60 BPM), « We Are Free » (remix trance, 130 BPM), « Tiger »
  (Eye of the Tiger, 108,66 BPM) et « Rock You » (We Will Rock You, 81,55 BPM), scènes dans
  `TimeLine/<titre>` ; enchaînement Intro Fox → We Are Free. Pour créer un show calé sur une
  musique : analyse par le moteur (`analyze_audio` du MCP : tempo, premier temps, sections,
  accents), puis scènes et clips en mesures (outils MCP, ou programmer par WebSocket). Pour une
  pulsation sur le kick, forme Beam « chase » (attaque sur le temps), pas « pulse ». Style rock :
  tableaux fixes, mouvements lents (8 à 16 temps), pas de rythme trance.

## Releases et installateurs

- Dépôt : https://github.com/sebsegard/LumiDMX (branche `main`). Identité Git du dépôt : adresse
  GitHub masquée (configurée localement).
- `.github/workflows/release.yml` : à chaque push sur `main` qui touche le code (pas `*.md` /
  `docs/`), compile et teste Windows, Linux, macOS (binaire universel via `lipo`) et fabrique les
  archives portables + installateurs (artefacts du run). Sur une étiquette `vX.Y.Z` : publiés dans
  la release. Penser à augmenter `version` dans `Cargo.toml` avant d'étiqueter.
- Empaquetage : `packaging/windows/lumidmx.iss` (Inno Setup, raccourcis `--open`, pare-feu),
  `packaging/linux/lumidmx.desktop` + `[package.metadata.deb]` dans `Cargo.toml` (cargo-deb),
  `packaging/macos/make-dmg.sh` (LumiDMX.app qui lance le moteur dans Terminal, puis .dmg).
- Application Android (prototype) : `packaging/android/` (Java, `make-apk.sh` sans Gradle, essai dans un
  émulateur), workflow `android.yml`. Le moteur est la même bibliothèque (`src/lib.rs`), démarrée par
  `src/android.rs` au lieu de `src/desktop.rs` ; ni USB, ni MIDI, ni télécommande, ni IA : Art-Net seul.
  Côté interface : `web/src/lib/platform.ts`. Nom « Console LumiDMX », à ne pas confondre avec la
  télécommande installable (« LumiRemote »).
- Dossier de données par défaut (`default_data_dir` dans `desktop.rs`) : `./data` ou `data/` à côté de
  l'exécutable s'il existe (portable, cas du PC de développement), sinon le dossier utilisateur
  (`%LOCALAPPDATA%\LumiDMX`, `~/.local/share/lumidmx`, `~/Library/Application Support/LumiDMX`).
- `--open` ouvre le navigateur ; si le port est déjà pris (LumiDMX déjà lancé), ouvre l'interface
  existante et quitte.
- Dépôt public (GPL-3.0) : toute contribution est validée par le mainteneur (CONTRIBUTING.md),
  branche `main` protégée. Les machines macOS de GitHub sont parfois saturées (job annulé faute de
  machine) : relancer « Re-run failed jobs ». Notes de release : reprendre la section du
  CHANGELOG.md et le tableau des téléchargements.
- Ne jamais pousser sans l'accord de l'utilisateur.
