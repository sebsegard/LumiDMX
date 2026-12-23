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
  `server.rs` (HTTP, WebSocket, API), `project.rs`, `stage.rs`, `tls.rs`.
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
- Tests : `cargo test --release` (~40 tests du moteur : patch, programmer, playbacks, effets,
  timeline, enchaînement, multi-univers, MIDI, Art-Net). Toujours les relancer après un changement
  du moteur ; ajouter un test pour toute nouvelle logique moteur.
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
- Timelines : « Intro Fox » (21,9 s, 60 BPM) et « We Are Free » (remix trance, 130 BPM, 1er temps à
  0,055 s), scènes dans les dossiers `TimeLine/Fox` et `TimeLine/We Are Free` ; enchaînement
  Intro Fox → We Are Free. Pour créer un show calé sur une musique : décoder le MP3 dans le
  navigateur (OfflineAudioContext), mesurer l'énergie par bandes, trouver le tempo par
  autocorrélation des attaques graves, puis créer les scènes par le programmer (WebSocket) et poser
  les clips sur les mesures. Pour une pulsation sur le kick, utiliser la forme Beam « chase »
  (attaque sur le temps), pas « pulse » (maximum au milieu du temps).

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
- Dossier de données par défaut (`default_data_dir` dans `main.rs`) : `./data` ou `data/` à côté de
  l'exécutable s'il existe (portable, cas du PC de développement), sinon le dossier utilisateur
  (`%LOCALAPPDATA%\LumiDMX`, `~/.local/share/lumidmx`, `~/Library/Application Support/LumiDMX`).
- `--open` ouvre le navigateur ; si le port est déjà pris (LumiDMX déjà lancé), ouvre l'interface
  existante et quitte.
- Dépôt privé : les minutes macOS de GitHub Actions comptent 10 fois ; éviter les pushes inutiles
  (regrouper les commits) ou rendre le dépôt public (minutes illimitées).
