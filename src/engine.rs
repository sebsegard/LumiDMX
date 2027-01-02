//! Cœur du moteur : état central de la console et calcul de la sortie DMX.
//!
//! # Principe
//! - Un seul état (`State`) protégé par un `Mutex` dans `Engine`, partagé (`Arc<Engine>`) entre
//!   le serveur web, la boucle de sortie DMX, la sortie Art-Net et le thread MIDI.
//! - Les interfaces (PC, téléphone, MIDI, clavier) envoient des `Command` ; `Engine::apply` les
//!   applique sous verrou et produit des `Event`, diffusés à tous les clients par un canal
//!   `broadcast` (toute modification est ainsi visible partout). Un client qui se connecte reçoit
//!   l'état complet (`Engine::snapshot`).
//! - Le projet (`Show` : patch, groupes, scènes, chasers, playbacks, timelines, mappings MIDI,
//!   plateau 3D…) est sauvegardé automatiquement dans data/autosave.json à chaque modification
//!   (`dirty` = modifié depuis le dernier enregistrement nommé dans data/projects/). Le reste
//!   (programmer, effets en cours, masters de groupe…) est de l'état live non enregistré.
//!
//! # Sortie
//! La boucle de sortie appelle `Engine::render` à chaque trame : `render_at` empile les couches
//! (défauts → timeline → playbacks → effets des scènes → programmer → effets live → boutons
//! rapides → faders bruts HTP/LTP → zones pan/tilt → aperçu de zone → dimmer virtuel → masters
//! de groupe → grand master / blackout). Puis `Engine::publish_levels` fait le suivi de la
//! timeline et diffuse niveaux, état des playbacks et retour MIDI (~10 Hz, univers du projet).
//!
//! # Adresses
//! Tous les univers sont mis bout à bout dans un tableau de `CHANNELS` octets : l'adresse absolue
//! (0-based) d'un canal est `univers × 512 + adresse − 1`. Les sorties USB / Art-Net découpent
//! ensuite ce tableau par univers.
//!
//! # HTP / LTP
//! Couche brute : sur un canal d'intensité, la plus haute valeur gagne (HTP) ; sur les autres
//! canaux (position, couleur…), la dernière couche qui écrit gagne (LTP), et le fader brut ne
//! passe que si le programmer, les effets et les boutons rapides n'ont pas écrit le canal.
//!
//! # Verrous
//! Le lecteur audio (musique et horloge des timelines) a son propre verrou. Ordre : état puis
//! audio (dans `apply`) ; le rendu lit l'audio avant de prendre l'état. Jamais l'audio tenu en
//! attendant l'état : pas d'interblocage.

use crate::dmx::artnet::{ArtNetConfig, ArtNetStatus};
use crate::fixture::{qxf, Attr, EditDef, Library, LibraryEntry};
use crate::fx::{self, Effect, FxCategory, FxEngine, FxPatch, FxShape, FxSpec};
use crate::midimap::{self, KeyMap, MidiAction, MidiMap, MidiMsg, MsgKind};
use crate::playback::{PbState, Playbacks};
use crate::timeline::{Clip, ClipTarget, Setlist, Timeline, TimelinePatch};
use crate::package;
use crate::project::{self, ProjectInfo};
use crate::atmos::{self, Atmos, AtmosRun, AtmosView};
use crate::show::{
    self, ButtonMode, Chaser, ChaserMode, FixtureView, Group, ItemKind, LiveLayout, Playback, Preset, PresetKind, QuickButton, QuickConfig, QuickKind, Resolved, Scene, SceneSummary,
    Show, Target,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

/// Canaux d'un univers DMX.
pub const UNIVERSE: usize = 512;
/// Univers DMX au maximum.
pub const MAX_UNIVERSES: usize = 8;
/// Taille de la sortie calculée : tous les univers bout à bout (univers × 512 + adresse − 1).
pub const CHANNELS: usize = UNIVERSE * MAX_UNIVERSES;

/// Programmer : identifiant de fixture → valeur par position de canal dans la fixture
/// (None = canal non touché, laissé aux couches inférieures).
type Programmer = BTreeMap<u32, Vec<Option<u8>>>;

/// Événements envoyés aux interfaces (sérialisés en JSON `{"t": "...", ...}`).
/// Diffusés à tous les clients via le canal broadcast de l'`Engine` ; `Error` et les instantanés
/// initiaux (`Engine::snapshot`) ne vont qu'à un seul client.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "t", rename_all = "camelCase")]
pub enum Event {
    /// Couche « canaux bruts » (faders 1 à 512).
    Channels { start: usize, values: Vec<u8> },
    /// ~10 fois par seconde : `values` = valeurs envoyées (après master et blackout),
    /// `pre` = valeurs des canaux avant master (ce qu'affichent les faders de la vue Canaux).
    Levels { values: Vec<u8>, pre: Vec<u8> },
    /// Valeurs que donnent les scènes en cours (défauts, timeline, playbacks), avant leurs effets et
    /// avant le programmer : ce que montre l'onglet Programmer pour un canal non réglé à la main.
    Base { values: Vec<u8> },
    Master { v: u8 },
    Blackout { on: bool },
    Output(OutputStatus),
    /// Sortie Art-Net : réglages et état.
    ArtNet { config: ArtNetConfig, status: ArtNetStatus },
    /// Résultat d'une recherche de nœuds Art-Net (searching = recherche en cours).
    ArtNetNodes { nodes: Vec<crate::dmx::artnet::ArtNode>, searching: bool },
    Patch { fixtures: Vec<FixtureView> },
    /// Nombre d'univers DMX du projet (les niveaux envoyés couvrent count × 512 canaux).
    Universes { count: u8 },
    Groups { groups: Vec<Group> },
    Selection { ids: Vec<u32> },
    /// Valeurs du programmer par fixture et par position de canal (null = non touché).
    Programmer { values: Programmer },
    Library { count: usize },
    /// Formes 3D de l'utilisateur (types d'éléments ajoutés au plateau).
    Shapes { list: Vec<crate::shapes::Shape> },
    /// Projet courant (None = sans titre) et modifications non enregistrées.
    Project { name: Option<String>, dirty: bool },
    Projects { list: Vec<ProjectInfo> },
    Scenes { scenes: Vec<SceneSummary> },
    Chasers { chasers: Vec<Chaser> },
    /// Machines à fumée et à brouillard : réglages et état de marche.
    Atmos { machines: Vec<AtmosView> },
    Playbacks { playbacks: Vec<Playback> },
    /// Disposition de la vue Live et noms de ses pages.
    Live { layout: LiveLayout, pages: Vec<String> },
    Folders { folders: Vec<String> },
    /// Niveaux et pas courants des playbacks (~10 fois par seconde, si changement).
    PlaybackState { list: Vec<PbState> },
    /// Playbacks en attente (emplacements, dans l'ordre où ils ont été choisis).
    Armed { slots: Vec<usize> },
    /// Effets live en cours et tempo.
    Fx { effects: Vec<Effect>, bpm: f32 },
    /// Effets des scènes jouées par les playbacks (avec leurs réglages temporaires), si changement.
    SceneFx { list: Vec<SceneFxView> },
    /// Nouveau temps (pour le témoin de tempo).
    Beat { n: u64 },
    /// Tempo des effets changé, quelle qu'en soit la cause (musique suivie, timeline, TAP…).
    Tempo { bpm: f32 },
    /// Contrôleurs détectés, page MIDI, action en attente d'apprentissage.
    MidiState { page: usize, learning: Option<MidiAction>, inputs: Vec<String>, outputs: Vec<String> },
    MidiMaps { maps: Vec<MidiMap> },
    KeyMaps { keys: Vec<KeyMap> },
    /// Plateau du visualiseur 3D.
    Stage { stage: crate::stage::Stage },
    /// Trame DMX de sortie à la cadence de l'interface (seulement pour les clients abonnés : visualiseur).
    Frame { values: Vec<u8> },
    /// Masters de groupe différents de 100 % (identifiant de groupe → 0..255).
    GroupMasters { levels: BTreeMap<u32, u8> },
    /// Boutons rapides : réglages (enregistrés dans le projet) et boutons actifs.
    Quick { config: QuickConfig, active: Vec<QuickKind> },
    /// Shows timecodés du projet.
    Timelines { timelines: Vec<Timeline> },
    /// Enchaînement des timelines (setlist) du projet.
    Setlist { setlist: Setlist },
    /// Lecture de la timeline (à chaque changement, et ~10 fois par seconde pendant la lecture).
    Transport(Transport),
    /// Mode spectacle : assistants IA (MCP) en lecture seule.
    AiLock { on: bool },
    /// Scène (ou chaser) jouée par le bouton Reset.
    StartTarget { target: Option<Target> },
    /// Presets du projet.
    Presets { presets: Vec<Preset> },
    /// Listes de cues du projet.
    CueLists { cuelists: Vec<show::CueList> },
    /// Presets actifs dans le programmer : fixture → presets dont les valeurs y sont intactes.
    ProgRefs { refs: BTreeMap<u32, Vec<u32>> },
    /// Son en direct : réglages et entrées audio disponibles.
    SoundConfig { config: crate::sound::SoundConfig, devices: Vec<String>, outputs: Vec<String> },
    /// Son en direct : analyse (~10 fois par seconde quand il est actif).
    Sound(crate::sound::Status),
    /// Message reçu (moniteur MIDI).
    MidiIn(MidiMsg),
    /// Envoyé seulement au client dont la commande a échoué.
    Error { msg: String },
}

/// Commandes reçues des interfaces (WebSocket, MIDI, clavier, tests), désérialisées depuis
/// le JSON `{"t": "...", ...}`. Toutes passent par `Engine::apply`, qui modifie l'état sous
/// verrou et renvoie les événements à diffuser.
#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "camelCase")]
pub enum Command {
    /// Un canal de la couche brute (adresse absolue 0-based, tous univers confondus).
    Set { ch: usize, v: u8 },
    /// Plusieurs canaux bruts consécutifs à partir de `start`.
    SetMany { start: usize, values: Vec<u8> },
    /// Grand master (0..255), appliqué en toute fin de calcul.
    Master { v: u8 },
    Blackout { on: bool },
    /// Remet toute la couche brute à zéro.
    Clear,
    /// Faders de la vue Canaux : canal patché → programmer de la fixture, canal libre → couche brute.
    SetOutput { start: usize, values: Vec<u8> },
    /// Nouveau projet vide (sans titre).
    ProjectNew,
    /// Sans nom : enregistre sous le nom courant.
    ProjectSave { name: Option<String> },
    ProjectOpen { name: String },
    ProjectDelete { name: String },
    /// universe : univers (0 = le premier) ; sans adresse ni univers, première place libre.
    PatchAdd {
        def: String,
        mode: String,
        address: Option<u16>,
        count: Option<u16>,
        name: Option<String>,
        #[serde(default)]
        universe: Option<u8>,
    },
    PatchUpdate {
        id: u32,
        name: Option<String>,
        address: Option<u16>,
        mode: Option<String>,
        #[serde(default)]
        universe: Option<u8>,
    },
    /// Nombre d'univers DMX du projet (1 à 8).
    Universes { count: u8 },
    PatchRemove { ids: Vec<u32> },
    /// Crée (id None) ou remplace un groupe de fixtures.
    GroupSave { id: Option<u32>, name: String, fixtures: Vec<u32> },
    GroupDelete { id: u32 },
    /// Zone d'intervention pan / tilt (fractions 0..1) des fixtures ; None = course complète.
    PatchZone { ids: Vec<u32>, pan: Option<[f32; 2]>, tilt: Option<[f32; 2]> },
    /// Aperçu d'une limite de zone : les fixtures pointent la position brute (pan, tilt) de la
    /// course complète, sans tenir compte de leur zone. None = fin de l'aperçu. Non enregistré.
    ZonePreview { ids: Vec<u32>, pos: Option<[f32; 2]> },
    /// Numéros FX (ordre des effets « numéro du patch ») ; None = sans numéro.
    PatchFxPos { items: Vec<(u32, Option<f32>)> },
    /// Sélection courante : fixtures visées par les commandes Prog* et FxStart.
    Select { ids: Vec<u32> },
    /// Valeur normalisée 0..1 ; répartie sur canal grossier + fin (16 bits) si présent.
    ProgAttr { attr: Attr, v: f64 },
    /// Décale le pan ou le tilt des fixtures sélectionnées de `deg` degrés, chacune depuis sa
    /// position actuelle (programmer, sinon scène en cours) : les écarts entre lyres sont gardés.
    ProgNudge { attr: Attr, deg: f64 },
    /// `heads` : cellules visées (index 0..) des fixtures à cellules (barres LED) ; absent = toute
    /// la fixture. Avec `heads`, seules les fixtures à cellules de la sélection changent.
    ProgColor {
        r: u8,
        g: u8,
        b: u8,
        #[serde(default)]
        heads: Option<Vec<usize>>,
    },
    /// Valeur brute d'un canal (position `pos`) d'une fixture dans le programmer.
    ProgChannel { fixture: u32, pos: usize, v: u8 },
    /// Vide le programmer (et oublie les dimmers de groupe MIDI baissés à 0, `dim_zero`).
    ProgClear,
    /// Enregistre le contenu du programmer dans une nouvelle scène (id None) ou une scène existante,
    /// puis vide le programmer.
    SceneRecord {
        id: Option<u32>,
        name: Option<String>,
        #[serde(default)]
        folder: Option<String>,
        /// Inclure les effets live allumés dans la scène.
        #[serde(default)]
        with_fx: bool,
    },
    /// Enregistre l'état joué dans la scène en cours : son contenu, plus ce qui a été changé
    /// par-dessus (programmer, dimmers de groupe, réglages d'effets, effets live allumés), qui est
    /// ensuite relâché. `name` donné : crée une nouvelle scène et laisse l'originale intacte.
    SceneCapture {
        scene: u32,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        folder: Option<String>,
    },
    SceneRename { id: u32, name: String },
    SceneDelete { id: u32 },
    /// Charge une scène dans le programmer (pour la modifier) et sélectionne ses fixtures.
    SceneLoad { id: u32 },
    ChaserSave {
        id: Option<u32>,
        name: String,
        steps: Vec<u32>,
        hold_ms: u32,
        fade_ms: u32,
        mode: ChaserMode,
        #[serde(default)]
        folder: Option<String>,
        /// Calé sur le tempo : temps par pas (absent : durées en ms), et part du pas en fondu.
        #[serde(default)]
        beats: Option<f32>,
        #[serde(default)]
        beat_fade: Option<f32>,
    },
    /// Change la durée des pas d'un chaser, en temps (None : retour aux durées en ms). Il continue
    /// de jouer, recalé sur la nouvelle grille.
    ChaserBeats { id: u32, beats: Option<f32> },
    /// Réglages d'une machine à fumée (ou désigne une fixture comme telle).
    AtmosSet { config: Atmos },
    /// Traite une fixture quelconque (gradateur…) comme une machine à fumée, ou cesse de le faire.
    AtmosAdd { fixture: u32 },
    AtmosRemove { fixture: u32 },
    /// Marche / arrêt (None : bascule) d'une machine, ou de toutes (fixture None).
    AtmosRun { fixture: Option<u32>, on: Option<bool> },
    /// Jet manuel ; un nouvel appui pendant le jet le coupe.
    AtmosJet { fixture: Option<u32> },
    FolderCreate { path: String },
    FolderRename { path: String, name: String },
    /// Supprime un dossier ; son contenu remonte d'un niveau.
    FolderDelete { path: String },
    ItemMove { kind: ItemKind, id: u32, folder: String },
    ChaserDelete { id: u32 },
    /// target None et sans fondus : vide l'emplacement ; fondus seuls : les modifie.
    PlaybackAssign {
        slot: usize,
        target: Option<Target>,
        fade_in_ms: Option<u32>,
        fade_out_ms: Option<u32>,
        #[serde(default)]
        button: Option<ButtonMode>,
    },
    /// Disposition de la page Live (lignes × colonnes, faders ou boutons).
    LiveLayout { rows: u8, cols: u8, faders: bool },
    /// Nom d'une page Live (`page` à partir de 0 ; nom vide : effacé).
    LivePageName { page: usize, name: String },
    PlaybackLevel { slot: usize, v: f32 },
    PlaybackToggle { slot: usize },
    /// Joue ou arrête une scène, un chaser ou une liste de cues, où qu'ils soient dans le Live ;
    /// absents du Live, ils sont placés sur le premier emplacement libre.
    TargetPlay { target: Target, on: bool },
    /// Met en attente, ou en retire, une scène, un chaser ou une liste de cues (même placement).
    TargetArm { target: Target, on: bool },
    PlaybackFlash { slot: usize, on: bool },
    PlaybackNext { slot: usize },
    PlaybackReleaseAll,
    /// Met un playback en attente ou l'en retire (on absent : bascule) ; rien ne change en sortie.
    PlaybackArm { slot: usize, on: Option<bool> },
    /// Vide la liste d'attente.
    PlaybackArmClear,
    /// Lance les playbacks en attente et éteint tous les autres ; sans attente, ne fait rien.
    PlaybackArmedGo,
    /// Démarre un effet sur ces fixtures (par défaut : la sélection).
    FxStart { shape: FxShape, fixtures: Option<Vec<u32>> },
    FxUpdate { id: u32, patch: FxPatch },
    /// Réglage temporaire de l'effet n° `index` d'une scène allumée (oublié à son extinction).
    SceneFxAdjust { scene: u32, index: usize, patch: FxPatch },
    /// Transfère un effet live, avec ses réglages, dans une scène allumée (temporaire, comme
    /// `SceneFxAdjust`). Il remplace les effets de même catégorie sur ses fixtures.
    SceneFxAdd { scene: u32, id: u32 },
    /// Retire l'effet n° `index` d'une scène allumée (temporaire aussi).
    SceneFxRemove { scene: u32, index: usize },
    /// Enregistre les réglages temporaires dans la scène.
    SceneFxSave { scene: u32 },
    /// Abandonne les réglages temporaires (retour aux effets de la scène).
    SceneFxReset { scene: u32 },
    /// Supprime un effet.
    FxStop { id: u32 },
    /// Supprime tous les effets (d'une catégorie, ou tous).
    FxStopAll { category: Option<FxCategory> },
    /// Allume / éteint un effet (on absent : bascule). Allumer éteint les effets concurrents.
    FxToggle { id: u32, on: Option<bool> },
    /// Éteint tous les effets (d'une catégorie, ou tous) sans les supprimer.
    FxAllOff { category: Option<FxCategory> },
    Bpm { bpm: f32 },
    Tap,
    /// Apprentissage : la prochaine commande MIDI reçue sera affectée à cette action (None : annuler).
    MidiLearn { action: Option<MidiAction> },
    MidiMapDelete { id: u32 },
    MidiMapsClear,
    /// Ajoute un modèle de mappings (« bcf2000 », « mpd218 »).
    MidiTemplate { name: String },
    MidiPage { page: usize },
    /// Message MIDI simulé (tests, ou pilotage sans contrôleur).
    MidiInject { device: String, data: Vec<u8> },
    /// Ajoute une action à une commande MIDI existante (sans passer par l'apprentissage).
    MidiMapAdd { device: String, kind: MsgKind, channel: u8, number: u8, action: MidiAction },
    KeyMapAdd { key: String, action: MidiAction },
    KeyMapDelete { id: u32 },
    /// Touche du clavier appuyée ou relâchée dans l'interface.
    KeyPress { key: String, down: bool },
    /// Master d'un groupe (0..255, 255 = sans effet).
    GroupMaster { group: u32, v: u8 },
    /// Même valeur sur plusieurs canaux bruts (0..511).
    SetList { chs: Vec<usize>, v: u8 },
    /// Dimmer d'un groupe : canal dimmer des fixtures (couche brute) ; pour celles qui n'en ont
    /// pas (barres LED…), niveau de leurs couleurs.
    GroupDimmer { group: u32, v: u8 },
    /// Remplace le plateau 3D.
    StageSet { stage: crate::stage::Stage },
    /// Bouton rapide : marche / arrêt (on absent : bascule).
    Quick { kind: QuickKind, on: Option<bool> },
    /// Réglages d'un bouton rapide (groupes, maintenu / bascule, fréquence…).
    QuickSet { kind: QuickKind, button: QuickButton },
    /// Réglages de la sortie Art-Net (enregistrés dans data/artnet.json).
    ArtNetSet { config: ArtNetConfig },
    /// Recherche des nœuds Art-Net du réseau (ArtPoll).
    ArtNetPoll,
    /// Nouvelle timeline (choisie aussitôt) ; renvoie les timelines.
    TimelineCreate { name: Option<String> },
    TimelineUpdate { id: u32, patch: TimelinePatch },
    TimelineDelete { id: u32 },
    /// Timeline à jouer (charge sa musique) ; None = aucune.
    TimelineSelect { id: Option<u32> },
    /// Ajoute (id 0) ou modifie un clip.
    ClipSave { timeline: u32, clip: Clip },
    ClipDelete { timeline: u32, ids: Vec<u32> },
    /// Lecture de la timeline choisie.
    TlPlay,
    TlPause,
    TlToggle,
    /// Arrêt : retour au début, la timeline ne joue plus sur la sortie.
    TlStop,
    /// Va à la date `at` (secondes) ; à l'arrêt, la sortie montre la timeline à cette date.
    TlSeek { at: f64 },
    /// Enregistrement live : pendant la lecture, les playbacks et boutons rapides joués deviennent des clips.
    TlRecord { on: bool },
    /// Volume de la musique (0..1,5).
    TlVolume { v: f32 },
    /// Enregistre l'enchaînement (liste, pause, automatique ou non).
    SetlistSave { setlist: Setlist },
    /// Joue l'enchaînement à partir du morceau `index` (défaut : le premier).
    SetlistPlay { index: Option<usize> },
    /// Morceau suivant / précédent de l'enchaînement, lancé aussitôt.
    SetlistNext,
    SetlistPrev,
    /// Mode spectacle : interdit toute modification par les assistants IA (MCP).
    AiLock { on: bool },
    /// Reset : arrête tout (playbacks, programmer, effets live, boutons rapides, timeline et
    /// enchaînement, faders bruts, masters de groupe, blackout) puis joue la scène de départ.
    /// Les machines à fumée continuent.
    Reset,
    /// Scène (ou chaser) jouée par le Reset (None : noir).
    StartTarget { target: Option<Target> },
    /// Applique un preset aux fixtures sélectionnées (dans le programmer).
    PresetApply { id: u32 },
    /// Enregistre un preset (id None : nouveau ; sinon complète l'existant et met à jour les
    /// scènes qui l'utilisent) depuis le programmer : valeurs de la famille `kind` des fixtures
    /// sélectionnées (toutes celles du programmer si rien n'est sélectionné).
    PresetRecord { id: Option<u32>, name: Option<String>, kind: PresetKind },
    PresetRename { id: u32, name: String },
    /// Supprime un preset (les scènes gardent leurs valeurs).
    PresetDelete { id: u32 },
    /// Son en direct : entrée audio, suivi du tempo, sensibilité (data/sound.json).
    SoundSet { config: crate::sound::SoundConfig },
    /// Relit la liste des entrées audio du système (panneau « Son en direct »).
    SoundScan,
    /// Crée (id None) ou remplace une liste de cues.
    CueListSave {
        id: Option<u32>,
        name: String,
        cues: Vec<show::Cue>,
        #[serde(default)]
        tracking: bool,
        #[serde(default)]
        wrap: bool,
        #[serde(default)]
        folder: Option<String>,
    },
    CueListDelete { id: u32 },
    /// GO d'une liste de cues sur son emplacement : cue suivante (cue None) ou cue donnée.
    CueGo { slot: usize, cue: Option<usize> },
    /// Cue précédente.
    CueBack { slot: usize },
}

/// État de lecture de la timeline, pour l'interface.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Transport {
    pub current: Option<u32>,
    pub playing: bool,
    /// La timeline agit sur la sortie (lecture, ou arrêt sur image après une recherche).
    pub active: bool,
    pub pos: f64,
    /// Durée de la musique chargée (si connue).
    pub music: Option<f64>,
    pub recording: bool,
    /// Musique chargée (nom de fichier) et erreur audio éventuelle.
    pub audio: Option<String>,
    pub error: Option<String>,
    /// Enchaînement en cours : position dans la liste (None : timeline jouée seule).
    pub setlist: Option<usize>,
    /// Pause entre deux morceaux : secondes avant le suivant.
    pub next_in: Option<f64>,
}

/// Clip en cours d'enregistrement : clé (emplacement de playback ou bouton rapide).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RecKey {
    Slot(usize),
    Quick(QuickKind),
}

/// État de lecture des timelines (non enregistré dans le projet). Pendant la lecture, `pos` suit
/// l'horloge du lecteur audio (voir `timeline_tick`), ce qui garde la lumière calée sur la musique.
#[derive(Default)]
struct TlState {
    /// Timeline choisie (identifiant dans `show.timelines`).
    current: Option<u32>,
    /// La timeline agit sur la sortie (lecture, ou arrêt sur image après une recherche).
    active: bool,
    playing: bool,
    /// Enregistrement live demandé (effectif seulement pendant la lecture).
    recording: bool,
    /// Position de lecture (secondes).
    pos: f64,
    /// Clips ouverts par l'enregistrement : clé → (id du clip, niveau maximal atteint).
    rec: HashMap<RecKey, (u32, f32)>,
    /// Clips enregistrés modifiés (à diffuser / sauvegarder).
    rec_changed: bool,
    /// Un clip enregistré vient d'être refermé (sauvegarde du projet à faire).
    rec_finished: bool,
    /// Dernier `Transport` diffusé et sa date (pour ne renvoyer qu'en cas de changement / ~10 Hz).
    sent: Option<Transport>,
    sent_at: Option<Instant>,
    /// Dernière diffusion des timelines pendant l'enregistrement (limitée en fréquence).
    rec_sent_at: Option<Instant>,
    /// Enchaînement en cours : position dans la liste, et départ programmé du morceau suivant.
    set_pos: Option<usize>,
    next_at: Option<Instant>,
}

/// État de la sortie DMX USB (interface, cadence réelle, erreur), affiché par l'interface.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct OutputStatus {
    pub connected: bool,
    pub device: String,
    pub fps: f32,
    pub error: Option<String>,
}

/// État complet de la console, protégé par le `Mutex` de l'`Engine`.
/// Deux familles de données :
/// - `show` : le projet (patch, groupes, scènes, chasers, playbacks, timelines, MIDI, plateau…),
///   enregistré sur disque ; toute modification passe `dirty` à vrai et déclenche la sauvegarde
///   automatique ;
/// - l'état « live » non enregistré : couche brute, programmer, playbacks en cours, effets,
///   boutons rapides, masters de groupe, lecture de timeline…
/// `resolved`, `addr_map` et `id_map` sont des caches recalculés par `rebuild` à chaque
/// changement du patch.
struct State {
    /// Couche « canaux bruts » (faders de la vue Canaux), adresses absolues tous univers.
    raw: [u8; CHANNELS],
    /// Grand master (0..255).
    master: u8,
    blackout: bool,
    output: OutputStatus,
    /// Réglages Art-Net (data/artnet.json, communs à tous les projets) et état de la sortie.
    artnet: ArtNetConfig,
    artnet_status: ArtNetStatus,
    /// Projet courant.
    show: Show,
    /// Fixtures du patch résolues avec la bibliothèque (canaux, adresses absolues, attributs),
    /// dans le même ordre que `show.fixtures`.
    resolved: Vec<Resolved>,
    selection: Vec<u32>,
    programmer: Programmer,
    /// Presets appliqués dans le programmer : fixture → famille → preset. Vérifiés par
    /// comparaison des valeurs (`valid_refs`) : une retouche à la main rompt le lien.
    prog_refs: BTreeMap<u32, BTreeMap<PresetKind, u32>>,
    /// Pour chaque adresse : (index dans `resolved`, position du canal dans la fixture).
    addr_map: Vec<Option<(usize, usize)>>,
    /// Identifiant de fixture → index dans `resolved`.
    id_map: HashMap<u32, usize>,
    /// Moteur des playbacks (niveaux, fondus, pas des chasers).
    pb: Playbacks,
    /// Dernier état des playbacks diffusé (pour n'envoyer `PlaybackState` qu'en cas de changement).
    pb_sent: Vec<PbState>,
    /// Effets live (et tempo partagé).
    fx: FxEngine,
    /// Réglages temporaires des effets d'une scène jouée par un playback (copie modifiée de
    /// `scene.effects`) ; oubliés quand la scène s'éteint, sauf « enregistrer dans la scène ».
    scene_fx: HashMap<u32, SceneFxEdit>,
    /// Dernier état diffusé par `SceneFx` (n'envoyer qu'en cas de changement).
    scene_fx_sent: Vec<SceneFxView>,
    /// Dernier numéro de temps diffusé (événement `Beat`).
    beat_sent: u64,
    /// Dernier tempo annoncé aux interfaces.
    bpm_sent: f32,
    /// Action en attente d'apprentissage MIDI / clavier.
    midi_learn: Option<MidiAction>,
    /// Page MIDI : décale les index de playbacks des mappings (page × lignes × colonnes).
    midi_page: usize,
    /// Dernière valeur envoyée ou reçue par mapping (pas de renvoi inutile, pas d'écho).
    midi_fb: HashMap<u32, u8>,
    /// Messages de retour à envoyer (périphérique, octets), vidés par le thread MIDI (`take_midi_feedback`).
    midi_queue: Vec<(String, Vec<u8>)>,
    /// Contrôleurs MIDI détectés (entrées, sorties).
    midi_inputs: Vec<String>,
    midi_outputs: Vec<String>,
    /// Masters de groupe (absents = 100 %), non enregistrés dans le projet.
    group_masters: BTreeMap<u32, u8>,
    /// Aperçu de limite de zone (fixtures, position brute pan/tilt).
    zone_preview: Option<(Vec<u32>, [f32; 2])>,
    /// Boutons rapides actifs (non enregistrés).
    quick_on: Vec<QuickKind>,
    /// Playbacks en attente de lancement groupé (`PlaybackArmedGo`). Non enregistré.
    armed: Vec<usize>,
    /// Relâchement du Blinder : début de son fondu de sortie (None : pas de fondu en cours).
    blinder_off: Option<Instant>,
    /// Dimmer virtuel des fixtures sans canal dimmer (fixture → 0..255), réglé par le dimmer de
    /// groupe ; absent = 100 %. Non enregistré.
    vdim: HashMap<u32, u8>,
    /// Fixtures dont le dimmer de groupe MIDI est à 0 : tenues éteintes (scènes et effets compris)
    /// jusqu'à ce que le fader remonte ou qu'une scène qui les allume soit lancée
    /// (`scene_takes_over`). Le programmer, lui, ne garde pas de valeur. Non enregistré.
    dim_zero: std::collections::HashSet<u32>,
    /// Machines à fumée en marche ; dernier état diffusé. Non enregistré.
    atmos: HashMap<u32, AtmosRun>,
    atmos_sent: Vec<AtmosView>,
    /// Origine des temps du strobe.
    t0: Instant,
    /// Lecture des shows timecodés.
    tl: TlState,
    /// Dernier calcul avant master (rempli par `render`).
    pre: Vec<u8>,
    /// Derniers niveaux publiés (après / avant master) et date : `publish_levels` n'envoie
    /// qu'en cas de changement, au plus ~10 fois par seconde.
    levels: Vec<u8>,
    levels_pre: Vec<u8>,
    /// Valeurs des scènes au dernier calcul (`Event::Base`), et dernières envoyées.
    base: Vec<u8>,
    base_sent: Vec<u8>,
    levels_at: Instant,
    /// Nom du projet ouvert (None = sans titre) et modifications non enregistrées.
    project: Option<String>,
    dirty: bool,
    /// Mode spectacle : les assistants IA (MCP) ne peuvent plus rien modifier. Réglé dans
    /// l'interface uniquement ; propre au PC (data/mcp.json), pas au projet.
    ai_lock: bool,
    /// Son en direct : réglages (data/sound.json) et suivi des messages du contrôleur virtuel.
    sound_cfg: crate::sound::SoundConfig,
    sound_track: SoundTrack,
    /// Entrées audio connues (dernière liste demandée par `SoundScan`).
    sound_devices: Vec<String>,
    /// Sorties audio du PC que l'on peut écouter.
    sound_outputs: Vec<String>,
}

/// Suivi du contrôleur virtuel « Son » : dernières valeurs envoyées, événements déjà vus,
/// notes à relâcher, dernière diffusion de l'état.
struct SoundTrack {
    cc: [u8; 4],
    kicks: u64,
    beats: u64,
    note_off: Vec<(u8, Instant)>,
    sent_at: Instant,
    /// Dernière correction du temps des effets sur la musique.
    follow_at: Instant,
}

/// Réglages des assistants IA propres au PC (data/mcp.json).
#[derive(Default, Serialize, Deserialize)]
struct McpFile {
    #[serde(default)]
    locked: bool,
}

/// Le moteur : point d'entrée partagé (`Arc<Engine>`) entre le serveur web, la boucle de sortie
/// DMX, la tâche MIDI et la sortie Art-Net.
///
/// Verrous : `state` (Mutex) protège tout l'état ; `library` (RwLock) la bibliothèque de fixtures,
/// lue à chaque `rebuild` ; le lecteur audio `audio` a son propre verrou interne. Ordre de prise :
/// état puis audio (comme dans `apply`), jamais l'audio tenu en prenant l'état, pour éviter
/// tout interblocage.
pub struct Engine {
    state: Mutex<State>,
    library: RwLock<Library>,
    /// Formes 3D de l'utilisateur (`data/shapes/`). Verrou jamais pris en même temps que `state`.
    shapes: RwLock<Vec<crate::shapes::Shape>>,
    /// Diffusion des événements à tous les clients abonnés (`subscribe`).
    tx: broadcast::Sender<Event>,
    /// Dossier des données (bibliothèque, projets, réglages Art-Net…).
    data_dir: PathBuf,
    /// Nombre de clients abonnés aux trames (visualiseurs 3D ouverts).
    frame_subs: std::sync::atomic::AtomicUsize,
    /// Musique de la timeline.
    audio: crate::audio::Player,
    /// Son en direct (entrée audio analysée), voir `crate::sound`.
    sound: crate::sound::Sound,
}

/// Charge la bibliothèque de fixtures (fichiers QXF…) et journalise les fichiers ignorés.
fn load_library(dir: &Path) -> Library {
    let lib = Library::load(dir);
    tracing::info!("{} fixtures dans la bibliothèque", lib.len());
    if !lib.errors.is_empty() {
        tracing::warn!("{} fichiers de fixtures ignorés", lib.errors.len());
        for e in lib.errors.iter().take(10) {
            tracing::warn!("  {e}");
        }
    }
    lib
}

/// Lancement d'une timeline (et Reset) : tout ce qui joue en live passerait par-dessus (playbacks, programmer,
/// effets live, boutons rapides, dimmers de groupe à 0) et la masquerait ; on le relâche. Les effets
/// live sont éteints, pas supprimés. Restent : masters de groupe, grand master, faders bruts (canaux
/// non patchés) et machines à fumée (voir `atmos`).
fn release_live(s: &mut State) -> Vec<Event> {
    let mut evs = Vec::new();
    s.pb.release_all();
    if s.fx.effects.iter().any(|e| e.on) {
        s.fx.all_off(None);
        evs.push(fx_event(s));
    }
    if !s.programmer.is_empty() || !s.dim_zero.is_empty() || !s.vdim.is_empty() {
        s.programmer.clear();
        s.prog_refs.clear();
        s.dim_zero.clear();
        s.vdim.clear();
        evs.push(Event::Programmer { values: Programmer::new() });
    }
    s.blinder_off = None;
    if !s.quick_on.is_empty() {
        s.quick_on.clear();
        evs.push(quick_event(s));
    }
    evs
}

/// Timeline du projet par identifiant (erreur si introuvable).
fn timeline_mut(s: &mut State, id: u32) -> Result<&mut Timeline, String> {
    s.show.timelines.iter_mut().find(|t| t.id == id).ok_or_else(|| "timeline introuvable".to_string())
}

/// Timeline qui agit sur la sortie (choisie, et en lecture ou arrêtée sur une date).
fn live_timeline(st: &State) -> Option<&Timeline> {
    if !st.tl.active {
        return None;
    }
    st.tl.current.and_then(|id| st.show.timelines.iter().find(|t| t.id == id))
}

/// Scènes jouées par les clips de la timeline à la date courante : (scène, niveau).
fn timeline_scenes(st: &State) -> Vec<(u32, f32)> {
    let Some(tl) = live_timeline(st) else { return vec![] };
    let t = st.tl.pos;
    tl.active(t)
        .into_iter()
        .filter_map(|(c, l)| match c.target {
            ClipTarget::Scene(id) => Some((id, l)),
            ClipTarget::Chaser(id) => {
                let ch = st.show.chasers.iter().find(|x| x.id == id)?;
                let (cur, _, _) = crate::timeline::chaser_at(ch, t - c.start, c.id, tl.bpm.unwrap_or(st.fx.bpm))?;
                ch.steps.get(cur).map(|s| (*s, l))
            }
            ClipTarget::Quick(_) => None,
        })
        .collect()
}

/// Bouton rapide actif : appuyé, ou joué par un clip de la timeline.
fn quick_active(st: &State, kind: QuickKind) -> bool {
    st.quick_on.contains(&kind)
        || live_timeline(st).is_some_and(|tl| tl.active(st.tl.pos).iter().any(|(c, _)| c.target == ClipTarget::Quick(kind)))
}

/// Clips de la timeline (scènes, chasers) sur la sortie, comme des playbacks.
fn apply_timeline(st: &State, f: &mut [f32; CHANNELS]) {
    let Some(tl) = live_timeline(st) else { return };
    let t = st.tl.pos;
    let scene = |id: u32| st.show.scenes.iter().find(|s| s.id == id).map(|s| crate::playback::contrib(s, &st.resolved, &st.id_map));
    for (c, l) in tl.active(t) {
        let vals = match c.target {
            ClipTarget::Scene(id) => scene(id),
            ClipTarget::Chaser(id) => st.show.chasers.iter().find(|x| x.id == id).and_then(|ch| {
                let (cur, prev, k) = crate::timeline::chaser_at(ch, t - c.start, c.id, tl.bpm.unwrap_or(st.fx.bpm))?;
                let cur = scene(*ch.steps.get(cur)?)?;
                Some(match prev.and_then(|p| ch.steps.get(p)).and_then(|p| scene(*p)) {
                    Some(prev) => crate::playback::crossfade(prev, cur, k),
                    None => cur,
                })
            }),
            ClipTarget::Quick(_) => None,
        };
        if let Some(vals) = vals {
            crate::playback::merge(f, vals, l);
        }
    }
}

/// Enregistrement live : les playbacks et boutons rapides joués pendant la lecture deviennent
/// des clips (ouverts à l'allumage, refermés à l'extinction).
fn record_timeline(st: &mut State) {
    let recording = st.tl.recording && st.tl.playing;
    let Some(tid) = st.tl.current.filter(|_| recording || !st.tl.rec.is_empty()) else { return };
    let t = (st.tl.pos * 1000.0).round() / 1000.0; // dates au millième de seconde
    // Ce qui joue en ce moment : (clé, cible, niveau, fondus).
    let mut live: Vec<(RecKey, ClipTarget, f32, f64, f64)> = Vec::new();
    if recording {
        let states = st.pb.states();
        for p in &st.show.playbacks {
            let lvl = states.iter().find(|s| s.slot == p.slot).map(|s| s.level).unwrap_or(0.0);
            if lvl > 0.0 {
                let target = match p.target {
                    Target::Scene(id) => ClipTarget::Scene(id),
                    Target::Chaser(id) => ClipTarget::Chaser(id),
                    // Une liste de cues n'a pas d'équivalent en clip : non enregistrée.
                    Target::CueList(_) => continue,
                };
                live.push((RecKey::Slot(p.slot), target, lvl, p.fade_in_ms as f64 / 1000.0, p.fade_out_ms as f64 / 1000.0));
            }
        }
        for k in &st.quick_on {
            live.push((RecKey::Quick(*k), ClipTarget::Quick(*k), 1.0, 0.0, 0.0));
        }
    }
    let Some(tl) = st.show.timelines.iter_mut().find(|x| x.id == tid) else { return };
    // Clips refermés : ce qui ne joue plus (ou fin de l'enregistrement).
    let closed: Vec<RecKey> = st.tl.rec.keys().filter(|k| !live.iter().any(|l| l.0 == **k)).copied().collect();
    for key in closed {
        let (id, max) = st.tl.rec.remove(&key).unwrap();
        if let Some(c) = tl.clips.iter_mut().find(|c| c.id == id) {
            c.len = ((t - c.start) * 1000.0).round().max(50.0) / 1000.0;
            c.level = max.clamp(0.05, 1.0);
            if let RecKey::Slot(slot) = key {
                if let Some(p) = st.show.playbacks.iter().find(|p| p.slot == slot) {
                    c.fade_out = (p.fade_out_ms as f64 / 1000.0).min(c.len - c.fade_in).max(0.0);
                }
            }
        }
        st.tl.rec_changed = true;
        st.tl.rec_finished = true;
    }
    for (key, target, lvl, fade_in, _) in live {
        match st.tl.rec.get_mut(&key) {
            Some((id, max)) => {
                *max = max.max(lvl);
                if let Some(c) = tl.clips.iter_mut().find(|c| c.id == *id) {
                    c.len = (t - c.start).max(0.05);
                }
            }
            None => {
                // Première piste libre à cette date.
                let busy = |lane: u8| tl.clips.iter().any(|c| c.lane == lane && c.start <= t && c.end() > t);
                let lane = (0..crate::timeline::MAX_LANES).find(|l| !busy(*l)).unwrap_or(0);
                let id = tl.save_clip(Clip { id: 0, lane, start: t, len: 0.05, target, fade_in, fade_out: 0.0, level: 1.0 });
                st.tl.rec.insert(key, (id, lvl));
                st.tl.rec_changed = true;
            }
        }
        st.tl.rec_changed = true;
    }
}

/// Recalcule les caches dérivés du patch (`resolved`, `addr_map`, `id_map`) et purge ce qui
/// visait des fixtures disparues ou dont le nombre de canaux a changé (programmer, sélection,
/// playbacks, effets). À appeler après toute modification du patch ou de la bibliothèque.
fn rebuild(st: &mut State, lib: &Library) {
    st.resolved = st.show.fixtures.iter().map(|p| show::resolve(p, lib)).collect();
    atmos::claim(&mut st.show, &mut st.resolved, &mut st.atmos);
    let resolved = &st.resolved;
    st.programmer.retain(|id, v| resolved.iter().any(|r| r.id == *id && r.channels.len() == v.len()));
    let prog = &st.programmer;
    st.prog_refs.retain(|id, _| prog.contains_key(id));
    st.selection.retain(|id| resolved.iter().any(|r| r.id == *id));
    st.addr_map = vec![None; CHANNELS];
    st.id_map.clear();
    for (ri, r) in st.resolved.iter().enumerate() {
        st.id_map.insert(r.id, ri);
        for (pos, c) in r.channels.iter().enumerate() {
            st.addr_map[c.addr] = Some((ri, pos));
        }
    }
    st.pb.retain(&st.show);
    {
        let show = &st.show;
        st.armed.retain(|slot| show.playbacks.iter().any(|p| p.slot == *slot));
    }
    let ids = &st.id_map;
    st.fx.retain_fixtures(|id| ids.contains_key(&id));
}

fn midi_state(st: &State) -> Event {
    Event::MidiState {
        page: st.midi_page,
        learning: st.midi_learn.clone(),
        inputs: st.midi_inputs.clone(),
        outputs: st.midi_outputs.clone(),
    }
}

/// Retour d'état vers les contrôleurs (faders motorisés, LED) : seulement ce qui a changé.
/// Pour chaque mapping du projet (`show.midi.maps`), calcule la valeur MIDI (0..127) qui
/// reflète l'état courant ; un même contrôle physique n'est traité qu'une fois (premier mapping).
/// Les messages sont mis en file dans `midi_queue`, envoyés ensuite par la tâche MIDI.
fn midi_feedback(st: &mut State) {
    let per = st.show.live.rows as usize * st.show.live.cols as usize;
    let pb: HashMap<usize, crate::playback::PbState> = st.pb.states().into_iter().map(|p| (p.slot, p)).collect();
    let fx_of = |cat: FxCategory, slot: u8| st.fx.effects.iter().find(|e| e.category == cat && e.slot == slot);
    let mut out = Vec::new();
    let mut done: Vec<(&str, MsgKind, u8, u8)> = Vec::new();
    for m in st.show.midi.maps.iter().filter(|m| !m.device.is_empty()) {
        let ctl = (m.device.as_str(), m.kind, m.channel, m.number);
        if done.contains(&ctl) {
            continue;
        }
        let slot = |i: usize| st.midi_page * per + i;
        let v: Option<u8> = match &m.action {
            MidiAction::PlaybackLevel { index } => Some(pb.get(&slot(*index)).map(|p| (p.level * 127.0).round() as u8).unwrap_or(0)),
            MidiAction::PlaybackGo { index } => Some(if pb.get(&slot(*index)).is_some_and(|p| p.on) { 127 } else { 0 }),
            MidiAction::PlaybackFlash { index } => Some(if pb.get(&slot(*index)).is_some_and(|p| p.flash) { 127 } else { 0 }),
            MidiAction::Master => Some(st.master / 2),
            MidiAction::Blackout => Some(if st.blackout { 127 } else { 0 }),
            MidiAction::FxToggle { category, slot } => Some(if fx_of(*category, *slot).is_some_and(|e| e.on) { 127 } else { 0 }),
            MidiAction::FxLevel { category, slot } => Some(fx_of(*category, *slot).map(|e| (e.params.level * 127.0).round() as u8).unwrap_or(0)),
            MidiAction::TargetGo { target } => Some(
                if st.show.playbacks.iter().find(|p| p.target == *target).and_then(|p| pb.get(&p.slot)).is_some_and(|p| p.on) { 127 } else { 0 },
            ),
            MidiAction::DmxChannels { channels } => {
                channels.first().filter(|c| (1..=CHANNELS as u16).contains(c)).map(|c| st.raw[*c as usize - 1] / 2)
            }
            MidiAction::GroupDimmer { group } => group_dimmer_level(st, *group)
                .map(|v| v / 2)
                .or_else(|| dimmerless(st, *group).first().map(|id| st.vdim.get(id).copied().unwrap_or(255) / 2)),
            MidiAction::GroupMaster { group } => Some(st.group_masters.get(group).copied().unwrap_or(255) / 2),
            MidiAction::Quick { kind } => Some(if st.quick_on.contains(kind) { 127 } else { 0 }),
            // Voyant allumé tant qu'il y a quelque chose à lancer.
            MidiAction::ArmedGo => Some(if st.armed.is_empty() { 0 } else { 127 }),
            MidiAction::TimelinePlay => Some(if st.tl.playing { 127 } else { 0 }),
            MidiAction::AtmosRun => Some(if st.atmos.values().any(|r| r.on) { 127 } else { 0 }),
            MidiAction::AtmosJet => Some(if st.atmos_sent.iter().any(|a| a.jet) { 127 } else { 0 }),
            _ => None,
        };
        if let Some(v) = v {
            done.push(ctl);
            if st.midi_fb.get(&m.id) != Some(&v) {
                out.push((m.id, m.device.clone(), midimap::encode(m.kind, m.channel, m.number, v), v));
            }
        }
    }
    for (id, dev, bytes, v) in out {
        st.midi_fb.insert(id, v);
        st.midi_queue.push((dev, bytes));
    }
}

fn fx_event(st: &State) -> Event {
    Event::Fx { effects: st.fx.effects.clone(), bpm: st.fx.bpm }
}

fn project_event(st: &State) -> Event {
    Event::Project { name: st.project.clone(), dirty: st.dirty }
}

fn patch_event(st: &State) -> Event {
    Event::Patch {
        fixtures: st.show.fixtures.iter().zip(&st.resolved).map(|(p, r)| show::view(p, r)).collect(),
    }
}

/// Effets d'une scène jouée par les playbacks, tels qu'ils sortent (réglages temporaires compris).
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SceneFxView {
    pub scene: u32,
    pub name: String,
    /// Niveau du playback (0..1, arrondi au centième).
    pub level: f32,
    /// Réglages modifiés depuis l'allumage (pas encore enregistrés dans la scène).
    pub adjusted: bool,
    pub effects: Vec<FxSpec>,
}

impl PartialEq for FxSpec {
    fn eq(&self, o: &Self) -> bool {
        // Comparaison pour la diffusion « si changement » : la sérialisation suffit.
        serde_json::to_string(self).ok() == serde_json::to_string(o).ok()
    }
}

/// Effets d'une scène modifiés pendant qu'elle joue.
#[derive(Clone, Debug)]
struct SceneFxEdit {
    /// Catégorie et fixtures des effets de la scène au moment de la modification : si elles ont
    /// changé, la scène a été réenregistrée et la modification est caduque.
    base: Vec<(FxCategory, Vec<u32>)>,
    effects: Vec<FxSpec>,
}

impl SceneFxEdit {
    fn new(effects: &[FxSpec]) -> Self {
        SceneFxEdit {
            base: effects.iter().map(|e| (e.shape.category(), e.fixtures.clone())).collect(),
            effects: effects.to_vec(),
        }
    }

    fn matches(&self, effects: &[FxSpec]) -> bool {
        self.base.len() == effects.len()
            && self.base.iter().zip(effects).all(|((cat, ids), e)| *cat == e.shape.category() && *ids == e.fixtures)
    }
}

/// Modification en cours des effets d'une scène, créée au premier réglage (ou si elle est caduque).
fn scene_fx_edit(st: &mut State, scene: u32) -> Result<&mut SceneFxEdit, String> {
    let sc = st.show.scenes.iter().find(|x| x.id == scene).ok_or("scène introuvable")?;
    if scene_override(st, sc).is_none() {
        let edit = SceneFxEdit::new(&sc.effects);
        st.scene_fx.insert(scene, edit);
    }
    Ok(st.scene_fx.get_mut(&scene).expect("insérée ci-dessus"))
}

/// Scènes des playbacks actifs, avec les effets réellement joués (liste vide : scène sans effet,
/// à laquelle on peut en ajouter).
fn scene_fx_views(st: &State) -> Vec<SceneFxView> {
    st.pb
        .active_scenes(&st.show)
        .into_iter()
        .filter_map(|(sid, lvl)| {
            let scene = st.show.scenes.iter().find(|s| s.id == sid)?;
            let over = scene_override(st, scene);
            let effects = over.cloned().unwrap_or_else(|| scene.effects.clone());
            Some(SceneFxView {
                scene: sid,
                name: scene.name.clone(),
                level: (lvl * 100.0).round() / 100.0,
                adjusted: over.is_some(),
                effects,
            })
        })
        .collect()
}

/// Réglages temporaires d'une scène, s'ils correspondent encore à ses effets (mêmes effets sur les
/// mêmes fixtures) : une scène réenregistrée entre-temps les rend caducs.
fn scene_override<'a>(st: &'a State, scene: &Scene) -> Option<&'a Vec<FxSpec>> {
    st.scene_fx.get(&scene.id).filter(|v| v.matches(&scene.effects)).map(|v| &v.effects)
}

/// Effets d'une scène à jouer : réglages temporaires s'il y en a, sinon ceux de la scène.
fn scene_effects<'a>(st: &'a State, scene: &'a Scene) -> &'a [FxSpec] {
    scene_override(st, scene).map(|v| v.as_slice()).unwrap_or(&scene.effects)
}

/// Contenu d'une scène en cours augmenté de ce qui joue par-dessus, pour que la scène réenregistrée
/// donne la même image : (valeurs, effets, presets).
/// - Programmer : ses valeurs remplacent celles de la scène ; un effet de la scène qu'il masque
///   entièrement sur une fixture (pan et tilt, couleurs) n'agit plus sur elle.
/// - Dimmers de groupe : une fixture tenue à 0 est enregistrée éteinte ; un effet Beam prend le
///   niveau du dimmer qui le plafonne.
/// - Effets live allumés : ils remplacent les effets de même catégorie sur leurs fixtures.
fn captured_scene(st: &State, scene: &Scene) -> Result<(Programmer, Vec<FxSpec>, BTreeMap<u32, Vec<u32>>), String> {
    let mut values = scene.values.clone();
    let mut effects = scene_effects(st, scene).to_vec();
    let mut live: Vec<FxSpec> = st.fx.effects.iter().filter(|e| e.on).map(|e| e.spec()).collect();
    let drop_from = |list: &mut Vec<FxSpec>, id: u32, cats: &[FxCategory]| {
        for e in list.iter_mut().filter(|e| cats.contains(&e.shape.category())) {
            e.fixtures.retain(|f| *f != id);
        }
    };
    for r in &st.resolved {
        let n = r.channels.len();
        let has_dimmer = r.channels.iter().any(|c| c.attr == Attr::Dimmer);
        let prog = st.programmer.get(&r.id);
        let held = |pos: usize| prog.and_then(|v| v.get(pos).copied().flatten()).is_some();
        if prog.is_some() {
            let all_held = |ps: Vec<usize>| !ps.is_empty() && ps.into_iter().all(held);
            let of = |f: &dyn Fn(&show::ResolvedChannel) -> bool| (0..n).filter(|p| f(&r.channels[*p])).collect::<Vec<_>>();
            if all_held(of(&|c| matches!(c.attr, Attr::Pan | Attr::Tilt) && !c.fine)) {
                drop_from(&mut effects, r.id, &[FxCategory::Move]);
            }
            if all_held(color_targets(r, 255, 255, 255).into_iter().map(|(p, _)| p).collect()) {
                drop_from(&mut effects, r.id, &[FxCategory::Color]);
            }
            if !has_dimmer && all_held(of(&|c| c.master)) {
                drop_from(&mut effects, r.id, &[FxCategory::Beam]);
            }
            let e = values.entry(r.id).or_insert_with(|| vec![None; n]);
            e.resize(n, None);
            for (pos, v) in prog.into_iter().flatten().enumerate().filter(|(_, v)| v.is_some()) {
                e[pos] = *v;
            }
        }
        if st.dim_zero.contains(&r.id) && !(0..n).any(|p| r.channels[p].attr == Attr::Dimmer && held(p)) {
            let e = values.entry(r.id).or_insert_with(|| vec![None; n]);
            e.resize(n, None);
            for pos in (0..n).filter(|p| r.channels[*p].attr == Attr::Dimmer) {
                e[pos] = Some(0);
            }
            drop_from(&mut effects, r.id, &[FxCategory::Beam]);
            drop_from(&mut live, r.id, &[FxCategory::Beam]);
        }
        if let Some(&k) = st.vdim.get(&r.id) {
            for (_, v) in r.channels.iter().zip(values.get_mut(&r.id).into_iter().flatten()).filter(|(c, _)| c.master) {
                *v = v.map(|x| (x as u32 * k as u32 / 255) as u8);
            }
            if k == 0 {
                drop_from(&mut effects, r.id, &[FxCategory::Beam, FxCategory::Color]);
                drop_from(&mut live, r.id, &[FxCategory::Beam, FxCategory::Color]);
            }
        }
    }
    for l in &live {
        for id in &l.fixtures {
            drop_from(&mut effects, *id, &[l.shape.category()]);
        }
    }
    effects.extend(live);
    effects.retain(|e| !e.fixtures.is_empty());
    for e in effects.iter_mut().filter(|e| e.shape.category() == FxCategory::Beam) {
        let cap = |id: &u32| {
            let r = &st.resolved[*st.id_map.get(id)?];
            let pos = r.channels.iter().position(|c| c.attr == Attr::Dimmer && !c.fine)?;
            Some(dim_limit(st, r, pos))
        };
        e.params.level *= e.fixtures.iter().map(|id| cap(id).unwrap_or(1.0)).fold(0.0, f32::max);
    }
    for cat in [FxCategory::Move, FxCategory::Beam, FxCategory::Color] {
        if effects.iter().filter(|e| e.shape.category() == cat).count() > 4 {
            return Err("trop d'effets : 4 au plus par catégorie dans une scène (éteignez-en un)".into());
        }
    }
    // Presets de la scène et du programmer encore intacts dans le résultat.
    let mut refs: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (fid, vals) in &values {
        let known = scene.refs.get(fid).into_iter().flatten().chain(st.prog_refs.get(fid).into_iter().flat_map(|k| k.values()));
        for pid in known {
            let Some(p) = st.show.presets.iter().find(|p| p.id == *pid) else { continue };
            let intact = st
                .show
                .preset_values(p, *fid)
                .is_some_and(|pv| pv.len() == vals.len() && pv.iter().zip(vals).all(|(a, b)| a.is_none() || a == b));
            let list = refs.entry(*fid).or_default();
            if intact && !list.contains(pid) {
                list.push(*pid);
            }
        }
    }
    refs.retain(|_, l| !l.is_empty());
    Ok((values, effects, refs))
}

/// Tous les événements décrivant le projet : envoyés après ouverture / création d'un projet,
/// où tout peut avoir changé.
fn structure_events(st: &State) -> Vec<Event> {
    vec![
        patch_event(st),
        Event::Universes { count: st.show.universes.0 },
        Event::Groups { groups: st.show.groups.clone() },
        Event::Selection { ids: st.selection.clone() },
        Event::Programmer { values: st.programmer.clone() },
        Event::Scenes { scenes: st.show.scene_summaries() },
        Event::Chasers { chasers: st.show.chasers.clone() },
        Event::Playbacks { playbacks: st.show.playbacks.clone() },
        Event::Live { layout: st.show.live, pages: st.show.live_pages.clone() },
        Event::Folders { folders: st.show.folders.clone() },
        Event::PlaybackState { list: st.pb.states() },
        Event::Armed { slots: st.armed.clone() },
        fx_event(st),
        Event::SceneFx { list: scene_fx_views(st) },
        Event::Stage { stage: st.show.stage.clone() },
        quick_event(st),
        Event::MidiMaps { maps: st.show.midi.maps.clone() },
        Event::KeyMaps { keys: st.show.midi.keys.clone() },
        Event::Timelines { timelines: st.show.timelines.clone() },
        Event::Setlist { setlist: st.show.setlist.clone() },
        Event::StartTarget { target: st.show.start_target },
        Event::Presets { presets: st.show.presets.clone() },
        Event::ProgRefs { refs: valid_refs(st) },
        Event::CueLists { cuelists: st.show.cuelists.clone() },
        Event::Atmos { machines: atmos::views(&st.show, &st.resolved, &st.atmos, Instant::now()) },
    ]
}

/// Valeurs d'une fixture limitées à une famille de paramètres (canaux fins compris).
fn family_values(r: &Resolved, vals: &[Option<u8>], kind: PresetKind) -> Vec<Option<u8>> {
    r.channels.iter().enumerate().map(|(p, c)| if PresetKind::of(c.attr) == Some(kind) { vals.get(p).copied().flatten() } else { None }).collect()
}

/// Presets du programmer encore intacts (valeurs identiques à celles du preset).
fn valid_refs(st: &State) -> BTreeMap<u32, Vec<u32>> {
    let mut out = BTreeMap::new();
    for (fid, kinds) in &st.prog_refs {
        let Some(vals) = st.programmer.get(fid) else { continue };
        let ok: Vec<u32> = kinds
            .values()
            .copied()
            .filter(|pid| {
                let Some(p) = st.show.presets.iter().find(|p| p.id == *pid) else { return false };
                st.show.preset_values(p, *fid).is_some_and(|pv| pv.len() == vals.len() && pv.iter().zip(vals).all(|(a, b)| a.is_none() || a == b))
            })
            .collect();
        if !ok.is_empty() {
            out.insert(*fid, ok);
        }
    }
    out
}

fn quick_event(st: &State) -> Event {
    Event::Quick { config: st.show.quick.clone(), active: st.quick_on.clone() }
}

/// Écrit une valeur dans le programmer (crée l'entrée de la fixture au besoin).
fn prog_set(programmer: &mut Programmer, r: &Resolved, pos: usize, v: u8) {
    let e = programmer.entry(r.id).or_insert_with(|| vec![None; r.channels.len()]);
    if let Some(slot) = e.get_mut(pos) {
        *slot = Some(v);
    }
}

/// Couleur « #rrggbb » (capacités des roues de couleurs) → composantes.
fn hex_rgb(s: &str) -> Option<(i32, i32, i32)> {
    let s = s.strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let p = |i: usize| i32::from_str_radix(&s[i..i + 2], 16).ok();
    Some((p(0)?, p(2)?, p(4)?))
}

/// Règle un attribut (pan, tilt, dimmer…) des fixtures sélectionnées dans le programmer ;
/// la valeur 0..1 est convertie en 16 bits : octet haut sur le canal grossier, bas sur le fin.
fn prog_attr(st: &mut State, attr: Attr, v: f64) {
    let v16 = (v.clamp(0.0, 1.0) * 65535.0).round() as u16;
    for r in st.resolved.iter().filter(|r| st.selection.contains(&r.id)) {
        for (pos, c) in r.channels.iter().enumerate() {
            if c.attr == attr {
                let val = if c.fine { (v16 & 0xff) as u8 } else { (v16 >> 8) as u8 };
                prog_set(&mut st.programmer, r, pos, val);
            }
        }
    }
}

/// Décalage fin du pan ou du tilt, en degrés, depuis la position actuelle de chaque fixture.
/// L'angle demandé est converti selon la course de la fixture et sa zone ; sans canal fin, le plus
/// petit pas possible (un cran DMX) s'applique. La butée arrête la fixture.
fn prog_nudge(st: &mut State, attr: Attr, deg: f64) -> Result<(), String> {
    if !matches!(attr, Attr::Pan | Attr::Tilt) || !deg.is_finite() {
        return Err("réglage fin : pan ou tilt seulement".into());
    }
    for r in st.resolved.iter().filter(|r| st.selection.contains(&r.id)) {
        let find = |fine: bool| r.channels.iter().position(|c| c.attr == attr && c.fine == fine);
        let Some(coarse) = find(false) else { continue };
        let fine = find(true);
        let now = |pos: usize| {
            let prog = st.programmer.get(&r.id).and_then(|v| v.get(pos).copied().flatten());
            prog.unwrap_or(st.base[r.channels[pos].addr]) as i32
        };
        let (max, zone) = match attr {
            Attr::Pan => (r.def.as_ref().and_then(|d| d.pan_max).filter(|m| *m > 0.0).unwrap_or(540.0), r.pan_range),
            _ => (r.def.as_ref().and_then(|d| d.tilt_max).filter(|m| *m > 0.0).unwrap_or(270.0), r.tilt_range),
        };
        let width = zone.map_or(1.0, |[lo, hi]| (hi - lo).max(0.001));
        let raw = deg / (max as f64 * width as f64) * 65535.0;
        let unit = if fine.is_some() { 1.0 } else { 256.0 };
        let steps = (raw.abs() / unit).round().max(1.0) * unit * if raw < 0.0 { -1.0 } else { 1.0 };
        let v = now(coarse) * 256 + fine.map_or(0, now) + if deg == 0.0 { 0 } else { steps as i32 };
        let v = v.clamp(0, 65535);
        prog_set(&mut st.programmer, r, coarse, (v >> 8) as u8);
        if let Some(f) = fine {
            prog_set(&mut st.programmer, r, f, (v & 0xff) as u8);
        }
    }
    Ok(())
}

/// Emplacement du Live qui joue cette cible ; absente, elle est placée sur le premier libre
/// (`true` : le projet a changé).
fn target_slot(s: &mut State, target: Target) -> Result<(usize, bool), String> {
    let on = |p: &&crate::show::Playback| p.target == target;
    // Présente plusieurs fois : de préférence celle qui joue déjà.
    if let Some(p) = s.show.playbacks.iter().filter(on).find(|p| s.pb.is_on(p.slot)).or(s.show.playbacks.iter().find(on)) {
        return Ok((p.slot, false));
    }
    let per = s.show.live.rows as usize * s.show.live.cols as usize;
    let free = (0..per * crate::show::LIVE_PAGES)
        .find(|i| !s.show.playbacks.iter().any(|p| p.slot == *i))
        .ok_or("plus d'emplacement libre dans le Live")?;
    s.show.playback_assign(free, Some(target), None, None, None)?;
    Ok((free, true))
}

/// Bouton GO d'un emplacement : allume ou éteint ; pour une liste de cues, cue suivante.
fn playback_go(s: &mut State, slot: usize, evs: &mut Vec<Event>) {
    let Some(p) = s.show.playbacks.iter().find(|p| p.slot == slot) else { return };
    if matches!(p.target, Target::CueList(_)) {
        // GO d'une liste de cues : cue suivante (ou première, si éteinte).
        s.pb.cue_go(&s.show, slot, None, Instant::now());
    } else {
        s.pb.toggle(p, Instant::now());
    }
    if s.pb.is_on(slot) {
        // Lancé à la main : plus en attente.
        if s.armed.contains(&slot) {
            s.armed.retain(|x| *x != slot);
            evs.push(Event::Armed { slots: s.armed.clone() });
        }
        if scene_takes_over(s, slot) {
            evs.push(Event::Programmer { values: s.programmer.clone() });
        }
    }
}

/// Réglages et périphériques de « Son en direct ».
fn sound_event(s: &State) -> Event {
    Event::SoundConfig { config: s.sound_cfg.clone(), devices: s.sound_devices.clone(), outputs: s.sound_outputs.clone() }
}

/// Valeurs de canaux (position, valeur) pour obtenir une couleur RGB sur une fixture,
/// selon ses moyens : RGB(W), CMY ou roue de couleurs (emplacement le plus proche).
fn color_targets(r: &Resolved, r8: u8, g8: u8, b8: u8) -> Vec<(usize, u8)> {
    color_targets_in(r, None, r8, g8, b8)
}

/// Comme `color_targets`, limité aux canaux `only` (positions) : une tête d'une barre LED.
pub(crate) fn color_targets_in(r: &Resolved, only: Option<&[usize]>, r8: u8, g8: u8, b8: u8) -> Vec<(usize, u8)> {
    use Attr::*;
    let inside = |pos: usize| only.is_none_or(|o| o.contains(&pos));
    let has = |a: Attr| r.channels.iter().enumerate().any(|(p, c)| c.attr == a && !c.fine && inside(p));
    // Ambre (teinte 255, 170, 0, à toute intensité) : la vraie LED ambre si la fixture en a une,
    // les autres émetteurs éteints. Sinon, mélange RGB ou roue comme toute couleur.
    if has(Amber) && r8 > 0 && b8 == 0 && (g8 as i32 - (r8 as i32 * 170 + 127) / 255).abs() <= 2 {
        const EMITTERS: [Attr; 10] = [Red, Green, Blue, White, WarmWhite, ColdWhite, Amber, Uv, Lime, Indigo];
        return r
            .channels
            .iter()
            .enumerate()
            .filter(|(p, c)| inside(*p) && EMITTERS.contains(&c.attr))
            .map(|(p, c)| (p, if c.attr == Amber && !c.fine { r8 } else { 0 }))
            .collect();
    }
    let mut vals: Vec<(Attr, u8)> = Vec::new();
    if has(Red) && has(Green) && has(Blue) {
        let (mut rr, mut gg, mut bb) = (r8, g8, b8);
        if has(White) {
            let w = rr.min(gg).min(bb);
            vals.push((White, w));
            rr -= w;
            gg -= w;
            bb -= w;
        }
        vals.extend([(Red, rr), (Green, gg), (Blue, bb)]);
        for a in [Amber, Uv, Lime, Indigo, WarmWhite, ColdWhite] {
            vals.push((a, 0));
        }
    } else if has(Cyan) && has(Magenta) && has(Yellow) {
        vals.extend([(Cyan, 255 - r8), (Magenta, 255 - g8), (Yellow, 255 - b8)]);
    } else {
        let mut out = Vec::new();
        for (pos, c) in r.channels.iter().enumerate() {
            if c.attr != ColorWheel || c.fine || !inside(pos) {
                continue;
            }
            let best = r
                .capabilities(pos)
                .iter()
                .filter_map(|cap| hex_rgb(cap.color.as_deref()?).map(|rgb| (cap, rgb)))
                .min_by_key(|(_, (cr, cg, cb))| {
                    (cr - r8 as i32).pow(2) + (cg - g8 as i32).pow(2) + (cb - b8 as i32).pow(2)
                });
            if let Some((cap, _)) = best {
                out.push((pos, ((cap.min as u16 + cap.max as u16) / 2) as u8));
            }
        }
        return out;
    }
    r.channels
        .iter()
        .enumerate()
        .filter(|(pos, _)| inside(*pos))
        .filter_map(|(pos, c)| vals.iter().find(|(a, _)| *a == c.attr).map(|&(_, v)| (pos, if c.fine { 0 } else { v })))
        .collect()
}

/// Applique une couleur RGB aux fixtures sélectionnées, dans le programmer.
fn prog_color(st: &mut State, r8: u8, g8: u8, b8: u8, heads: Option<&[usize]>) {
    for r in st.resolved.iter().filter(|r| st.selection.contains(&r.id)) {
        let targets = match heads {
            None => color_targets(r, r8, g8, b8),
            Some(_) if r.heads.len() < 2 => continue,
            Some(hs) => hs.iter().filter_map(|k| r.heads.get(*k)).flat_map(|h| color_targets_in(r, Some(h), r8, g8, b8)).collect(),
        };
        for (pos, v) in targets {
            prog_set(&mut st.programmer, r, pos, v);
        }
    }
}

/// Zones d'intervention : la course 0..1 de chaque commande pan/tilt est ramenée dans la zone
/// de la fixture, en dernier, pour que rien (programmer, scène, effet, fader brut) n'en sorte.
fn apply_zones(resolved: &[Resolved], out: &mut [u8; CHANNELS]) {
    for (i, r) in resolved.iter().enumerate() {
        // Adresse partagée : une seule zone s'applique (la première), la course n'est réduite qu'une fois.
        let zone = |r: &Resolved| r.pan_range.is_some() || r.tilt_range.is_some();
        if zone(r) && resolved[..i].iter().any(|o| zone(o) && same_address(o, r)) {
            continue;
        }
        for (attr, range) in [(Attr::Pan, r.pan_range), (Attr::Tilt, r.tilt_range)] {
            let Some([lo, hi]) = range else { continue };
            let Some(c) = r.channels.iter().find(|c| c.attr == attr && !c.fine) else { continue };
            let fine = r.channels.iter().find(|c| c.attr == attr && c.fine);
            let v = (out[c.addr] as u32 * 256 + fine.map(|f| out[f.addr] as u32).unwrap_or(0)) as f32 / 65535.0;
            let m = ((lo + v * (hi - lo)).clamp(0.0, 1.0) * 65535.0).round() as u32;
            out[c.addr] = (m >> 8) as u8;
            if let Some(f) = fine {
                out[f.addr] = (m & 0xff) as u8;
            }
        }
    }
}

/// Écrit directement dans la sortie une valeur 0..1 sur un attribut (16 bits si canal fin).
fn write_raw16(r: &Resolved, attr: Attr, v: f32, out: &mut [u8; CHANNELS]) {
    let Some(c) = r.channels.iter().find(|c| c.attr == attr && !c.fine) else { return };
    let m = (v.clamp(0.0, 1.0) * 65535.0).round() as u32;
    out[c.addr] = (m >> 8) as u8;
    if let Some(f) = r.channels.iter().find(|c| c.attr == attr && c.fine) {
        out[f.addr] = (m & 0xff) as u8;
    }
}

/// Une fixture peut-elle recevoir un effet de cette catégorie ?
/// Move : pan ou tilt ; Couleur : mélange RGB ou CMY (pas une simple roue) ; Beam : une intensité.
pub fn fx_eligible(r: &Resolved, cat: FxCategory) -> bool {
    let has = |a: Attr| r.channels.iter().any(|c| c.attr == a && !c.fine);
    match cat {
        FxCategory::Move => has(Attr::Pan) || has(Attr::Tilt),
        FxCategory::Color => {
            (has(Attr::Red) && has(Attr::Green) && has(Attr::Blue))
                || (has(Attr::Cyan) && has(Attr::Magenta) && has(Attr::Yellow))
        }
        FxCategory::Beam => r.channels.iter().any(|c| c.master),
    }
}

/// Écrit une valeur normalisée 0..1 sur un attribut, en 16 bits si un canal fin existe.
/// `use_fine` à false : seul le canal principal est écrit (le canal fin garde sa valeur).
fn write16(r: &Resolved, attr: Attr, v: f32, use_fine: bool, f: &mut [f32; CHANNELS], touched: &mut [bool; CHANNELS]) {
    let coarse = r.channels.iter().find(|c| c.attr == attr && !c.fine);
    let fine = r.channels.iter().find(|c| c.attr == attr && c.fine);
    let Some(c) = coarse else { return };
    let v16 = (v.clamp(0.0, 1.0) * 65535.0).round() as u32;
    if !use_fine {
        f[c.addr] = (v.clamp(0.0, 1.0) * 255.0).round();
        touched[c.addr] = true;
        return;
    }
    f[c.addr] = (v16 >> 8) as f32;
    touched[c.addr] = true;
    if let Some(fc) = fine {
        f[fc.addr] = (v16 & 0xff) as f32;
        touched[fc.addr] = true;
    }
}

/// Lit la valeur 0..1 d'un attribut dans la trame en cours de calcul (canal fin compris).
fn read16(r: &Resolved, attr: Attr, f: &[f32; CHANNELS]) -> Option<f32> {
    let c = r.channels.iter().find(|c| c.attr == attr && !c.fine)?;
    let fine = r.channels.iter().find(|c| c.attr == attr && c.fine).map(|fc| f[fc.addr].round()).unwrap_or(0.0);
    Some((f[c.addr].round() * 256.0 + fine) / 65535.0)
}

/// Applique les effets live sur la trame (après le programmer).
/// Move FX : autour de la position donnée par un playback ou le programmer, sinon autour du centre.
/// `touched` marque les canaux écrits par une couche (ils échappent aux valeurs par défaut) ;
/// `positioned` marque les canaux pan/tilt déjà fixés par une couche inférieure.
/// Les effets s'appliquent dans l'ordre de la liste : un effet plus bas l'emporte sur les mêmes canaux.
fn apply_fx(
    st: &State,
    f: &mut [f32; CHANNELS],
    touched: &mut [bool; CHANNELS],
    positioned: &[bool; CHANNELS],
) {
    let mut layer = FxLayer::new();
    for e in st.fx.effects.iter().filter(|e| e.on) {
        apply_effect(st, e.shape, &e.fixtures, &e.params, e.phase, e.params.level, f, touched, positioned, &mut layer);
    }
    apply_mul(f, &layer.mul);
}

/// Couche d'effets : `mul` = modulation Beam des éléments sans dimmer (appliquée en fin de
/// couche) ; `dim` = canaux dimmer écrits par un effet Beam (déjà bornés par le dimmer du
/// programmer, que le programmer ne doit donc pas réécrire).
struct FxLayer {
    mul: [f32; CHANNELS],
    dim: [bool; CHANNELS],
    /// Crête (0..255) de l'effet Beam sur ces canaux, hors dimmer du programmer.
    top: [f32; CHANNELS],
}

impl FxLayer {
    fn new() -> Self {
        FxLayer { mul: [1.0; CHANNELS], dim: [false; CHANNELS], top: [0.0; CHANNELS] }
    }
}

/// Lancement (ou nouvelle cue) d'un playback : il prend la main sur ce qu'il pilote. Le programmer
/// et les dimmers de groupe lâchent les canaux réglés par la scène ou animés par ses effets ; le
/// reste du programmer est conservé (une scène qui ne fait que bouger des lyres ne les rallume pas,
/// une couleur posée à la main survit à une scène sans couleur). Renvoie vrai si le programmer a changé.
fn scene_takes_over(s: &mut State, slot: usize) -> bool {
    if s.programmer.is_empty() && s.dim_zero.is_empty() && s.vdim.is_empty() {
        return false;
    }
    let Some(p) = s.show.playbacks.iter().find(|p| p.slot == slot) else { return false };
    let ids: Vec<u32> = match p.target {
        Target::Scene(id) => vec![id],
        Target::Chaser(id) => s.show.chasers.iter().find(|c| c.id == id).map(|c| c.steps.clone()).unwrap_or_default(),
        Target::CueList(id) => {
            let step = s.pb.step(slot);
            s.show.cuelists.iter().find(|l| l.id == id).and_then(|l| l.cues.get(step)).map(|c| vec![c.scene]).unwrap_or_default()
        }
    };
    let scenes: Vec<&Scene> = s.show.scenes.iter().filter(|sc| ids.contains(&sc.id)).collect();
    let mut changed = false;
    for r in &s.resolved {
        let mut driven = vec![false; r.channels.len()];
        for sc in &scenes {
            for (d, v) in driven.iter_mut().zip(sc.values.get(&r.id).into_iter().flatten()) {
                *d |= v.is_some();
            }
            for e in scene_effects(s, sc).iter().filter(|e| e.on && e.params.level > 0.0 && e.fixtures.contains(&r.id)) {
                let category = e.shape.category();
                let colors: Vec<usize> = if category == FxCategory::Color {
                    color_targets(r, 255, 255, 255).into_iter().map(|(pos, _)| pos).collect()
                } else {
                    Vec::new()
                };
                for (pos, c) in r.channels.iter().enumerate() {
                    driven[pos] |= match category {
                        FxCategory::Move => matches!(c.attr, Attr::Pan | Attr::Tilt),
                        FxCategory::Beam => c.master,
                        FxCategory::Color => colors.contains(&pos),
                    };
                }
            }
        }
        // Le canal fin suit son canal principal : une valeur 16 bits ne se partage pas.
        for pos in 0..r.channels.len() {
            let c = &r.channels[pos];
            driven[pos] |= c.fine && r.channels.iter().zip(&driven).any(|(o, d)| *d && !o.fine && o.attr == c.attr);
        }
        // Intensité pilotée : le dimmer de la fixture ou, sans dimmer, ses couleurs.
        if r.channels.iter().zip(&driven).any(|(c, d)| *d && c.master) {
            s.dim_zero.remove(&r.id);
            s.vdim.remove(&r.id);
        }
        if let Some(vals) = s.programmer.get_mut(&r.id) {
            for (v, _) in vals.iter_mut().zip(&driven).filter(|(v, d)| **d && v.is_some()) {
                *v = None;
                changed = true;
            }
        }
    }
    s.programmer.retain(|_, e| e.iter().any(|x| x.is_some()));
    changed
}

/// Plafond d'un effet Beam sur un canal dimmer : le dimmer du programmer s'il est tenu (c'est
/// aussi le dimmer de groupe MIDI), 0 si le dimmer de groupe a été baissé à fond, sinon 100 %.
fn dim_limit(st: &State, r: &Resolved, pos: usize) -> f32 {
    if let Some(v) = st.programmer.get(&r.id).and_then(|e| e.get(pos).copied().flatten()) {
        return v as f32 / 255.0;
    }
    if st.dim_zero.contains(&r.id) { 0.0 } else { 1.0 }
}

/// Modulation Beam des éléments sans dimmer (têtes de barre…), appliquée après toute la couche
/// d'effets : un effet Couleur, quel que soit son rang, ne l'écrase pas.
fn apply_mul(f: &mut [f32; CHANNELS], mul: &[f32; CHANNELS]) {
    for (v, m) in f.iter_mut().zip(mul) {
        *v *= m;
    }
}

/// Effets enregistrés dans les scènes des playbacks actifs (dosés par le niveau du playback),
/// synchronisés sur le tempo global.
fn apply_scene_fx(
    st: &State,
    f: &mut [f32; CHANNELS],
    touched: &mut [bool; CHANNELS],
    positioned: &[bool; CHANNELS],
) -> FxLayer {
    let mut layer = FxLayer::new();
    for (sid, lvl) in st.pb.active_scenes(&st.show) {
        let Some(scene) = st.show.scenes.iter().find(|s| s.id == sid) else { continue };
        for spec in scene_effects(st, scene).iter().filter(|s| s.on) {
            let phase = st.fx.beat / spec.params.beats.max(0.125) as f64;
            apply_effect(st, spec.shape, &spec.fixtures, &spec.params, phase, spec.params.level * lvl, f, touched, positioned, &mut layer);
        }
    }
    // Scènes des clips de la timeline : effets calés sur les temps du morceau (s'il a un tempo).
    let tl_beat = live_timeline(st).and_then(|tl| tl.beat_at(st.tl.pos)).unwrap_or(st.fx.beat);
    for (sid, lvl) in timeline_scenes(st) {
        let Some(scene) = st.show.scenes.iter().find(|s| s.id == sid) else { continue };
        for spec in scene.effects.iter().filter(|s| s.on) {
            let phase = tl_beat / spec.params.beats.max(0.125) as f64;
            apply_effect(st, spec.shape, &spec.fixtures, &spec.params, phase, spec.params.level * lvl, f, touched, positioned, &mut layer);
        }
    }
    apply_mul(f, &layer.mul);
    layer
}

/// Élément d'un effet : une fixture, ou une tête (cellule) d'une fixture à têtes multiples
/// pour les effets Beam et Couleur. `num` : numéro FX (celui de la fixture ; les têtes se
/// répartissent entre ce numéro et le suivant).
struct FxElem<'a> {
    r: &'a Resolved,
    head: Option<&'a [usize]>,
    num: Option<f64>,
    /// Rang du groupe de la fixture (ordre « groupe ») ; les têtes se répartissent jusqu'au suivant.
    unit: f64,
}

/// Rang de groupe de chaque fixture de l'effet (ordre « groupe »). Une fixture prend, parmi les
/// groupes qui la contiennent, le plus petit groupe entièrement présent dans l'effet (à défaut le
/// plus petit qui la contient) ; sans groupe, elle forme son propre rang. Les rangs suivent
/// l'ordre d'apparition dans la liste.
fn fx_units(groups: &[show::Group], ids: &[u32]) -> HashMap<u32, usize> {
    let full = |g: &show::Group| g.fixtures.iter().all(|f| ids.contains(f));
    let mut key_of: HashMap<u32, (bool, u32)> = HashMap::new(); // fixture → (groupe ?, clé)
    for id in ids {
        let best = groups
            .iter()
            .filter(|g| g.fixtures.contains(id))
            .min_by_key(|g| (!full(g), g.fixtures.len()))
            .map(|g| (true, g.id))
            .unwrap_or((false, *id));
        key_of.insert(*id, best);
    }
    let mut ranks: Vec<(bool, u32)> = Vec::new();
    let mut out = HashMap::new();
    for id in ids {
        let k = key_of[id];
        let r = ranks.iter().position(|x| *x == k).unwrap_or_else(|| {
            ranks.push(k);
            ranks.len() - 1
        });
        out.insert(*id, r);
    }
    out
}

impl<'a> FxElem<'a> {
    /// Canaux de l'élément : ceux de la tête, ou toute la fixture.
    fn channels(&self) -> impl Iterator<Item = &'a show::ResolvedChannel> + '_ {
        let r = self.r;
        r.channels.iter().enumerate().filter(move |(p, _)| self.head.is_none_or(|h| h.contains(p))).map(|(_, c)| c)
    }
}

/// Éléments d'un effet, dans l'ordre de la liste ; une fixture à têtes compte une fois par tête
/// (Beam, Couleur).
fn fx_elements<'a>(st: &'a State, ids: &[u32], cat: FxCategory, order: fx::FxOrder) -> Vec<FxElem<'a>> {
    let units = if order == fx::FxOrder::Group { fx_units(&st.show.groups, ids) } else { HashMap::new() };
    let mut out: Vec<FxElem> = Vec::new();
    for id in ids {
        let Some(&ri) = st.id_map.get(id) else { continue };
        let r = &st.resolved[ri];
        // Adresse partagée avec un élément déjà pris : même canal, donc un seul pas de l'effet.
        if out.iter().any(|e| same_address(e.r, r)) {
            continue;
        }
        let num = r.fx_pos.map(|v| v as f64);
        let unit = units.get(id).copied().unwrap_or(0) as f64;
        if cat != FxCategory::Move && r.heads.len() > 1 {
            let n = r.heads.len() as f64;
            for (k, h) in r.heads.iter().enumerate() {
                let d = k as f64 / n;
                out.push(FxElem { r, head: Some(h.as_slice()), num: num.map(|v| v + d), unit: unit + d });
            }
        } else {
            out.push(FxElem { r, head: None, num, unit });
        }
    }
    out
}

/// Décalage de chaque élément (0..1) : rang dans la liste, ou numéro FX du patch. Avec les
/// numéros, 1-2-3-4 donnent le même décalage que l'ordre de liste, deux fixtures de même numéro
/// restent en phase et un trou dans la numérotation laisse un vide dans la vague. Les éléments
/// sans numéro passent après les autres, dans l'ordre de la liste.
fn fx_offsets(elems: &[FxElem], order: fx::FxOrder) -> Vec<f64> {
    let n = elems.len();
    if order == fx::FxOrder::Group {
        // Même formule que les numéros : rang de groupe (+ fraction de tête) sur le nombre de rangs.
        if n < 2 {
            return vec![0.0; n];
        }
        let hi = elems.iter().map(|e| e.unit).fold(0.0, f64::max).floor();
        return elems.iter().map(|e| e.unit / (hi + 1.0)).collect();
    }
    if order == fx::FxOrder::List || n < 2 || elems.iter().all(|e| e.num.is_none()) {
        return (0..n).map(|i| if n > 1 { i as f64 / n as f64 } else { 0.0 }).collect();
    }
    let max = elems.iter().filter_map(|e| e.num).fold(f64::MIN, f64::max);
    let mut extra = 0.0;
    let keys: Vec<f64> = elems
        .iter()
        .map(|e| {
            e.num.unwrap_or_else(|| {
                extra += 1.0;
                max + extra
            })
        })
        .collect();
    let (lo, hi) = keys.iter().fold((f64::MAX, f64::MIN), |(a, b), k| (a.min(*k), b.max(*k)));
    keys.iter().map(|k| (k - lo) / (hi - lo + 1.0)).collect()
}

/// Applique un effet (live ou enregistré) : forme, fixtures, réglages, phase et niveau effectif.
/// Principe : l'effet est découpé en éléments (fixtures ou têtes), chacun décalé dans le cycle
/// (`fx_offsets`) pour former une vague ; `fx::phase_at` donne sa position dans la forme.
/// - Move : décalage pan/tilt autour de la position de base (amplitude = size × niveau) ;
/// - Beam : intensité entre (1 − size) et 100 %, écrite sur les dimmers (bornée par `dim_limit`)
///   ou, sans dimmer, en multiplicateur différé (`FxLayer::mul`) ;
/// - Couleur : couleur de la forme, mélangée à la valeur en place selon le niveau.
#[allow(clippy::too_many_arguments)]
fn apply_effect(
    st: &State,
    shape: FxShape,
    ids: &[u32],
    pr: &fx::FxParams,
    phase: f64,
    level: f32,
    f: &mut [f32; CHANNELS],
    touched: &mut [bool; CHANNELS],
    positioned: &[bool; CHANNELS],
    layer: &mut FxLayer,
) {
    if level <= 0.0 {
        return;
    }
    let category = shape.category();
    let elems = fx_elements(st, ids, category, pr.order);
    let fracs = fx_offsets(&elems, pr.order);
    // « 1/2 » : parité du rang de chaque élément dans l'ordre de l'effet (liste, numéro FX ou
    // groupe). Rang dense : des éléments à la même place (homologues en ordre groupe) partagent
    // la même parité.
    let ranks: Vec<usize> = if shape.by_halves() {
        let mut places: Vec<f64> = fracs.clone();
        places.sort_by(f64::total_cmp);
        places.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        fracs.iter().map(|f| places.iter().position(|p| (p - f).abs() < 1e-9).unwrap_or(0)).collect()
    } else {
        Vec::new()
    };
    {
        for (i, (el, frac)) in elems.iter().zip(fracs).enumerate() {
            let r = el.r;
            // Graine des motifs aléatoires : en ordre « groupe », la même pour les éléments
            // homologues de chaque fixture du groupe (même motif partout).
            let i = if shape.by_halves() {
                ranks[i]
            } else if pr.order == fx::FxOrder::Group {
                (el.unit * 1000.0).round() as usize
            } else {
                i
            };
            let (p, cycle) = fx::phase_at(phase, pr, frac);
            match category {
                FxCategory::Move => {
                    let (x, y) = fx::move_xy(shape, p);
                    let amp = pr.size * 0.5 * level;
                    for (attr, d) in [(Attr::Pan, x), (Attr::Tilt, y)] {
                        let Some(c) = r.channels.iter().find(|c| c.attr == attr && !c.fine) else { continue };
                        let base = if positioned[c.addr] { read16(r, attr, f).unwrap_or(0.5) } else { 0.5 };
                        write16(r, attr, base + d * amp, pr.fine, f, touched);
                    }
                }
                FxCategory::Beam => {
                    let w = fx::beam_w(shape, p, i, cycle);
                    let high = level;
                    let k = high * (1.0 - pr.size) + high * pr.size * w;
                    // Tous les dimmers (certaines lyres en ont deux : général et spot) de l'élément.
                    let dimmers: Vec<usize> = (0..r.channels.len())
                        .filter(|p| el.head.is_none_or(|h| h.contains(p)))
                        .filter(|p| r.channels[*p].attr == Attr::Dimmer && !r.channels[*p].fine)
                        .collect();
                    if dimmers.is_empty() {
                        // Sans dimmer (fixture, ou tête d'une barre) : module les couleurs en place.
                        let head = el.head.is_some();
                        for c in el.channels().filter(|c| if head { c.attr.is_intensity() } else { c.master }) {
                            layer.mul[c.addr] *= k;
                        }
                    } else {
                        // Borné par le dimmer du programmer / de groupe : le fader garde la main.
                        for pos in dimmers {
                            let a = r.channels[pos].addr;
                            f[a] = 255.0 * k * dim_limit(st, r, pos);
                            touched[a] = true;
                            layer.dim[a] = true;
                            layer.top[a] = 255.0 * level;
                        }
                    }
                }
                FxCategory::Color => {
                    let [r8, g8, b8] = fx::color_at(shape, p, i, cycle, &pr.colors);
                    for (pos, v) in color_targets_in(r, el.head, r8, g8, b8) {
                        let a = r.channels[pos].addr;
                        f[a] += (v as f32 - f[a]) * level.min(1.0);
                        touched[a] = true;
                    }
                }
            }
        }
    }
}

/// Valeur « obturateur ouvert » d'un canal Shutter : plage nommée ouvert / sans strobe, sinon
/// la valeur par défaut du canal.
fn shutter_open(r: &Resolved, pos: usize) -> u8 {
    let open = |n: &str| {
        let n = n.to_lowercase();
        ["pas de", "sans", "no ", "aucun", "off", "ouvert", "open"].iter().any(|k| n.contains(k)) || n == "no"
    };
    r.capabilities(pos)
        .iter()
        .find(|c| open(&c.name))
        .map(|c| ((c.min as u16 + c.max as u16) / 2) as u8)
        .unwrap_or(r.channels[pos].default)
}

/// Fixtures concernées par un bouton rapide (groupes choisis ; aucun = toutes).
fn quick_targets(st: &State, b: &QuickButton) -> Vec<u32> {
    if b.groups.is_empty() {
        return st.resolved.iter().map(|r| r.id).collect();
    }
    let mut ids = Vec::new();
    for g in st.show.groups.iter().filter(|g| b.groups.contains(&g.id)) {
        for id in &g.fixtures {
            if !ids.contains(id) && st.id_map.contains_key(id) {
                ids.push(*id);
            }
        }
    }
    ids
}

/// Écrit un canal de la trame et le marque comme touché.
fn set_ch(f: &mut [f32; CHANNELS], touched: &mut [bool; CHANNELS], addr: usize, v: f32) {
    f[addr] = v;
    touched[addr] = true;
}

/// Plein feu blanc : toutes les intensités à fond (sauf UV), obturateur ouvert ; couleur blanche
/// par CMY ou roue pour les fixtures sans RGB.
fn full_white(r: &Resolved, f: &mut [f32; CHANNELS], touched: &mut [bool; CHANNELS]) {
    let rgb = [Attr::Red, Attr::Green, Attr::Blue].iter().all(|a| r.channels.iter().any(|c| c.attr == *a));
    for (pos, c) in r.channels.iter().enumerate() {
        match c.attr {
            Attr::Uv => set_ch(f, touched, c.addr, 0.0),
            a if a.is_intensity() => set_ch(f, touched, c.addr, 255.0),
            Attr::Shutter if !c.fine => set_ch(f, touched, c.addr, shutter_open(r, pos) as f32),
            _ => {}
        }
    }
    if !rgb {
        for (pos, v) in color_targets(r, 255, 255, 255) {
            set_ch(f, touched, r.channels[pos].addr, v as f32);
        }
    }
}

/// Ouvre la fixture sans toucher aux couleurs : dimmers à fond, obturateur ouvert.
fn open_up(r: &Resolved, f: &mut [f32; CHANNELS], touched: &mut [bool; CHANNELS]) {
    for (pos, c) in r.channels.iter().enumerate() {
        match c.attr {
            Attr::Dimmer => set_ch(f, touched, c.addr, 255.0),
            Attr::Shutter if !c.fine => set_ch(f, touched, c.addr, shutter_open(r, pos) as f32),
            _ => {}
        }
    }
}

/// Part restante (1 → 0) du Blinder pendant son fondu de sortie ; None s'il n'y en a pas en cours.
fn blinder_fade(st: &State, now: Instant) -> Option<f32> {
    let dur = st.show.quick.blinder.fade_out_ms as f32 / 1000.0;
    let t = now.saturating_duration_since(st.blinder_off?).as_secs_f32();
    (t < dur).then(|| 1.0 - t / dur)
}

/// Blinder en fondu de sortie : du plein feu (`w` = 1) vers ce qui joue dessous (`w` = 0).
/// Rien d'allumé dessous : seule l'intensité descend, la fixture reste blanche jusqu'au noir.
/// Sinon tout se mélange ; obturateur et roue de couleurs, qui ne se mélangent pas, passent à la
/// scène à mi-fondu.
fn fade_white(r: &Resolved, w: f32, f: &mut [f32; CHANNELS], touched: &mut [bool; CHANNELS]) {
    let under: Vec<f32> = r.channels.iter().map(|c| f[c.addr]).collect();
    let dark = r.channels.iter().zip(&under).all(|(c, v)| !c.master || *v < 0.5);
    full_white(r, f, touched);
    for (c, u) in r.channels.iter().zip(under) {
        let white = f[c.addr];
        f[c.addr] = if c.master || (!dark && !matches!(c.attr, Attr::Shutter | Attr::ColorWheel)) {
            u + (white - u) * w
        } else if dark || w >= 0.5 {
            white
        } else {
            u
        };
    }
}

/// Boutons rapides, par-dessus le programmer et les effets : Magic (show automatique calé sur
/// le tempo), Strobe (éclairs logiciels), Blinder (plein feu blanc). Le dernier l'emporte.
fn apply_quick(st: &State, f: &mut [f32; CHANNELS], touched: &mut [bool; CHANNELS], now: Instant) {
    for kind in [QuickKind::Magic, QuickKind::Strobe, QuickKind::Blinder] {
        if !quick_active(st, kind) {
            if let Some(w) = blinder_fade(st, now).filter(|_| kind == QuickKind::Blinder) {
                for id in quick_targets(st, &st.show.quick.blinder) {
                    fade_white(&st.resolved[st.id_map[&id]], w, f, touched);
                }
            }
            continue;
        }
        let b = st.show.quick.get(kind);
        let ids = quick_targets(st, b);
        match kind {
            QuickKind::Blinder => {
                for id in &ids {
                    full_white(&st.resolved[st.id_map[id]], f, touched);
                }
            }
            QuickKind::Strobe => {
                // Éclair logiciel : allumé 40 % de chaque période (fréquence `rate` en Hz).
                let t = now.saturating_duration_since(st.t0).as_secs_f64();
                let lit = (t * b.rate as f64).fract() < 0.4;
                for id in &ids {
                    let r = &st.resolved[st.id_map[id]];
                    if b.white {
                        full_white(r, f, touched);
                    } else {
                        open_up(r, f, touched);
                    }
                    if !lit {
                        for c in r.channels.iter().filter(|c| c.attr.is_intensity()) {
                            set_ch(f, touched, c.addr, 0.0);
                        }
                    }
                }
            }
            QuickKind::Magic => magic(st, &ids, f, touched),
        }
    }
}

/// Magic : un motif tiré au sort toutes les 8 temps (couleur commune pulsée, arc-en-ciel qui
/// défile, couleurs aléatoires en flash, deux couleurs alternées), avec des mouvements doux vers
/// des points aléatoires toutes les 2 temps.
fn magic(st: &State, ids: &[u32], f: &mut [f32; CHANNELS], touched: &mut [bool; CHANNELS]) {
    let b = st.fx.beat;
    let beat = b.floor() as i64;
    let frac = (b - b.floor()) as f32;
    let block = (b / 8.0).floor() as i64;
    let pattern = (fx::hash(7, block) * 4.0) as u32 % 4;
    let base = fx::hash(11, block);
    // Couleurs et intensités par élément (une tête de barre compte pour un élément).
    let elems = fx_elements(st, ids, FxCategory::Color, fx::FxOrder::List);
    let n = elems.len().max(1) as f32;
    for (j, el) in elems.iter().enumerate() {
        let r = el.r;
        let (hue, k) = match pattern {
            0 => (fx::hash(13, beat), 1.0 - 0.7 * frac),
            1 => (((b / 8.0) as f32 + j as f32 / n).fract(), 1.0),
            2 => (fx::hash(j * 31 + 1, beat), if frac < 0.5 { 1.0 } else { 0.0 }),
            _ => (base + if (j as i64 + beat) % 2 == 0 { 0.0 } else { 0.5 }, 1.0),
        };
        let [r8, g8, b8] = fx::hsv(hue);
        let cols = color_targets_in(r, el.head, r8, g8, b8);
        if cols.is_empty() {
            continue; // sans couleur (blinder, trad.) : Magic ne l'allume pas
        }
        open_up(r, f, touched);
        for (pos, v) in cols {
            set_ch(f, touched, r.channels[pos].addr, v as f32);
        }
        let dimmers: Vec<usize> = el.channels().filter(|c| c.attr == Attr::Dimmer && !c.fine).map(|c| c.addr).collect();
        if dimmers.is_empty() {
            for c in el.channels().filter(|c| c.attr.is_intensity()) {
                f[c.addr] *= k;
            }
        } else {
            for a in dimmers {
                f[a] = 255.0 * k;
            }
        }
    }
    // Mouvements : points aléatoires (tous ensemble, en miroir, ou chacun le sien).
    let seg = (b / 2.0).floor() as i64;
    let u = ((b / 2.0) - (b / 2.0).floor()) as f32;
    let u = u * u * (3.0 - 2.0 * u);
    for (j, id) in ids.iter().enumerate() {
        let r = &st.resolved[st.id_map[id]];
        if !r.channels.iter().any(|c| c.attr == Attr::Pan || c.attr == Attr::Tilt) {
            continue;
        }
        let who = if pattern == 0 || pattern == 3 { 0 } else { j };
        let pt = |s: i64| (0.2 + 0.6 * fx::hash(who * 2 + 100, s), 0.25 + 0.5 * fx::hash(who * 2 + 101, s));
        let (p0, t0) = pt(seg);
        let (p1, t1) = pt(seg + 1);
        let mut pan = p0 + (p1 - p0) * u;
        if pattern == 3 && j % 2 == 1 {
            pan = 1.0 - pan;
        }
        write16(r, Attr::Pan, pan, true, f, touched);
        write16(r, Attr::Tilt, t0 + (t1 - t0) * u, true, f, touched);
    }
}

impl Engine {
    /// Crée le moteur : charge la bibliothèque (data/fixtures), reprend le dernier état
    /// (autosave.json), migre l'ancien data/midi.json dans le projet s'il existe encore, charge
    /// les réglages Art-Net, puis calcule les caches du patch.
    pub fn new(data_dir: PathBuf) -> Arc<Self> {
        let fixtures_dir = data_dir.join("fixtures");
        let _ = fs::create_dir_all(&fixtures_dir);
        let library = load_library(&fixtures_dir);
        // Reprise : sauvegarde automatique, sinon ancien show.json (étape 2), sinon projet vide.
        let (project, dirty, mut show) = [data_dir.join("autosave.json"), data_dir.join("show.json")]
            .iter()
            .filter(|p| p.exists())
            .find_map(|p| match project::read(p) {
                Ok(f) => Some((f.name, f.dirty, f.show)),
                Err(e) => {
                    tracing::error!("{e}");
                    None
                }
            })
            .unwrap_or((None, false, Show::default()));
        let project = project.filter(|n| project::path(&data_dir, n).exists() || dirty);
        if data_dir.join("midi.json").exists() {
            Self::migrate_midi(&data_dir, &mut show);
            // Le projet courant a reçu les mappings : sauvegarde automatique tout de suite.
            if let Err(e) = project::write(&data_dir.join("autosave.json"), project.as_deref(), dirty, &show) {
                tracing::error!("sauvegarde automatique impossible : {e}");
            }
        }
        tracing::info!(
            "projet « {} »{} : {} fixtures patchées, {} groupes",
            project.as_deref().unwrap_or("sans titre"),
            if dirty { " (modifié)" } else { "" },
            show.fixtures.len(),
            show.groups.len()
        );
        let mut st = State {
            raw: [0; CHANNELS],
            master: 255,
            blackout: false,
            output: OutputStatus::default(),
            artnet: ArtNetConfig::load(&data_dir.join("artnet.json")),
            artnet_status: ArtNetStatus::default(),
            show,
            resolved: vec![],
            selection: vec![],
            programmer: BTreeMap::new(),
            prog_refs: BTreeMap::new(),
            addr_map: vec![None; CHANNELS],
            id_map: HashMap::new(),
            pb: Playbacks::default(),
            pb_sent: vec![],
            fx: FxEngine::default(),
            scene_fx: HashMap::new(),
            scene_fx_sent: vec![],
            beat_sent: 0,
            bpm_sent: 0.0,
            midi_learn: None,
            midi_page: 0,
            midi_fb: HashMap::new(),
            midi_queue: vec![],
            midi_inputs: vec![],
            midi_outputs: vec![],
            group_masters: BTreeMap::new(),
            zone_preview: None,
            quick_on: vec![],
            armed: vec![],
            blinder_off: None,
            atmos: HashMap::new(),
            atmos_sent: vec![],
            vdim: HashMap::new(),
            dim_zero: Default::default(),
            t0: Instant::now(),
            tl: TlState::default(),
            pre: vec![0; CHANNELS],
            levels: vec![0; CHANNELS],
            levels_pre: vec![0; CHANNELS],
            base: vec![0; CHANNELS],
            base_sent: vec![],
            levels_at: Instant::now(),
            project,
            dirty,
            ai_lock: fs::read(data_dir.join("mcp.json")).ok().and_then(|b| serde_json::from_slice::<McpFile>(&b).ok()).unwrap_or_default().locked,
            sound_cfg: fs::read(data_dir.join("sound.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default(),
            sound_track: SoundTrack { cc: [0; 4], kicks: 0, beats: 0, note_off: vec![], sent_at: Instant::now(), follow_at: Instant::now() },
            sound_devices: vec![],
            sound_outputs: vec![],
        };
        let sound = crate::sound::Sound::new();
        if st.sound_cfg.enabled {
            sound.configure(&st.sound_cfg);
        }
        rebuild(&mut st, &library);
        // File de diffusion large : un client lent perd des événements (Lagged) sans bloquer les autres.
        let (tx, _) = broadcast::channel(4096);
        Arc::new(Self {
            state: Mutex::new(st),
            library: RwLock::new(library),
            tx,
            shapes: RwLock::new(crate::shapes::load(&data_dir)),
            data_dir,
            frame_subs: Default::default(),
            audio: crate::audio::Player::new(),
            sound,
        })
    }

    /// Abonnement d'un client aux trames de sortie (true) ou désabonnement (false).
    pub fn frames_subscribe(&self, on: bool) {
        use std::sync::atomic::Ordering::SeqCst;
        if on {
            self.frame_subs.fetch_add(1, SeqCst);
        } else {
            let _ = self.frame_subs.try_update(SeqCst, SeqCst, |n| n.checked_sub(1));
        }
    }

    /// Abonnement aux événements diffusés (un récepteur par client connecté).
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.tx.subscribe()
    }

    /// Diffuse un événement à tous les abonnés (ignoré s'il n'y en a aucun).
    fn emit(&self, ev: Event) {
        let _ = self.tx.send(ev);
    }

    /// État complet, envoyé à un client qui se connecte.
    pub fn snapshot(&self) -> Vec<Event> {
        let count = self.library.read().unwrap().len();
        let shapes = self.shapes();
        let s = self.state.lock().unwrap();
        let mut v = vec![
            Event::Shapes { list: shapes }, // avant le plateau, qui s'y réfère
            Event::Channels { start: 0, values: s.raw[..s.show.universes.0 as usize * UNIVERSE].to_vec() },
            Event::Levels { values: s.levels.clone(), pre: s.levels_pre.clone() },
            Event::Base { values: s.base[..s.show.universes.0 as usize * UNIVERSE].to_vec() },
            Event::Master { v: s.master },
            Event::Blackout { on: s.blackout },
            Event::Output(s.output.clone()),
            Event::ArtNet { config: s.artnet.clone(), status: s.artnet_status.clone() },
            Event::Library { count },
            project_event(&s),
            Event::Projects { list: project::list(&self.data_dir) },
            midi_state(&s),
            Event::GroupMasters { levels: s.group_masters.clone() },
        ];
        v.extend(structure_events(&s));
        v.push(Event::Transport(self.transport_of(&s)));
        v.push(Event::AiLock { on: s.ai_lock });
        // Entrées audio : liste demandée par l'interface (`soundScan`), pas à chaque connexion.
        v.push(sound_event(&s));
        v
    }

    /// Son en direct (appelé à chaque image) : suivi du tempo, puis messages du contrôleur
    /// virtuel « Son » vers les actions affectées (onglet MIDI), et état pour l'interface.
    /// Tempo réglé à la main (TAP, BPM) : il ne suit plus la musique, jusqu'à nouvel ordre.
    fn manual_tempo(&self, s: &mut State, evs: &mut Vec<Event>) {
        if s.sound_cfg.enabled && s.sound_cfg.follow {
            s.sound_cfg.follow = false;
            self.save_sound(s);
            evs.push(sound_event(s));
        }
    }

    fn save_sound(&self, s: &State) {
        if let Err(e) = fs::write(self.data_dir.join("sound.json"), serde_json::to_vec_pretty(&s.sound_cfg).unwrap_or_default()) {
            tracing::error!("data/sound.json : {e}");
        }
    }

    fn sound_tick(&self) {
        let st = self.sound.status();
        let now = Instant::now();
        let mut msgs: Vec<(MsgKind, u8, u8)> = Vec::new();
        let status_ev = {
            let mut guard = self.state.lock().unwrap();
            let s = &mut *guard;
            if !s.sound_cfg.enabled {
                return;
            }
            let snap = &st.snap;
            // Tempo : hors timeline à tempo en lecture (c'est alors elle qui décide).
            let tl_tempo = self.audio.playing() && s.tl.current.and_then(|id| s.show.timelines.iter().find(|t| t.id == id)).is_some_and(|t| t.bpm.is_some());
            if let (true, Some(bpm), false) = (s.sound_cfg.follow, snap.bpm, tl_tempo) {
                if (s.fx.bpm - bpm).abs() > 0.05 {
                    s.fx.set_bpm(bpm);
                }
                // Phase : rapproche doucement le compteur de temps du temps entendu.
                let err = (snap.phase - s.fx.beat.rem_euclid(1.0) + 0.5).rem_euclid(1.0) - 0.5;
                let dt = now.duration_since(s.sound_track.follow_at).as_secs_f64().min(0.1);
                s.sound_track.follow_at = now;
                let shift = crate::sound::follow_shift(err, dt, bpm as f64);
                s.fx.beat += shift;
                for e in &mut s.fx.effects {
                    e.phase += shift / e.params.beats as f64;
                }
            }
            // Contrôleur virtuel : niveaux (CC 1 à 4, seulement s'ils bougent), kick et temps (notes).
            let t = &mut s.sound_track;
            for (i, lvl) in snap.levels.iter().enumerate() {
                let v = (lvl.clamp(0.0, 1.0) * 127.0).round() as u8;
                if v.abs_diff(t.cc[i]) >= 2 || (v == 0 && t.cc[i] != 0) {
                    t.cc[i] = v;
                    msgs.push((MsgKind::Cc, i as u8 + 1, v));
                }
            }
            for (count, seen, note) in [(snap.kicks, &mut t.kicks, 36u8), (snap.beats, &mut t.beats, 37u8)] {
                if count > *seen {
                    *seen = count;
                    msgs.push((MsgKind::Note, note, 127));
                    t.note_off.push((note, now + Duration::from_millis(80)));
                }
            }
            t.note_off.retain(|(note, at)| {
                let due = *at <= now;
                if due {
                    msgs.push((MsgKind::Note, *note, 0));
                }
                !due
            });
            (now.duration_since(t.sent_at) >= Duration::from_millis(100)).then(|| {
                t.sent_at = now;
                Event::Sound(st.clone())
            })
        };
        for (kind, number, value) in msgs {
            self.midi_msg(crate::sound::DEVICE, kind, 0, number, value, false);
        }
        if let Some(e) = status_ev {
            self.emit(e);
        }
    }

    // ---- Couche IA (crate::ai) ----------------------------------------------------------

    /// Lecture du projet et des fixtures résolues (canaux, capacités), sous verrou.
    pub fn read_show<R>(&self, f: impl FnOnce(&Show, &[Resolved]) -> R) -> R {
        let s = self.state.lock().unwrap();
        f(&s.show, &s.resolved)
    }

    /// Mode spectacle (assistants IA en lecture seule).
    pub fn ai_locked(&self) -> bool {
        self.state.lock().unwrap().ai_lock
    }

    /// Niveaux de sortie avant grand master et blackout (derniers publiés, ~10 Hz).
    pub fn levels_pre(&self) -> Vec<u8> {
        self.state.lock().unwrap().levels_pre.clone()
    }

    /// Modification du projet par la couche IA, atomique : `f` travaille sur une copie du show ;
    /// en cas de succès et hors essai (`dry`), la copie remplace le show (patch recalculé, projet
    /// modifié, sauvegarde automatique, diffusion à toutes les interfaces). Renvoie le résultat de
    /// `f` et le show d'avant (point de retour pour `undo`). Refusé en mode spectacle.
    pub fn edit_show<R>(&self, dry: bool, f: impl FnOnce(&mut Show, &[Resolved], &Library) -> Result<R, String>) -> Result<(R, Show), String> {
        let lib = self.library.read().unwrap();
        let mut guard = self.state.lock().unwrap();
        let s = &mut *guard;
        if s.ai_lock && !dry {
            return Err("mode spectacle actif : les modifications par l'IA sont désactivées (à lever par l'utilisateur dans l'onglet Projet)".into());
        }
        let mut show = s.show.clone();
        let r = f(&mut show, &s.resolved, &lib)?;
        show.normalize();
        if dry {
            return Ok((r, s.show.clone()));
        }
        let before = std::mem::replace(&mut s.show, show);
        s.dirty = true;
        rebuild(s, &lib);
        let groups = &s.show.groups;
        s.group_masters.retain(|id, _| groups.iter().any(|g| g.id == *id));
        if s.tl.current.is_some_and(|id| !s.show.timelines.iter().any(|t| t.id == id)) {
            s.tl.current = None;
            s.tl.active = false;
            s.tl.recording = false;
            s.tl.set_pos = None;
            s.tl.next_at = None;
            self.audio.pause();
        }
        self.autosave(s);
        let mut evs = structure_events(s);
        evs.push(Event::GroupMasters { levels: s.group_masters.clone() });
        evs.push(project_event(s));
        let wanted = s.tl.current.and_then(|id| s.show.timelines.iter().find(|t| t.id == id)).and_then(|t| t.audio.clone()).map(|a| self.audio_dir().join(a));
        drop(guard);
        drop(lib);
        for e in evs {
            self.emit(e);
        }
        if self.audio.file() != wanted {
            self.audio.load(wanted);
        }
        self.send_transport(true);
        Ok((r, before))
    }

    /// Sauvegarde automatique de secours (état courant, nom du projet, drapeau « modifié »).
    fn autosave(&self, st: &State) {
        let path = self.data_dir.join("autosave.json");
        if let Err(e) = project::write(&path, st.project.as_deref(), st.dirty, &st.show) {
            tracing::error!("sauvegarde automatique impossible : {e}");
        }
    }

    /// Remplace le show courant (nouveau projet, ouverture, import).
    fn load_show(st: &mut State, lib: &Library, show: Show, name: Option<String>) {
        st.show = show;
        st.project = name;
        st.dirty = false;
        st.programmer.clear();
        st.selection.clear();
        st.pb.clear();
        st.armed.clear();
        st.atmos.clear();
        st.fx.effects.clear();
        st.midi_fb.clear(); // contrôleurs : renvoyer l'état des nouveaux mappings
        st.midi_learn = None;
        rebuild(st, lib);
    }

    /// Point d'entrée unique des commandes. Déroulement :
    /// 1. prend la bibliothèque (lecture) puis l'état (Mutex) ;
    /// 2. applique la commande sur l'état et collecte les événements à diffuser ;
    /// 3. selon les drapeaux (`save`, `loaded`, `list_changed`), recalcule le patch, marque le
    ///    projet modifié, fait la sauvegarde automatique et ajoute les événements de structure ;
    /// 4. relâche l'état, diffuse les événements, puis lance l'enchaînement (`setlist_go`) ou
    ///    charge la musique de la timeline choisie, et envoie l'état de lecture.
    /// Les commandes simples du lecteur audio (lecture, pause, recherche) sont faites sous le
    /// verrou d'état (ordre état → audio) ; le chargement d'un fichier, plus long, hors verrou.
    /// Une erreur (`Err`) n'est renvoyée qu'au client à l'origine de la commande.
    pub fn apply(&self, cmd: Command) -> Result<(), String> {
        // Message simulé : traité comme un message reçu (sans verrou ici, midi_in le prend).
        if let Command::MidiInject { device, data } = &cmd {
            self.midi_in(device, data);
            return Ok(());
        }
        if let Command::KeyPress { key, down } = &cmd {
            self.key_press(key, *down);
            return Ok(());
        }
        let lib = self.library.read().unwrap();
        let mut guard = self.state.lock().unwrap();
        let s = &mut *guard;
        let mut evs = Vec::new();
        // `save` : le show a changé (patch, groupes) ; `loaded` : un autre show a été chargé.
        let mut save = false;
        let mut loaded = false;
        let mut list_changed = false;
        // Enchaînement : morceau à lancer après la commande (hors verrou : chargement de la musique).
        let mut setlist_after: Option<(Option<usize>, bool)> = None;
        let cmd_is_next = matches!(cmd, Command::SetlistNext);
        // Chaque bras modifie l'état et pousse ses événements dans `evs` ; les modifications du
        // projet lèvent `save` (traitement commun après le match) ou font leur propre autosave.
        match cmd {
            Command::SetOutput { start, values } => {
                if start >= CHANNELS {
                    return Ok(());
                }
                let end = (start + values.len()).min(CHANNELS);
                let mut raw_changed = false;
                let mut prog_changed = false;
                for (a, &v) in (start..end).zip(&values) {
                    match s.addr_map[a] {
                        Some((ri, pos)) => {
                            prog_set(&mut s.programmer, &s.resolved[ri], pos, v);
                            prog_changed = true;
                            // Le fader brut (HTP) ne doit plus empêcher de descendre.
                            if s.raw[a] != 0 {
                                s.raw[a] = 0;
                                raw_changed = true;
                            }
                        }
                        None => {
                            s.raw[a] = v;
                            raw_changed = true;
                        }
                    }
                }
                if raw_changed {
                    evs.push(Event::Channels { start, values: s.raw[start..end].to_vec() });
                }
                if prog_changed {
                    evs.push(Event::Programmer { values: s.programmer.clone() });
                }
            }
            Command::ProjectNew => {
                Self::load_show(s, &lib, Show::default(), None);
                loaded = true;
            }
            Command::ProjectSave { name } => {
                let name = match name {
                    Some(n) => project::safe_name(&n)?,
                    None => s.project.clone().ok_or("le projet n'a pas encore de nom")?,
                };
                project::write(&project::path(&self.data_dir, &name), Some(&name), false, &s.show)?;
                tracing::info!("projet enregistré : {name}");
                s.project = Some(name);
                s.dirty = false;
                list_changed = true;
            }
            Command::ProjectOpen { name } => {
                let name = project::safe_name(&name)?;
                let file = project::read(&project::path(&self.data_dir, &name))?;
                Self::load_show(s, &lib, file.show, Some(name));
                loaded = true;
            }
            Command::ProjectDelete { name } => {
                let name = project::safe_name(&name)?;
                fs::remove_file(project::path(&self.data_dir, &name)).map_err(|e| format!("suppression impossible : {e}"))?;
                if s.project.as_deref() == Some(name.as_str()) {
                    s.project = None;
                    s.dirty = true;
                }
                list_changed = true;
            }
            Command::Set { ch, v } => {
                if ch < CHANNELS {
                    s.raw[ch] = v;
                    evs.push(Event::Channels { start: ch, values: vec![v] });
                }
            }
            Command::SetMany { start, mut values } => {
                if start < CHANNELS {
                    values.truncate(CHANNELS - start);
                    s.raw[start..start + values.len()].copy_from_slice(&values);
                    evs.push(Event::Channels { start, values });
                }
            }
            Command::Master { v } => {
                s.master = v;
                evs.push(Event::Master { v });
            }
            Command::Blackout { on } => {
                s.blackout = on;
                evs.push(Event::Blackout { on });
            }
            Command::Clear => {
                s.raw = [0; CHANNELS];
                evs.push(Event::Channels { start: 0, values: vec![0; CHANNELS] });
            }
            Command::PatchAdd { def, mode, address, count, name, universe } => {
                s.show.add(&lib, &def, &mode, address, universe, count.unwrap_or(1), name)?;
                save = true;
            }
            Command::PatchUpdate { id, name, address, mode, universe } => {
                s.show.update(&lib, id, name, address, universe, mode)?;
                save = true;
            }
            Command::Universes { count } => {
                s.show.set_universes(count)?;
                save = true;
            }
            Command::PatchRemove { ids } => {
                s.show.remove(&ids);
                save = true;
            }
            Command::GroupSave { id, name, fixtures } => {
                s.show.group_save(id, name, fixtures)?;
                save = true;
            }
            Command::PatchZone { ids, pan, tilt } => {
                s.show.set_zone(&ids, pan, tilt);
                save = true;
            }
            Command::ZonePreview { ids, pos } => {
                s.zone_preview = pos.map(|p| (ids, p.map(|v| v.clamp(0.0, 1.0))));
            }
            Command::PatchFxPos { items } => {
                s.show.set_fx_pos(&items);
                save = true;
            }
            Command::GroupDelete { id } => {
                s.show.group_delete(id);
                save = true;
            }
            Command::Select { ids } => {
                let ids: Vec<u32> = ids.into_iter().filter(|i| s.resolved.iter().any(|r| r.id == *i)).collect();
                s.selection = s.show.with_twins(&ids); // même adresse : réglées ensemble
                evs.push(Event::Selection { ids: s.selection.clone() });
            }
            Command::ProgAttr { attr, v } => {
                if attr == Attr::Dimmer {
                    for id in &s.selection {
                        s.dim_zero.remove(id);
                    }
                }
                prog_attr(s, attr, v);
                evs.push(Event::Programmer { values: s.programmer.clone() });
            }
            Command::ProgNudge { attr, deg } => {
                prog_nudge(s, attr, deg)?;
                evs.push(Event::Programmer { values: s.programmer.clone() });
            }
            Command::ProgColor { r, g, b, heads } => {
                prog_color(s, r, g, b, heads.as_deref());
                evs.push(Event::Programmer { values: s.programmer.clone() });
            }
            Command::ProgChannel { fixture, pos, v } => {
                let r = s.resolved.iter().find(|r| r.id == fixture).ok_or("fixture introuvable")?;
                if pos >= r.channels.len() {
                    return Err("canal hors fixture".into());
                }
                if r.channels[pos].attr == Attr::Dimmer {
                    s.dim_zero.remove(&fixture);
                }
                prog_set(&mut s.programmer, r, pos, v);
                evs.push(Event::Programmer { values: s.programmer.clone() });
            }
            Command::ProgClear => {
                s.programmer.clear();
                s.prog_refs.clear();
                s.dim_zero.clear();
                evs.push(Event::Programmer { values: Programmer::new() });
            }
            Command::SceneRecord { id, name, folder, with_fx } => {
                let effects = with_fx.then(|| s.fx.effects.iter().filter(|e| e.on).map(|e| e.spec()).collect::<Vec<_>>());
                let sid = s.show.scene_record(id, name, s.programmer.clone(), folder, effects)?;
                // Presets encore intacts dans le programmer : la scène les suivra.
                let refs = valid_refs(s);
                if let Some(sc) = s.show.scenes.iter_mut().find(|x| x.id == sid) {
                    sc.refs = refs.into_iter().filter(|(f, _)| sc.values.contains_key(f)).collect();
                }
                s.programmer.clear();
                s.prog_refs.clear();
                s.dim_zero.clear();
                evs.push(Event::Programmer { values: Programmer::new() });
                save = true;
            }
            Command::SceneCapture { scene, name, folder } => {
                let sc = s.show.scenes.iter().find(|x| x.id == scene).ok_or("scène introuvable")?;
                let (values, effects, refs) = captured_scene(s, sc)?;
                let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
                let target = name.is_none().then_some(scene);
                let sid = s.show.scene_record(target, name, values, folder, Some(effects))?;
                if let Some(sc) = s.show.scenes.iter_mut().find(|x| x.id == sid) {
                    sc.refs = refs;
                    // La scène porte maintenant ces niveaux : on relâche ce qui les tenait.
                    s.vdim.retain(|id, _| !sc.values.contains_key(id));
                }
                s.scene_fx.remove(&scene);
                s.fx.all_off(None);
                evs.push(fx_event(s));
                s.programmer.clear();
                s.prog_refs.clear();
                s.dim_zero.clear();
                evs.push(Event::Programmer { values: Programmer::new() });
                save = true;
            }
            Command::SceneRename { id, name } => {
                s.show.scene_rename(id, &name)?;
                save = true;
            }
            Command::SceneDelete { id } => {
                s.show.scene_delete(id);
                save = true;
            }
            Command::SceneLoad { id } => {
                let scene = s.show.scenes.iter().find(|sc| sc.id == id).ok_or("scène introuvable")?.clone();
                let mut sel = Vec::new();
                for (fid, vals) in &scene.values {
                    let Some(&ri) = s.id_map.get(fid) else { continue };
                    let r = &s.resolved[ri];
                    for (pos, v) in vals.iter().enumerate() {
                        if let Some(v) = v {
                            prog_set(&mut s.programmer, r, pos, *v);
                        }
                    }
                    sel.push(*fid);
                }
                // Presets de la scène : de nouveau actifs dans le programmer.
                for (fid, ids) in &scene.refs {
                    for pid in ids {
                        if let Some(p) = s.show.presets.iter().find(|p| p.id == *pid) {
                            s.prog_refs.entry(*fid).or_default().insert(p.kind, *pid);
                        }
                    }
                }
                // Effets de la scène : rechargés dans les effets live (allumés) pour être retouchés.
                for spec in &scene.effects {
                    if let Err(err) = s.fx.load_spec(spec) {
                        tracing::warn!("effet de la scène non chargé : {err}");
                    }
                    for fid in &spec.fixtures {
                        if !sel.contains(fid) {
                            sel.push(*fid);
                        }
                    }
                }
                s.selection = sel;
                evs.push(Event::Programmer { values: s.programmer.clone() });
                evs.push(Event::Selection { ids: s.selection.clone() });
                evs.push(fx_event(s));
            }
            Command::ChaserSave { id, name, steps, hold_ms, fade_ms, mode, folder, beats, beat_fade } => {
                let id = s.show.chaser_save(id, name, steps, hold_ms, fade_ms, mode, folder)?;
                s.show.chaser_beats(id, beats, beat_fade)?;
                save = true;
            }
            Command::ChaserBeats { id, beats } => {
                s.show.chaser_beats(id, beats, None)?;
                save = true;
            }
            Command::AtmosSet { config } => {
                atmos::set(&mut s.show, &s.resolved, config)?;
                save = true;
            }
            Command::AtmosAdd { fixture } => {
                atmos::add(&mut s.show, &s.resolved, fixture)?;
                save = true;
            }
            Command::AtmosRemove { fixture } => {
                s.show.atmos.retain(|a| a.fixture != fixture);
                save = true;
            }
            Command::AtmosRun { fixture, on } => atmos::switch(&s.show, &mut s.atmos, fixture, on, Instant::now()),
            Command::AtmosJet { fixture } => atmos::jet(&s.show, &mut s.atmos, fixture, Instant::now()),
            Command::FolderCreate { path } => {
                s.show.folder_create(&path)?;
                save = true;
            }
            Command::FolderRename { path, name } => {
                s.show.folder_rename(&path, &name)?;
                save = true;
            }
            Command::FolderDelete { path } => {
                s.show.folder_delete(&path)?;
                save = true;
            }
            Command::ItemMove { kind, id, folder } => {
                s.show.item_move(kind, id, &folder)?;
                save = true;
            }
            Command::ChaserDelete { id } => {
                s.show.chaser_delete(id);
                save = true;
            }
            Command::PlaybackAssign { slot, target, fade_in_ms, fade_out_ms, button } => {
                s.show.playback_assign(slot, target, fade_in_ms, fade_out_ms, button)?;
                save = true;
            }
            Command::LiveLayout { rows, cols, faders } => {
                s.show.live = LiveLayout { rows, cols, faders }.sanitized();
                save = true;
            }
            Command::LivePageName { page, name } => {
                s.show.live_page_name(page, &name)?;
                save = true;
            }
            Command::PlaybackLevel { slot, v } => {
                if s.show.playbacks.iter().any(|p| p.slot == slot) {
                    let was = s.pb.is_on(slot);
                    s.pb.set_level(slot, v, Instant::now());
                    if !was && s.pb.is_on(slot) {
                        if scene_takes_over(s, slot) {
                            evs.push(Event::Programmer { values: s.programmer.clone() });
                        }
                    }
                }
            }
            Command::PlaybackToggle { slot } => playback_go(s, slot, &mut evs),
            Command::TargetPlay { target, on: true } => {
                let (slot, new) = target_slot(s, target)?;
                save = new;
                if !s.pb.is_on(slot) {
                    playback_go(s, slot, &mut evs);
                }
                evs.push(Event::PlaybackState { list: s.pb.states() });
            }
            Command::TargetPlay { target, on: false } => {
                for p in s.show.playbacks.iter().filter(|p| p.target == target) {
                    if s.pb.is_on(p.slot) {
                        s.pb.toggle(p, Instant::now()); // fondu de sortie, liste de cues comprise
                    }
                }
                evs.push(Event::PlaybackState { list: s.pb.states() });
            }
            Command::TargetArm { target, on } => {
                let State { show, armed, .. } = &mut *s;
                armed.retain(|slot| !show.playbacks.iter().any(|p| p.slot == *slot && p.target == target));
                if on {
                    let (slot, new) = target_slot(s, target)?;
                    save = new;
                    s.armed.push(slot);
                }
                evs.push(Event::Armed { slots: s.armed.clone() });
            }
            Command::CueGo { slot, cue } => {
                s.pb.cue_go(&s.show, slot, cue, Instant::now());
                if scene_takes_over(s, slot) {
                    evs.push(Event::Programmer { values: s.programmer.clone() });
                }
            }
            Command::CueBack { slot } => {
                s.pb.cue_back(&s.show, slot, Instant::now());
                if s.pb.is_on(slot) && scene_takes_over(s, slot) {
                    evs.push(Event::Programmer { values: s.programmer.clone() });
                }
            }
            Command::CueListSave { id, name, cues, tracking, wrap, folder } => {
                s.show.cuelist_save(id, name, cues, tracking, wrap, folder)?;
                save = true;
            }
            Command::CueListDelete { id } => {
                s.show.cuelist_delete(id);
                save = true;
            }
            Command::PlaybackFlash { slot, on } => {
                if s.show.playbacks.iter().any(|p| p.slot == slot) {
                    s.pb.flash(slot, on, Instant::now());
                    if on {
                        if scene_takes_over(s, slot) {
                            evs.push(Event::Programmer { values: s.programmer.clone() });
                        }
                    }
                }
            }
            Command::PlaybackNext { slot } => {
                s.pb.next(&s.show, slot, Instant::now());
                // Cue suivante : nouvelle scène. Le pas suivant d'un chaser déjà lancé, lui, ne reprend rien.
                if s.pb.is_on(slot) && crate::playback::cuelist_of(&s.show, slot).is_some() && scene_takes_over(s, slot) {
                    evs.push(Event::Programmer { values: s.programmer.clone() });
                }
            }
            Command::PlaybackReleaseAll => s.pb.release_all(),
            Command::PlaybackArm { slot, on } => {
                if !s.show.playbacks.iter().any(|p| p.slot == slot) {
                    return Err("emplacement vide".into());
                }
                let was = s.armed.contains(&slot);
                if on.unwrap_or(!was) != was {
                    if was {
                        s.armed.retain(|x| *x != slot);
                    } else {
                        s.armed.push(slot);
                    }
                    evs.push(Event::Armed { slots: s.armed.clone() });
                }
            }
            Command::PlaybackArmClear => {
                s.armed.clear();
                evs.push(Event::Armed { slots: vec![] });
            }
            Command::PlaybackArmedGo => {
                let slots = std::mem::take(&mut s.armed);
                if !slots.is_empty() {
                    s.pb.switch_to(&s.show, &slots, Instant::now());
                    let mut changed = false;
                    for slot in &slots {
                        changed |= scene_takes_over(s, *slot);
                    }
                    if changed {
                        evs.push(Event::Programmer { values: s.programmer.clone() });
                    }
                    evs.push(Event::PlaybackState { list: s.pb.states() });
                    evs.push(Event::Armed { slots: vec![] });
                }
            }
            Command::FxStart { shape, fixtures } => {
                // Ordre du patch (adresses croissantes) pour un décalage lisible.
                let wanted = fixtures.unwrap_or_else(|| s.selection.clone());
                let cat = shape.category();
                let ordered: Vec<u32> = s
                    .resolved
                    .iter()
                    .filter(|r| wanted.contains(&r.id) && fx_eligible(r, cat))
                    .map(|r| r.id)
                    .collect();
                if ordered.is_empty() && !wanted.is_empty() {
                    return Err(match cat {
                        FxCategory::Move => "aucune fixture sélectionnée n'a de canal pan/tilt",
                        FxCategory::Color => "aucune fixture sélectionnée n'a de mélange de couleurs (RGB ou CMY)",
                        FxCategory::Beam => "aucune fixture sélectionnée n'a de canal d'intensité",
                    }
                    .into());
                }
                s.fx.start(shape, ordered)?;
                evs.push(fx_event(s));
            }
            Command::FxUpdate { id, patch } => {
                s.fx.update(id, patch)?;
                evs.push(fx_event(s));
            }
            Command::SceneFxAdjust { scene, index, patch } => {
                let spec = scene_fx_edit(s, scene)?.effects.get_mut(index).ok_or("effet introuvable dans la scène")?;
                if let Some(sh) = patch.shape {
                    if sh.category() != spec.shape.category() {
                        return Err("forme d'une autre catégorie".into());
                    }
                    spec.shape = sh;
                }
                if let Some(on) = patch.on {
                    spec.on = on;
                }
                spec.params.apply_patch(&patch);
                evs.push(Event::SceneFx { list: scene_fx_views(s) });
                s.scene_fx_sent = scene_fx_views(s);
            }
            Command::SceneFxAdd { scene, id } => {
                if !s.pb.active_scenes(&s.show).iter().any(|(sid, _)| *sid == scene) {
                    return Err("cette scène n'est plus allumée".into());
                }
                let spec = s.fx.effects.iter().find(|e| e.id == id).ok_or("effet introuvable")?.spec();
                let cat = spec.shape.category();
                let edit = scene_fx_edit(s, scene)?;
                let mut list = edit.effects.clone();
                for e in list.iter_mut().filter(|e| e.shape.category() == cat) {
                    e.fixtures.retain(|f| !spec.fixtures.contains(f));
                }
                list.retain(|e| !e.fixtures.is_empty());
                if list.iter().filter(|e| e.shape.category() == cat).count() >= fx::MAX_PER_CATEGORY {
                    return Err("cette scène a déjà 4 effets de cette catégorie : retirez-en un".into());
                }
                list.push(spec);
                edit.effects = list;
                // Il joue maintenant dans la scène : le garder aussi en live le doublerait.
                s.fx.stop(id);
                evs.push(fx_event(s));
                evs.push(Event::SceneFx { list: scene_fx_views(s) });
                s.scene_fx_sent = scene_fx_views(s);
            }
            Command::SceneFxRemove { scene, index } => {
                let list = &mut scene_fx_edit(s, scene)?.effects;
                if index >= list.len() {
                    return Err("effet introuvable dans la scène".into());
                }
                list.remove(index);
                evs.push(Event::SceneFx { list: scene_fx_views(s) });
                s.scene_fx_sent = scene_fx_views(s);
            }
            Command::SceneFxSave { scene } => {
                let sc = s.show.scenes.iter().find(|x| x.id == scene).ok_or("scène introuvable")?;
                let Some(list) = scene_override(s, sc).cloned() else {
                    s.scene_fx.remove(&scene);
                    return Ok(());
                };
                s.scene_fx.remove(&scene);
                let sc = s.show.scenes.iter_mut().find(|x| x.id == scene).expect("trouvée ci-dessus");
                sc.effects = list;
                s.dirty = true;
                self.autosave(s);
                evs.push(Event::Scenes { scenes: s.show.scene_summaries() });
                evs.push(project_event(s));
                evs.push(Event::SceneFx { list: scene_fx_views(s) });
                s.scene_fx_sent = scene_fx_views(s);
            }
            Command::SceneFxReset { scene } => {
                s.scene_fx.remove(&scene);
                evs.push(Event::SceneFx { list: scene_fx_views(s) });
                s.scene_fx_sent = scene_fx_views(s);
            }
            Command::FxStop { id } => {
                s.fx.stop(id);
                evs.push(fx_event(s));
            }
            Command::FxStopAll { category } => {
                s.fx.stop_all(category);
                evs.push(fx_event(s));
            }
            Command::FxToggle { id, on } => {
                s.fx.set_on(id, on)?;
                evs.push(fx_event(s));
            }
            Command::FxAllOff { category } => {
                s.fx.all_off(category);
                evs.push(fx_event(s));
            }
            Command::Bpm { bpm } => {
                self.manual_tempo(s, &mut evs);
                s.fx.set_bpm(bpm);
                evs.push(fx_event(s));
            }
            Command::MidiLearn { action } => {
                s.midi_learn = action;
                evs.push(midi_state(s));
            }
            // Mappings MIDI et clavier : stockés dans le projet (show.midi), `save_midi` marque le
            // projet modifié et fait la sauvegarde automatique.
            Command::MidiMapDelete { id } => {
                s.show.midi.maps.retain(|m| m.id != id);
                self.save_midi(s);
                evs.push(Event::MidiMaps { maps: s.show.midi.maps.clone() });
            }
            Command::MidiMapsClear => {
                s.show.midi.maps.clear();
                s.midi_fb.clear();
                self.save_midi(s);
                evs.push(Event::MidiMaps { maps: vec![] });
            }
            Command::MidiTemplate { name } => {
                let list = midimap::template(&name).ok_or_else(|| format!("modèle inconnu : {name}"))?;
                for (dev, kind, ch, num, action) in list {
                    s.show.midi.set(&dev, kind, ch, num, action);
                }
                s.midi_fb.clear();
                self.save_midi(s);
                evs.push(Event::MidiMaps { maps: s.show.midi.maps.clone() });
            }
            Command::MidiPage { page } => {
                s.midi_page = page.min(7);
                evs.push(midi_state(s));
            }
            Command::MidiInject { .. } | Command::KeyPress { .. } => {}
            Command::MidiMapAdd { device, kind, channel, number, action } => {
                s.show.midi.set(&device, kind, channel, number, action);
                s.midi_fb.clear();
                self.save_midi(s);
                evs.push(Event::MidiMaps { maps: s.show.midi.maps.clone() });
            }
            Command::KeyMapAdd { key, action } => {
                s.show.midi.set_key(&key, action)?;
                self.save_midi(s);
                evs.push(Event::KeyMaps { keys: s.show.midi.keys.clone() });
            }
            Command::KeyMapDelete { id } => {
                s.show.midi.keys.retain(|k| k.id != id);
                self.save_midi(s);
                evs.push(Event::KeyMaps { keys: s.show.midi.keys.clone() });
            }
            Command::Tap => {
                self.manual_tempo(s, &mut evs);
                s.fx.tap(Instant::now());
                evs.push(fx_event(s));
            }
            Command::GroupMaster { group, v } => {
                if !s.show.groups.iter().any(|g| g.id == group) {
                    return Err("groupe inconnu".into());
                }
                let changed = if v == 255 { s.group_masters.remove(&group).is_some() } else { s.group_masters.insert(group, v) != Some(v) };
                if changed {
                    evs.push(Event::GroupMasters { levels: s.group_masters.clone() });
                }
            }
            Command::StageSet { mut stage } => {
                let ids: Vec<u32> = s.show.fixtures.iter().map(|f| f.id).collect();
                stage.sanitize(&ids);
                if stage != s.show.stage {
                    s.show.stage = stage;
                    s.dirty = true;
                    evs.push(Event::Stage { stage: s.show.stage.clone() });
                    evs.push(project_event(s));
                    self.autosave(s);
                }
            }
            Command::GroupDimmer { group, v } => {
                if !s.show.groups.iter().any(|g| g.id == group) {
                    return Err("groupe inconnu".into());
                }
                // Fixtures à dimmer : c'est le dimmer du programmer (même valeur que le fader Intensité,
                // retour vers le contrôleur). À 0, le programmer ne garde pas de valeur mais le groupe
                // est tenu éteint (`dim_zero`) jusqu'au prochain lancement d'une scène qui l'allume.
                let members: Vec<u32> = s.show.groups.iter().find(|g| g.id == group).map(|g| g.fixtures.clone()).unwrap_or_default();
                let v16 = (v as u32 * 65535 / 255) as u16;
                let mut changed = false;
                for r in s.resolved.iter().filter(|r| members.contains(&r.id)) {
                    if r.channels.iter().any(|c| c.attr == Attr::Dimmer) {
                        if v == 0 {
                            s.dim_zero.insert(r.id);
                        } else {
                            s.dim_zero.remove(&r.id);
                        }
                    }
                    for (pos, c) in r.channels.iter().enumerate().filter(|(_, c)| c.attr == Attr::Dimmer) {
                        let val = if c.fine { (v16 & 0xff) as u8 } else { (v16 >> 8) as u8 };
                        let cur = s.programmer.get(&r.id).and_then(|e| e.get(pos).copied().flatten());
                        if v == 0 {
                            if let Some(e) = s.programmer.get_mut(&r.id).filter(|_| cur.is_some()) {
                                e[pos] = None;
                                changed = true;
                            }
                        } else if cur != Some(val) {
                            prog_set(&mut s.programmer, r, pos, val);
                            changed = true;
                        }
                    }
                }
                s.programmer.retain(|_, e| e.iter().any(|x| x.is_some()));
                if changed {
                    evs.push(Event::Programmer { values: s.programmer.clone() });
                }
                // Fixtures sans dimmer : dimmer virtuel (`vdim`), appliqué au rendu sur leurs intensités.
                for id in dimmerless(s, group) {
                    if v == 255 {
                        s.vdim.remove(&id);
                    } else {
                        s.vdim.insert(id, v);
                    }
                }
            }
            Command::Quick { kind, on } => {
                let was = s.quick_on.contains(&kind);
                let on = on.unwrap_or(!was);
                if on != was {
                    if on {
                        s.quick_on.push(kind);
                        if kind == QuickKind::Blinder {
                            s.blinder_off = None;
                        }
                        s.t0 = Instant::now(); // le strobe démarre par un éclair
                    } else {
                        s.quick_on.retain(|k| *k != kind);
                        if kind == QuickKind::Blinder && s.show.quick.blinder.fade_out_ms > 0 {
                            s.blinder_off = Some(Instant::now());
                        }
                    }
                    evs.push(quick_event(s));
                }
            }
            Command::QuickSet { kind, mut button } => {
                button.rate = if button.rate.is_finite() { button.rate.clamp(0.5, 25.0) } else { 10.0 };
                button.fade_out_ms = button.fade_out_ms.min(10_000);
                button.groups.retain(|g| s.show.groups.iter().any(|x| x.id == *g));
                if *s.show.quick.get(kind) != button {
                    *s.show.quick.get_mut(kind) = button;
                    s.dirty = true;
                    evs.push(quick_event(s));
                    evs.push(project_event(s));
                    self.autosave(s);
                }
            }
            Command::ArtNetSet { config } => {
                let config = config.sanitize()?;
                if config != s.artnet {
                    config.save(&self.data_dir.join("artnet.json"))?;
                    if !config.enabled {
                        s.artnet_status = ArtNetStatus::default();
                    }
                    s.artnet = config;
                    tracing::info!("Art-Net : {:?}", s.artnet);
                }
                evs.push(Event::ArtNet { config: s.artnet.clone(), status: s.artnet_status.clone() });
            }
            Command::ArtNetPoll => {
                // Recherche (≈2,5 s) dans un fil à part : le verrou d'état n'est pas tenu pendant
                // l'attente ; le résultat est diffusé directement par le canal broadcast.
                evs.push(Event::ArtNetNodes { nodes: vec![], searching: true });
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let ips = crate::net::local_ips();
                    let ev = match crate::dmx::artnet::discover(&ips, Duration::from_millis(2500)) {
                        Ok(nodes) => Event::ArtNetNodes { nodes, searching: false },
                        Err(msg) => {
                            let _ = tx.send(Event::ArtNetNodes { nodes: vec![], searching: false });
                            Event::Error { msg: format!("recherche Art-Net : {msg}") }
                        }
                    };
                    let _ = tx.send(ev);
                });
            }
            Command::TimelineCreate { name } => {
                let id = s.show.timeline_create(name);
                s.tl.current = Some(id);
                s.tl.active = false;
                self.timelines_changed(s, &mut evs);
            }
            Command::TimelineUpdate { id, patch } => {
                timeline_mut(s, id)?.apply(patch)?;
                self.timelines_changed(s, &mut evs);
            }
            Command::Reset => {
                // Tout ce qui joue en live (comme au lancement d'une timeline)…
                evs.extend(release_live(s));
                s.armed.clear();
                evs.push(Event::Armed { slots: vec![] });
                // … plus la timeline et l'enchaînement, la sélection, les faders bruts, les masters.
                self.audio.pause();
                self.audio.seek(0.0);
                s.tl.active = false;
                s.tl.recording = false;
                s.tl.set_pos = None;
                s.tl.next_at = None;
                s.selection.clear();
                evs.push(Event::Selection { ids: vec![] });
                if s.raw.iter().any(|v| *v != 0) {
                    s.raw = [0; CHANNELS];
                    evs.push(Event::Channels { start: 0, values: vec![0; s.show.universes.0 as usize * UNIVERSE] });
                }
                s.group_masters.clear();
                evs.push(Event::GroupMasters { levels: BTreeMap::new() });
                s.zone_preview = None;
                s.master = 255;
                s.blackout = false;
                evs.push(Event::Master { v: 255 });
                evs.push(Event::Blackout { on: false });
                // Scène de départ : jouée par son playback (placé au premier emplacement libre s'il
                // n'est sur aucun, comme un GO MIDI), donc avec son fondu d'entrée.
                if let Some(t) = s.show.start_target {
                    let per = s.show.live.rows as usize * s.show.live.cols as usize;
                    let slot = match s.show.playbacks.iter().find(|p| p.target == t) {
                        Some(p) => p.slot,
                        None => {
                            let free = (0..per * 8).find(|i| !s.show.playbacks.iter().any(|p| p.slot == *i)).unwrap_or(0);
                            s.show.playback_assign(free, Some(t), None, None, None)?;
                            save = true;
                            free
                        }
                    };
                    if let Some(p) = s.show.playbacks.iter().find(|p| p.slot == slot) {
                        s.pb.toggle(p, Instant::now());
                    }
                }
                evs.push(Event::PlaybackState { list: s.pb.states() });
            }
            Command::SoundSet { mut config } => {
                config.gain = if config.gain.is_finite() { config.gain.clamp(0.2, 5.0) } else { 1.0 };
                self.sound.configure(&config);
                s.sound_cfg = config;
                self.save_sound(s);
                evs.push(sound_event(s));
            }
            Command::SoundScan => {
                (s.sound_devices, s.sound_outputs) = crate::sound::Sound::devices();
                evs.push(sound_event(s));
            }
            Command::PresetApply { id } => {
                let p = s.show.presets.iter().find(|p| p.id == id).ok_or("preset introuvable")?.clone();
                let mut applied = 0;
                for fid in s.selection.clone() {
                    let Some(v) = s.show.preset_values(&p, fid) else { continue };
                    let Some(&ri) = s.id_map.get(&fid) else { continue };
                    let r = &s.resolved[ri];
                    if v.len() != r.channels.len() {
                        continue;
                    }
                    for (pos, x) in v.iter().enumerate() {
                        if let Some(x) = x {
                            prog_set(&mut s.programmer, r, pos, *x);
                        }
                    }
                    if p.kind == PresetKind::Intensity {
                        s.dim_zero.remove(&fid);
                    }
                    s.prog_refs.entry(fid).or_default().insert(p.kind, id);
                    applied += 1;
                }
                if applied == 0 {
                    return Err(if s.selection.is_empty() {
                        "sélectionnez d'abord des fixtures".into()
                    } else {
                        format!("« {} » n'a pas de valeurs pour ces fixtures (ni pour des fixtures du même modèle)", p.name)
                    });
                }
                evs.push(Event::Programmer { values: s.programmer.clone() });
            }
            Command::PresetRecord { id, name, kind } => {
                let ids: Vec<u32> = if s.selection.is_empty() { s.programmer.keys().copied().collect() } else { s.selection.clone() };
                let mut values = show::Values::new();
                for fid in &ids {
                    let (Some(vals), Some(&ri)) = (s.programmer.get(fid), s.id_map.get(fid)) else { continue };
                    values.insert(*fid, family_values(&s.resolved[ri], vals, kind));
                }
                let pid = s.show.preset_record(id, name, kind, values)?;
                // Ces fixtures portent désormais ce preset (pour l'enregistrement des scènes).
                for fid in ids {
                    if s.programmer.contains_key(&fid) {
                        s.prog_refs.entry(fid).or_default().insert(kind, pid);
                    }
                }
                save = true;
            }
            Command::PresetRename { id, name } => {
                s.show.preset_rename(id, &name)?;
                save = true;
            }
            Command::PresetDelete { id } => {
                s.show.preset_delete(id);
                for kinds in s.prog_refs.values_mut() {
                    kinds.retain(|_, p| *p != id);
                }
                save = true;
            }
            Command::StartTarget { target } => {
                if target.is_some_and(|t| !s.show.target_exists(t)) {
                    return Err("scène, chaser ou liste de cues introuvable".into());
                }
                s.show.start_target = target;
                save = true;
            }
            Command::AiLock { on } => {
                s.ai_lock = on;
                let body = serde_json::to_vec_pretty(&McpFile { locked: on }).unwrap_or_default();
                if let Err(e) = fs::write(self.data_dir.join("mcp.json"), body) {
                    tracing::error!("data/mcp.json : {e}");
                }
                evs.push(Event::AiLock { on });
            }
            Command::SetlistSave { setlist } => {
                let ids: Vec<u32> = s.show.timelines.iter().map(|t| t.id).collect();
                let sl = setlist.sanitize(|id| ids.contains(&id));
                if sl != s.show.setlist {
                    s.show.setlist = sl;
                    s.dirty = true;
                    self.autosave(s);
                    evs.push(Event::Setlist { setlist: s.show.setlist.clone() });
                    evs.push(project_event(s));
                }
            }
            Command::SetlistPlay { index } => {
                if s.show.setlist.items.is_empty() {
                    return Err("l'enchaînement est vide : ajoutez-y des timelines".into());
                }
                setlist_after = Some((Some(index.unwrap_or(0).min(s.show.setlist.items.len() - 1)), true));
            }
            Command::SetlistNext | Command::SetlistPrev => {
                // Position courante : celle de l'enchaînement, sinon la timeline choisie si elle y figure.
                let n = s.show.setlist.items.len();
                let cur = s.tl.set_pos.or_else(|| s.tl.current.and_then(|id| s.show.setlist.items.iter().position(|x| *x == id)));
                let next = match (cmd_is_next, cur) {
                    (true, Some(i)) => (i + 1 < n).then_some(i + 1),
                    (true, None) => (n > 0).then_some(0),
                    (false, Some(i)) => Some(i.saturating_sub(1)),
                    (false, None) => None,
                };
                if next.is_none() && n == 0 {
                    return Err("l'enchaînement est vide : ajoutez-y des timelines".into());
                }
                setlist_after = Some((next, true));
            }
            Command::TimelineDelete { id } => {
                s.show.timelines.retain(|t| t.id != id);
                let before = s.show.setlist.items.len();
                s.show.setlist.items.retain(|x| *x != id);
                if s.show.setlist.items.len() != before {
                    evs.push(Event::Setlist { setlist: s.show.setlist.clone() });
                }
                if s.tl.current == Some(id) {
                    s.tl.current = None;
                    s.tl.active = false;
                    self.audio.pause();
                }
                self.timelines_changed(s, &mut evs);
            }
            Command::TimelineSelect { id } => {
                if let Some(id) = id {
                    timeline_mut(s, id)?;
                }
                if s.tl.current != id {
                    s.tl.current = id;
                    s.tl.active = false;
                    s.tl.recording = false;
                    // Choix manuel d'une autre timeline : fin de l'enchaînement en cours.
                    s.tl.set_pos = None;
                    s.tl.next_at = None;
                    self.audio.pause();
                    self.audio.seek(0.0);
                }
            }
            Command::ClipSave { timeline, clip } => {
                let target_ok = match clip.target {
                    ClipTarget::Scene(id) => s.show.scenes.iter().any(|x| x.id == id),
                    ClipTarget::Chaser(id) => s.show.chasers.iter().any(|x| x.id == id),
                    ClipTarget::Quick(_) => true,
                };
                if !target_ok {
                    return Err("scène ou chaser introuvable".into());
                }
                timeline_mut(s, timeline)?.save_clip(clip);
                self.timelines_changed(s, &mut evs);
            }
            Command::ClipDelete { timeline, ids } => {
                timeline_mut(s, timeline)?.clips.retain(|c| !ids.contains(&c.id));
                s.tl.rec.retain(|_, (id, _)| !ids.contains(id));
                self.timelines_changed(s, &mut evs);
            }
            // Pendant la pause entre deux morceaux d'un enchaînement, ▶ lance le suivant sans attendre.
            Command::TlPlay | Command::TlToggle if s.tl.next_at.is_some() && !self.audio.playing() => {
                setlist_after = Some((s.tl.set_pos.map(|i| i + 1), true));
            }
            Command::TlPlay => self.tl_play(s, &mut evs)?,
            Command::TlToggle => {
                if self.audio.playing() {
                    self.audio.pause();
                } else {
                    self.tl_play(s, &mut evs)?;
                }
            }
            Command::TlPause => self.audio.pause(),
            Command::TlStop => {
                self.audio.pause();
                self.audio.seek(0.0);
                s.tl.active = false;
                s.tl.recording = false;
                s.tl.set_pos = None;
                s.tl.next_at = None;
            }
            Command::TlSeek { at } => {
                if at.is_finite() && s.tl.current.is_some() {
                    self.audio.seek(at);
                    s.tl.active = true;
                }
            }
            Command::TlRecord { on } => {
                s.tl.recording = on && s.tl.current.is_some();
            }
            Command::TlVolume { v } => {
                if v.is_finite() {
                    self.audio.set_volume(v);
                }
            }
            Command::SetList { chs, v } => {
                for ch in chs.into_iter().filter(|c| *c < CHANNELS) {
                    if s.raw[ch] != v {
                        s.raw[ch] = v;
                        evs.push(Event::Channels { start: ch, values: vec![v] });
                    }
                }
            }
        }
        // Masters de groupes supprimés ou d'un autre show.
        if save || loaded {
            let groups = &s.show.groups;
            let before = s.group_masters.len();
            s.group_masters.retain(|id, _| !loaded && groups.iter().any(|g| g.id == *id));
            if s.group_masters.len() != before {
                evs.push(Event::GroupMasters { levels: s.group_masters.clone() });
            }
        }
        if save {
            s.dirty = true;
            rebuild(s, &lib);
        }
        if save || loaded {
            evs.extend(structure_events(s));
        } else if evs.iter().any(|e| matches!(e, Event::Programmer { .. })) {
            evs.push(Event::ProgRefs { refs: valid_refs(s) });
        }
        if save || loaded || list_changed {
            evs.push(project_event(s));
            self.autosave(s);
        }
        if list_changed {
            evs.push(Event::Projects { list: project::list(&self.data_dir) });
        }
        // Lecture de la timeline : timeline supprimée ou absente du show chargé.
        if s.tl.current.is_some_and(|id| !s.show.timelines.iter().any(|t| t.id == id)) {
            s.tl.current = None;
            s.tl.active = false;
            s.tl.recording = false;
            self.audio.pause();
        }
        if loaded || s.tl.current.is_none() {
            s.tl.set_pos = None;
            s.tl.next_at = None;
        }
        let wanted = s
            .tl
            .current
            .and_then(|id| s.show.timelines.iter().find(|t| t.id == id))
            .and_then(|t| t.audio.clone())
            .map(|a| self.audio_dir().join(a));
        drop(guard);
        drop(lib);
        for e in evs {
            self.emit(e);
        }
        if let Some((idx, play)) = setlist_after {
            self.setlist_go(idx, play);
            return Ok(());
        }
        // Musique de la timeline choisie (chargée hors verrou : décodage de l'en-tête).
        if self.audio.file() != wanted {
            self.audio.load(wanted);
        }
        self.send_transport(true);
        Ok(())
    }

    /// Lance la timeline choisie : relâche d'abord le live (`release_live`) pour que rien ne la
    /// masque, puis démarre la musique, dont l'horloge pilote la position.
    fn tl_play(&self, s: &mut State, evs: &mut Vec<Event>) -> Result<(), String> {
        if s.tl.current.is_none() {
            return Err("choisissez d'abord une timeline (onglet Timeline)".into());
        }
        evs.extend(release_live(s));
        s.tl.active = true;
        self.audio.play();
        Ok(())
    }

    /// Timelines modifiées : projet modifié, sauvegarde automatique, diffusion.
    fn timelines_changed(&self, s: &mut State, evs: &mut Vec<Event>) {
        s.dirty = true;
        self.autosave(s);
        evs.push(Event::Timelines { timelines: s.show.timelines.clone() });
        evs.push(project_event(s));
    }

    /// Dossier des musiques des timelines (data/audio).
    pub fn audio_dir(&self) -> PathBuf {
        self.data_dir.join("audio")
    }

    /// État de lecture courant (le lecteur audio a son propre verrou, pris ici sous le verrou d'état :
    /// le rendu, lui, lit le lecteur avant de prendre l'état, jamais l'inverse en même temps).
    fn transport_of(&self, s: &State) -> Transport {
        Transport {
            current: s.tl.current,
            playing: self.audio.playing(),
            active: s.tl.active,
            pos: (self.audio.pos() * 1000.0).round() / 1000.0,
            music: self.audio.duration(),
            recording: s.tl.recording,
            audio: self.audio.file().and_then(|f| f.file_name().map(|n| n.to_string_lossy().into_owned())),
            error: self.audio.error(),
            setlist: s.tl.set_pos,
            next_in: s.tl.next_at.map(|at| (at.saturating_duration_since(Instant::now()).as_secs_f64() * 10.0).ceil() / 10.0),
        }
    }

    /// Passe au morceau `idx` de l'enchaînement (None : fin de l'enchaînement) et le lance si
    /// `play`. Charge sa musique hors verrou.
    fn setlist_go(&self, idx: Option<usize>, play: bool) {
        let path = {
            let mut s = self.state.lock().unwrap();
            s.tl.next_at = None;
            let id = idx.and_then(|i| s.show.setlist.items.get(i).copied()).filter(|id| s.show.timelines.iter().any(|t| t.id == *id));
            let Some(id) = id else {
                s.tl.set_pos = None;
                drop(s);
                self.send_transport(true);
                return;
            };
            s.tl.set_pos = idx;
            s.tl.current = Some(id);
            s.tl.recording = false;
            s.tl.active = play;
            if play {
                for e in release_live(&mut s) {
                    self.emit(e);
                }
            }
            s.show.timelines.iter().find(|t| t.id == id).and_then(|t| t.audio.clone()).map(|a| self.audio_dir().join(a))
        };
        self.audio.pause();
        if self.audio.file() != path {
            self.audio.load(path);
        }
        self.audio.seek(0.0);
        if play {
            self.audio.play();
        }
        self.send_transport(true);
    }

    /// État de lecture ; `force` : envoyé même s'il n'a pas changé de nature (position seule).
    fn send_transport(&self, force: bool) {
        let t = {
            let mut s = self.state.lock().unwrap();
            let t = self.transport_of(&s);
            if s.tl.sent.as_ref() == Some(&t) {
                return;
            }
            // Seule la position a changé pendant la lecture : au plus 10 fois par seconde.
            let pos_only = s.tl.sent.as_ref().is_some_and(|o| Transport { pos: t.pos, ..o.clone() } == t);
            let due = s.tl.sent_at.is_none_or(|at| at.elapsed() >= Duration::from_millis(100));
            if pos_only && !force && !due {
                return;
            }
            s.tl.sent = Some(t.clone());
            s.tl.sent_at = Some(Instant::now());
            t
        };
        self.emit(Event::Transport(t));
    }

    /// Calcule la trame DMX complète (tous les univers), appelée par la boucle de sortie à
    /// chaque trame. Voir `render_at` pour l'ordre des couches.
    pub fn render(&self, out: &mut [u8; CHANNELS]) {
        self.render_at(out, Instant::now());
    }

    /// Calcul d'une trame à l'instant `now`, couche par couche (chaque couche écrit par-dessus
    /// la précédente sur les canaux qu'elle touche) :
    /// 1. valeurs par défaut des canaux des fixtures patchées (0 ailleurs) ; avance des playbacks
    ///    et du tempo des effets (le tempo d'une timeline en lecture l'emporte) ;
    /// 2. timeline : clips (scènes, chasers) à la position de lecture ;
    /// 3. playbacks actifs (scènes, chasers), par-dessus la timeline ;
    /// 4. effets enregistrés dans les scènes jouées (playbacks et clips de timeline) ;
    /// 5. programmer (priorité sur les canaux qu'il touche, sauf un dimmer déjà animé par un
    ///    effet Beam de scène, qui en tient compte), et dimmers de groupe MIDI tenus à 0 ;
    /// 6. effets live (`apply_fx`) ;
    /// 7. boutons rapides (`apply_quick` : Magic, Strobe, Blinder) ;
    /// 8. faders bruts : HTP (le plus haut gagne) sur les intensités, LTP sinon, mais seulement
    ///    si aucune couche 5 à 7 n'a écrit le canal ;
    /// 9. zones pan/tilt (`apply_zones`), puis aperçu de limite de zone ;
    /// 10. dimmer virtuel des fixtures sans dimmer (`apply_vdim`), masters de groupe ;
    ///     puis machines à fumée, seules maîtresses de leurs canaux (`atmos`) ;
    /// 11. copie « avant master » (`pre`, affichée par les faders), puis grand master et blackout
    ///     sur les canaux soumis au master (dimmer, ou couleurs des fixtures sans dimmer, et
    ///     canaux non patchés).
    /// Les couches 1 à 7 calculent en f32 (fondus, mélanges) ; arrondi en octets avant l'étape 8.
    fn render_at(&self, out: &mut [u8; CHANNELS], now: Instant) {
        // Horloge de la timeline (lue avant le verrou d'état : le lecteur a son propre verrou).
        let (tl_pos, tl_playing) = (self.audio.pos(), self.audio.playing());
        let mut guard = self.state.lock().unwrap();
        let s = &mut *guard;
        s.tl.pos = tl_pos;
        s.tl.playing = tl_playing;
        record_timeline(s);
        // Masques par adresse : soumis au grand master, canal d'intensité (HTP), et écrit par
        // le programmer / les effets / les boutons rapides (le fader brut LTP ne passe plus).
        // Les canaux non patchés restent « intensité » et « master » : HTP et soumis au master.
        let mut master_mask = [true; CHANNELS];
        let mut intensity = [true; CHANNELS];
        let mut programmed = [false; CHANNELS];
        let mut f = [0f32; CHANNELS];
        for r in &s.resolved {
            for c in &r.channels {
                f[c.addr] = c.default as f32;
                master_mask[c.addr] = c.master;
                intensity[c.addr] = c.attr.is_intensity();
            }
        }
        s.fx.tick(now);
        // Timeline en lecture avec un tempo : les effets suivent le tempo et les temps du morceau.
        if tl_playing {
            if let Some((bpm, beat)) = live_timeline(s).and_then(|tl| Some((tl.bpm?, tl.beat_at(tl_pos)?))) {
                s.fx.bpm = bpm;
                s.fx.beat = beat;
            }
        }
        // Après le tempo : les chasers calés sur les temps lisent la même horloge que les effets.
        s.pb.tick(&s.show, now, s.fx.beat);
        // Timeline d'abord : les playbacks joués en live passent par-dessus.
        apply_timeline(s, &mut f);
        s.pb.apply(&s.show, &s.resolved, &s.id_map, &mut f, now, s.fx.beat);
        // Effets des scènes jouées par les playbacks (avant le programmer, qui garde la priorité).
        let scene_beam_dim;
        {
            // Canaux déplacés de leur valeur par défaut : centre des Move FX de scène.
            let mut pb_pos = [false; CHANNELS];
            for r in &s.resolved {
                for c in &r.channels {
                    pb_pos[c.addr] = f[c.addr] != c.default as f32;
                }
            }
            let mut scratch = [false; CHANNELS];
            let scenes_only = f;
            let layer = apply_scene_fx(s, &mut f, &mut scratch, &pb_pos);
            // Valeurs des scènes pour l'onglet Programmer : stables, un dimmer animé vaut sa crête.
            for r in &s.resolved {
                let dark = s.dim_zero.contains(&r.id);
                for c in &r.channels {
                    let v = if dark && c.attr == Attr::Dimmer {
                        0.0
                    } else if layer.dim[c.addr] {
                        layer.top[c.addr]
                    } else {
                        scenes_only[c.addr]
                    };
                    s.base[c.addr] = v.round().clamp(0.0, 255.0) as u8;
                }
            }
            scene_beam_dim = layer.dim;
        }
        for r in &s.resolved {
            let Some(prog) = s.programmer.get(&r.id) else { continue };
            for (pos, c) in r.channels.iter().enumerate() {
                if let Some(v) = prog.get(pos).copied().flatten() {
                    // Dimmer animé par un effet Beam d'une scène : déjà borné par ce dimmer.
                    if !scene_beam_dim[c.addr] {
                        f[c.addr] = v as f32;
                    }
                    programmed[c.addr] = true;
                }
            }
        }
        // Dimmer de groupe MIDI à 0 : il tient les fixtures éteintes, comme toute autre position du
        // fader tient son niveau (sauf valeur posée depuis dans le programmer).
        for r in s.resolved.iter().filter(|r| s.dim_zero.contains(&r.id)) {
            let prog = s.programmer.get(&r.id);
            for (pos, c) in r.channels.iter().enumerate().filter(|(_, c)| c.attr == Attr::Dimmer) {
                if prog.and_then(|e| e.get(pos).copied().flatten()).is_none() {
                    f[c.addr] = 0.0;
                }
            }
        }
        // Canaux positionnés par un playback ou le programmer (pour centrer les Move FX).
        let mut positioned = programmed;
        for r in &s.resolved {
            for c in &r.channels {
                if f[c.addr] != c.default as f32 {
                    positioned[c.addr] = true;
                }
            }
        }
        apply_fx(s, &mut f, &mut programmed, &positioned);
        apply_quick(s, &mut f, &mut programmed, now);
        for (o, v) in out.iter_mut().zip(f.iter()) {
            *o = v.round().clamp(0.0, 255.0) as u8;
        }
        // Faders bruts : HTP sur les intensités, LTP (seulement si non programmé) sinon.
        for i in 0..CHANNELS {
            let r = s.raw[i];
            if r > 0 {
                if intensity[i] {
                    out[i] = out[i].max(r);
                } else if !programmed[i] {
                    out[i] = r;
                }
            }
        }
        apply_zones(&s.resolved, out);
        if let Some((ids, [pan, tilt])) = &s.zone_preview {
            for r in s.resolved.iter().filter(|r| ids.contains(&r.id)) {
                write_raw16(r, Attr::Pan, *pan, out);
                write_raw16(r, Attr::Tilt, *tilt, out);
            }
        }
        apply_vdim(s, out);
        apply_group_masters(s, out);
        // Machines à fumée : canaux réservés, hors de toutes les couches et du master. Seul un fader
        // brut (vue Canaux) peut encore les monter, pour un essai.
        for (addr, v) in atmos::values(&s.show, &s.resolved, &s.atmos, now) {
            out[addr] = v.max(s.raw[addr]);
        }
        s.pre.copy_from_slice(out);
        // Grand master / blackout, arrondi au plus proche.
        let m = if s.blackout { 0 } else { s.master as u16 };
        if m < 255 {
            for i in 0..CHANNELS {
                if master_mask[i] {
                    out[i] = ((out[i] as u16 * m + 127) / 255) as u8;
                }
            }
        }
    }

    /// Suivi de la timeline à chaque trame : fin du show, clips enregistrés, position de lecture.
    /// En fin de morceau d'un enchaînement : arrêt (dernier morceau), suivant préparé en attente
    /// de ▶ (mode manuel), lancé aussitôt, ou programmé après la pause `gap` (`next_at`).
    fn timeline_tick(&self) {
        let pos = self.audio.pos();
        let playing = self.audio.playing();
        let mut evs = Vec::new();
        let mut end = None;
        // Enchaînement : morceau suivant à préparer (et à lancer ou non).
        let mut go: Option<(Option<usize>, bool)> = None;
        {
            let mut guard = self.state.lock().unwrap();
            let s = &mut *guard;
            if playing {
                if let Some(d) = s.tl.current.and_then(|id| s.show.timelines.iter().find(|t| t.id == id)).map(|t| t.duration) {
                    if pos >= d {
                        end = Some(d);
                        if let Some(i) = s.tl.set_pos {
                            let next = (i + 1 < s.show.setlist.items.len()).then_some(i + 1);
                            if next.is_none() {
                                s.tl.set_pos = None; // dernier morceau : fin de l'enchaînement
                            } else if !s.show.setlist.auto {
                                go = Some((next, false)); // suivant prêt, attend ▶
                            } else if s.show.setlist.gap <= 0.0 {
                                go = Some((next, true));
                            } else {
                                s.tl.next_at = Some(Instant::now() + Duration::from_secs_f64(s.show.setlist.gap));
                            }
                        }
                    }
                }
            }
            if s.tl.next_at.is_some_and(|at| Instant::now() >= at) {
                go = Some((s.tl.set_pos.map(|i| i + 1), true));
            }
            let due = s.tl.rec_sent_at.is_none_or(|at| at.elapsed() >= Duration::from_millis(500));
            if s.tl.rec_finished || (s.tl.rec_changed && due) {
                evs.push(Event::Timelines { timelines: s.show.timelines.clone() });
                s.tl.rec_changed = false;
                s.tl.rec_sent_at = Some(Instant::now());
                if std::mem::take(&mut s.tl.rec_finished) {
                    s.dirty = true;
                    self.autosave(s);
                    evs.push(project_event(s));
                }
            }
        }
        if let Some(d) = end {
            // Fin du show : arrêt sur la dernière image.
            self.audio.pause();
            self.audio.seek(d);
        }
        for e in evs {
            self.emit(e);
        }
        if let Some((idx, play)) = go {
            self.setlist_go(idx, play);
            return;
        }
        self.send_transport(end.is_some());
    }

    /// Appelée par la boucle de sortie après chaque trame envoyée (`buf` = trame après master).
    /// Fait le suivi de la timeline, envoie la trame aux visualiseurs 3D abonnés, puis diffuse
    /// les niveaux de sortie, l'état des playbacks, le temps et le retour MIDI
    /// (au plus 10 fois par seconde, seulement ce qui a changé).
    pub fn publish_levels(&self, buf: &[u8; CHANNELS]) {
        self.timeline_tick();
        self.sound_tick();
        // Seulement les univers du projet.
        let n = self.universes() * UNIVERSE;
        if self.frame_subs.load(std::sync::atomic::Ordering::Relaxed) > 0 {
            self.emit(Event::Frame { values: buf[..n].to_vec() });
        }
        let evs = {
            let mut guard = self.state.lock().unwrap();
            let s = &mut *guard;
            if s.levels_at.elapsed() < Duration::from_millis(100) {
                return;
            }
            let mut evs = Vec::new();
            if s.levels[..] != buf[..n] || s.levels_pre[..] != s.pre[..n] {
                s.levels = buf[..n].to_vec();
                s.levels_pre = s.pre[..n].to_vec();
                evs.push(Event::Levels { values: s.levels.clone(), pre: s.levels_pre.clone() });
            }
            if s.base_sent[..] != s.base[..n] {
                s.base_sent = s.base[..n].to_vec();
                evs.push(Event::Base { values: s.base_sent.clone() });
            }
            let states = s.pb.states();
            if states != s.pb_sent {
                s.pb_sent = states.clone();
                evs.push(Event::PlaybackState { list: states });
            }
            // Réglages temporaires des scènes éteintes : oubliés. Puis effets des scènes en cours.
            let active: Vec<u32> = s.pb.active_scenes(&s.show).into_iter().map(|(id, _)| id).collect();
            s.scene_fx.retain(|id, _| active.contains(id));
            let views = scene_fx_views(s);
            if views != s.scene_fx_sent {
                s.scene_fx_sent = views.clone();
                evs.push(Event::SceneFx { list: views });
            }
            let machines = atmos::views(&s.show, &s.resolved, &s.atmos, Instant::now());
            if machines != s.atmos_sent {
                s.atmos_sent = machines.clone();
                evs.push(Event::Atmos { machines });
            }
            midi_feedback(s);
            if s.fx.bpm != s.bpm_sent {
                s.bpm_sent = s.fx.bpm;
                evs.push(Event::Tempo { bpm: s.fx.bpm });
            }
            let beat = s.fx.beat.floor() as u64;
            if beat != s.beat_sent {
                s.beat_sent = beat;
                evs.push(Event::Beat { n: beat });
            }
            if evs.is_empty() {
                return;
            }
            s.levels_at = Instant::now();
            evs
        };
        for e in evs {
            self.emit(e);
        }
    }

    /// Nombre d'univers du projet (sorties USB / Art-Net, niveaux affichés).
    pub fn universes(&self) -> usize {
        self.state.lock().unwrap().show.universes.0 as usize
    }

    /// État de la sortie DMX USB (appelé par la boucle de sortie) ; diffusé s'il change.
    pub fn set_output_status(&self, status: OutputStatus) {
        {
            let mut s = self.state.lock().unwrap();
            if s.output == status {
                return;
            }
            s.output = status.clone();
        }
        self.emit(Event::Output(status));
    }

    /// Réglages Art-Net courants (lus à chaque trame par le thread de sortie).
    pub fn artnet_config(&self) -> ArtNetConfig {
        self.state.lock().unwrap().artnet.clone()
    }

    /// État de la sortie Art-Net (appelé par le thread Art-Net) ; diffusé s'il change.
    pub fn set_artnet_status(&self, status: ArtNetStatus) {
        let ev = {
            let mut s = self.state.lock().unwrap();
            if s.artnet_status == status {
                return;
            }
            s.artnet_status = status;
            Event::ArtNet { config: s.artnet.clone(), status: s.artnet_status.clone() }
        };
        self.emit(ev);
    }

    /// Nom et copie du projet courant (l'état n'est pas gardé verrouillé pendant l'export).
    fn project_copy(&self) -> (String, Show) {
        let s = self.state.lock().unwrap();
        (s.project.clone().unwrap_or_else(|| "Sans titre".into()), s.show.clone())
    }

    /// Projet courant seul, sans ses fichiers : (nom de fichier, contenu JSON).
    pub fn export_project(&self) -> (String, String) {
        let (name, show) = self.project_copy();
        (format!("{name}.lumidmx.json"), project::to_json(Some(&name), false, &show))
    }

    /// Paquet du projet courant, avec ses fixtures, musiques, gobos et formes : (nom de fichier, contenu).
    pub fn export_package(&self) -> Result<(String, Vec<u8>), String> {
        let (name, show) = self.project_copy();
        let zip = package::build(&name, &show, &self.data_dir, &|k| self.library.read().unwrap().get(k), &self.shapes())?;
        Ok((format!("{name}.{}", package::EXT), zip))
    }

    /// Ce que contiendra le paquet du projet courant, et ce qui manque sur ce PC.
    pub fn package_contents(&self) -> package::Contents {
        package::contents(&self.project_copy().1, &self.data_dir, &|k| self.library.read().unwrap().get(k), &self.shapes())
    }

    /// Importe un paquet (.lumidmx) ou un projet seul (.json) : ses fichiers sont copiés dans `data/`,
    /// puis il est enregistré dans `data/projects/` et ouvert. `replace` : que faire des fixtures,
    /// gobos et formes différents sur ce PC (None : les signaler sans rien importer).
    pub fn import_project(&self, filename: &str, data: &[u8], replace: Option<bool>) -> Result<package::Imported, package::Refused> {
        let mut added = package::Added::default();
        let file = if package::is_package(data) {
            let mut pkg = package::open(data)?;
            let defs = |k: &str| self.library.read().unwrap().get(k);
            if replace.is_none() {
                let list = pkg.conflicts(&self.data_dir, &defs, &self.shapes());
                if !list.is_empty() {
                    return Err(package::Refused::Conflicts(list));
                }
            }
            let replace = replace.unwrap_or(false);
            added = pkg.install(&self.data_dir, &defs, replace)?;
            for (shape, glb) in pkg.shapes_to_save(&self.data_dir, &self.shapes(), replace) {
                self.save_shape(shape, glb, replace)?;
                added.shapes += 1;
            }
            if added.fixtures > 0 {
                self.reload_library();
            }
            pkg.project
        } else {
            let mut file = project::parse(String::from_utf8_lossy(data).trim_start_matches('\u{feff}'))?;
            file.show.normalize();
            file
        };
        let stem = Path::new(filename).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let stem = stem.trim_end_matches(".json").trim_end_matches(".lumidmx").to_string();
        let wanted = file.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or(stem);
        let wanted = project::safe_name(&project::sanitize(&wanted)).unwrap_or_else(|_| "Projet importé".into());
        let name = project::unique_name(&self.data_dir, &wanted);
        project::write(&project::path(&self.data_dir, &name), Some(&name), false, &file.show)?;
        let evs = {
            let lib = self.library.read().unwrap();
            let mut guard = self.state.lock().unwrap();
            let s = &mut *guard;
            Self::load_show(s, &lib, file.show, Some(name.clone()));
            self.autosave(s);
            let mut evs = structure_events(s);
            evs.push(project_event(s));
            evs.push(Event::Projects { list: project::list(&self.data_dir) });
            evs
        };
        for e in evs {
            self.emit(e);
        }
        tracing::info!("projet importé : {name} ({added:?})");
        Ok(package::Imported { name, added, missing: self.package_contents().missing })
    }

    /// Liste de la bibliothèque de fixtures (pour le choix au patch).
    pub fn library_entries(&self) -> Vec<LibraryEntry> {
        self.library.read().unwrap().entries()
    }

    /// Importe un fichier de fixture (.qxf ou .json) dans le dossier utilisateur.
    pub fn import_fixture(&self, filename: &str, data: &[u8]) -> Result<String, String> {
        let base = Path::new(filename).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let safe: String = base
            .chars()
            .map(|c| if c.is_alphanumeric() || "._- +()".contains(c) { c } else { '_' })
            .collect();
        if safe.is_empty() || safe.starts_with('.') {
            return Err("nom de fichier invalide".into());
        }
        let def = Library::parse_bytes(&safe, data, None, "utilisateur")?;
        let dir = self.data_dir.join("fixtures");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        fs::write(dir.join(&safe), data).map_err(|e| format!("écriture impossible : {e}"))?;
        self.reload_library();
        tracing::info!("fixture importée : {} ({safe})", def.key);
        Ok(def.key)
    }

    /// Relit la bibliothèque et met à jour le patch (définitions modifiées).
    fn reload_library(&self) {
        let new_lib = load_library(&self.data_dir.join("fixtures"));
        let count = new_lib.len();
        *self.library.write().unwrap() = new_lib;
        let evs = {
            let lib = self.library.read().unwrap();
            let mut s = self.state.lock().unwrap();
            rebuild(&mut s, &lib);
            let mut evs = structure_events(&s);
            evs.push(Event::Library { count });
            evs
        };
        for e in evs {
            self.emit(e);
        }
    }

    /// Définition éditable d'une fixture de la bibliothèque.
    pub fn fixture_def(&self, key: &str) -> Option<EditDef> {
        self.library.read().unwrap().get(key).map(|d| EditDef::from(&*d))
    }

    /// Enregistre une définition (créée ou modifiée dans l'éditeur) dans le dossier utilisateur,
    /// au format QLC+. Une fixture intégrée modifiée est ainsi remplacée par la version utilisateur.
    pub fn save_fixture(&self, mut d: EditDef) -> Result<String, String> {
        d.validate()?;
        let text = qxf::write(&d);
        let parsed = qxf::parse(&text, "utilisateur")?; // garde-fou : relisible
        let dir = self.data_dir.join("fixtures");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        fs::write(dir.join(d.file_name()), text).map_err(|e| format!("écriture impossible : {e}"))?;
        self.reload_library();
        tracing::info!("fixture enregistrée : {}", parsed.key);
        Ok(parsed.key)
    }

    /// Formes 3D de l'utilisateur.
    pub fn shapes(&self) -> Vec<crate::shapes::Shape> {
        self.shapes.read().unwrap().clone()
    }

    /// Fichier .glb d'une forme (None : forme inconnue ou recette).
    pub fn shape_model(&self, kind: &str) -> Option<PathBuf> {
        self.shapes.read().unwrap().iter().find(|s| s.kind == kind && s.model).map(|s| crate::shapes::dir(&self.data_dir).join(format!("{}.glb", s.kind)))
    }

    /// Ajoute ou remplace une forme : modèle `glb`, sinon recette `parts`.
    pub fn save_shape(&self, mut shape: crate::shapes::Shape, glb: Option<&[u8]>, replace: bool) -> Result<crate::shapes::Shape, String> {
        shape.validate()?;
        match glb {
            Some(b) => {
                crate::shapes::check_glb(b)?;
                shape.parts.clear();
            }
            None if shape.parts.is_empty() => return Err("forme vide : au moins une pièce dans « parts »".into()),
            None => {}
        }
        shape.model = glb.is_some();
        let list = {
            let mut list = self.shapes.write().unwrap();
            let old = list.iter().find(|s| s.kind == shape.kind).map(|s| (s.label.clone(), s.rev));
            if let (Some((label, _)), false) = (&old, replace) {
                return Err(format!("la forme « {label} » existe déjà"));
            }
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(1);
            shape.rev = now.max(old.map_or(0, |o| o.1 + 1));
            crate::shapes::save(&self.data_dir, &shape, glb)?;
            list.retain(|s| s.kind != shape.kind);
            list.push(shape.clone());
            crate::shapes::sort(&mut list);
            list.clone()
        };
        tracing::info!("forme 3D enregistrée : {} ({})", shape.label, shape.kind);
        self.emit(Event::Shapes { list });
        Ok(shape)
    }

    /// Supprime une forme ; les éléments qui l'utilisent restent sur le plateau, dessinés en boîte.
    pub fn remove_shape(&self, kind: &str) -> Result<(), String> {
        let list = {
            let mut list = self.shapes.write().unwrap();
            if !list.iter().any(|s| s.kind == kind) {
                return Err("forme introuvable".into());
            }
            crate::shapes::remove(&self.data_dir, kind)?;
            list.retain(|s| s.kind != kind);
            list.clone()
        };
        self.emit(Event::Shapes { list });
        Ok(())
    }

    /// Dossier des images de gobos (data/gobos).
    pub fn gobo_dir(&self) -> PathBuf {
        self.data_dir.join("gobos")
    }

    // ---- MIDI ---------------------------------------------------------------------------

    /// Mappings MIDI / clavier modifiés : ils font partie du projet.
    fn save_midi(&self, st: &mut State) {
        st.dirty = true;
        self.autosave(st);
        self.emit(project_event(st));
    }

    /// Anciennes versions : mappings dans `data/midi.json`, communs à tous les projets. On les
    /// recopie dans le projet courant et dans chaque projet enregistré qui n'en a pas, puis le
    /// fichier est renommé `midi.json.bak`.
    fn migrate_midi(data_dir: &Path, show: &mut Show) {
        let old = data_dir.join("midi.json");
        if !old.exists() {
            return;
        }
        let cfg = midimap::MidiConfig::load(&old);
        if cfg.maps.is_empty() && cfg.keys.is_empty() {
            let _ = fs::rename(&old, data_dir.join("midi.json.bak"));
            return;
        }
        if show.midi.maps.is_empty() && show.midi.keys.is_empty() {
            show.midi = cfg.clone();
        }
        for info in project::list(data_dir) {
            let path = project::path(data_dir, &info.name);
            match project::read(&path) {
                Ok(mut f) if f.show.midi.maps.is_empty() && f.show.midi.keys.is_empty() => {
                    f.show.midi = cfg.clone();
                    if let Err(e) = project::write(&path, f.name.as_deref(), false, &f.show) {
                        tracing::error!("mappings MIDI non recopiés dans « {} » : {e}", info.name);
                        return; // on garde midi.json pour réessayer au prochain démarrage
                    }
                }
                _ => {}
            }
        }
        match fs::rename(&old, data_dir.join("midi.json.bak")) {
            Ok(_) => tracing::info!("mappings MIDI déplacés dans les projets (ancien fichier : midi.json.bak)"),
            Err(e) => tracing::error!("renommage de midi.json impossible : {e}"),
        }
    }

    /// Contrôleurs détectés par le thread MIDI.
    pub fn set_midi_devices(&self, inputs: Vec<String>, outputs: Vec<String>) {
        let ev = {
            let mut s = self.state.lock().unwrap();
            if s.midi_inputs == inputs && s.midi_outputs == outputs {
                return;
            }
            s.midi_inputs = inputs;
            s.midi_outputs = outputs;
            s.midi_fb.clear(); // un contrôleur rebranché doit recevoir tout l'état
            midi_state(&s)
        };
        self.emit(ev);
    }

    /// Messages de retour d'état à envoyer (appelé par le thread MIDI).
    pub fn take_midi_feedback(&self) -> Vec<(String, Vec<u8>)> {
        std::mem::take(&mut self.state.lock().unwrap().midi_queue)
    }

    /// Message MIDI reçu d'un contrôleur (nom normalisé) : apprentissage ou exécution des actions.
    pub fn midi_in(&self, device: &str, bytes: &[u8]) {
        let Some((kind, channel, number, value)) = midimap::parse(bytes) else { return };
        self.midi_msg(device, kind, channel, number, value, true);
    }

    /// Message d'un contrôleur, réel (`real` : moniteur et apprentissage) ou virtuel (son en
    /// direct : ni moniteur, qu'il inonderait, ni apprentissage, qu'il déclencherait sans cesse).
    fn midi_msg(&self, device: &str, kind: MsgKind, channel: u8, number: u8, value: u8, real: bool) {
        let msg = MidiMsg { device: device.to_string(), kind, channel, number, value };
        let mut evs = if real { vec![Event::MidiIn(msg)] } else { vec![] };
        let mut cmds = Vec::new();
        {
            let mut guard = self.state.lock().unwrap();
            let s = &mut *guard;
            // Apprentissage : on ignore les relâchements (note off, CC à 0 d'un bouton).
            if real && s.midi_learn.is_some() && value > 0 {
                let action = s.midi_learn.take().unwrap();
                let id = s.show.midi.set(device, kind, channel, number, action);
                s.midi_fb.remove(&id);
                self.save_midi(s);
                evs.push(Event::MidiMaps { maps: s.show.midi.maps.clone() });
                evs.push(midi_state(s));
            } else {
                let press = value > 63 || (kind == MsgKind::Note && value > 0);
                let matching: Vec<MidiMap> = s
                    .show
                    .midi
                    .maps
                    .iter()
                    .filter(|m| (m.device.is_empty() || m.device == device) && m.kind == kind && m.channel == channel && m.number == number)
                    .cloned()
                    .collect();
                for m in matching {
                    // Valeur reçue = valeur connue du contrôleur : pas d'écho vers un fader motorisé.
                    s.midi_fb.insert(m.id, value);
                    cmds.extend(action_commands(s, &m.action, value, press, &mut evs));
                }
            }
        }
        self.run(evs, cmds);
    }

    /// Touche du clavier (appuyée / relâchée) : exécute les actions qui lui sont affectées.
    pub fn key_press(&self, key: &str, down: bool) {
        let mut evs = Vec::new();
        let mut cmds = Vec::new();
        {
            let mut guard = self.state.lock().unwrap();
            let s = &mut *guard;
            let actions: Vec<MidiAction> = s.show.midi.keys.iter().filter(|k| k.key == key).map(|k| k.action.clone()).collect();
            for a in actions {
                cmds.extend(action_commands(s, &a, if down { 127 } else { 0 }, down, &mut evs));
            }
        }
        self.run(evs, cmds);
    }

    /// Diffuse les événements puis exécute les commandes produites par une action MIDI /
    /// clavier, une fois le verrou d'état relâché (`apply` le reprend).
    fn run(&self, evs: Vec<Event>, cmds: Vec<Command>) {
        for e in evs {
            self.emit(e);
        }
        for c in cmds {
            if let Err(e) = self.apply(c) {
                tracing::debug!("action MIDI / clavier : {e}");
            }
        }
    }
}

/// Masters de groupe : les canaux soumis au master (dimmer, ou couleurs sans dimmer) des fixtures
/// de chaque groupe sont multipliés par son niveau (produit si une fixture est dans plusieurs groupes).
fn apply_group_masters(s: &State, out: &mut [u8; CHANNELS]) {
    if s.group_masters.is_empty() {
        return;
    }
    let mut factor: HashMap<u32, f32> = HashMap::new();
    for g in &s.show.groups {
        if let Some(&v) = s.group_masters.get(&g.id) {
            for id in &g.fixtures {
                *factor.entry(*id).or_insert(1.0) *= v as f32 / 255.0;
            }
        }
    }
    for (r, k) in per_address(&s.resolved, |id| factor.get(&id).copied()) {
        for c in r.channels.iter().filter(|c| c.master) {
            out[c.addr] = (out[c.addr] as f32 * k).round() as u8;
        }
    }
}


/// Position du fader « dimmer de groupe » (retour vers un fader motorisé) : le dimmer du programmer
/// de la première fixture à dimmer s'il est tenu, 0 si le fader tient le groupe éteint, sinon
/// l'intensité donnée par les scènes en cours (la plus haute du groupe).
/// None si le groupe n'a aucune fixture à dimmer.
fn group_dimmer_level(s: &State, group: u32) -> Option<u8> {
    let g = s.show.groups.iter().find(|g| g.id == group)?;
    let r = s.resolved.iter().find(|r| g.fixtures.contains(&r.id) && r.channels.iter().any(|c| c.attr == Attr::Dimmer))?;
    let pos = r.channels.iter().position(|c| c.attr == Attr::Dimmer && !c.fine)?;
    if let Some(v) = s.programmer.get(&r.id).and_then(|e| e.get(pos).copied().flatten()) {
        return Some(v);
    }
    if s.dim_zero.contains(&r.id) {
        return Some(0);
    }
    let top = s
        .pb
        .on_targets(&s.show)
        .into_iter()
        .map(|(target, step, level)| level * target_dimmer(s, target, step, &g.fixtures))
        .fold(0.0, f32::max);
    Some(top.round().clamp(0.0, 255.0) as u8)
}

/// Intensité (0..255) donnée à des fixtures par une scène, un chaser ou une liste de cues : valeur
/// stable, sans les fondus ni les battements d'effet, pour ne pas agiter un fader motorisé (un
/// chaser compte pour le plus haut de ses pas).
fn target_dimmer(s: &State, target: Target, step: usize, ids: &[u32]) -> f32 {
    let scene_dimmer = |id: u32| s.show.scenes.iter().find(|sc| sc.id == id).and_then(|sc| scene_dimmer(s, sc, ids));
    match target {
        Target::Scene(id) => scene_dimmer(id),
        Target::Chaser(id) => {
            let ch = s.show.chasers.iter().find(|c| c.id == id);
            ch.and_then(|c| c.steps.iter().filter_map(|id| scene_dimmer(*id)).reduce(f32::max))
        }
        // Avec suivi, une cue sans intensité garde celle de la précédente.
        Target::CueList(id) => s.show.cuelists.iter().find(|l| l.id == id).and_then(|l| {
            let past = if l.tracking { step + 1 } else { 1 };
            l.cues.iter().take(step + 1).rev().take(past).find_map(|c| scene_dimmer(c.scene))
        }),
    }
    .unwrap_or(0.0)
}

/// Plus haute intensité (0..255) qu'une scène donne à ces fixtures : crête de l'effet Beam si leur
/// dimmer est animé, sinon valeur du dimmer. None si elle n'y touche pas.
fn scene_dimmer(s: &State, scene: &Scene, ids: &[u32]) -> Option<f32> {
    ids.iter()
        .filter_map(|id| {
            let r = &s.resolved[*s.id_map.get(id)?];
            let pos = r.channels.iter().position(|c| c.attr == Attr::Dimmer && !c.fine)?;
            let beam = scene_effects(s, scene)
                .iter()
                .rev()
                .find(|e| e.on && e.params.level > 0.0 && e.shape.category() == FxCategory::Beam && e.fixtures.contains(id));
            match beam {
                Some(e) => Some(255.0 * e.params.level),
                None => scene.values.get(id)?.get(pos).copied().flatten().map(|v| v as f32),
            }
        })
        .reduce(f32::max)
}

/// Fixtures d'un groupe sans canal dimmer (leur intensité passe par les couleurs).
fn dimmerless(s: &State, group: u32) -> Vec<u32> {
    let Some(g) = s.show.groups.iter().find(|g| g.id == group) else { return vec![] };
    s.resolved
        .iter()
        .filter(|r| g.fixtures.contains(&r.id) && !r.channels.iter().any(|c| c.attr == Attr::Dimmer))
        .map(|r| r.id)
        .collect()
}

/// Fixtures concernées par un réglage qui dose la sortie, une seule fois par adresse : si plusieurs
/// appareils partagent la même, le réglage le plus bas vaut pour tous (sans se multiplier).
fn per_address<T: PartialOrd>(resolved: &[Resolved], get: impl Fn(u32) -> Option<T>) -> Vec<(&Resolved, T)> {
    let mut out: Vec<(&Resolved, T)> = Vec::new();
    for r in resolved {
        let Some(v) = get(r.id) else { continue };
        match out.iter_mut().find(|(o, _)| same_address(o, r)) {
            Some(o) => {
                if v < o.1 {
                    o.1 = v;
                }
            }
            None => out.push((r, v)),
        }
    }
    out
}

/// Deux fixtures patchées à la même adresse (donc identiques).
fn same_address(a: &Resolved, b: &Resolved) -> bool {
    matches!((a.channels.first(), b.channels.first()), (Some(x), Some(y)) if x.addr == y.addr)
}

/// Dimmer virtuel : les canaux d'intensité soumis au master (couleurs) des fixtures sans dimmer.
fn apply_vdim(s: &State, out: &mut [u8; CHANNELS]) {
    for (r, v) in per_address(&s.resolved, |id| s.vdim.get(&id).copied()) {
        for c in r.channels.iter().filter(|c| c.master) {
            out[c.addr] = (out[c.addr] as u32 * v as u32 / 255) as u8;
        }
    }
}

/// Commandes correspondant à une action MIDI ou clavier.
/// `value` : 0..127 (CC, vélocité, ou 127 / 0 pour une touche) ; `press` : appui (sinon relâchement).
/// Principe : une action ne modifie pas l'état directement (sauf la page MIDI) ; elle est traduite
/// en `Command` ordinaires, exécutées ensuite par `Engine::run` → `apply`, exactement comme si
/// elles venaient de l'interface. Les index de playbacks sont relatifs à la page MIDI courante.
fn action_commands(s: &mut State, action: &MidiAction, value: u8, press: bool, evs: &mut Vec<Event>) -> Vec<Command> {
    let per = s.show.live.rows as usize * s.show.live.cols as usize;
    let slot = |i: usize| s.midi_page * per + i;
    let v = value as f32 / 127.0;
    let fx_id = |cat: FxCategory, sl: u8| s.fx.effects.iter().find(|e| e.category == cat && e.slot == sl).map(|e| e.id);
    // Emplacement d'une scène / d'un chaser ; s'il n'est sur aucun, premier emplacement libre (à affecter).
    let target_slot = |t: Target| -> (usize, bool) {
        if let Some(p) = s.show.playbacks.iter().find(|p| p.target == t) {
            return (p.slot, false);
        }
        let free = (0..per * 8).find(|i| !s.show.playbacks.iter().any(|p| p.slot == *i)).unwrap_or(0);
        (free, true)
    };
    let assign = |slot: usize, target: Target| Command::PlaybackAssign { slot, target: Some(target), fade_in_ms: None, fade_out_ms: None, button: None };
    let mut cmds = Vec::new();
    match action {
        MidiAction::PlaybackLevel { index } => cmds.push(Command::PlaybackLevel { slot: slot(*index), v }),
        MidiAction::PlaybackGo { index } if press => cmds.push(Command::PlaybackToggle { slot: slot(*index) }),
        MidiAction::PlaybackFlash { index } => cmds.push(Command::PlaybackFlash { slot: slot(*index), on: press }),
        MidiAction::PlaybackNext { index } if press => cmds.push(Command::PlaybackNext { slot: slot(*index) }),
        MidiAction::Master => cmds.push(Command::Master { v: (value as u16 * 255 / 127) as u8 }),
        MidiAction::Blackout if press => cmds.push(Command::Blackout { on: !s.blackout }),
        MidiAction::Tap if press => cmds.push(Command::Tap),
        MidiAction::FxToggle { category, slot } if press => {
            if let Some(id) = fx_id(*category, *slot) {
                cmds.push(Command::FxToggle { id, on: None });
            }
        }
        MidiAction::FxLevel { category, slot } => {
            if let Some(id) = fx_id(*category, *slot) {
                cmds.push(Command::FxUpdate { id, patch: FxPatch { level: Some(v), ..Default::default() } });
            }
        }
        MidiAction::FxAllOff if press => cmds.push(Command::FxAllOff { category: None }),
        MidiAction::ReleaseAll if press => cmds.push(Command::PlaybackReleaseAll),
        MidiAction::ArmedGo if press => cmds.push(Command::PlaybackArmedGo),
        MidiAction::TimelinePlay if press => cmds.push(Command::TlToggle),
        MidiAction::TimelineStop if press => cmds.push(Command::TlStop),
        MidiAction::Reset if press => cmds.push(Command::Reset),
        MidiAction::CueBack { target } if press => {
            if let Some(p) = s.show.playbacks.iter().find(|p| p.target == *target) {
                cmds.push(Command::CueBack { slot: p.slot });
            }
        }
        MidiAction::SetlistNext if press => cmds.push(Command::SetlistNext),
        MidiAction::AtmosRun if press => cmds.push(Command::AtmosRun { fixture: None, on: None }),
        MidiAction::AtmosJet if press => cmds.push(Command::AtmosJet { fixture: None }),
        MidiAction::TargetGo { target } if press => {
            let (sl, new) = target_slot(*target);
            if new {
                cmds.push(assign(sl, *target));
            }
            cmds.push(Command::PlaybackToggle { slot: sl });
        }
        MidiAction::TargetFlash { target } => {
            let (sl, new) = target_slot(*target);
            if new && press {
                cmds.push(assign(sl, *target));
            }
            if !new || press {
                cmds.push(Command::PlaybackFlash { slot: sl, on: press });
            }
        }
        MidiAction::DmxChannels { channels } => {
            let chs = channels.iter().filter(|c| (1..=CHANNELS as u16).contains(c)).map(|c| *c as usize - 1).collect();
            cmds.push(Command::SetList { chs, v: (value as u16 * 255 / 127) as u8 });
        }
        MidiAction::GroupDimmer { group } => {
            cmds.push(Command::GroupDimmer { group: *group, v: (value as u16 * 255 / 127) as u8 });
        }
        MidiAction::GroupMaster { group } => cmds.push(Command::GroupMaster { group: *group, v: (value as u16 * 255 / 127) as u8 }),
        MidiAction::Quick { kind } => {
            if s.show.quick.get(*kind).hold {
                cmds.push(Command::Quick { kind: *kind, on: Some(press) });
            } else if press {
                cmds.push(Command::Quick { kind: *kind, on: None });
            }
        }
        MidiAction::PageNext if press => {
            s.midi_page = (s.midi_page + 1).min(7);
            evs.push(midi_state(s));
        }
        MidiAction::PagePrev if press => {
            s.midi_page = s.midi_page.saturating_sub(1);
            evs.push(midi_state(s));
        }
        _ => {}
    }
    cmds
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lance un effet et l'allume (les effets sont créés éteints).
    fn start_on(e: &Engine, shape: FxShape, fixtures: Option<Vec<u32>>) {
        e.apply(Command::FxStart { shape, fixtures }).unwrap();
        let id = e.state.lock().unwrap().fx.effects.iter().find(|x| x.shape == shape).unwrap().id;
        e.apply(Command::FxToggle { id, on: Some(true) }).unwrap();
    }

    /// Effet « 1/2 » : 4 appareils, 1 et 3 allumés quand 2 et 4 sont éteints, puis l'inverse.
    #[test]
    fn fx_alternate() {
        let e = engine();
        for a in [1, 5, 9, 13] {
            add(&e, "generic/rgbw", "4 canaux", a);
        }
        let ids: Vec<u32> = e.state.lock().unwrap().show.fixtures.iter().map(|f| f.id).collect();
        e.apply(Command::Select { ids: ids.clone() }).unwrap();
        e.apply(Command::ProgColor { r: 255, g: 0, b: 0, heads: None }).unwrap();
        start_on(&e, FxShape::Alternate, Some(ids));
        let (mut odd, mut even) = (false, false);
        for k in 0..60 {
            e.state.lock().unwrap().fx.tick(Instant::now() + Duration::from_millis(23 * k));
            let mut out = [0u8; CHANNELS];
            e.render(&mut out);
            let lit: Vec<bool> = [0, 4, 8, 12].iter().map(|&c| out[c] > 0).collect();
            match lit.as_slice() {
                [true, false, true, false] => odd = true,
                [false, true, false, true] => even = true,
                other => panic!("motif inattendu {other:?}"),
            }
        }
        assert!(odd && even, "les deux moitiés doivent alterner");
    }

    /// « 1/2 » couleur : 4 appareils en rouge / bleu alternés, puis l'inverse.
    #[test]
    fn fx_alternate_colors() {
        let e = engine();
        for a in [1, 5, 9, 13] {
            add(&e, "generic/rgbw", "4 canaux", a);
        }
        let ids: Vec<u32> = e.state.lock().unwrap().show.fixtures.iter().map(|f| f.id).collect();
        start_on(&e, FxShape::AlternateColors, Some(ids));
        let (mut odd, mut even) = (false, false);
        for k in 0..60 {
            e.state.lock().unwrap().fx.tick(Instant::now() + Duration::from_millis(23 * k));
            let mut out = [0u8; CHANNELS];
            e.render(&mut out);
            let red: Vec<bool> = [0, 4, 8, 12].iter().map(|&c| (out[c], out[c + 2]) == (255, 0)).collect();
            let blue: Vec<bool> = [0, 4, 8, 12].iter().map(|&c| (out[c], out[c + 2]) == (0, 255)).collect();
            match (red.as_slice(), blue.as_slice()) {
                ([true, false, true, false], [false, true, false, true]) => odd = true,
                ([false, true, false, true], [true, false, true, false]) => even = true,
                other => panic!("motif inattendu {other:?}"),
            }
        }
        assert!(odd && even, "les deux moitiés doivent alterner");
    }

    /// Ajout d'un effet live à la scène allumée : temporaire, puis annulé ou enregistré.
    #[test]
    fn scene_fx_add() {
        let e = engine();
        for a in [1, 5, 9] {
            add(&e, "generic/rgbw", "4 canaux", a);
        }
        let ids: Vec<u32> = e.state.lock().unwrap().show.fixtures.iter().map(|f| f.id).collect();
        e.apply(Command::Select { ids: ids.clone() }).unwrap();
        e.apply(Command::ProgColor { r: 255, g: 0, b: 0, heads: None }).unwrap();
        start_on(&e, FxShape::Pulse, Some(ids.clone()));
        e.apply(Command::SceneRecord { id: None, name: Some("Rouge".into()), folder: None, with_fx: true }).unwrap();
        e.apply(Command::ProgClear).unwrap();
        e.apply(Command::FxStopAll { category: None }).unwrap();
        let sid = e.state.lock().unwrap().show.scenes[0].id;
        let view = || scene_fx_views(&e.state.lock().unwrap())[0].clone();
        let shapes = || view().effects.iter().map(|x| (x.shape, x.fixtures.clone())).collect::<Vec<_>>();
        let live = |shape: FxShape, on: &[u32]| {
            e.apply(Command::FxStart { shape, fixtures: Some(on.to_vec()) }).unwrap();
            e.state.lock().unwrap().fx.effects.last().unwrap().id
        };

        // Scène éteinte : refusé, l'effet live reste.
        let id = live(FxShape::Strobe, &ids[..1]);
        assert!(e.apply(Command::SceneFxAdd { scene: sid, id }).is_err());
        assert_eq!(e.state.lock().unwrap().fx.effects.len(), 1);

        // Allumée : il quitte le live et prend ses fixtures à l'effet de même catégorie.
        e.apply(Command::PlaybackAssign { slot: 0, target: Some(Target::Scene(sid)), fade_in_ms: None, fade_out_ms: None, button: None })
            .unwrap();
        e.apply(Command::PlaybackLevel { slot: 0, v: 1.0 }).unwrap();
        e.apply(Command::SceneFxAdd { scene: sid, id }).unwrap();
        assert!(e.state.lock().unwrap().fx.effects.is_empty());
        assert_eq!(shapes(), vec![(FxShape::Pulse, ids[1..].to_vec()), (FxShape::Strobe, ids[..1].to_vec())]);
        // Autre catégorie : cumul. Un réglage ensuite garde les ajouts.
        let id = live(FxShape::Rainbow, &ids);
        e.apply(Command::SceneFxAdd { scene: sid, id }).unwrap();
        e.apply(Command::SceneFxAdjust { scene: sid, index: 2, patch: FxPatch { beats: Some(4.0), ..Default::default() } }).unwrap();
        assert!(view().adjusted && view().effects.len() == 3 && view().effects[2].params.beats == 4.0);
        assert_eq!(e.state.lock().unwrap().show.scenes[0].effects.len(), 1, "scène non modifiée");
        // Il joue vraiment : l'arc-en-ciel sort du rouge de la scène.
        let t = Instant::now();
        assert!((0..20).any(|k| frame(&e, t + Duration::from_millis(100 * k))[9..11].iter().any(|v| *v > 0)));

        // Annuler : retour à l'effet d'origine sur toutes ses fixtures.
        e.apply(Command::SceneFxReset { scene: sid }).unwrap();
        assert_eq!(shapes(), vec![(FxShape::Pulse, ids.clone())]);
        // Retirer, ajouter, puis enregistrer dans la scène.
        e.apply(Command::SceneFxRemove { scene: sid, index: 0 }).unwrap();
        assert!(view().adjusted && view().effects.is_empty());
        assert!(e.apply(Command::SceneFxRemove { scene: sid, index: 0 }).is_err());
        let id = live(FxShape::Rainbow, &ids);
        e.apply(Command::SceneFxAdd { scene: sid, id }).unwrap();
        e.apply(Command::SceneFxSave { scene: sid }).unwrap();
        assert!(!view().adjusted);
        assert_eq!(shapes(), vec![(FxShape::Rainbow, ids.clone())]);
        assert!(e.state.lock().unwrap().show.scenes[0].effects[0].on);
    }

    /// Moteur de test sur un dossier de données temporaire et vide (propre à chaque thread de test).
    fn engine() -> Arc<Engine> {
        let dir = std::env::temp_dir().join(format!("lumidmx-test-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = fs::remove_dir_all(&dir);
        Engine::new(dir)
    }

    /// Patche une fixture de la bibliothèque à une adresse de l'univers 1.
    fn add(e: &Engine, def: &str, mode: &str, address: u16) {
        e.apply(Command::PatchAdd { def: def.into(), mode: mode.into(), address: Some(address), count: None, name: None, universe: None })
            .unwrap();
    }

    /// Timeline : clips de scène et de chaser, fondus, bouton rapide en clip, stop, enregistrement live.
    #[test]
    fn timeline_show() {
        let e = engine();
        add(&e, "generic/rgbw", "4 canaux", 1); // rouge = canal 1
        let fid = e.state.lock().unwrap().show.fixtures[0].id;
        e.apply(Command::Select { ids: vec![fid] }).unwrap();
        let scene = |r: u8, g: u8, name: &str| {
            e.apply(Command::ProgColor { r, g, b: 0, heads: None }).unwrap();
            e.apply(Command::SceneRecord { id: None, name: Some(name.into()), folder: None, with_fx: false }).unwrap();
            e.apply(Command::Select { ids: vec![fid] }).unwrap();
            e.state.lock().unwrap().show.scenes.last().unwrap().id
        };
        let red = scene(255, 0, "Rouge");
        let green = scene(0, 255, "Vert");
        let out = |e: &Engine| {
            let mut o = [0u8; CHANNELS];
            e.render(&mut o);
            (o[0], o[1])
        };

        // Pas de timeline choisie : lecture refusée.
        assert!(e.apply(Command::TlPlay).is_err());
        e.apply(Command::TimelineCreate { name: Some("Morceau".into()) }).unwrap();
        let tl = e.state.lock().unwrap().tl.current.unwrap();
        let clip = |lane, start, len, fade_in, target| Clip { id: 0, lane, start, len, target, fade_in, fade_out: 0.0, level: 1.0 };
        e.apply(Command::ClipSave { timeline: tl, clip: clip(1, 1.0, 4.0, 1.0, ClipTarget::Scene(red)) }).unwrap();
        e.apply(Command::ClipSave { timeline: tl, clip: clip(0, 3.0, 1.0, 0.0, ClipTarget::Scene(green)) }).unwrap();
        assert!(e.apply(Command::ClipSave { timeline: tl, clip: clip(0, 0.0, 1.0, 0.0, ClipTarget::Scene(999)) }).is_err());

        assert_eq!(out(&e), (0, 0)); // timeline à l'arrêt : sans effet
        e.apply(Command::TlSeek { at: 1.5 }).unwrap();
        assert_eq!(out(&e), (128, 0)); // milieu du fondu d'entrée (couleur d'une fixture sans dimmer : HTP)
        e.apply(Command::TlSeek { at: 3.5 }).unwrap();
        assert_eq!(out(&e), (255, 255)); // rouge (piste 1) + vert (piste 0), HTP
        e.apply(Command::TlSeek { at: 5.5 }).unwrap();
        assert_eq!(out(&e), (0, 0));

        // Chaser : rouge puis vert, 1 s par pas, déterministe selon la date.
        e.apply(Command::ChaserSave { id: None, name: "RV".into(), steps: vec![red, green], hold_ms: 1000, fade_ms: 0, mode: ChaserMode::Loop, folder: None, beats: None, beat_fade: None }).unwrap();
        let ch = e.state.lock().unwrap().show.chasers[0].id;
        e.apply(Command::ClipSave { timeline: tl, clip: clip(2, 10.0, 10.0, 0.0, ClipTarget::Chaser(ch)) }).unwrap();
        e.apply(Command::TlSeek { at: 10.5 }).unwrap();
        assert_eq!(out(&e), (255, 0));
        e.apply(Command::TlSeek { at: 11.5 }).unwrap();
        assert_eq!(out(&e), (0, 255));
        e.apply(Command::TlSeek { at: 12.5 }).unwrap();
        assert_eq!(out(&e), (255, 0));

        // Bouton rapide en clip : Blinder (toutes les fixtures) entre 30 et 31 s.
        e.apply(Command::ClipSave { timeline: tl, clip: clip(0, 30.0, 1.0, 0.0, ClipTarget::Quick(QuickKind::Blinder)) }).unwrap();
        e.apply(Command::TlSeek { at: 30.5 }).unwrap();
        assert_eq!(out(&e), (255, 255));
        assert!(e.state.lock().unwrap().quick_on.is_empty()); // le bouton lui-même n'est pas appuyé

        // Stop : plus rien, retour au début.
        e.apply(Command::TlStop).unwrap();
        assert_eq!(out(&e), (0, 0));
        assert_eq!(e.audio.pos(), 0.0);

        // Enregistrement live : un playback allumé pendant la lecture devient un clip.
        e.apply(Command::PlaybackAssign { slot: 0, target: Some(Target::Scene(green)), fade_in_ms: Some(0), fade_out_ms: Some(500), button: None }).unwrap();
        e.apply(Command::TlSeek { at: 40.0 }).unwrap();
        e.apply(Command::TlRecord { on: true }).unwrap();
        e.apply(Command::TlPlay).unwrap();
        out(&e);
        e.apply(Command::PlaybackToggle { slot: 0 }).unwrap();
        out(&e);
        std::thread::sleep(Duration::from_millis(150));
        e.apply(Command::PlaybackToggle { slot: 0 }).unwrap(); // fondu de sortie 0,5 s
        std::thread::sleep(Duration::from_millis(600));
        out(&e);
        e.apply(Command::TlPause).unwrap();
        out(&e);
        let s = e.state.lock().unwrap();
        let rec = s.show.timelines[0].clips.iter().find(|c| c.target == ClipTarget::Scene(green) && c.start >= 40.0).expect("clip enregistré");
        assert!(rec.start < 40.1 && rec.len > 0.6 && rec.len < 1.2, "{rec:?}");
        assert!((rec.fade_out - 0.5).abs() < 1e-9);
        assert!(s.tl.rec.is_empty());
        assert!(s.dirty);
    }

    /// Lancer une timeline relâche le live (playbacks, programmer, effets, boutons rapides).
    #[test]
    fn timeline_start_releases_live() {
        let e = engine();
        add(&e, "generic/rgbw", "4 canaux", 1);
        let fid = e.state.lock().unwrap().show.fixtures[0].id;
        e.apply(Command::Select { ids: vec![fid] }).unwrap();
        e.apply(Command::ProgColor { r: 0, g: 255, b: 0, heads: None }).unwrap();
        e.apply(Command::SceneRecord { id: None, name: Some("Vert".into()), folder: None, with_fx: false }).unwrap();
        let green = e.state.lock().unwrap().show.scenes[0].id;
        e.apply(Command::Select { ids: vec![fid] }).unwrap();
        e.apply(Command::ProgColor { r: 255, g: 0, b: 0, heads: None }).unwrap();
        let red = {
            e.apply(Command::SceneRecord { id: None, name: Some("Rouge".into()), folder: None, with_fx: false }).unwrap();
            e.state.lock().unwrap().show.scenes[1].id
        };
        // Timeline : rouge de 0 à 10 s.
        e.apply(Command::TimelineCreate { name: None }).unwrap();
        let tl = e.state.lock().unwrap().tl.current.unwrap();
        e.apply(Command::ClipSave { timeline: tl, clip: Clip { id: 0, lane: 0, start: 0.0, len: 10.0, target: ClipTarget::Scene(red), fade_in: 0.0, fade_out: 0.0, level: 1.0 } }).unwrap();
        // On joue en live : playback vert, programmer bleu, effet live allumé, bouton Blinder.
        e.apply(Command::PlaybackAssign { slot: 0, target: Some(Target::Scene(green)), fade_in_ms: Some(0), fade_out_ms: Some(0), button: None }).unwrap();
        e.apply(Command::PlaybackToggle { slot: 0 }).unwrap();
        e.apply(Command::Select { ids: vec![fid] }).unwrap();
        e.apply(Command::ProgColor { r: 0, g: 0, b: 255, heads: None }).unwrap();
        e.apply(Command::FxStart { shape: FxShape::Rainbow, fixtures: Some(vec![fid]) }).unwrap();
        let fx = e.state.lock().unwrap().fx.effects[0].id;
        e.apply(Command::FxToggle { id: fx, on: Some(true) }).unwrap();
        e.apply(Command::Quick { kind: QuickKind::Blinder, on: Some(true) }).unwrap();
        let mut out = [0u8; CHANNELS];
        e.render(&mut out);
        assert_ne!((out[0], out[1], out[2]), (255, 0, 0));
        // ▶ : tout ce qui jouait en live est relâché, la timeline se voit.
        e.apply(Command::TlPlay).unwrap();
        e.render(&mut out);
        assert_eq!((out[0], out[1], out[2]), (255, 0, 0));
        let s = e.state.lock().unwrap();
        assert!(s.programmer.is_empty() && s.quick_on.is_empty());
        assert!(!s.fx.effects[0].on && s.fx.effects.len() == 1); // éteint, pas supprimé
        assert!(s.pb.states().iter().all(|p| p.level == 0.0));
        drop(s);
        e.apply(Command::TlStop).unwrap();
    }

    /// Enchaînement : pause automatique entre morceaux, suivant, fin, mode manuel, sortie de l'enchaînement.
    #[test]
    fn setlist_chains_timelines() {
        let e = engine();
        let mk = |name: &str| {
            e.apply(Command::TimelineCreate { name: Some(name.into()) }).unwrap();
            let id = e.state.lock().unwrap().tl.current.unwrap();
            e.apply(Command::TimelineUpdate { id, patch: serde_json::from_str(r#"{"duration":1}"#).unwrap() }).unwrap();
            id
        };
        let (a, b, c) = (mk("A"), mk("B"), mk("C"));
        let tick_until = |e: &Engine, cond: &dyn Fn(&State) -> bool, ms: u64| {
            let end = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < end {
                e.timeline_tick();
                if cond(&e.state.lock().unwrap()) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            false
        };
        assert!(e.apply(Command::SetlistPlay { index: None }).is_err()); // vide
        // Timeline inconnue écartée ; pause de 0,3 s, automatique.
        e.apply(Command::SetlistSave { setlist: Setlist { items: vec![a, 999, b, c], gap: 0.3, auto: true } }).unwrap();
        assert_eq!(e.state.lock().unwrap().show.setlist.items, vec![a, b, c]);
        e.apply(Command::SetlistPlay { index: None }).unwrap();
        {
            let s = e.state.lock().unwrap();
            assert_eq!((s.tl.current, s.tl.set_pos, s.tl.active), (Some(a), Some(0), true));
        }
        assert!(e.audio.playing());
        // Fin de A : pause de 0,3 s (compte à rebours), puis B démarre seul.
        assert!(tick_until(&e, &|s| s.tl.next_at.is_some(), 1500));
        assert_eq!(e.state.lock().unwrap().tl.current, Some(a));
        assert!(tick_until(&e, &|s| s.tl.current == Some(b), 800));
        assert!(e.audio.playing() && e.audio.pos() < 0.2);
        // Suivant (MIDI / bouton) : C aussitôt ; à sa fin, l'enchaînement s'arrête.
        e.apply(Command::SetlistNext).unwrap();
        assert_eq!(e.state.lock().unwrap().tl.current, Some(c));
        assert!(tick_until(&e, &|s| s.tl.set_pos.is_none(), 1500));
        assert!(!e.audio.playing());

        // Mode manuel : en fin de morceau, le suivant est prêt mais attend ▶.
        e.apply(Command::SetlistSave { setlist: Setlist { items: vec![a, b], gap: 0.0, auto: false } }).unwrap();
        e.apply(Command::SetlistPlay { index: None }).unwrap();
        assert!(tick_until(&e, &|s| s.tl.current == Some(b), 1500));
        assert!(!e.audio.playing());
        assert_eq!(e.state.lock().unwrap().tl.set_pos, Some(1));
        e.apply(Command::TlPlay).unwrap();
        assert!(e.audio.playing());
        // Choisir une autre timeline à la main : fin de l'enchaînement.
        e.apply(Command::TimelineSelect { id: Some(a) }).unwrap();
        assert_eq!(e.state.lock().unwrap().tl.set_pos, None);
        // Timeline supprimée : retirée de l'enchaînement.
        e.apply(Command::TimelineDelete { id: b }).unwrap();
        assert_eq!(e.state.lock().unwrap().show.setlist.items, vec![a]);
    }

    /// Multi-univers : adresses absolues, conflits par univers, niveaux publiés, retrait d'univers.
    #[test]
    fn several_universes() {
        let e = engine();
        let patch = |address: Option<u16>, universe: Option<u8>| {
            e.apply(Command::PatchAdd { def: "generic/rgbw".into(), mode: "4 canaux".into(), address, count: None, name: None, universe })
        };
        // Un seul univers au départ : l'univers 2 est refusé.
        assert!(patch(Some(1), Some(1)).is_err());
        e.apply(Command::Universes { count: 2 }).unwrap();
        patch(Some(1), Some(0)).unwrap();
        patch(Some(1), Some(1)).unwrap(); // même adresse, autre univers : pas de conflit
        assert!(patch(Some(3), Some(1)).is_err()); // chevauche la fixture de l'univers 2
        assert!(patch(Some(510), Some(1)).is_err()); // déborderait sur l'univers 3
        let (a, b) = {
            let s = e.state.lock().unwrap();
            assert_eq!(s.resolved[1].channels[0].addr, UNIVERSE);
            (s.show.fixtures[0].id, s.show.fixtures[1].id)
        };
        e.apply(Command::Select { ids: vec![b] }).unwrap();
        e.apply(Command::ProgColor { r: 255, g: 0, b: 0, heads: None }).unwrap();
        let mut out = [0u8; CHANNELS];
        e.render(&mut out);
        assert_eq!((out[0], out[UNIVERSE]), (0, 255)); // rouge sur l'univers 2 seulement
        // Niveaux publiés : les 2 univers du projet.
        e.state.lock().unwrap().levels_at = Instant::now() - Duration::from_secs(1);
        let mut rx = e.subscribe();
        e.publish_levels(&out);
        let mut len = 0;
        while let Ok(ev) = rx.try_recv() {
            if let Event::Levels { values, .. } = ev {
                len = values.len();
            }
        }
        assert_eq!(len, 2 * UNIVERSE);
        // Univers occupé : impossible de le retirer ; déplacement vers l'univers 1 puis retrait.
        assert!(e.apply(Command::Universes { count: 1 }).is_err());
        e.apply(Command::PatchUpdate { id: b, name: None, address: Some(5), mode: None, universe: Some(0) }).unwrap();
        e.apply(Command::Universes { count: 1 }).unwrap();
        // Sans adresse ni univers : première place libre, univers après univers.
        e.apply(Command::Universes { count: 2 }).unwrap();
        e.apply(Command::PatchAdd { def: "generic/rgbw".into(), mode: "4 canaux".into(), address: None, count: Some(127), name: None, universe: None }).unwrap();
        let s = e.state.lock().unwrap();
        let last = s.show.fixtures.iter().max_by_key(|f| f.start()).unwrap();
        // 2 + 126 fixtures de 4 canaux remplissent l'univers 1 ; la 127e passe sur l'univers 2.
        assert_eq!((last.universe, last.address), (1, 1));
        assert!(s.show.fixtures.iter().any(|f| f.id == a));
    }

    /// Les mappings MIDI / clavier suivent le projet ; migration de l'ancien data/midi.json.
    #[test]
    fn midi_maps_belong_to_project() {
        let e = engine();
        e.apply(Command::KeyMapAdd { key: "t".into(), action: MidiAction::Tap }).unwrap();
        e.apply(Command::MidiTemplate { name: "bcf2000".into() }).unwrap();
        let n = e.state.lock().unwrap().show.midi.maps.len();
        assert!(n > 0);
        e.apply(Command::ProjectSave { name: Some("Avec MIDI".into()) }).unwrap();
        e.apply(Command::ProjectNew).unwrap();
        assert!(e.state.lock().unwrap().show.midi.maps.is_empty());
        e.apply(Command::ProjectOpen { name: "Avec MIDI".into() }).unwrap();
        let s = e.state.lock().unwrap();
        assert_eq!((s.show.midi.maps.len(), s.show.midi.keys.len()), (n, 1));
        drop(s);

        // Migration : ancien data/midi.json → projet courant et projets enregistrés sans mappings.
        let dir = e.data_dir.clone();
        e.apply(Command::ProjectNew).unwrap();
        e.apply(Command::ProjectSave { name: Some("Vide".into()) }).unwrap();
        let mut old = midimap::MidiConfig::default();
        old.set_key("g", MidiAction::Tap).unwrap();
        old.save(&dir.join("midi.json")).unwrap();
        drop(e);
        let e = Engine::new(dir.clone());
        assert_eq!(e.state.lock().unwrap().show.midi.keys.len(), 1); // projet courant (Vide)
        assert!(!dir.join("midi.json").exists() && dir.join("midi.json.bak").exists());
        let avec = project::read(&project::path(&dir, "Avec MIDI")).unwrap();
        assert_eq!(avec.show.midi.maps.len(), n); // déjà des mappings : inchangé
        let vide = project::read(&project::path(&dir, "Vide")).unwrap();
        assert_eq!(vide.show.midi.keys.len(), 1);
    }

    /// Patch, programmer et calcul de la trame (couches, HTP / LTP, master).
    #[test]
    fn patch_programmer_render() {
        let e = engine();
        add(&e, "generic/rgbw", "4 canaux", 1); // 1-4
        add(&e, "generic/moving-head-spot", "11 canaux", 10); // 10-20
        // Conflit d'adresse refusé
        assert!(e
            .apply(Command::PatchAdd { def: "generic/dimmer".into(), mode: "1 canal".into(), address: Some(3), count: None, name: None, universe: None })
            .is_err());

        let ids: Vec<u32> = e.state.lock().unwrap().show.fixtures.iter().map(|f| f.id).collect();
        e.apply(Command::Select { ids }).unwrap();
        e.apply(Command::ProgColor { r: 255, g: 255, b: 0, heads: None }).unwrap(); // jaune
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Pan, v: 0.5 }).unwrap();

        let mut out = [0u8; CHANNELS];
        e.render(&mut out);
        assert_eq!(&out[0..4], &[255, 255, 0, 0]); // RGBW : R, G, B, W (min = 0)
        assert_eq!((out[9], out[10]), (128, 0)); // pan 16 bits = 0x8000
        // Lyre en 10 : pan 10, pan fin 11, tilt 12, tilt fin 13, vitesse 14, dimmer 15, shutter 16, roue 17
        assert_eq!(out[14], 255); // dimmer de la lyre
        assert_eq!(out[15], 8); // shutter : valeur par défaut « ouvert »
        assert!((30..=39).contains(&out[16])); // roue de couleurs sur « Jaune »

        e.apply(Command::ProgColor { r: 255, g: 255, b: 255, heads: None }).unwrap();
        e.render(&mut out);
        assert_eq!(&out[0..4], &[0, 0, 0, 255]); // blanc pur → canal blanc seul

        // Master à 50 % : intensités divisées, pan inchangé
        e.apply(Command::Master { v: 128 }).unwrap();
        e.render(&mut out);
        assert_eq!(out[3], 128);
        assert_eq!(out[14], 128);
        assert_eq!(out[9], 128);
        assert_eq!(out[15], 8);

        // Blackout : intensités à zéro
        e.apply(Command::Blackout { on: true }).unwrap();
        e.render(&mut out);
        assert_eq!((out[3], out[14], out[9]), (0, 0, 128));
    }

    /// Faders de la vue Canaux (`SetOutput`) : canal patché → programmer, canal libre → couche brute.
    #[test]
    fn set_output_routing() {
        let e = engine();
        add(&e, "generic/dimmer", "1 canal", 5);
        // Canal 5 (index 4) patché, avec un fader brut haut : la vue Canaux doit pouvoir descendre.
        e.apply(Command::Set { ch: 4, v: 200 }).unwrap();
        e.apply(Command::SetOutput { start: 3, values: vec![50, 30] }).unwrap();
        let mut out = [0u8; CHANNELS];
        e.render(&mut out);
        assert_eq!((out[3], out[4]), (50, 30)); // libre → brut ; patché → programmer, brut remis à 0
        let s = e.state.lock().unwrap();
        assert_eq!((s.raw[3], s.raw[4]), (50, 0));
        assert_eq!(s.pre[4], 30);
        assert_eq!(s.programmer.values().next().unwrap()[0], Some(30));
    }

    /// PAR LED 7 canaux en 1 (dimmer 1, R 2, G 3, B 4…) et lyre en 10 (pan 10, dimmer 15).
    fn rig() -> (Arc<Engine>, u32, u32) {
        let e = engine();
        add(&e, "generic/led-par-rgb-7ch", "7 canaux", 1);
        add(&e, "generic/moving-head-spot", "11 canaux", 10);
        let ids: Vec<u32> = e.state.lock().unwrap().show.fixtures.iter().map(|f| f.id).collect();
        (e, ids[0], ids[1])
    }

    /// Appareils identiques à la même adresse : acceptés, réglés ensemble, dosés une seule fois.
    #[test]
    fn shared_address() {
        let e = engine();
        let patch = |def: &str, mode: &str, address: u16| {
            e.apply(Command::PatchAdd { def: def.into(), mode: mode.into(), address: Some(address), count: Some(1), name: None, universe: None })
        };
        let par = "generic/led-par-rgb-7ch";
        for _ in 0..2 {
            patch(par, "7 canaux", 1).unwrap();
        }
        patch(par, "7 canaux", 10).unwrap();
        // Autre mode, autre modèle ou recouvrement partiel : toujours refusés.
        assert!(patch(par, "3 canaux (RGB)", 1).is_err());
        assert!(patch("generic/dimmer", "1 canal", 1).is_err());
        assert!(patch(par, "7 canaux", 4).is_err());
        let ids: Vec<u32> = e.state.lock().unwrap().show.fixtures.iter().map(|f| f.id).collect();
        // En sélectionner un règle les deux.
        e.apply(Command::Select { ids: vec![ids[0]] }).unwrap();
        assert_eq!(e.state.lock().unwrap().selection, ids[..2]);
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }).unwrap();
        // Master de groupe à 50 % : 50 % en sortie, pas 25 %.
        e.apply(Command::GroupSave { id: None, name: "Tous".into(), fixtures: ids.clone() }).unwrap();
        let g = e.state.lock().unwrap().show.groups[0].id;
        e.apply(Command::GroupMaster { group: g, v: 128 }).unwrap();
        assert_eq!(frame(&e, Instant::now())[0], 128);
        // Effet : les deux jumeaux comptent pour un seul pas.
        let s = e.state.lock().unwrap();
        assert_eq!(fx_elements(&s, &ids, FxCategory::Beam, fx::FxOrder::List).len(), 2);
        drop(s);
        // Déplacer un jumeau vers une adresse libre, puis le remettre avec l'autre.
        let mv = |a: u16| e.apply(Command::PatchUpdate { id: ids[1], name: None, address: Some(a), universe: None, mode: None });
        mv(30).unwrap();
        assert!(mv(12).is_err());
        mv(1).unwrap();
    }

    /// Ambre : vraie LED ambre quand la fixture en a une, mélange RGB sinon.
    #[test]
    fn amber_color() {
        let e = engine();
        add(&e, "generic/wash-rgbwa-uv", "8 canaux", 1); // dimmer, R, V, B, blanc, ambre, UV, obturateur
        add(&e, "generic/led-par-rgb-7ch", "7 canaux", 20);
        let ids: Vec<u32> = e.state.lock().unwrap().show.fixtures.iter().map(|f| f.id).collect();
        e.apply(Command::Select { ids: ids.clone() }).unwrap();
        e.apply(Command::ProgColor { r: 0, g: 0, b: 255, heads: None }).unwrap();
        e.apply(Command::ProgColor { r: 255, g: 170, b: 0, heads: None }).unwrap();
        let s = e.state.lock().unwrap();
        let wash = &s.programmer[&ids[0]];
        assert_eq!(wash[1..7], [Some(0), Some(0), Some(0), Some(0), Some(255), Some(0)], "LED ambre seule");
        let par = &s.programmer[&ids[1]];
        assert_eq!((par[1], par[2], par[3]), (Some(255), Some(170), Some(0)), "RGB équivalent");
        drop(s);
        // Une autre couleur sur la fixture à LED ambre : l'ambre s'éteint.
        e.apply(Command::ProgColor { r: 255, g: 0, b: 0, heads: None }).unwrap();
        assert_eq!(e.state.lock().unwrap().programmer[&ids[0]][5], Some(0));
    }

    /// Presets : enregistrement depuis le programmer, application par modèle, suivi dans les
    /// scènes, rupture du lien par une retouche, suppression.
    #[test]
    fn presets() {
        let e = engine();
        add(&e, "generic/led-par-rgb-7ch", "7 canaux", 1);
        add(&e, "generic/led-par-rgb-7ch", "7 canaux", 8);
        let ids: Vec<u32> = e.state.lock().unwrap().show.fixtures.iter().map(|f| f.id).collect();
        let (a, b) = (ids[0], ids[1]);
        // Preset « Rouge » enregistré sur le PAR A seulement (dimmer hors famille couleur).
        e.apply(Command::Select { ids: vec![a] }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }).unwrap();
        e.apply(Command::ProgColor { r: 255, g: 0, b: 0, heads: None }).unwrap();
        assert!(e.apply(Command::PresetRecord { id: None, name: Some("Rouge".into()), kind: PresetKind::Position }).is_err());
        e.apply(Command::PresetRecord { id: None, name: Some("Rouge".into()), kind: PresetKind::Color }).unwrap();
        let pid = {
            let s = e.state.lock().unwrap();
            let p = &s.show.presets[0];
            assert_eq!((p.name.as_str(), p.values[&a][0], p.values[&a][1]), ("Rouge", None, Some(255)));
            p.id
        };
        e.apply(Command::ProgClear).unwrap();

        // Appliqué au PAR B (même modèle) : valeurs reprises de A ; scène qui suit le preset.
        e.apply(Command::Select { ids: vec![b] }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }).unwrap();
        e.apply(Command::PresetApply { id: pid }).unwrap();
        assert_eq!(e.state.lock().unwrap().programmer[&b][1], Some(255));
        assert_eq!(valid_refs(&e.state.lock().unwrap())[&b], vec![pid]);
        e.apply(Command::SceneRecord { id: None, name: Some("S".into()), folder: None, with_fx: false }).unwrap();
        let sid = e.state.lock().unwrap().show.scenes[0].id;
        assert_eq!(e.state.lock().unwrap().show.scenes[0].refs[&b], vec![pid]);

        // Le preset devient vert : la scène suit.
        e.apply(Command::Select { ids: vec![a] }).unwrap();
        e.apply(Command::ProgColor { r: 0, g: 255, b: 0, heads: None }).unwrap();
        e.apply(Command::PresetRecord { id: Some(pid), name: None, kind: PresetKind::Color }).unwrap();
        e.apply(Command::ProgClear).unwrap();
        {
            let s = e.state.lock().unwrap();
            let v = &s.show.scenes[0].values[&b];
            assert_eq!((v[0], v[1], v[2]), (Some(255), Some(0), Some(255)));
        }

        // Retouche à la main après application : le lien est rompu, la scène ne suivra pas.
        e.apply(Command::Select { ids: vec![b] }).unwrap();
        e.apply(Command::PresetApply { id: pid }).unwrap();
        e.apply(Command::ProgColor { r: 0, g: 0, b: 255, heads: None }).unwrap();
        assert!(valid_refs(&e.state.lock().unwrap()).is_empty());
        e.apply(Command::SceneRecord { id: Some(sid), name: None, folder: None, with_fx: false }).unwrap();
        assert!(e.state.lock().unwrap().show.scenes[0].refs.is_empty());

        // Chargement d'une scène : ses presets redeviennent actifs ; suppression du preset.
        e.apply(Command::Select { ids: vec![b] }).unwrap();
        e.apply(Command::PresetApply { id: pid }).unwrap();
        e.apply(Command::SceneRecord { id: Some(sid), name: None, folder: None, with_fx: false }).unwrap();
        e.apply(Command::SceneLoad { id: sid }).unwrap();
        assert_eq!(valid_refs(&e.state.lock().unwrap())[&b], vec![pid]);
        e.apply(Command::PresetDelete { id: pid }).unwrap();
        let s = e.state.lock().unwrap();
        assert!(s.show.presets.is_empty() && s.show.scenes[0].refs.is_empty());
        assert_eq!(s.show.scenes[0].values[&b][2], Some(255)); // valeurs gardées
    }

    /// Listes de cues : GO successifs, délai et fondu, suivi (tracking), enchaînement automatique,
    /// retour, fin de liste.
    #[test]
    fn cue_lists() {
        let (e, par, _) = rig();
        // Scène 1 : PAR rouge plein ; scène 2 : vert seul (sans dimmer) ; scène 3 : dimmer à 50 %.
        let scene = |cmds: Vec<Command>, name: &str| {
            e.apply(Command::Select { ids: vec![par] }).unwrap();
            for c in cmds {
                e.apply(c).unwrap();
            }
            e.apply(Command::SceneRecord { id: None, name: Some(name.into()), folder: None, with_fx: false }).unwrap();
            e.state.lock().unwrap().show.scenes.last().unwrap().id
        };
        let s1 = scene(vec![Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }, Command::ProgColor { r: 255, g: 0, b: 0, heads: None }], "Rouge");
        let s2 = scene(vec![Command::ProgChannel { fixture: par, pos: 1, v: 0 }, Command::ProgChannel { fixture: par, pos: 2, v: 255 }], "Vert");
        let s3 = scene(vec![Command::ProgAttr { attr: Attr::Dimmer, v: 0.5 }], "Moitié");
        let cue = |scene, fade_ms, delay_ms, follow_ms| show::Cue { scene, name: None, fade_ms, delay_ms, follow_ms };
        e.apply(Command::CueListSave { id: None, name: "Acte 1".into(), cues: vec![cue(s1, 0, 0, None), cue(s2, 1000, 500, None), cue(s3, 0, 0, Some(1000))], tracking: true, wrap: false, folder: None }).unwrap();
        assert!(e.apply(Command::CueListSave { id: None, name: "X".into(), cues: vec![cue(999, 0, 0, None)], tracking: false, wrap: false, folder: None }).is_err());
        let lid = e.state.lock().unwrap().show.cuelists[0].id;
        e.apply(Command::PlaybackAssign { slot: 0, target: Some(Target::CueList(lid)), fade_in_ms: None, fade_out_ms: None, button: None }).unwrap();
        let frame = |t: Instant| {
            let mut out = [0u8; CHANNELS];
            e.render_at(&mut out, t);
            (out[0], out[1], out[2]) // dimmer, rouge, vert du PAR
        };
        let step = || e.state.lock().unwrap().pb.states()[0].step;

        // GO : première cue.
        e.apply(Command::PlaybackToggle { slot: 0 }).unwrap();
        let t0 = Instant::now();
        assert_eq!(frame(t0), (255, 255, 0));
        // GO : cue 2 (délai 0,5 s puis fondu 1 s) ; suivi : le dimmer de la cue 1 reste.
        e.apply(Command::PlaybackToggle { slot: 0 }).unwrap();
        let t1 = e.state.lock().unwrap().pb.rt_start(0);
        assert_eq!(frame(t1 + Duration::from_millis(300)), (255, 255, 0), "pendant le délai");
        let (d, r, g) = frame(t1 + Duration::from_millis(1000));
        assert_eq!(d, 255);
        assert!((120..=135).contains(&r) && (120..=135).contains(&g), "mi-fondu : {r} {g}");
        assert_eq!(frame(t1 + Duration::from_millis(1600)), (255, 0, 255), "vert, dimmer suivi");
        // GO : cue 3 (dimmer 50 %, couleur suivie), qui s'enchaîne seule… mais c'est la dernière.
        e.apply(Command::PlaybackToggle { slot: 0 }).unwrap();
        assert_eq!(frame(Instant::now()), (128, 0, 255));
        e.apply(Command::PlaybackToggle { slot: 0 }).unwrap();
        assert_eq!(step(), 2, "fin de liste sans rebouclage");
        // Retour à la cue précédente, puis cue donnée.
        e.apply(Command::CueBack { slot: 0 }).unwrap();
        assert_eq!(step(), 1);
        e.apply(Command::CueGo { slot: 0, cue: Some(0) }).unwrap();
        assert_eq!(step(), 0);

        // Enchaînement automatique : rebouclage, cue 3 suivie de la 1 après 1 s.
        let l = e.state.lock().unwrap().show.cuelists[0].clone();
        e.apply(Command::CueListSave { id: Some(lid), name: l.name, cues: l.cues, tracking: false, wrap: true, folder: None }).unwrap();
        e.apply(Command::CueGo { slot: 0, cue: Some(2) }).unwrap();
        let t2 = e.state.lock().unwrap().pb.rt_start(0);
        frame(t2 + Duration::from_millis(1100)); // tick : passe à la cue 1
        assert_eq!(step(), 0);
        // Sans suivi, la cue 3 seule n'a pas de couleur : seul son dimmer joue.
        e.apply(Command::CueGo { slot: 0, cue: Some(2) }).unwrap();
        assert_eq!(frame(Instant::now()), (128, 0, 0));

        // Suppression de la liste : son playback disparaît.
        e.apply(Command::CueListDelete { id: lid }).unwrap();
        assert!(e.state.lock().unwrap().show.playbacks.is_empty());
    }

    /// Son en direct : les sources du contrôleur virtuel déclenchent les actions affectées, sans
    /// apprentissage ni moniteur.
    #[test]
    fn sound_virtual_controller() {
        let (e, _, _) = rig();
        let dev = crate::sound::DEVICE.to_string();
        e.apply(Command::MidiMapAdd { device: dev.clone(), kind: MsgKind::Note, channel: 0, number: 36, action: MidiAction::Quick { kind: QuickKind::Blinder } }).unwrap();
        e.apply(Command::MidiMapAdd { device: dev.clone(), kind: MsgKind::Cc, channel: 0, number: 2, action: MidiAction::Master }).unwrap();
        // Apprentissage en cours (pour un vrai contrôleur) : le son ne doit pas le capter.
        e.apply(Command::MidiLearn { action: Some(MidiAction::Tap) }).unwrap();
        e.midi_msg(&dev, MsgKind::Note, 0, 36, 127, false);
        e.midi_msg(&dev, MsgKind::Cc, 0, 2, 64, false);
        {
            let s = e.state.lock().unwrap();
            assert!(s.midi_learn.is_some(), "apprentissage intact");
            assert!(s.quick_on.contains(&QuickKind::Blinder), "kick → blinder");
            assert_eq!(s.master, 128, "graves → grand master");
        }
        e.midi_msg(&dev, MsgKind::Note, 0, 36, 0, false);
        assert!(e.state.lock().unwrap().quick_on.is_empty(), "fin du kick → blinder relâché (maintenu)");
    }

    /// Tempo changé par le moteur lui-même (musique suivie) : l'interface est prévenue, une fois.
    #[test]
    fn tempo_change_is_announced() {
        let (e, _, _) = rig();
        let levels = [0u8; CHANNELS];
        let mut rx = e.subscribe();
        let mut heard = || {
            std::thread::sleep(Duration::from_millis(120)); // publication limitée à ~10 Hz
            e.publish_levels(&levels);
            let mut v = vec![];
            while let Ok(ev) = rx.try_recv() {
                if let Event::Tempo { bpm } = ev {
                    v.push(bpm);
                }
            }
            v
        };
        heard();
        e.state.lock().unwrap().fx.set_bpm(140.0);
        assert_eq!(heard(), [140.0]);
        assert!(heard().is_empty());
    }

    /// TAP ou BPM réglé à la main : la musique ne donne plus le tempo.
    #[test]
    fn manual_tempo_stops_following() {
        let (e, _, _) = rig();
        let follow = || e.state.lock().unwrap().sound_cfg.follow;
        for (enabled, cmd, expect) in [(true, Command::Tap, false), (false, Command::Tap, true), (true, Command::Bpm { bpm: 90.0 }, false)] {
            // Réglage posé directement : le test n'ouvre pas de carte son.
            e.state.lock().unwrap().sound_cfg = crate::sound::SoundConfig { enabled, follow: true, ..Default::default() };
            e.apply(cmd).unwrap();
            assert_eq!(follow(), expect);
        }
        assert_eq!(e.state.lock().unwrap().fx.bpm, 90.0);
    }

    /// Reset : tout s'arrête, puis la scène de départ joue par son playback.
    #[test]
    fn reset_to_start_scene() {
        let (e, par, spot) = rig();
        let frame = |e: &Engine| {
            let mut out = [0u8; CHANNELS];
            e.render(&mut out);
            out
        };
        // Scène de départ : PAR en bleu.
        e.apply(Command::Select { ids: vec![par] }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }).unwrap();
        e.apply(Command::ProgColor { r: 0, g: 0, b: 255, heads: None }).unwrap();
        e.apply(Command::SceneRecord { id: None, name: Some("Départ".into()), folder: None, with_fx: false }).unwrap();
        let sid = e.state.lock().unwrap().show.scenes[0].id;
        assert!(e.apply(Command::StartTarget { target: Some(Target::Scene(9999)) }).is_err());
        e.apply(Command::StartTarget { target: Some(Target::Scene(sid)) }).unwrap();

        // Tout un état live : programmer, effet, bouton rapide, fader brut, master, blackout.
        e.apply(Command::Select { ids: vec![spot] }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }).unwrap();
        start_on(&e, FxShape::Circle, Some(vec![spot]));
        e.apply(Command::Quick { kind: QuickKind::Strobe, on: Some(true) }).unwrap();
        e.apply(Command::Set { ch: 500, v: 200 }).unwrap();
        e.apply(Command::GroupSave { id: None, name: "G".into(), fixtures: vec![par] }).unwrap();
        let g = e.state.lock().unwrap().show.groups[0].id;
        e.apply(Command::GroupMaster { group: g, v: 10 }).unwrap();
        e.apply(Command::Master { v: 50 }).unwrap();
        e.apply(Command::Blackout { on: true }).unwrap();

        e.apply(Command::Reset).unwrap();
        {
            let s = e.state.lock().unwrap();
            assert!(s.programmer.is_empty() && s.selection.is_empty() && s.quick_on.is_empty());
            assert!(s.fx.effects.iter().all(|x| !x.on), "effets éteints");
            assert_eq!((s.raw[500], s.master, s.blackout), (0, 255, false));
            assert!(s.group_masters.is_empty() && !s.tl.active);
            // Scène placée sur un playback (premier emplacement libre) et allumée.
            assert_eq!(s.show.playbacks[0].target, Target::Scene(sid));
        }
        let out = frame(&e);
        assert_eq!((out[0], out[3]), (255, 255)); // PAR : dimmer et bleu
        let spot_dim = e.state.lock().unwrap().resolved.iter().find(|r| r.id == spot).unwrap().channels.iter().find(|c| c.attr == Attr::Dimmer).unwrap().addr;
        assert_eq!(out[spot_dim], 0); // la lyre du programmer est relâchée

        // Deuxième Reset : même playback, toujours allumé (pas de bascule à l'arrêt).
        e.apply(Command::Reset).unwrap();
        assert_eq!(e.state.lock().unwrap().show.playbacks.len(), 1);
        assert_eq!(frame(&e)[3], 255);
        // Scène supprimée : plus de scène de départ, Reset laisse au noir.
        e.apply(Command::SceneDelete { id: sid }).unwrap();
        assert_eq!(e.state.lock().unwrap().show.start_target, None);
        e.apply(Command::Reset).unwrap();
        assert_eq!(frame(&e)[3], 0);
    }

    /// Boutons rapides (Blinder, Strobe, Magic) et leurs réglages.
    #[test]
    fn quick_buttons() {
        let (e, par, spot) = rig();
        let addr = |id: u32, a: Attr| {
            let s = e.state.lock().unwrap();
            s.resolved.iter().find(|r| r.id == id).unwrap().channels.iter().find(|c| c.attr == a && !c.fine).map(|c| c.addr)
        };
        let frame = |e: &Engine| {
            let mut out = [0u8; CHANNELS];
            e.render(&mut out);
            out
        };
        let (par_r, spot_dim) = (addr(par, Attr::Red).unwrap(), addr(spot, Attr::Dimmer).unwrap());
        assert_eq!(frame(&e)[par_r], 0);

        // Blinder sans groupe : toutes les fixtures en plein feu.
        e.apply(Command::Quick { kind: QuickKind::Blinder, on: Some(true) }).unwrap();
        let out = frame(&e);
        assert_eq!((out[par_r], out[spot_dim]), (255, 255));
        // Limité à un groupe : le spot reste éteint.
        e.apply(Command::GroupSave { id: None, name: "PAR".into(), fixtures: vec![par] }).unwrap();
        let g = e.state.lock().unwrap().show.groups[0].id;
        let mut b = e.state.lock().unwrap().show.quick.blinder.clone();
        b.groups = vec![g, 9999];
        e.apply(Command::QuickSet { kind: QuickKind::Blinder, button: b }).unwrap();
        assert_eq!(e.state.lock().unwrap().show.quick.blinder.groups, vec![g]); // groupe inconnu retiré
        let out = frame(&e);
        assert_eq!((out[par_r], out[spot_dim]), (255, 0));
        e.apply(Command::Quick { kind: QuickKind::Blinder, on: None }).unwrap(); // bascule : arrêt
        assert_eq!(frame(&e)[par_r], 0);

        // Fondu de sortie du Blinder : du blanc vers ce qui joue dessous (ici noir, puis PAR rouge).
        let mut b = e.state.lock().unwrap().show.quick.blinder.clone();
        b.fade_out_ms = 1000;
        e.apply(Command::QuickSet { kind: QuickKind::Blinder, button: b }).unwrap();
        let (par_dim, par_g) = (addr(par, Attr::Dimmer).unwrap(), addr(par, Attr::Green).unwrap());
        let blind = |on: bool| e.apply(Command::Quick { kind: QuickKind::Blinder, on: Some(on) }).unwrap();
        let after = |ms: u64| {
            let mut out = [0u8; CHANNELS];
            let off = e.state.lock().unwrap().blinder_off.unwrap();
            e.render_at(&mut out, off + Duration::from_millis(ms));
            (out[par_dim], out[par_r], out[par_g])
        };
        blind(true);
        assert_eq!((frame(&e)[par_dim], e.state.lock().unwrap().blinder_off), (255, None));
        blind(false);
        assert_eq!((after(0), after(500), after(1000)), ((255, 255, 255), (128, 255, 255), (0, 0, 0)), "noir dessous");
        e.apply(Command::Select { ids: vec![par] }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }).unwrap();
        e.apply(Command::ProgColor { r: 255, g: 0, b: 0, heads: None }).unwrap();
        blind(true);
        blind(false);
        assert_eq!((after(0), after(500), after(1000)), ((255, 255, 255), (255, 255, 128), (255, 255, 0)), "rouge dessous");
        // Nouvel appui pendant le fondu : plein feu aussitôt. Lancer une timeline ou Reset coupe le fondu.
        blind(true);
        assert_eq!(frame(&e)[par_g], 255);
        blind(false);
        e.apply(Command::Reset).unwrap();
        assert!(e.state.lock().unwrap().blinder_off.is_none());
        assert_eq!(frame(&e)[par_r], 0);

        // Strobe : allumé puis éteint au fil du temps.
        e.apply(Command::Quick { kind: QuickKind::Strobe, on: Some(true) }).unwrap();
        let t0 = e.state.lock().unwrap().t0;
        let at = |ms: u64| {
            let mut out = [0u8; CHANNELS];
            e.render_at(&mut out, t0 + Duration::from_millis(ms));
            out[par_r]
        };
        assert_eq!((at(10), at(70)), (255, 0)); // 10 Hz : allumé 40 ms sur 100
        e.apply(Command::Quick { kind: QuickKind::Strobe, on: Some(false) }).unwrap();

        // Maintenu au clavier : actif tant que la touche est enfoncée.
        e.apply(Command::KeyMapAdd { key: "B".into(), action: MidiAction::Quick { kind: QuickKind::Strobe } }).unwrap();
        e.key_press("B", true);
        assert!(e.state.lock().unwrap().quick_on.contains(&QuickKind::Strobe));
        e.key_press("B", false);
        assert!(e.state.lock().unwrap().quick_on.is_empty());

        // Magic : couleurs et position qui changent avec le tempo.
        e.apply(Command::Quick { kind: QuickKind::Magic, on: None }).unwrap();
        let pan = addr(spot, Attr::Pan).unwrap();
        let mut seen = std::collections::HashSet::new();
        for k in 0..32 {
            e.state.lock().unwrap().fx.beat = k as f64 * 0.75;
            let out = frame(&e);
            seen.insert((out[par_r], out[pan]));
        }
        assert!(seen.len() > 8, "Magic doit varier : {seen:?}");
    }

    /// Effets sur les têtes des barres LED et ordres de décalage (liste, numéro FX, groupe).
    #[test]
    fn fx_heads_and_spatial_order() {
        use crate::fixture::{EditChannel, EditDef, EditMode};
        let (e, par, _) = rig();
        // Barre à 3 têtes RGB et tilt (comme une L1015 en mode pixels).
        let ch = |name: &str, attr: Attr| EditChannel { name: name.into(), attr, fine: false, default: 0, caps: vec![] };
        let mut channels = vec![ch("Tilt", Attr::Tilt)];
        let mut heads = vec![];
        for k in 1..=3 {
            channels.extend([ch(&format!("R{k}"), Attr::Red), ch(&format!("G{k}"), Attr::Green), ch(&format!("B{k}"), Attr::Blue)]);
            heads.push(vec![format!("R{k}"), format!("G{k}"), format!("B{k}")]);
        }
        let names = channels.iter().map(|c| c.name.clone()).collect();
        let def = EditDef { manufacturer: "Test".into(), model: "Barre".into(), kind: "LED Bar (Beams)".into(), pan_max: None, tilt_max: Some(180.0), channels, modes: vec![EditMode { name: "10 canaux".into(), channels: names, heads }] };
        let key = e.save_fixture(def).unwrap();
        add(&e, &key, "10 canaux", 100);
        let bar = e.state.lock().unwrap().show.fixtures.iter().find(|f| f.def == key).unwrap().id;
        assert_eq!(e.state.lock().unwrap().resolved.iter().find(|r| r.id == bar).unwrap().heads.len(), 3);

        // Couleur sur la barre seule : chaque tête est un élément, décalée des autres.
        start_on(&e, FxShape::TwoColors, Some(vec![bar]));
        let id = e.state.lock().unwrap().fx.effects[0].id;
        e.apply(Command::FxUpdate { id, patch: FxPatch { spread: Some(1.0), ..Default::default() } }).unwrap();
        let mut differ = false;
        for k in 0..20 {
            e.state.lock().unwrap().fx.tick(Instant::now() + Duration::from_millis(50 * k));
            let mut out = [0u8; CHANNELS];
            e.render(&mut out);
            let heads: Vec<[u8; 3]> = (0..3).map(|h| [out[100 + h * 3], out[101 + h * 3], out[102 + h * 3]]).collect();
            differ |= heads[0] != heads[2];
        }
        assert!(differ, "les têtes doivent recevoir des couleurs différentes");

        // Numéros FX : PAR n° 1, barre n° 2 (ses 3 têtes entre 2 et 3), sélection dans l'autre sens.
        e.apply(Command::PatchFxPos { items: vec![(par, Some(1.0)), (bar, Some(2.0))] }).unwrap();
        let s = e.state.lock().unwrap();
        let elems = fx_elements(&s, &[bar, par], FxCategory::Color, fx::FxOrder::Number);
        assert_eq!(elems.len(), 4);
        let list = fx_offsets(&elems, fx::FxOrder::List);
        let num = fx_offsets(&elems, fx::FxOrder::Number);
        assert_eq!(list[3], 0.75); // PAR en dernier dans la liste…
        assert_eq!(num[3], 0.0); // … mais n° 1
        assert!(num[0] < num[1] && num[1] < num[2]); // têtes dans l'ordre
        let span = 2.0 + 2.0 / 3.0; // de 1 à 2,67, plus un pas
        assert!((num[0] - 1.0 / span).abs() < 1e-9 && (num[2] - (5.0 / 3.0) / span).abs() < 1e-9);
        drop(s);
        // Même numéro = en phase ; sans numéro = après les autres.
        e.apply(Command::PatchFxPos { items: vec![(bar, Some(1.0))] }).unwrap();
        let s = e.state.lock().unwrap();
        let num = fx_offsets(&fx_elements(&s, &[bar, par], FxCategory::Move, fx::FxOrder::Number), fx::FxOrder::Number);
        assert_eq!(num, vec![0.0, 0.0]);
        drop(s);
        e.apply(Command::PatchFxPos { items: vec![(par, None)] }).unwrap();
        let s = e.state.lock().unwrap();
        let num = fx_offsets(&fx_elements(&s, &[par, bar], FxCategory::Move, fx::FxOrder::Number), fx::FxOrder::Number);
        assert_eq!(num, vec![0.5, 0.0]);
        drop(s);

        // Ordre « groupe » : barre et PAR dans deux groupes → la barre (têtes réparties) puis le PAR.
        let g = |id, fixtures| Group { id, name: String::new(), fixtures };
        e.state.lock().unwrap().show.groups = vec![g(1, vec![bar]), g(2, vec![par])];
        let s = e.state.lock().unwrap();
        let grp = fx_offsets(&fx_elements(&s, &[bar, par], FxCategory::Color, fx::FxOrder::Group), fx::FxOrder::Group);
        let want = [0.0, 1.0 / 6.0, 1.0 / 3.0, 0.5];
        assert!(grp.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9), "{grp:?}");
        drop(s);
        // Un seul groupe : même motif sur chaque fixture (le PAR en phase avec la 1re tête).
        e.state.lock().unwrap().show.groups = vec![g(1, vec![bar, par]), g(2, vec![bar, par, 999])];
        let s = e.state.lock().unwrap();
        let grp = fx_offsets(&fx_elements(&s, &[bar, par], FxCategory::Color, fx::FxOrder::Group), fx::FxOrder::Group);
        let want = [0.0, 1.0 / 3.0, 2.0 / 3.0, 0.0];
        assert!(grp.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9), "{grp:?}");
        drop(s);

        // Beam puis Couleur sur la barre (sans dimmer) : la couleur n'écrase pas le Beam.
        e.state.lock().unwrap().fx.effects.clear();
        start_on(&e, FxShape::OnOff, Some(vec![bar]));
        let beam = e.state.lock().unwrap().fx.effects[0].id;
        e.apply(Command::FxUpdate { id: beam, patch: FxPatch { size: Some(1.0), ..Default::default() } }).unwrap();
        start_on(&e, FxShape::TwoColors, Some(vec![bar]));
        assert_eq!(e.state.lock().unwrap().fx.effects.iter().filter(|x| x.on).count(), 2);
        let (mut dark, mut lit) = (false, false);
        for k in 0..40 {
            e.state.lock().unwrap().fx.tick(Instant::now() + Duration::from_millis(37 * k));
            let mut out = [0u8; CHANNELS];
            e.render(&mut out);
            let sum: u32 = out[100..103].iter().map(|v| *v as u32).sum();
            dark |= sum == 0;
            lit |= sum > 0;
        }
        assert!(dark && lit, "la tête doit s'éteindre (Beam) et s'allumer en couleur");

        // Programmer par cellule : rouge sur les cellules 1 et 3 seulement ; le PAR sélectionné aussi
        // ne change pas (seules les fixtures à cellules suivent un choix de cellules).
        e.state.lock().unwrap().fx.effects.clear();
        e.apply(Command::Select { ids: vec![bar, par] }).unwrap();
        e.apply(Command::ProgColor { r: 255, g: 0, b: 0, heads: Some(vec![0, 2, 9]) }).unwrap();
        let mut out = [0u8; CHANNELS];
        e.render(&mut out);
        assert_eq!((out[100], out[103], out[106]), (255, 0, 255));
        assert!(e.state.lock().unwrap().programmer.get(&par).is_none());
        // Toutes les cellules, en bleu.
        e.apply(Command::ProgColor { r: 0, g: 0, b: 255, heads: None }).unwrap();
        e.render(&mut out);
        assert_eq!((out[102], out[105], out[108]), (255, 255, 255));

        // Dimmer de groupe sur une fixture sans dimmer : agit sur ses couleurs.
        e.state.lock().unwrap().show.groups = vec![g(1, vec![bar])];
        e.apply(Command::GroupDimmer { group: 1, v: 128 }).unwrap();
        e.render(&mut out);
        assert_eq!(out[102], 128);
        e.apply(Command::GroupDimmer { group: 1, v: 255 }).unwrap();
        e.render(&mut out);
        assert_eq!(out[102], 255);
    }

    /// Ordre « groupe » : chaque fixture prend le plus petit groupe entièrement présent dans l'effet.
    #[test]
    fn fx_units_pick_smallest_full_group() {
        let g = |id, fixtures: Vec<u32>| Group { id, name: String::new(), fixtures };
        // « Lyres » (1-4) contient « Lyres G » (1-2) et « Lyres D » (3-4) : deux rangs.
        let groups = vec![g(10, vec![1, 2, 3, 4]), g(11, vec![1, 2]), g(12, vec![3, 4])];
        let u = fx_units(&groups, &[3, 4, 1, 2]);
        assert_eq!((u[&3], u[&4], u[&1], u[&2]), (0, 0, 1, 1));
        // Seulement 1 et 3 : aucun groupe entier, on garde le plus petit contenant ; 7 sans groupe.
        let u = fx_units(&groups, &[1, 3, 7]);
        assert_eq!((u[&1], u[&3], u[&7]), (0, 1, 2));
    }

    /// Le plateau 3D est enregistré avec le projet.
    #[test]
    fn stage_saved_with_project() {
        let (e, par, spot) = rig();
        let mut stage = crate::stage::Stage::default();
        stage.fixtures.push(crate::stage::FixturePlace { fixture: spot, pos: [0.0, 5.0, 0.0], rot: [180.0, 0.0, 0.0], beam: None, lumens: None });
        stage.fixtures.push(crate::stage::FixturePlace { fixture: 999, pos: [0.0; 3], rot: [0.0; 3], beam: None, lumens: None });
        e.apply(Command::StageSet { stage }).unwrap();
        assert_eq!(e.state.lock().unwrap().show.stage.fixtures.len(), 1); // 999 : pas patchée
        e.apply(Command::ProjectSave { name: Some("Plateau".into()) }).unwrap();
        e.apply(Command::PatchRemove { ids: vec![par] }).unwrap();
        e.apply(Command::PatchRemove { ids: vec![spot] }).unwrap();
        assert!(e.state.lock().unwrap().show.stage.fixtures.is_empty());
        e.apply(Command::ProjectOpen { name: "Plateau".into() }).unwrap();
        let s = e.state.lock().unwrap();
        assert_eq!(s.show.stage.fixtures[0].rot, [180.0, 0.0, 0.0]);
        assert_eq!(s.show.stage.room, [10.0, 20.0, 6.0]);
    }

    /// Actions MIDI sur canaux DMX bruts, dimmers de groupe (programmer / dimmer virtuel) et masters de groupe.
    #[test]
    fn dmx_channels_and_group_dimmers() {
        let (e, par, spot) = rig();
        e.apply(Command::GroupSave { id: None, name: "Tout".into(), fixtures: vec![par, spot] }).unwrap();
        let g = e.state.lock().unwrap().show.groups[0].id;
        let key = |k: &str, a: MidiAction| e.apply(Command::KeyMapAdd { key: k.into(), action: a }).unwrap();
        let cc = |n: u8, a: MidiAction| {
            e.apply(Command::MidiMapAdd { device: "bcf2000".into(), kind: MsgKind::Cc, channel: 0, number: n, action: a }).unwrap()
        };
        cc(81, MidiAction::GroupDimmer { group: g });
        cc(82, MidiAction::DmxChannels { channels: vec![100, 102, 0, 600] }); // 0 et 600 ignorés
        cc(83, MidiAction::GroupMaster { group: g });
        key("D", MidiAction::DmxChannels { channels: vec![200] });
        let inject = |n: u8, v: u8| e.apply(Command::MidiInject { device: "bcf2000".into(), data: vec![0xb0, n, v] }).unwrap();
        let mut out = [0u8; CHANNELS];

        // Dimmer de groupe : dimmer du PAR (1) et de la lyre (15), pas ses couleurs.
        inject(81, 127);
        e.render(&mut out);
        assert_eq!((out[0], out[1], out[14]), (255, 0, 255));
        // C'est le dimmer du programmer : le fader Intensité le montre, et le bouger renvoie la
        // nouvelle valeur au contrôleur (fader motorisé).
        assert_eq!(e.state.lock().unwrap().programmer[&par][0], Some(255));
        e.apply(Command::Select { ids: vec![par, spot] }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 0.5 }).unwrap();
        let fb = {
            let mut s = e.state.lock().unwrap();
            midi_feedback(&mut s);
            std::mem::take(&mut s.midi_queue)
        };
        assert!(fb.iter().any(|(d, b)| d == "bcf2000" && b == &vec![0xb0, 81, 64]), "{fb:?}");
        // À 0 : plus de valeur dans le programmer, mais le groupe reste tenu éteint.
        inject(81, 0);
        assert!(e.state.lock().unwrap().programmer.get(&par).is_none_or(|v| v[0].is_none()));
        // Effet Beam : il reste sous le dimmer de groupe (moitié → 128 au plus ; 0 → éteint).
        start_on(&e, FxShape::OnOff, Some(vec![par, spot]));
        let id = e.state.lock().unwrap().fx.effects[0].id;
        e.apply(Command::FxUpdate { id, patch: FxPatch { size: Some(1.0), ..Default::default() } }).unwrap();
        let peak = |e: &Engine| {
            let t0 = Instant::now();
            (0..30).map(|k| frame(e, t0 + Duration::from_millis(40 * k))[0]).max().unwrap()
        };
        assert_eq!(peak(&e), 0, "fader à 0 : l'effet ne rallume pas");
        inject(81, 64);
        assert_eq!(peak(&e), 128);
        inject(81, 127);
        assert_eq!(peak(&e), 255);
        e.apply(Command::FxStopAll { category: None }).unwrap();
        // Canaux DMX directs.
        inject(82, 64);
        e.render(&mut out);
        assert_eq!((out[99], out[100], out[101]), (128, 0, 128));
        // Touche : plein tant qu'elle est appuyée.
        e.apply(Command::KeyPress { key: "D".into(), down: true }).unwrap();
        e.render(&mut out);
        assert_eq!(out[199], 255);
        e.apply(Command::KeyPress { key: "D".into(), down: false }).unwrap();
        e.render(&mut out);
        assert_eq!(out[199], 0);
        // Master de groupe à 50 % : dimmers du groupe divisés, canaux hors groupe inchangés.
        inject(83, 64);
        e.render(&mut out);
        assert_eq!((out[0], out[14], out[99]), (128, 128, 128));
        assert_eq!(e.state.lock().unwrap().group_masters.get(&g), Some(&128));
        // À fond : plus de master enregistré ; groupe supprimé : master oublié.
        inject(83, 127);
        assert!(e.state.lock().unwrap().group_masters.is_empty());
        inject(83, 0);
        e.apply(Command::GroupDelete { id: g }).unwrap();
        e.render(&mut out);
        assert_eq!(out[0], 255);
        assert!(e.state.lock().unwrap().group_masters.is_empty());
    }

    /// Sélectionne `ids`, joue les commandes de programmer puis enregistre une scène ; renvoie son id.
    fn scene(e: &Engine, ids: Vec<u32>, cmds: Vec<Command>, name: &str) -> u32 {
        e.apply(Command::Select { ids }).unwrap();
        for c in cmds {
            e.apply(c).unwrap();
        }
        e.apply(Command::SceneRecord { id: None, name: Some(name.into()), folder: None, with_fx: false }).unwrap();
        let s = e.state.lock().unwrap();
        assert!(s.programmer.is_empty(), "le programmer est vidé après l'enregistrement");
        s.show.scenes.last().unwrap().id
    }

    /// Trame calculée à un instant donné (tests des fondus et effets, sans attendre).
    fn frame(e: &Engine, now: Instant) -> [u8; CHANNELS] {
        let mut out = [0u8; CHANNELS];
        e.render_at(&mut out, now);
        out
    }

    /// Enregistrement de scènes et lecture par les playbacks.
    #[test]
    fn scenes_and_playbacks() {
        let (e, par, lyre) = rig();
        assert!(e.apply(Command::SceneRecord { id: None, name: None, folder: None, with_fx: false }).is_err()); // programmer vide
        let rouge = scene(
            &e,
            vec![par, lyre],
            vec![
                Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 },
                Command::ProgColor { r: 255, g: 0, b: 0, heads: None },
                Command::ProgAttr { attr: Attr::Pan, v: 1.0 },
            ],
            "Rouge",
        );
        e.apply(Command::PlaybackAssign { slot: 0, target: Some(Target::Scene(rouge)), fade_in_ms: Some(1000), fade_out_ms: None, button: None })
            .unwrap();
        assert!(e.state.lock().unwrap().dirty);

        let t0 = Instant::now();
        assert_eq!(frame(&e, t0)[0], 0); // playback éteint

        // Fader à 50 % : dimmers (HTP) à moitié ; rouge du PAR (fixture à dimmer) et pan de la lyre
        // pris tels quels (LTP), pour que le fader dose l'intensité sans fausser couleur ni position.
        e.apply(Command::PlaybackLevel { slot: 0, v: 0.5 }).unwrap();
        let o = frame(&e, t0);
        assert_eq!((o[0], o[1], o[9], o[14]), (128, 255, 255, 128));

        // Le programmer garde la priorité
        e.apply(Command::Select { ids: vec![par] }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 0.2 }).unwrap();
        assert_eq!(frame(&e, t0)[0], 51);
        e.apply(Command::ProgClear).unwrap();

        // GO : éteint (fondu de sortie 0 ms), puis rallume avec un fondu d'entrée d'1 s
        e.apply(Command::PlaybackToggle { slot: 0 }).unwrap();
        let t1 = Instant::now();
        assert_eq!(frame(&e, t1)[0], 0);
        e.apply(Command::PlaybackToggle { slot: 0 }).unwrap();
        let t2 = Instant::now();
        let mid = frame(&e, t2 + Duration::from_millis(500))[0];
        assert!((115..=140).contains(&mid), "mi-fondu : {mid}");
        assert_eq!(frame(&e, t2 + Duration::from_millis(1100))[0], 255);

        // Flash : 100 % pendant l'appui, puis retour au niveau précédent
        e.apply(Command::PlaybackLevel { slot: 0, v: 0.25 }).unwrap();
        e.apply(Command::PlaybackFlash { slot: 0, on: true }).unwrap();
        assert_eq!(frame(&e, Instant::now())[0], 255);
        e.apply(Command::PlaybackFlash { slot: 0, on: false }).unwrap();
        assert_eq!(frame(&e, Instant::now())[0], 64);

        // Suppression de la scène : l'emplacement est libéré
        e.apply(Command::SceneDelete { id: rouge }).unwrap();
        assert!(e.state.lock().unwrap().show.playbacks.is_empty());
    }

    /// Dimmer de groupe à 0 pendant une scène : il tient les fixtures éteintes (valeurs fixes et
    /// effet Beam de la scène) ; lancer une scène qui les allume rend la main à ses valeurs.
    #[test]
    fn group_dimmer_zero_holds_during_scene() {
        let (e, par, lyre) = rig();
        e.apply(Command::GroupSave { id: None, name: "Tout".into(), fixtures: vec![par, lyre] }).unwrap();
        let g = e.state.lock().unwrap().show.groups[0].id;
        let full = scene(&e, vec![par, lyre], vec![Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }], "Plein");
        let pan = scene(&e, vec![lyre], vec![Command::ProgAttr { attr: Attr::Pan, v: 1.0 }], "Pan");
        // Troisième scène : seulement un effet Beam sur le PAR.
        start_on(&e, FxShape::OnOff, Some(vec![par]));
        let fx = e.state.lock().unwrap().fx.effects[0].id;
        e.apply(Command::FxUpdate { id: fx, patch: FxPatch { size: Some(1.0), ..Default::default() } }).unwrap();
        e.apply(Command::SceneRecord { id: None, name: Some("Beam".into()), folder: None, with_fx: true }).unwrap();
        e.apply(Command::FxStopAll { category: None }).unwrap();
        let beam = e.state.lock().unwrap().show.scenes.iter().find(|s| s.name == "Beam").unwrap().id;
        for (slot, id) in [full, pan, beam].into_iter().enumerate() {
            e.apply(Command::PlaybackAssign { slot, target: Some(Target::Scene(id)), fade_in_ms: Some(0), fade_out_ms: Some(0), button: None })
                .unwrap();
        }
        let go = |slot: usize| e.apply(Command::PlaybackToggle { slot }).unwrap();
        let dim = |v: u8| e.apply(Command::GroupDimmer { group: g, v }).unwrap();
        // Intensité la plus haute sur 1,2 s : (PAR, lyre).
        let peak = || {
            let t0 = Instant::now();
            (0..30).map(|k| frame(&e, t0 + Duration::from_millis(40 * k))).fold((0, 0), |m, o| (m.0.max(o[0]), m.1.max(o[14])))
        };

        go(0);
        assert_eq!(peak(), (255, 255));
        dim(1);
        assert_eq!(peak(), (1, 1));
        dim(0);
        assert_eq!(peak(), (0, 0), "à 0, la scène ne reprend pas la main");
        // Remonter le fader rallume au niveau du fader.
        dim(128);
        assert_eq!(peak(), (128, 128));
        dim(0);
        // Une scène qui ne fait que bouger la lyre ne rallume rien ; éteindre une scène non plus.
        go(1);
        assert_eq!(peak(), (0, 0));
        go(1);
        assert_eq!(peak(), (0, 0));
        // Relancer la scène : ses vraies valeurs.
        go(0);
        dim(0);
        go(0);
        assert_eq!(peak(), (255, 255));
        // Effet Beam d'une scène en cours : tenu à 0 aussi, puis libéré au lancement (PAR seulement).
        go(0);
        go(2);
        assert_eq!(peak().0, 255);
        dim(0);
        assert_eq!(peak(), (0, 0));
        go(2);
        go(2);
        assert_eq!(peak().0, 255);
        assert!(e.state.lock().unwrap().dim_zero.contains(&lyre));
    }

    /// Une scène lancée écrase le programmer sur les canaux qu'elle pilote, effets compris, et
    /// seulement ceux-là ; le programmer réglé ensuite reprend la priorité.
    #[test]
    fn launched_scene_overrides_programmer() {
        let (e, par, lyre) = rig();
        let rouge = scene(
            &e,
            vec![par],
            vec![Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }, Command::ProgColor { r: 255, g: 0, b: 0, heads: None }],
            "Rouge",
        );
        e.apply(Command::Bpm { bpm: 60.0 }).unwrap();
        start_on(&e, FxShape::Circle, Some(vec![lyre]));
        e.apply(Command::SceneRecord { id: None, name: Some("Cercle".into()), folder: None, with_fx: true }).unwrap();
        e.apply(Command::FxStopAll { category: None }).unwrap();
        let cercle = e.state.lock().unwrap().show.scenes.iter().find(|s| s.name == "Cercle").unwrap().id;
        for (slot, id) in [rouge, cercle].into_iter().enumerate() {
            e.apply(Command::PlaybackAssign { slot, target: Some(Target::Scene(id)), fade_in_ms: Some(0), fade_out_ms: Some(0), button: None })
                .unwrap();
        }
        // Programmer : PAR bleu à 20 %, lyre à 50 % et tournée à fond.
        e.apply(Command::Select { ids: vec![par] }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 0.2 }).unwrap();
        e.apply(Command::ProgColor { r: 0, g: 0, b: 255, heads: None }).unwrap();
        e.apply(Command::Select { ids: vec![lyre] }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 0.5 }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Pan, v: 1.0 }).unwrap();
        let o = frame(&e, Instant::now());
        assert_eq!((o[0], o[1], o[3], o[9]), (51, 0, 255, 255));

        e.apply(Command::PlaybackToggle { slot: 0 }).unwrap();
        let o = frame(&e, Instant::now());
        assert_eq!((o[0], o[1], o[3]), (255, 255, 0), "le PAR passe à la scène");
        assert_eq!((o[9], o[14]), (255, 128), "la lyre, absente de la scène, garde ses réglages");
        assert!(!e.state.lock().unwrap().programmer.contains_key(&par));

        // Scène qui ne contient qu'un mouvement : elle prend la position, pas l'intensité.
        e.apply(Command::PlaybackToggle { slot: 1 }).unwrap();
        let t = Instant::now();
        let pans: Vec<u8> = (0..20).map(|k| frame(&e, t + Duration::from_millis(100 * k))[9]).collect();
        assert!(pans.iter().any(|p| *p != pans[0]), "le mouvement se voit : {pans:?}");
        assert_eq!(frame(&e, Instant::now())[14], 128);

        // Pendant la scène, le programmer garde la priorité ; l'éteindre n'y touche pas.
        e.apply(Command::Select { ids: vec![par] }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 0.2 }).unwrap();
        assert_eq!(frame(&e, Instant::now())[0], 51);
        e.apply(Command::PlaybackToggle { slot: 0 }).unwrap();
        assert_eq!(frame(&e, Instant::now())[0], 51);
    }

    /// « Enregistrer dans la scène en cours » : la scène garde son contenu, prend ce qui jouait
    /// par-dessus, et l'image ne change pas une fois le programmer et les effets live relâchés.
    #[test]
    fn capture_running_scene() {
        let (e, par, lyre) = rig();
        let scenes = || e.state.lock().unwrap().show.scenes.clone();
        // Scène : PAR rouge pulsé, lyre qui tourne.
        e.apply(Command::Bpm { bpm: 60.0 }).unwrap();
        e.apply(Command::Select { ids: vec![par, lyre] }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }).unwrap();
        e.apply(Command::ProgColor { r: 255, g: 0, b: 0, heads: None }).unwrap();
        start_on(&e, FxShape::OnOff, Some(vec![par]));
        start_on(&e, FxShape::Circle, Some(vec![lyre]));
        e.apply(Command::SceneRecord { id: None, name: Some("Base".into()), folder: None, with_fx: true }).unwrap();
        e.apply(Command::FxStopAll { category: None }).unwrap();
        let sid = scenes()[0].id;
        e.apply(Command::PlaybackAssign { slot: 0, target: Some(Target::Scene(sid)), fade_in_ms: Some(0), fade_out_ms: Some(0), button: None })
            .unwrap();
        e.apply(Command::PlaybackToggle { slot: 0 }).unwrap();

        // Par-dessus : PAR en bleu à 50 %, réglage du cercle, lyre tenue à 0.
        e.apply(Command::Select { ids: vec![par] }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 0.5 }).unwrap();
        e.apply(Command::ProgColor { r: 0, g: 0, b: 255, heads: None }).unwrap();
        let circle = scenes()[0].effects.iter().position(|x| x.shape == FxShape::Circle).unwrap();
        e.apply(Command::SceneFxAdjust { scene: sid, index: circle, patch: FxPatch { size: Some(0.1), ..Default::default() } }).unwrap();
        e.apply(Command::GroupSave { id: None, name: "L".into(), fixtures: vec![lyre] }).unwrap();
        let g = e.state.lock().unwrap().show.groups[0].id;
        e.apply(Command::GroupDimmer { group: g, v: 0 }).unwrap();
        // Crêtes sur un cycle : dimmer, rouge et bleu du PAR, dimmer de la lyre.
        let look = || {
            let t0 = Instant::now();
            (0..50).map(|k| frame(&e, t0 + Duration::from_millis(50 * k))).fold([0u8; 4], |m, o| {
                [m[0].max(o[0]), m[1].max(o[1]), m[2].max(o[3]), m[3].max(o[14])]
            })
        };
        let before = look();
        assert_eq!(before, [128, 0, 255, 0]);

        // Copie sous un autre nom : l'originale ne bouge pas.
        let original = scenes()[0].clone();
        let (prog, zero, adjusted) = {
            let s = e.state.lock().unwrap();
            (s.programmer.clone(), s.dim_zero.clone(), s.scene_fx.clone())
        };
        e.apply(Command::SceneCapture { scene: sid, name: Some("Copie".into()), folder: None }).unwrap();
        assert_eq!(scenes().len(), 2);
        assert_eq!((&scenes()[0].values, &scenes()[0].effects), (&original.values, &original.effects));
        {
            let mut s = e.state.lock().unwrap();
            (s.programmer, s.dim_zero, s.scene_fx) = (prog, zero, adjusted);
        }

        // Dans la scène : même image, sans rien par-dessus.
        e.apply(Command::SceneCapture { scene: sid, name: None, folder: None }).unwrap();
        {
            let s = e.state.lock().unwrap();
            assert!(s.programmer.is_empty() && s.dim_zero.is_empty() && s.scene_fx.is_empty() && s.dirty);
            assert_eq!(s.show.scenes.len(), 2);
            let sc = &s.show.scenes[0];
            assert_eq!(sc.name, "Base");
            assert!((sc.effects.iter().find(|x| x.shape == FxShape::Circle).unwrap().params.size - 0.1).abs() < 1e-6);
            assert_eq!(sc.effects.len(), 2);
            assert_eq!((&s.show.scenes[1].values, &s.show.scenes[1].effects), (&sc.values, &sc.effects));
        }
        assert_eq!(look(), before);

        // Un effet live remplace celui de la scène sur ses fixtures, puis s'éteint.
        start_on(&e, FxShape::Strobe, Some(vec![par]));
        e.apply(Command::SceneCapture { scene: sid, name: None, folder: None }).unwrap();
        let shapes: Vec<FxShape> = scenes()[0].effects.iter().map(|x| x.shape).collect();
        assert_eq!(shapes, [FxShape::Circle, FxShape::Strobe]);
        assert!(e.state.lock().unwrap().fx.effects.iter().all(|x| !x.on));
        assert!(e.apply(Command::SceneCapture { scene: 9999, name: None, folder: None }).is_err());
    }

    /// Valeurs des scènes montrées par le Programmer : stables sous un effet, indépendantes du
    /// programmer, et à 0 pour un groupe tenu éteint.
    #[test]
    fn scene_base_values() {
        let (e, par, lyre) = rig();
        e.apply(Command::Bpm { bpm: 60.0 }).unwrap();
        e.apply(Command::Select { ids: vec![par, lyre] }).unwrap();
        e.apply(Command::ProgColor { r: 255, g: 0, b: 0, heads: None }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Pan, v: 1.0 }).unwrap();
        start_on(&e, FxShape::OnOff, Some(vec![par]));
        let fx = e.state.lock().unwrap().fx.effects[0].id;
        e.apply(Command::FxUpdate { id: fx, patch: FxPatch { size: Some(1.0), level: Some(0.8), ..Default::default() } }).unwrap();
        start_on(&e, FxShape::Circle, Some(vec![lyre]));
        e.apply(Command::SceneRecord { id: None, name: Some("S".into()), folder: None, with_fx: true }).unwrap();
        e.apply(Command::FxStopAll { category: None }).unwrap();
        let sid = e.state.lock().unwrap().show.scenes[0].id;
        let target = Some(Target::Scene(sid));
        e.apply(Command::PlaybackAssign { slot: 0, target, fade_in_ms: Some(0), fade_out_ms: Some(0), button: None }).unwrap();
        // Dimmer et rouge du PAR, pan de la lyre, sur un cycle d'effet.
        let base = || -> Vec<(u8, u8, u8)> {
            let t = Instant::now();
            let mut v: Vec<_> = (0..30)
                .map(|k| {
                    frame(&e, t + Duration::from_millis(100 * k));
                    let s = e.state.lock().unwrap();
                    (s.base[0], s.base[1], s.base[9])
                })
                .collect();
            v.dedup();
            v
        };
        assert_eq!(base(), [(0, 0, 128)], "au repos : valeurs par défaut");
        e.apply(Command::PlaybackToggle { slot: 0 }).unwrap();
        assert_eq!(base(), [(204, 255, 255)], "scène : crête de l'effet, sans battement");
        e.apply(Command::ProgColor { r: 0, g: 0, b: 255, heads: None }).unwrap();
        assert_eq!(base(), [(204, 255, 255)], "le programmer n'y change rien");
        e.apply(Command::GroupSave { id: None, name: "P".into(), fixtures: vec![par] }).unwrap();
        let group = e.state.lock().unwrap().show.groups[0].id;
        e.apply(Command::GroupDimmer { group, v: 0 }).unwrap();
        assert_eq!(base(), [(0, 255, 255)]);
    }

    /// Sans rien qui la pilote, une lyre se tient au centre de sa course, zone comprise.
    #[test]
    fn moving_head_rests_at_center() {
        let (e, _, lyre) = rig();
        let pos = |e: &Engine| { let o = frame(e, Instant::now()); (o[9], o[11]) };
        assert_eq!(pos(&e), (128, 128));
        e.apply(Command::PatchZone { ids: vec![lyre], pan: Some([0.4, 0.6]), tilt: Some([0.0, 0.5]) }).unwrap();
        let (pan, tilt) = pos(&e);
        assert!((127..=128).contains(&pan) && (63..=64).contains(&tilt), "centre de la zone : {pan}, {tilt}");
        // Une position à 0 demandée reste possible.
        e.apply(Command::Select { ids: vec![lyre] }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Tilt, v: 0.0 }).unwrap();
        assert_eq!(pos(&e).1, 0);
    }

    /// Retour vers un fader motorisé réglé sur un dimmer de groupe : il suit l'intensité de la scène
    /// lancée, sauf si le fader tient lui-même une valeur.
    #[test]
    fn group_dimmer_feedback_follows_scenes() {
        let (e, par, lyre) = rig();
        e.apply(Command::GroupSave { id: None, name: "Tout".into(), fixtures: vec![par, lyre] }).unwrap();
        let group = e.state.lock().unwrap().show.groups[0].id;
        let half = scene(&e, vec![par, lyre], vec![Command::ProgAttr { attr: Attr::Dimmer, v: 0.5 }], "Moitié");
        let full = scene(&e, vec![lyre], vec![Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }], "Lyre seule");
        start_on(&e, FxShape::OnOff, Some(vec![par]));
        let fx = e.state.lock().unwrap().fx.effects[0].id;
        e.apply(Command::FxUpdate { id: fx, patch: FxPatch { level: Some(0.8), ..Default::default() } }).unwrap();
        e.apply(Command::SceneRecord { id: None, name: Some("Beam".into()), folder: None, with_fx: true }).unwrap();
        e.apply(Command::FxStopAll { category: None }).unwrap();
        let beam = e.state.lock().unwrap().show.scenes.iter().find(|s| s.name == "Beam").unwrap().id;
        e.apply(Command::ChaserSave { id: None, name: "C".into(), steps: vec![half, full], hold_ms: 100, fade_ms: 0, mode: ChaserMode::Loop, folder: None, beats: None, beat_fade: None })
            .unwrap();
        let chaser = e.state.lock().unwrap().show.chasers[0].id;
        let targets = [Target::Scene(half), Target::Scene(full), Target::Scene(beam), Target::Chaser(chaser)];
        for (slot, target) in targets.into_iter().enumerate() {
            e.apply(Command::PlaybackAssign { slot, target: Some(target), fade_in_ms: Some(2000), fade_out_ms: Some(0), button: None }).unwrap();
        }
        e.apply(Command::MidiMapAdd {
            device: "bcf2000".into(), kind: MsgKind::Cc, channel: 0, number: 81, action: MidiAction::GroupDimmer { group },
        })
        .unwrap();
        let go = |slot: usize| e.apply(Command::PlaybackToggle { slot }).unwrap();
        let fader = |v: u8| e.apply(Command::MidiInject { device: "bcf2000".into(), data: vec![0xb0, 81, v] }).unwrap();
        // Valeurs envoyées au fader depuis le dernier appel.
        let sent = || -> Vec<u8> {
            let mut s = e.state.lock().unwrap();
            midi_feedback(&mut s);
            std::mem::take(&mut s.midi_queue).into_iter().filter(|(_, b)| b[..2] == [0xb0, 81]).map(|(_, b)| b[2]).collect()
        };

        assert_eq!(sent(), [0], "rien ne joue");
        go(0);
        assert_eq!(sent(), [64], "niveau visé, sans attendre le fondu");
        assert!(sent().is_empty(), "rien de neuf : pas de message");
        go(1);
        assert_eq!(sent(), [127], "la plus haute du groupe");
        go(1);
        go(0);
        assert_eq!(sent(), [0], "scènes éteintes");
        go(2);
        assert_eq!(sent(), [102], "crête de l'effet Beam");
        go(2);
        go(3);
        assert_eq!(sent(), [127], "chaser : le plus haut des pas");
        go(3);
        // Le fader tient le groupe : pas d'écho ; une nouvelle scène reprend la main et le déplace.
        go(0);
        sent();
        fader(30);
        assert!(sent().is_empty());
        go(0);
        assert!(sent().is_empty(), "éteindre une scène ne rend rien");
        go(0);
        assert_eq!(sent(), [64]);
        go(0);
        // À 0 pendant la scène il y reste ; relancer la scène le fait remonter.
        go(0);
        fader(0);
        assert!(sent().is_empty());
        go(0);
        go(0);
        assert_eq!(sent(), [64]);
    }

    /// Vue Scènes : jouer, mettre en attente et arrêter une scène, placée au besoin dans le Live.
    #[test]
    fn play_target_from_library() {
        let (e, par, lyre) = rig();
        let a = scene(&e, vec![par], vec![Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }], "A");
        let b = scene(&e, vec![lyre], vec![Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }], "B");
        e.apply(Command::PlaybackAssign { slot: 0, target: Some(Target::Scene(a)), fade_in_ms: Some(0), fade_out_ms: Some(0), button: None }).unwrap();
        let play = |id: u32, on: bool| e.apply(Command::TargetPlay { target: Target::Scene(id), on });
        let arm = |id: u32, on: bool| e.apply(Command::TargetArm { target: Target::Scene(id), on });
        let state = || {
            let s = e.state.lock().unwrap();
            (s.pb.is_on(0), s.pb.is_on(1), s.armed.clone(), s.show.playbacks.len())
        };
        // Déjà lancée : « jouer » ne l'éteint pas.
        play(a, true).unwrap();
        play(a, true).unwrap();
        assert_eq!(state(), (true, false, vec![], 1));
        // Absente du Live : placée au premier emplacement libre, sans rien allumer.
        arm(b, true).unwrap();
        arm(b, true).unwrap();
        assert_eq!(state(), (true, false, vec![1], 2));
        arm(b, false).unwrap();
        assert_eq!(state(), (true, false, vec![], 2));
        arm(b, true).unwrap();
        play(b, true).unwrap();
        assert_eq!(state(), (true, true, vec![], 2));
        play(a, false).unwrap();
        play(a, false).unwrap();
        assert_eq!(state(), (false, true, vec![], 2));
        assert!(play(9999, true).is_err());
        assert_eq!(state().3, 2);
    }

    /// Flèches de position : même angle pour chaque lyre, écarts gardés, zone et butées respectées.
    #[test]
    fn nudge_position() {
        let (e, _, lyre) = rig();
        add(&e, "generic/moving-head-spot", "11 canaux", 30);
        let two = e.state.lock().unwrap().show.fixtures[2].id;
        let attr = Attr::Pan;
        for (id, v) in [(lyre, 0.25), (two, 0.75)] {
            e.apply(Command::Select { ids: vec![id] }).unwrap();
            e.apply(Command::ProgAttr { attr, v }).unwrap();
        }
        let pan = |id: u32| {
            let s = e.state.lock().unwrap();
            let r = s.resolved.iter().find(|r| r.id == id).unwrap();
            let get = |fine| r.channels.iter().position(|c| c.attr == attr && c.fine == fine).map_or(0, |p| s.programmer[&id][p].unwrap() as i32);
            get(false) * 256 + get(true)
        };
        let nudge = |deg: f64| e.apply(Command::ProgNudge { attr, deg }).unwrap();
        e.apply(Command::Select { ids: vec![lyre, two] }).unwrap();
        let before = [pan(lyre), pan(two)];
        nudge(1.0); // course de 540° : 65535 / 540 ≈ 121
        assert_eq!([pan(lyre) - before[0], pan(two) - before[1]], [121, 121]);
        nudge(-1.0);
        assert_eq!([pan(lyre), pan(two)], before);
        // Zone deux fois plus étroite : la commande bouge deux fois plus pour le même angle.
        e.apply(Command::PatchZone { ids: vec![lyre], pan: Some([0.25, 0.75]), tilt: None }).unwrap();
        nudge(1.0);
        assert_eq!([pan(lyre) - before[0], pan(two) - before[1]], [243, 121]);
        nudge(1000.0);
        assert_eq!([pan(lyre), pan(two)], [65535, 65535]);
        assert!(e.apply(Command::ProgNudge { attr: Attr::Dimmer, deg: 1.0 }).is_err());
    }

    /// Playbacks en attente : rien ne bouge avant le lancement, qui remplace tout ce qui jouait.
    #[test]
    fn armed_playbacks() {
        let (e, par, lyre) = rig();
        let dim = |id: u32, v: f64, name: &str| scene(&e, vec![id], vec![Command::ProgAttr { attr: Attr::Dimmer, v }], name);
        let ids = [dim(par, 1.0, "A"), dim(par, 0.5, "B"), dim(lyre, 1.0, "C")];
        for (slot, id) in ids.into_iter().enumerate() {
            e.apply(Command::PlaybackAssign { slot, target: Some(Target::Scene(id)), fade_in_ms: Some(0), fade_out_ms: Some(1000), button: None })
                .unwrap();
        }
        let arm = |slot: usize| e.apply(Command::PlaybackArm { slot, on: None });
        let armed = || e.state.lock().unwrap().armed.clone();
        let on = || (0..3).map(|k| e.state.lock().unwrap().pb.is_on(k)).collect::<Vec<_>>();
        let look = |ms: u64| {
            let o = frame(&e, Instant::now() + Duration::from_millis(ms));
            (o[0], o[14])
        };
        let action = MidiAction::ArmedGo;
        e.apply(Command::KeyMapAdd { key: "G".into(), action }).unwrap();

        e.apply(Command::PlaybackToggle { slot: 0 }).unwrap();
        // Rien en attente : la touche n'éteint pas ce qui joue.
        e.key_press("G", true);
        e.key_press("G", false);
        assert_eq!(on(), [true, false, false]);
        assert!(arm(9).is_err(), "emplacement vide");
        // Deux scènes en attente : la sortie ne change pas ; un second clic retire de l'attente.
        for slot in [1, 2, 0, 0] {
            arm(slot).unwrap();
        }
        assert_eq!((armed(), look(0)), (vec![1, 2], (255, 0)));
        // Lancement : la scène A s'éteint (fondu d'une seconde), B et C s'allument.
        e.key_press("G", true);
        assert_eq!((armed(), on()), (vec![], vec![false, true, true]));
        let mid = look(400);
        assert!((140..170).contains(&mid.0) && mid.1 == 255, "A en fondu de sortie : {mid:?}");
        assert_eq!(look(1100), (128, 255));
        // Déjà allumée et en attente : elle reste, les autres s'éteignent.
        arm(1).unwrap();
        e.apply(Command::PlaybackArmedGo).unwrap();
        assert_eq!(on(), [false, true, false]);
        // Lancée à la main, ou retirée de son emplacement : plus en attente.
        arm(0).unwrap();
        arm(2).unwrap();
        e.apply(Command::PlaybackToggle { slot: 0 }).unwrap();
        assert_eq!(armed(), [2]);
        e.apply(Command::SceneDelete { id: ids[2] }).unwrap();
        assert!(armed().is_empty());
        arm(1).unwrap();
        e.apply(Command::PlaybackArmClear).unwrap();
        assert!(armed().is_empty());
    }

    /// Zones pan / tilt : course ramenée dans la zone, aperçu de limite.
    #[test]
    fn position_zone() {
        let (e, _, lyre) = rig();
        // Zone : pan 25-75 %, tilt 50-100 % (lyres orientées vers le public).
        e.apply(Command::PatchZone { ids: vec![lyre], pan: Some([0.25, 0.75]), tilt: Some([1.0, 0.5]) }).unwrap();
        e.apply(Command::Select { ids: vec![lyre] }).unwrap();
        let pt = |e: &Engine| {
            let o = frame(e, Instant::now());
            ((o[9] as u32 * 256 + o[10] as u32) as f32 / 65535.0, (o[11] as u32 * 256 + o[12] as u32) as f32 / 65535.0)
        };
        e.apply(Command::ProgAttr { attr: Attr::Pan, v: 0.0 }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Tilt, v: 0.0 }).unwrap();
        let (p, t) = pt(&e);
        assert!((p - 0.25).abs() < 0.001 && (t - 0.5).abs() < 0.001, "{p} {t}");
        e.apply(Command::ProgAttr { attr: Attr::Pan, v: 1.0 }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Tilt, v: 0.5 }).unwrap();
        let (p, t) = pt(&e);
        assert!((p - 0.75).abs() < 0.001 && (t - 0.75).abs() < 0.001, "{p} {t}");
        // Même un effet Move de grande taille reste dans la zone.
        start_on(&e, FxShape::PanSweep, None);
        let id = e.state.lock().unwrap().fx.effects[0].id;
        e.apply(Command::FxUpdate { id, patch: FxPatch { size: Some(1.0), ..Default::default() } }).unwrap();
        let t0 = Instant::now();
        for k in 0..40 {
            let o = frame(&e, t0 + Duration::from_millis(100 * k));
            let p = (o[9] as u32 * 256 + o[10] as u32) as f32 / 65535.0;
            assert!((0.249..=0.751).contains(&p), "hors zone : {p}");
        }
        // Aperçu d'une limite : position brute, hors zone, puis retour à la zone.
        e.apply(Command::ZonePreview { ids: vec![lyre], pos: Some([0.1, 0.9]) }).unwrap();
        let (p, t) = pt(&e);
        assert!((p - 0.1).abs() < 0.001 && (t - 0.9).abs() < 0.001, "{p} {t}");
        e.apply(Command::ZonePreview { ids: vec![], pos: None }).unwrap();
        let o = frame(&e, t0);
        let p = (o[9] as u32 * 256 + o[10] as u32) as f32 / 65535.0;
        assert!((0.249..=0.751).contains(&p), "{p}");
        // Retour à la course complète ; la zone est enregistrée dans le show.
        assert!(e.state.lock().unwrap().show.fixtures.iter().any(|f| f.pan_range == Some([0.25, 0.75])));
        e.apply(Command::PatchZone { ids: vec![lyre], pan: None, tilt: None }).unwrap();
        assert!(e.state.lock().unwrap().show.fixtures.iter().all(|f| f.pan_range.is_none()));
    }

    /// Scène enregistrée avec ses effets, rejoués par le playback.
    #[test]
    fn scene_with_fx() {
        let (e, _, lyre) = rig();
        e.apply(Command::Bpm { bpm: 60.0 }).unwrap();
        e.apply(Command::Select { ids: vec![lyre] }).unwrap();
        start_on(&e, FxShape::Circle, None);
        // Scène ne contenant que l'effet (programmer vide) : refusée sans les effets, acceptée avec.
        assert!(e.apply(Command::SceneRecord { id: None, name: Some("x".into()), folder: None, with_fx: false }).is_err());
        e.apply(Command::SceneRecord { id: None, name: Some("Cercle".into()), folder: None, with_fx: true }).unwrap();
        let sid = e.state.lock().unwrap().show.scenes[0].id;
        assert_eq!(e.state.lock().unwrap().show.scene_summaries()[0].effects, 1);
        e.apply(Command::FxStopAll { category: None }).unwrap();
        e.apply(Command::PlaybackAssign { slot: 0, target: Some(Target::Scene(sid)), fade_in_ms: None, fade_out_ms: None, button: None })
            .unwrap();

        let t = Instant::now();
        let pans = |e: &Engine| -> Vec<u8> { (0..40).map(|k| frame(e, t + Duration::from_millis(100 * k))[9]).collect() };
        assert!(pans(&e).iter().all(|&p| p == 128), "playback à 0 : pas d'effet, lyre au centre");
        e.apply(Command::PlaybackLevel { slot: 0, v: 1.0 }).unwrap();
        let p = pans(&e);
        let (lo, hi) = (*p.iter().min().unwrap(), *p.iter().max().unwrap());
        assert!(lo >= 90 && hi <= 165 && hi - lo > 40, "cercle autour du centre : {lo}..{hi}");

        // Réglage temporaire depuis la fenêtre FX : niveau 0 → plus de mouvement, scène intacte.
        let adjust = |patch: FxPatch| e.apply(Command::SceneFxAdjust { scene: sid, index: 0, patch }).unwrap();
        assert_eq!(scene_fx_views(&e.state.lock().unwrap()).len(), 1);
        adjust(FxPatch { level: Some(0.0), ..Default::default() });
        let p = pans(&e);
        assert!(p.iter().all(|&v| v == p[0]), "effet coupé par le réglage temporaire");
        {
            let s = e.state.lock().unwrap();
            let v = scene_fx_views(&s);
            assert!(v[0].adjusted && v[0].effects[0].params.level == 0.0);
            assert_eq!(s.show.scenes[0].effects[0].params.level, 1.0, "scène non modifiée");
        }
        // Annuler : retour aux réglages de la scène.
        e.apply(Command::SceneFxReset { scene: sid }).unwrap();
        assert!(!scene_fx_views(&e.state.lock().unwrap())[0].adjusted);
        // OFF temporaire : l'effet ne joue plus, réglages conservés ; ON le relance.
        adjust(FxPatch { on: Some(false), ..Default::default() });
        let p = pans(&e);
        assert!(p.iter().all(|&v| v == p[0]), "effet éteint");
        assert_eq!(scene_fx_views(&e.state.lock().unwrap())[0].effects[0].params.level, 1.0);
        adjust(FxPatch { on: Some(true), ..Default::default() });
        let p = pans(&e);
        assert!(p.iter().any(|&v| v != p[0]), "effet rallumé");
        e.apply(Command::SceneFxReset { scene: sid }).unwrap();
        // Enregistrer dans la scène : le réglage devient celui de la scène.
        adjust(FxPatch { size: Some(0.1), ..Default::default() });
        e.apply(Command::SceneFxSave { scene: sid }).unwrap();
        {
            let s = e.state.lock().unwrap();
            assert!((s.show.scenes[0].effects[0].params.size - 0.1).abs() < 1e-6);
            assert!(s.scene_fx.is_empty() && s.dirty);
        }
        // Scène éteinte : les réglages temporaires sont oubliés au prochain état diffusé.
        adjust(FxPatch { level: Some(0.5), ..Default::default() });
        e.apply(Command::PlaybackLevel { slot: 0, v: 0.0 }).unwrap();
        e.state.lock().unwrap().levels_at = Instant::now() - Duration::from_secs(1);
        e.publish_levels(&[0u8; CHANNELS]);
        assert!(e.state.lock().unwrap().scene_fx.is_empty());

        // « Charger » remet l'effet dans les effets live, avec ses réglages.
        e.apply(Command::PlaybackReleaseAll).unwrap();
        e.apply(Command::SceneLoad { id: sid }).unwrap();
        let id = {
            let s = e.state.lock().unwrap();
            assert_eq!(s.fx.effects.len(), 1);
            assert!(s.fx.effects[0].on && s.fx.effects[0].shape == FxShape::Circle);
            s.fx.effects[0].id
        };
        // Canaux fins décochés : le pan bouge, le pan fin reste à sa valeur (0).
        e.apply(Command::FxUpdate { id, patch: FxPatch { fine: Some(false), ..Default::default() } }).unwrap();
        let t2 = Instant::now();
        let mut moved = false;
        for k in 0..30 {
            let o = frame(&e, t2 + Duration::from_millis(100 * k));
            assert_eq!(o[10], 0, "pan fin intouché");
            moved |= o[9] != 127;
        }
        assert!(moved);
    }

    /// MIDI : apprentissage, exécution des actions, pages, retour d'état.
    #[test]
    fn midi() {
        let (e, par, _) = rig();
        e.apply(Command::Select { ids: vec![par] }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }).unwrap();
        e.apply(Command::SceneRecord { id: None, name: Some("A".into()), folder: None, with_fx: false }).unwrap();
        let sid = e.state.lock().unwrap().show.scenes[0].id;
        // Page Live 1 × 8 : la page MIDI 1 commence à l'emplacement 8.
        for slot in [0, 8] {
            e.apply(Command::PlaybackAssign { slot, target: Some(Target::Scene(sid)), fade_in_ms: None, fade_out_ms: None, button: None })
                .unwrap();
        }
        e.apply(Command::MidiTemplate { name: "bcf2000".into() }).unwrap();
        let level = |e: &Engine, slot: usize| e.state.lock().unwrap().pb.states().iter().find(|p| p.slot == slot).map(|p| p.level).unwrap_or(0.0);
        let inject = |dev: &str, data: Vec<u8>| e.apply(Command::MidiInject { device: dev.into(), data }).unwrap();

        // Fader 1 du BCF2000 (CC 81) : niveau du playback 1. Même CC d'un autre contrôleur : ignoré.
        inject("mpd218", vec![0xb0, 81, 127]);
        assert_eq!(level(&e, 0), 0.0);
        inject("bcf2000", vec![0xb0, 81, 127]);
        assert_eq!(level(&e, 0), 1.0);
        // Bouton GO (CC 65) : bascule (le playback allumé s'éteint) ; relâchement sans effet.
        inject("bcf2000", vec![0xb0, 65, 127]);
        inject("bcf2000", vec![0xb0, 65, 0]);
        assert_eq!(level(&e, 0), 0.0);
        // Flash (CC 73) : 100 % pendant l'appui.
        inject("bcf2000", vec![0xb0, 73, 127]);
        assert_eq!(level(&e, 0), 1.0);
        inject("bcf2000", vec![0xb0, 73, 0]);
        assert_eq!(level(&e, 0), 0.0);
        // Page suivante (CC 40) : le fader 1 pilote l'emplacement 9 (index 8).
        inject("bcf2000", vec![0xb0, 40, 127]);
        assert_eq!(e.state.lock().unwrap().midi_page, 1);
        inject("bcf2000", vec![0xb0, 81, 64]);
        assert!((level(&e, 8) - 64.0 / 127.0).abs() < 0.01);
        assert_eq!(level(&e, 0), 0.0);

        // Apprentissage : un pad du MPD218 devient TAP (le relâchement n'est pas appris).
        e.apply(Command::MidiLearn { action: Some(MidiAction::Tap) }).unwrap();
        inject("mpd218", vec![0x99, 60, 100]);
        {
            let s = e.state.lock().unwrap();
            assert!(s.midi_learn.is_none());
            let m = s.show.midi.maps.iter().find(|m| m.action == MidiAction::Tap && m.device == "mpd218").unwrap();
            assert_eq!((m.kind, m.channel, m.number), (MsgKind::Note, 9, 60));
        }
        assert!(e.state.lock().unwrap().dirty); // les mappings font partie du projet
        assert!(fs::read_to_string(e.data_dir.join("autosave.json")).unwrap().contains("mpd218"));

        // Retour d'état : master et faders ; pas d'écho de la valeur que le fader vient d'envoyer.
        e.apply(Command::Master { v: 255 }).unwrap();
        {
            let mut s = e.state.lock().unwrap();
            midi_feedback(&mut s);
        }
        let fb = e.take_midi_feedback();
        assert!(fb.contains(&("bcf2000".to_string(), vec![0xb0, 1, 127])), "{fb:?}");
        assert!(!fb.iter().any(|(_, b)| b[1] == 81), "pas d'écho vers le fader 1 : {fb:?}");
        // Retour à la page 0 : le fader 1 doit se replacer sur le niveau de l'emplacement 1 (0).
        e.apply(Command::MidiPage { page: 0 }).unwrap();
        {
            let mut s = e.state.lock().unwrap();
            midi_feedback(&mut s);
        }
        let fb = e.take_midi_feedback();
        assert!(fb.contains(&("bcf2000".to_string(), vec![0xb0, 81, 0])), "{fb:?}");
    }

    /// Raccourcis clavier, et plusieurs actions sur une même commande.
    #[test]
    fn keyboard_and_multi_actions() {
        let (e, par, lyre) = rig();
        e.apply(Command::Select { ids: vec![par] }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }).unwrap();
        e.apply(Command::SceneRecord { id: None, name: Some("A".into()), folder: None, with_fx: false }).unwrap();
        e.apply(Command::Select { ids: vec![lyre] }).unwrap();
        start_on(&e, FxShape::Circle, None);
        e.apply(Command::FxAllOff { category: None }).unwrap();
        let sid = e.state.lock().unwrap().show.scenes[0].id;
        let target = Target::Scene(sid);
        let fx_on = |e: &Engine| e.state.lock().unwrap().fx.effects[0].on;
        let slot_of = |e: &Engine| e.state.lock().unwrap().show.playbacks.iter().find(|p| p.target == target).map(|p| p.slot);
        let level = |e: &Engine, slot: usize| e.state.lock().unwrap().pb.states().iter().find(|p| p.slot == slot).map(|p| p.level).unwrap_or(0.0);

        // Une touche, deux actions : lancer la scène (placée seule sur un emplacement libre) et allumer le Move FX 1.
        e.apply(Command::KeyMapAdd { key: "A".into(), action: MidiAction::TargetGo { target } }).unwrap();
        e.apply(Command::KeyMapAdd { key: "A".into(), action: MidiAction::FxToggle { category: FxCategory::Move, slot: 0 } }).unwrap();
        assert!(slot_of(&e).is_none());
        e.apply(Command::KeyPress { key: "A".into(), down: true }).unwrap();
        e.apply(Command::KeyPress { key: "A".into(), down: false }).unwrap();
        let slot = slot_of(&e).expect("scène placée sur un emplacement");
        assert_eq!(level(&e, slot), 1.0);
        assert!(fx_on(&e));
        // Deuxième appui : tout s'éteint.
        e.apply(Command::KeyPress { key: "A".into(), down: true }).unwrap();
        assert_eq!(level(&e, slot), 0.0);
        assert!(!fx_on(&e));

        // Flash clavier : 100 % pendant l'appui.
        e.apply(Command::KeyMapAdd { key: "F".into(), action: MidiAction::TargetFlash { target } }).unwrap();
        e.apply(Command::KeyPress { key: "F".into(), down: true }).unwrap();
        assert_eq!(level(&e, slot), 1.0);
        e.apply(Command::KeyPress { key: "F".into(), down: false }).unwrap();
        assert_eq!(level(&e, slot), 0.0);
        // Touche non affectée : rien.
        e.apply(Command::KeyPress { key: "Z".into(), down: true }).unwrap();

        // MIDI : une commande, deux actions (GO de la scène + blackout).
        e.apply(Command::MidiMapAdd { device: "mpd218".into(), kind: MsgKind::Note, channel: 9, number: 36, action: MidiAction::TargetGo { target } })
            .unwrap();
        e.apply(Command::MidiMapAdd { device: "mpd218".into(), kind: MsgKind::Note, channel: 9, number: 36, action: MidiAction::Blackout }).unwrap();
        e.apply(Command::MidiInject { device: "mpd218".into(), data: vec![0x99, 36, 100] }).unwrap();
        assert_eq!(level(&e, slot), 1.0);
        assert!(e.state.lock().unwrap().blackout);
        let s = e.state.lock().unwrap();
        assert_eq!(s.show.midi.maps.iter().filter(|m| m.number == 36).count(), 2);
        assert_eq!(s.show.midi.keys.len(), 3);
    }

    /// Dossiers de scènes / chasers : création, renommage, suppression, déplacement.
    #[test]
    fn folders() {
        let (e, par, _) = rig();
        e.apply(Command::FolderCreate { path: "Concert/Rock".into() }).unwrap();
        assert!(e.apply(Command::FolderCreate { path: "A/B/C".into() }).is_err()); // 3 niveaux
        e.apply(Command::Select { ids: vec![par] }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }).unwrap();
        e.apply(Command::SceneRecord { id: None, name: Some("Intro".into()), folder: Some("Concert/Rock".into()), with_fx: false }).unwrap();
        let sid = e.state.lock().unwrap().show.scenes[0].id;
        e.apply(Command::ChaserSave {
            id: None,
            name: "C".into(),
            steps: vec![sid],
            hold_ms: 100,
            fade_ms: 0,
            mode: ChaserMode::Loop,
            folder: Some("Concert".into()), beats: None, beat_fade: None
        })
        .unwrap();
        let folders = |e: &Engine| e.state.lock().unwrap().show.folders.clone();
        assert_eq!(folders(&e), vec!["Concert", "Concert/Rock"]);

        // Renommer le parent : sous-dossier et contenu suivent.
        e.apply(Command::FolderRename { path: "Concert".into(), name: "Live".into() }).unwrap();
        assert_eq!(folders(&e), vec!["Live", "Live/Rock"]);
        {
            let s = e.state.lock().unwrap();
            assert_eq!(s.show.scenes[0].folder, "Live/Rock");
            assert_eq!(s.show.chasers[0].folder, "Live");
        }
        // Déplacer, puis supprimer « Live » : tout remonte d'un niveau.
        e.apply(Command::ItemMove { kind: ItemKind::Scene, id: sid, folder: "Live".into() }).unwrap();
        e.apply(Command::FolderDelete { path: "Live".into() }).unwrap();
        let s = e.state.lock().unwrap();
        assert_eq!(s.show.folders, vec!["Rock"]);
        assert_eq!((s.show.scenes[0].folder.as_str(), s.show.chasers[0].folder.as_str()), ("", ""));
    }

    /// Chasers : pas, fondus, modes de lecture.
    #[test]
    fn chasers() {
        let (e, par, _) = rig();
        let mut steps = Vec::new();
        for (name, (r, g, b)) in [("R", (255, 0, 0)), ("V", (0, 255, 0)), ("B", (0, 0, 255))] {
            steps.push(scene(
                &e,
                vec![par],
                vec![Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }, Command::ProgColor { r, g, b, heads: None }],
                name,
            ));
        }
        e.apply(Command::ChaserSave {
            id: None,
            name: "RVB".into(),
            steps: steps.clone(),
            hold_ms: 400,
            fade_ms: 200,
            mode: ChaserMode::PingPong,
            folder: None, beats: None, beat_fade: None
        })
        .unwrap();
        let cid = e.state.lock().unwrap().show.chasers[0].id;
        e.apply(Command::PlaybackAssign { slot: 3, target: Some(Target::Chaser(cid)), fade_in_ms: None, fade_out_ms: None, button: None })
            .unwrap();
        e.apply(Command::PlaybackLevel { slot: 3, v: 1.0 }).unwrap();
        let t0 = e.state.lock().unwrap().pb.states()[0].step;
        assert_eq!(t0, 0);
        let start = Instant::now();
        let rgb = |o: [u8; CHANNELS]| (o[1], o[2], o[3]);
        assert_eq!(rgb(frame(&e, start)), (255, 0, 0)); // pas 1 : rouge

        // Après 600 ms (fondu 200 + maintien 400) : pas 2, fondu enchaîné rouge → vert
        let t = start + Duration::from_millis(610);
        let o = frame(&e, t); // passe au pas 2
        assert_eq!(e.state.lock().unwrap().pb.states()[0].step, 1);
        assert_eq!(rgb(o).1 < 100, true, "début du fondu : {:?}", rgb(o));
        let o = frame(&e, t + Duration::from_millis(100)); // mi-fondu
        let (r, g, _) = rgb(o);
        assert!((100..=155).contains(&r) && (100..=155).contains(&g), "mi-fondu : {:?}", rgb(o));
        assert_eq!(rgb(frame(&e, t + Duration::from_millis(250))), (0, 255, 0));

        // Aller-retour : 3e pas (bleu) puis retour au 2e
        frame(&e, t + Duration::from_millis(610));
        assert_eq!(e.state.lock().unwrap().pb.states()[0].step, 2);
        frame(&e, t + Duration::from_millis(1220));
        assert_eq!(e.state.lock().unwrap().pb.states()[0].step, 1);

        // Pas suivant manuel
        e.apply(Command::PlaybackNext { slot: 3 }).unwrap();
        assert_eq!(e.state.lock().unwrap().pb.states()[0].step, 0);

        // Mode « une fois » : s'arrête sur le dernier pas
        e.apply(Command::ChaserSave { id: Some(cid), name: "RVB".into(), steps, hold_ms: 0, fade_ms: 0, mode: ChaserMode::Once, folder: None, beats: None, beat_fade: None })
            .unwrap();
        let t = Instant::now();
        for i in 1..10 {
            frame(&e, t + Duration::from_millis(60 * i));
        }
        assert_eq!(e.state.lock().unwrap().pb.states()[0].step, 2);
        assert_eq!(rgb(frame(&e, t + Duration::from_secs(1))), (0, 0, 255));
    }

    /// Chaser calé sur le tempo : un pas par case de la grille des effets, durée changée en cours de
    /// route, fondu en part du pas.
    #[test]
    fn chaser_on_beats() {
        let (e, par, _) = rig();
        let steps: Vec<u32> = [("R", (255, 0, 0)), ("V", (0, 255, 0)), ("B", (0, 0, 255))]
            .map(|(name, (r, g, b))| scene(&e, vec![par], vec![Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }, Command::ProgColor { r, g, b, heads: None }], name))
            .to_vec();
        e.apply(Command::ChaserSave { id: None, name: "L".into(), steps, hold_ms: 10, fade_ms: 0, mode: ChaserMode::Loop, folder: None, beats: Some(1.0), beat_fade: Some(0.5) }).unwrap();
        let cid = e.state.lock().unwrap().show.chasers[0].id;
        // Horloge tenue à la main : aucun temps ne s'écoule entre deux trames au même instant.
        let now = Instant::now() + Duration::from_secs(1);
        let at = |beat: f64| {
            e.state.lock().unwrap().fx.beat = beat;
            let o = frame(&e, now);
            (e.state.lock().unwrap().pb.states()[0].step, (o[1], o[2], o[3]))
        };
        frame(&e, now);
        e.state.lock().unwrap().fx.beat = 10.8;
        e.apply(Command::TargetPlay { target: Target::Chaser(cid), on: true }).unwrap();
        frame(&e, now);
        e.apply(Command::PlaybackLevel { slot: 0, v: 1.0 }).unwrap();
        // Lancé juste avant le temps 11 : ce temps n'avale pas le premier pas.
        assert_eq!(at(10.9).0, 0);
        assert_eq!(at(11.1), (0, (255, 0, 0)));
        let (s, (r, g, _)) = at(12.25);
        assert_eq!(s, 1);
        assert!((120..=135).contains(&r) && (120..=135).contains(&g), "mi-fondu : {r} {g}");
        assert_eq!(at(12.6).1, (0, 255, 0));
        assert_eq!(at(11.95).0, 1, "petit recul de l'horloge");
        assert_eq!(at(12.9).0, 1);
        assert_eq!(at(13.0).0, 2);
        // Deux fois plus lent, sans sauter de pas : prochain changement au temps 14.
        e.apply(Command::ChaserBeats { id: cid, beats: Some(2.0) }).unwrap();
        assert_eq!(at(13.9).0, 2);
        assert_eq!(at(14.0).0, 0);
        assert_eq!(at(15.9).0, 0);
        // Saut en arrière (timeline déplacée) : recalé, puis un pas à la fois.
        assert_eq!(at(3.0).0, 0);
        assert_eq!(at(4.1).0, 1);
    }

    /// Machine à fumée : hors des scènes, effets, masters, blackout et Reset ; cycle, jet, arrêt.
    #[test]
    fn smoke_machine() {
        let (e, par, _) = rig();
        add(&e, "generic/machine-brouillard", "2 canaux", 100);
        add(&e, "generic/machine-fum-e", "1 canal", 110);
        add(&e, "generic/dimmer", "1 canal", 120);
        let id = |a: u16| e.state.lock().unwrap().show.fixtures.iter().find(|f| f.address == a).unwrap().id;
        let (haze, smoke, dim) = (id(100), id(110), id(120));
        {
            let s = e.state.lock().unwrap();
            assert_eq!(s.show.atmos.len(), 2, "reconnues à leur type");
            let h = &s.show.atmos[0];
            assert_eq!((h.output, h.fan, h.cycle), (0, Some(1), false));
        }
        let out = |ms: u64| {
            let o = frame(&e, Instant::now() + Duration::from_millis(ms));
            (o[99], o[100], o[109], o[119])
        };
        // À l'arrêt ; une scène ou le programmer ne la font pas partir.
        e.apply(Command::Select { ids: vec![haze, smoke, par] }).unwrap();
        e.apply(Command::ProgChannel { fixture: haze, pos: 0, v: 200 }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Dimmer, v: 1.0 }).unwrap();
        assert_eq!(out(0), (0, 0, 0, 0));
        // Brouillard en continu : ni blackout, ni master, ni Reset ne l'arrêtent.
        e.apply(Command::AtmosRun { fixture: Some(haze), on: Some(true) }).unwrap();
        e.apply(Command::Master { v: 0 }).unwrap();
        e.apply(Command::Blackout { on: true }).unwrap();
        assert_eq!(out(0), (128, 128, 0, 0));
        e.apply(Command::Reset).unwrap();
        assert_eq!(out(0), (128, 128, 0, 0));
        // Fumée par cycle : 3 s toutes les 60 s.
        e.apply(Command::AtmosRun { fixture: Some(smoke), on: Some(true) }).unwrap();
        assert_eq!((out(1000).2, out(5000).2, out(59_000).2, out(61_000).2), (255, 0, 0, 255));
        // Arrêt de tout (bascule), puis jet manuel, qui s'arrête seul, ou à un nouvel appui.
        e.apply(Command::AtmosRun { fixture: None, on: None }).unwrap();
        assert_eq!(out(1000), (0, 0, 0, 0));
        e.apply(Command::AtmosJet { fixture: Some(smoke) }).unwrap();
        assert_eq!((out(1000).2, out(4000).2), (255, 0));
        e.apply(Command::AtmosJet { fixture: Some(smoke) }).unwrap();
        assert_eq!(out(0).2, 0);
        // Une machine branchée sur un gradateur ordinaire, désignée à la main.
        e.apply(Command::AtmosAdd { fixture: dim }).unwrap();
        e.apply(Command::AtmosJet { fixture: Some(dim) }).unwrap();
        e.apply(Command::Blackout { on: true }).unwrap();
        assert_eq!(out(0).3, 255);
        // Redevenue un gradateur : plus rien.
        e.apply(Command::AtmosRemove { fixture: dim }).unwrap();
        assert_eq!(out(0).3, 0);
        // Réglages enregistrés avec le projet, pas l'état de marche.
        let text = serde_json::to_string(&e.state.lock().unwrap().show).unwrap();
        assert!(text.contains("\"atmos\"") && serde_json::from_str::<Show>(&text).unwrap().atmos.len() == 2);
    }

    /// Effets live : démarrage, allumage, réglages, arrêt.
    #[test]
    fn live_fx() {
        let (e, par, lyre) = rig();
        add(&e, "generic/led-par-rgb-7ch", "7 canaux", 30); // 2e PAR en 30
        let par2 = e.state.lock().unwrap().show.fixtures.iter().find(|f| f.address == 30).unwrap().id;
        // Position de base de la lyre au centre, via le programmer.
        e.apply(Command::Select { ids: vec![lyre] }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Pan, v: 0.5 }).unwrap();
        e.apply(Command::ProgAttr { attr: Attr::Tilt, v: 0.5 }).unwrap();

        // Cercle : 1 cycle en 8 temps, amplitude 0,25 → ± 0,125 autour du centre.
        start_on(&e, FxShape::Circle, None);
        e.apply(Command::Bpm { bpm: 60.0 }).unwrap(); // 1 temps par seconde
        let t = Instant::now();
        // Fait défiler des images toutes les 50 ms jusqu'à `ms` (comme la boucle de sortie).
        let clock = std::cell::Cell::new(0u64);
        let at = |ms: u64| {
            let mut o = frame(&e, t + Duration::from_millis(clock.get()));
            while clock.get() < ms {
                clock.set((clock.get() + 50).min(ms));
                o = frame(&e, t + Duration::from_millis(clock.get()));
            }
            o
        };
        let pan_tilt = |o: [u8; CHANNELS]| (o[9] as f32 / 255.0, o[11] as f32 / 255.0);
        let (p0, t0) = pan_tilt(at(0));
        let (p2, t2) = pan_tilt(at(2000)); // quart de tour
        let (p4, _) = pan_tilt(at(4000)); // demi-tour
        assert!(p0.max(p2).max(p4) <= 0.63 && p0.min(p2).min(p4) >= 0.37, "{p0} {p2} {p4}");
        assert!((p0 - p4).abs() > 0.2, "le pan doit traverser le cercle : {p0} → {p4}");
        assert!((t0 - t2).abs() > 0.08, "le tilt doit bouger : {t0} → {t2}");

        // Pulsation d'intensité sur les 2 PAR : le dimmer varie ; le programmer ne la bloque pas.
        start_on(&e, FxShape::Pulse, Some(vec![par, par2]));
        let mut seen = vec![];
        for k in 1..=10 {
            seen.push(at(4000 + 100 * k)[0]);
        }
        assert!(seen.iter().max().unwrap() - seen.iter().min().unwrap() > 150, "{seen:?}");

        // Arc-en-ciel avec décalage complet : les 2 PAR n'ont pas la même couleur.
        start_on(&e, FxShape::Rainbow, Some(vec![par, par2]));
        let o = at(5100);
        assert_ne!((o[1], o[2], o[3]), (o[30], o[31], o[32]));
        let id = e.state.lock().unwrap().fx.effects.iter().find(|x| x.shape == FxShape::Rainbow).unwrap().id;
        e.apply(Command::FxUpdate { id, patch: FxPatch { spread: Some(0.0), ..Default::default() } }).unwrap();
        let o = at(5200);
        assert_eq!((o[1], o[2], o[3]), (o[30], o[31], o[32]));

        // OFF : l'arc-en-ciel n'agit plus (le PAR repasse au noir), ON : il reprend.
        e.apply(Command::FxToggle { id, on: Some(false) }).unwrap();
        let o = at(5250);
        assert_eq!((o[1], o[2], o[3]), (0, 0, 0));
        e.apply(Command::FxToggle { id, on: None }).unwrap();
        let o = at(5300);
        assert_ne!((o[1], o[2], o[3]), (0, 0, 0));

        // Tout arrêter : le pan revient au centre.
        e.apply(Command::FxStopAll { category: None }).unwrap();
        let (p, _) = pan_tilt(at(5350));
        assert!((p - 0.5).abs() < 0.01);

        // Sans position réglée (programmer vide), le cercle tourne autour du centre, pas en butée.
        e.apply(Command::ProgClear).unwrap();
        e.apply(Command::Select { ids: vec![lyre] }).unwrap();
        start_on(&e, FxShape::Circle, None);
        let (p, _) = pan_tilt(at(5400));
        assert!((0.35..=0.65).contains(&p), "pan autour du centre : {p}");
        assert!(e.apply(Command::FxStart { shape: FxShape::Circle, fixtures: Some(vec![]) }).is_err());

        // Compatibilité : pas de Move sur un PAR, pas d'effet couleur sur une lyre à roue de couleurs.
        assert!(e.apply(Command::FxStart { shape: FxShape::Eight, fixtures: Some(vec![par]) }).is_err());
        assert!(e.apply(Command::FxStart { shape: FxShape::Palette, fixtures: Some(vec![lyre]) }).is_err());
        // Sélection mixte : seules les fixtures compatibles reçoivent l'effet.
        start_on(&e, FxShape::Palette, Some(vec![par, lyre]));
        let s = e.state.lock().unwrap();
        assert_eq!(s.fx.effects.iter().find(|x| x.shape == FxShape::Palette).unwrap().fixtures, vec![par]);
    }

    /// Projets : enregistrement, ouverture, suppression, sauvegarde automatique.
    #[test]
    fn projects() {
        let e = engine();
        let dir = e.data_dir.clone();
        add(&e, "generic/rgb", "3 canaux", 1);
        assert!(e.state.lock().unwrap().dirty);
        assert!(e.apply(Command::ProjectSave { name: None }).is_err()); // pas encore de nom
        assert!(e.apply(Command::ProjectSave { name: Some("../x".into()) }).is_err());
        e.apply(Command::ProjectSave { name: Some("Concert".into()) }).unwrap();
        assert!(!e.state.lock().unwrap().dirty);
        assert!(project::path(&dir, "Concert").exists());

        e.apply(Command::ProjectNew).unwrap();
        assert!(e.state.lock().unwrap().show.fixtures.is_empty());

        // La sauvegarde automatique restaure le projet vide « sans titre » au redémarrage.
        drop(e);
        let e = Engine::new(dir.clone());
        assert_eq!(e.state.lock().unwrap().project, None);

        e.apply(Command::ProjectOpen { name: "Concert".into() }).unwrap();
        {
            let s = e.state.lock().unwrap();
            assert_eq!(s.show.fixtures.len(), 1);
            assert_eq!(s.project.as_deref(), Some("Concert"));
        }

        // Export puis import : nouveau nom pour ne pas écraser
        let (filename, json) = e.export_project();
        assert_eq!(filename, "Concert.lumidmx.json");
        let name = e.import_project(&filename, json.as_bytes(), None).unwrap().name;
        assert_eq!(name, "Concert (2)");
        assert_eq!(project::list(&dir).len(), 2);

        e.apply(Command::ProjectDelete { name: "Concert (2)".into() }).unwrap();
        assert_eq!(project::list(&dir).len(), 1);
        assert!(e.state.lock().unwrap().dirty); // projet ouvert supprimé → à réenregistrer
    }

    /// Paquet : le projet s'ouvre complet sur un PC vierge, et n'écrase rien sans accord.
    #[test]
    fn packages() {
        let e = engine();
        let dir = e.data_dir.clone();
        let qxf = |red: &str| {
            let d: EditDef = serde_json::from_value(serde_json::json!({
                "manufacturer": "Essai", "model": "Spot", "kind": "Moving Head",
                "channels": [{ "name": red, "attr": "red" }, { "name": "Gobo", "attr": "gobo", "caps": [{ "min": 0, "max": 255, "name": "Étoile", "image": "user/étoile.png" }] }],
                "modes": [{ "name": "2 canaux", "channels": [red, "Gobo"] }]
            }))
            .unwrap();
            qxf::write(&d)
        };
        e.import_fixture("mon spot.qxf", qxf("Rouge").as_bytes()).unwrap();
        for (sub, name, body) in [("gobos", "étoile.png", "image"), ("audio", "Été (live).mp3", "musique"), ("audio", "autre.mp3", "pas utilisée")] {
            fs::create_dir_all(dir.join(sub)).unwrap();
            fs::write(dir.join(sub).join(name), body).unwrap();
        }
        let shape: crate::shapes::Shape =
            serde_json::from_str(r#"{"label":"Harpe","size":[1,2,1],"parts":[{"form":"box","pos":[0,1,0],"size":[1,2,1]}]}"#).unwrap();
        e.save_shape(shape, None, false).unwrap();
        add(&e, "essai/spot", "2 canaux", 1);
        add(&e, "generic/rgb", "3 canaux", 10);
        {
            let mut s = e.state.lock().unwrap();
            let mut t = Timeline::new(50, "Morceau".into());
            t.audio = Some("Été (live).mp3".into());
            let mut lost = Timeline::new(51, "Perdu".into());
            lost.audio = Some("absent.mp3".into());
            s.show.timelines.extend([t, lost]);
            s.show.stage.objects.push(crate::stage::StageObject { id: 1, kind: "xharpe".into(), name: "".into(), pos: [0.0; 3], rot: [0.0; 3], size: [1.0; 3], color: None });
        }
        e.apply(Command::ProjectSave { name: Some("Gala".into()) }).unwrap();
        let c = e.package_contents();
        assert_eq!((c.fixtures, c.audio, c.gobos, c.shapes), (2, 1, 1, 1));
        assert_eq!(c.missing, ["musique absent.mp3"]);
        let (filename, zip) = e.export_package().unwrap();
        assert_eq!(filename, "Gala.lumidmx");

        // PC vierge.
        let dir2 = dir.with_file_name(format!("{}-vierge", dir.file_name().unwrap().to_string_lossy()));
        let _ = fs::remove_dir_all(&dir2);
        let b = Engine::new(dir2.clone());
        let r = b.import_project(&filename, &zip, None).unwrap();
        assert_eq!(r.name, "Gala");
        assert_eq!(r.added, package::Added { fixtures: 1, audio: 1, gobos: 1, shapes: 1 }); // générique : déjà intégrée
        assert_eq!(r.missing, ["musique absent.mp3"]);
        assert_eq!(fs::read(dir2.join("audio/Été (live).mp3")).unwrap(), b"musique");
        assert_eq!(b.state.lock().unwrap().resolved.len(), 2);
        assert_eq!(b.shapes().len(), 1);
        // Une deuxième fois : tout est déjà là.
        assert_eq!(b.import_project(&filename, &zip, None).unwrap().added, package::Added::default());

        // Mêmes noms, contenus différents : rien n'est touché sans réponse.
        fs::remove_file(dir2.join("fixtures/essai-spot.qxf")).unwrap();
        b.import_fixture("mon spot.qxf", qxf("Red").as_bytes()).unwrap();
        fs::write(dir2.join("audio/Été (live).mp3"), "un autre morceau").unwrap();
        let before = project::list(&dir2).len();
        match b.import_project(&filename, &zip, None) {
            Err(package::Refused::Conflicts(l)) => assert_eq!(l, ["fixture Essai Spot"]),
            r => panic!("{r:?}"),
        }
        assert_eq!(project::list(&dir2).len(), before);
        let red = |b: &Engine| b.fixture_def("essai/spot").unwrap().channels[0].name.clone();
        // Garder : fixture inchangée ; la musique différente arrive à côté et le projet la suit.
        let r = b.import_project(&filename, &zip, Some(false)).unwrap();
        assert_eq!((red(&b).as_str(), r.added.audio), ("Red", 1));
        assert_eq!(b.state.lock().unwrap().show.timelines[0].audio.as_deref(), Some("Été (live) (2).mp3"));
        assert_eq!(fs::read(dir2.join("audio/Été (live).mp3")).unwrap(), b"un autre morceau");
        // Remplacer : celle du paquet, l'ancienne est mise de côté.
        b.import_project(&filename, &zip, Some(true)).unwrap();
        assert_eq!(red(&b), "Rouge");
        assert!(dir2.join("fixtures/mon spot.bak").exists());
    }
}
