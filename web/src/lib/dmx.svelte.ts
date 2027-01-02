// Connexion WebSocket au moteur et état partagé de l'interface.
//
// Principe : le moteur Rust est la seule source de vérité. L'interface ne
// calcule rien de « lumière » : elle envoie des commandes JSON `{ t: '…', … }`
// (cmd / live) et le moteur répond en diffusant à TOUS les clients connectés
// (PC, téléphone, 2e écran) des événements `{ t: '…', … }` qui remplacent les
// morceaux correspondants de l'objet réactif `dmx`. Les vues Svelte lisent `dmx`
// et se redessinent toutes seules. En règle générale une vue ne modifie pas `dmx`
// elle-même : elle attend l'écho du moteur, ce qui garde tous les écrans
// synchronisés (rares exceptions d'affichage immédiat, ex. faders de la vue Canaux ;
// pendant un glissé, Fader/XYPad affichent leur valeur locale).
// Les types ci-dessous reflètent les structures sérialisées par le moteur
// (src/engine.rs, enum Event) : noms en camelCase côté JSON.

import { setShapes, type UserShape } from './viz/shapes';

/** Nombre de canaux d'un univers DMX. */
export const UNIVERSE = 512;
/** Univers DMX au maximum (8 × 512 canaux). */
export const MAX_UNIVERSES = 8;
/** Taille de l'espace d'adresses absolu (canal absolu = univers × 512 + adresse − 1). */
export const CHANNELS = UNIVERSE * MAX_UNIVERSES;

/** Rôle d'un canal de fixture (issu des définitions de la bibliothèque) : sert à choisir le bon contrôle. */
export type Attr =
  | 'dimmer' | 'red' | 'green' | 'blue' | 'white' | 'warmWhite' | 'coldWhite' | 'amber' | 'uv'
  | 'lime' | 'indigo' | 'cyan' | 'magenta' | 'yellow' | 'pan' | 'tilt' | 'panTiltSpeed'
  | 'colorWheel' | 'gobo' | 'goboRotation' | 'shutter' | 'prism' | 'zoom' | 'focus' | 'iris'
  | 'frost' | 'speed' | 'effect' | 'maintenance' | 'nothing' | 'generic';

/** Plage de valeurs nommée d'un canal (ex. « Gobo 3 » de 40 à 47), avec couleur ou image éventuelle. */
export interface Capability { min: number; max: number; name: string; color?: string; image?: string }
/** Canal d'une fixture patchée ; `fine` = octet de poids faible d'un canal 16 bits. */
export interface ChannelView { name: string; attr: Attr; fine: boolean; caps: Capability[] }
/** Fixture patchée telle que vue par l'interface (définition + mode + adresse). */
export interface FixtureView {
  id: number; name: string; def: string; manufacturer: string; model: string; kind: string;
  mode: string; modes: string[]; address: number; footprint: number; missing: boolean;
  /** Univers DMX (0 = le premier). */
  universe: number;
  channels: ChannelView[]; panMax: number | null; tiltMax: number | null;
  panRange: [number, number] | null; tiltRange: [number, number] | null;
  /** Têtes (cellules) : positions des canaux de chaque tête. */
  heads?: number[][];
  /** Numéro FX (ordre des effets « numéro du patch »). */
  fxPos?: number | null;
  /** Canaux réservés à la machine à fumée (positions) : hors de l'éclairage. */
  claimed?: number[];
}
export interface Group { id: number; name: string; fixtures: number[] }
export type Vec3 = [number, number, number];
// Plateau 3D : pièce, objets de décor et placement des fixtures (en mètres / degrés).
export interface StageObject { id: number; kind: string; name: string; pos: Vec3; rot: Vec3; size: Vec3; color?: string }
export interface FixturePlace { fixture: number; pos: Vec3; rot: Vec3; beam?: number; lumens?: number }
export interface Stage { room: Vec3; haze: number; objects: StageObject[]; fixtures: FixturePlace[]; nextId: number }
export interface OutputStatus { connected: boolean; device: string; fps: number; error: string | null }
export interface ArtNetConfig { enabled: boolean; target: string; universe: number; usb_universe: number; usb_enabled: boolean }
export interface ArtNetStatus { sending: boolean; error: string | null }
export interface ArtNode { ip: string; name: string; long_name: string; universes: number[] }
export interface ProjectInfo { name: string; modified: number; fixtures: number }
/** Résumé d'une scène (le contenu détaillé reste dans le moteur). */
export interface SceneSummary { id: number; name: string; fixtures: number; channels: number; folder: string; effects: number }
// Chaser : suite de scènes (steps = ids de scènes) enchaînées avec maintien et fondu.
export type ChaserMode = 'loop' | 'pingPong' | 'random' | 'once';
export interface Chaser { id: number; name: string; steps: number[]; holdMs: number; fadeMs: number; mode: ChaserMode; folder: string;
  /** Calé sur le tempo : temps par pas (absent : durées en ms), et part du pas en fondu (0 à 1). */
  beats?: number | null; beatFade: number }
/** Machine à fumée ou à brouillard : réglages (projet) et état de marche. Canaux = positions dans la fixture. */
export interface Atmos {
  fixture: number; output: number; fan: number | null; level: number; fanLevel: number;
  cycle: boolean; onS: number; everyS: number; jetS: number;
  auto: boolean; on: boolean; jet: boolean; blowing: boolean; nextIn: number | null;
}
/** Ce qu'un playback, une touche ou un message MIDI déclenche. */
export type Target = { kind: 'scene' | 'chaser' | 'cueList'; id: number };
/** Liste de cues : chaque GO de son playback passe à la cue suivante. */
export interface Cue { scene: number; name: string | null; fadeMs: number; delayMs: number; followMs: number | null }
export interface CueList { id: number; name: string; cues: Cue[]; tracking: boolean; wrap: boolean; folder: string }
export type ButtonMode = 'toggle' | 'flash';
// Playback : emplacement (slot) de la vue Live affecté à une scène/un chaser,
// avec fader de niveau et bouton ; PbState = son état courant envoyé par le moteur.
export interface Playback { slot: number; target: Target; fadeInMs: number; fadeOutMs: number; button: ButtonMode }
export interface LiveLayout { rows: number; cols: number; faders: boolean }
export interface PbState { slot: number; level: number; step: number; flash: boolean; on: boolean }
// Effets (FX) : formes générées par le moteur au tempo (beats), par catégorie
// (mouvement, faisceau/intensité, couleur), appliquées à une liste de fixtures.
export type FxCategory = 'move' | 'beam' | 'color';
export type FxShape =
  | 'circle' | 'eight' | 'panSweep' | 'tiltSweep' | 'wave' | 'square'
  | 'pulse' | 'chase' | 'ramp' | 'onOff' | 'randomFlash' | 'strobe' | 'alternate'
  | 'rainbow' | 'twoColors' | 'palette' | 'paletteFade' | 'randomColor' | 'alternateColors';
export type FxOrder = 'list' | 'number' | 'group';
/** Réglages d'un effet : période en temps, amplitude, décalage entre fixtures (spread), sens, niveau, couleurs, ordre. */
export interface FxParams { beats: number; size: number; spread: number; reverse: boolean; level: number; colors: [number, number, number][]; fine: boolean; order?: FxOrder }
/** Effet enregistré dans une scène. */
export interface FxSpec { shape: FxShape; fixtures: number[]; params: FxParams; on?: boolean }
/** Scène allumée par un playback, avec ses effets tels qu'ils jouent (réglages temporaires compris). */
export interface SceneFxView { scene: number; name: string; level: number; adjusted: boolean; effects: FxSpec[] }
/** Action déclenchable par une commande MIDI ou une touche clavier (exécutée par le moteur). */
export type MidiAction =
  | { type: 'playbackLevel' | 'playbackGo' | 'playbackFlash' | 'playbackNext'; index: number }
  | { type: 'master' | 'blackout' | 'tap' | 'pageNext' | 'pagePrev' | 'fxAllOff' | 'releaseAll' | 'reset' | 'armedGo' | 'atmosRun' | 'atmosJet' }
  | { type: 'fxToggle' | 'fxLevel'; category: FxCategory; slot: number }
  | { type: 'targetGo' | 'targetFlash' | 'cueBack'; target: Target }
  | { type: 'dmxChannels'; channels: number[] }
  | { type: 'groupDimmer' | 'groupMaster'; group: number }
  | { type: 'quick'; kind: QuickKind }
  | { type: 'timelinePlay' | 'timelineStop' | 'setlistNext' };
export type QuickKind = 'strobe' | 'magic' | 'blinder';
/** Preset (palette) : valeurs d'une famille de paramètres par fixture (id → valeur par position). */
export type PresetKind = 'intensity' | 'color' | 'position' | 'beam';
export interface Preset { id: number; name: string; kind: PresetKind; values: Record<string, (number | null)[]> }
export interface QuickButton { groups: number[]; hold: boolean; rate: number; white: boolean; fadeOutMs: number }
export type QuickConfig = Record<QuickKind, QuickButton>;
// Timeline : show timecodé (secondes) sur une piste audio optionnelle ; chaque clip
// joue une scène, un chaser ou un bouton rapide sur une piste (lane) pendant `len`.
// Transport = état de lecture diffusé par le moteur ; Setlist = timelines enchaînées.
export type ClipTarget ={ kind: 'scene' | 'chaser'; id: number } | { kind: 'quick'; id: QuickKind };
export interface Clip { id: number; lane: number; start: number; len: number; target: ClipTarget; fadeIn: number; fadeOut: number; level: number }
export interface Timeline { id: number; name: string; audio: string | null; duration: number; bpm: number | null; offset: number; clips: Clip[]; nextClip: number }
export interface Transport { current: number | null; playing: boolean; active: boolean; pos: number; music: number | null; recording: boolean; audio: string | null; error: string | null; setlist: number | null; nextIn: number | null }
export interface Setlist { items: number[]; gap: number; auto: boolean }
export interface KeyMap { id: number; key: string; action: MidiAction }
export interface MidiMap { id: number; device: string; kind: 'cc' | 'note'; channel: number; number: number; action: MidiAction }
export interface MidiMsg { device: string; kind: 'cc' | 'note'; channel: number; number: number; value: number; at: number }
export interface Effect { id: number; shape: FxShape; category: FxCategory; slot: number; on: boolean; fixtures: number[]; params: FxParams }

/**
 * État partagé réactif ($state Svelte 5) : miroir local de l'état du moteur.
 * Chaque champ est remplacé par l'événement WebSocket du même nom (voir connect()).
 * Exceptions locales à cet écran : `keyLearn`, `midiLog`, `error`, `online`, `transport.at`.
 */
export const dmx = $state({
  /** Couche « canaux bruts » (valeurs posées à la main dans la vue Canaux), tous univers. */
  raw: new Array<number>(CHANNELS).fill(0),
  /** Nombre d'univers DMX du projet. */
  universes: 1,
  /** Valeurs réellement envoyées (après master et blackout), ~10 Hz, universes × 512 canaux. */
  levels: new Array<number>(UNIVERSE).fill(0),
  /** Valeurs des canaux avant master (position des faders de la vue Canaux). */
  pre: new Array<number>(UNIVERSE).fill(0),
  /** Valeurs données par les scènes en cours, avant effets et programmer (adresse absolue). */
  base: new Array<number>(UNIVERSE).fill(0),
  project: { name: null as string | null, dirty: false },
  projects: [] as ProjectInfo[],
  scenes: [] as SceneSummary[],
  chasers: [] as Chaser[],
  /** Machines à fumée et à brouillard ; panneau ouvert sur cet écran. */
  atmos: [] as Atmos[],
  atmosOpen: false,
  playbacks: [] as Playback[],
  /** État des playbacks par emplacement. */
  pb: {} as Record<number, PbState>,
  fx: [] as Effect[],
  /** Effets des scènes jouées par les playbacks (réglables en cours de scène). */
  sceneFx: [] as SceneFxView[],
  live: { rows: 1, cols: 8, faders: true } as LiveLayout,
  /** Noms des pages Live (chaîne vide ou absente : sans nom). */
  livePages: [] as string[],
  midi: { page: 0, learning: null as MidiAction | null, inputs: [] as string[], outputs: [] as string[] },
  midiMaps: [] as MidiMap[],
  keyMaps: [] as KeyMap[],
  /** Shows timecodés du projet et lecture en cours (pos reçue à `at` = performance.now()). */
  timelines: [] as Timeline[],
  transport: { current: null, playing: false, active: false, pos: 0, music: null, recording: false, audio: null, error: null, setlist: null, nextIn: null, at: 0 } as Transport & { at: number },
  setlist: { items: [], gap: 2, auto: true } as Setlist,
  /** Apprentissage d'une touche (local à cet écran) : la prochaine touche reçoit cette action. */
  keyLearn: null as MidiAction | null,
  /** Derniers messages MIDI reçus (le plus récent en premier). */
  midiLog: [] as MidiMsg[],
  folders: [] as string[],
  bpm: 120,
  beat: 0,
  master: 255,
  blackout: false,
  online: false,
  output: { connected: false, device: '', fps: 0, error: null } as OutputStatus,
  artnet: { config: { enabled: false, target: 'broadcast', universe: 0, usb_universe: 0, usb_enabled: true } as ArtNetConfig, status: { sending: false, error: null } as ArtNetStatus },
  artnetNodes: { nodes: [] as ArtNode[], searching: false, done: false },
  patch: [] as FixtureView[],
  groups: [] as Group[],
  stage: { room: [10, 20, 6], haze: 0.35, objects: [], fixtures: [], nextId: 0 } as Stage,
  /** Masters de groupe différents de 100 % (id de groupe → 0..255). */
  groupMasters: {} as Record<number, number>,
  /** Playbacks en attente de lancement groupé (emplacements). */
  armed: [] as number[],
  /** Boutons rapides (Strobe, Magic, Blinder) : réglages et boutons actifs. */
  quick: {
    config: {
      strobe: { groups: [], hold: true, rate: 10, white: true, fadeOutMs: 0 },
      magic: { groups: [], hold: false, rate: 10, white: true, fadeOutMs: 0 },
      blinder: { groups: [], hold: true, rate: 10, white: true, fadeOutMs: 0 },
    } as QuickConfig,
    active: [] as QuickKind[],
  },
  /** Fixtures sélectionnées dans le programmer (partagé entre écrans). */
  selection: [] as number[],
  /** Valeurs du programmer : id de fixture → valeur par position de canal (null = non touché). */
  programmer: {} as Record<string, (number | null)[]>,
  /** Nombre de définitions de fixtures dans la bibliothèque du moteur. */
  libraryCount: 0,
  /** Formes 3D ajoutées par l'utilisateur. */
  shapes: [] as UserShape[],
  /** Mode spectacle : les assistants IA (MCP) ne peuvent rien modifier. */
  aiLock: false,
  /** Scène (ou chaser) jouée par le bouton Reset (null : noir). */
  startTarget: null as Target | null,
  /** Son en direct : réglages (propres au PC), entrées audio, analyse (~10 Hz quand actif). */
  sound: { config: { enabled: false, device: null as string | null, output: false, follow: false, gain: 1 }, devices: [] as string[], outputs: [] as string[] },
  soundStatus: { device: null as string | null, error: null as string | null, levels: [0, 0, 0, 0], bpm: null as number | null, confidence: 0 },
  /** Presets (palettes) du projet. */
  presets: [] as Preset[],
  /** Listes de cues (conduites) du projet. */
  cuelists: [] as CueList[],
  /** Presets actifs dans le programmer : id de fixture → presets dont les valeurs sont intactes. */
  progRefs: {} as Record<string, number[]>,
  /** Message d'erreur affiché en toast (effacé après 5 s). */
  error: null as string | null,
});

let ws: WebSocket | null = null;
let errorTimer: ReturnType<typeof setTimeout> | undefined;

/** Affiche un message d'erreur en toast pendant 5 s. */
export function showError(msg: string) {
  dmx.error = msg;
  clearTimeout(errorTimer);
  errorTimer = setTimeout(() => (dmx.error = null), 5000);
}

/**
 * Envoie une commande au moteur, ex. `cmd({ t: 'blackout', on: true })`.
 * Pas de réponse directe : le moteur applique la commande puis diffuse le nouvel
 * état (événements), ou un événement `error`. Hors connexion, la commande est perdue.
 */
export function cmd(msg: object) {
  if (ws?.readyState === WebSocket.OPEN) ws.send(JSON.stringify(msg));
  else showError('Moteur déconnecté');
}

/** Dernière trame DMX de sortie (hors état réactif : lue à chaque image par le visualiseur 3D). */
export const frame = { values: new Uint8Array(CHANNELS), at: 0 };
let framesWanted = 0;

/**
 * Abonnement aux trames temps réel (~30 par seconde) ; renvoie la fonction de désabonnement.
 * Compteur de références : le moteur n'envoie les trames (lourdes) qu'aux clients
 * qui en ont besoin (vue 3D, fenêtre /?viz) ; le premier abonné les active, le dernier les coupe.
 */
export function wantFrames(): () => void {
  if (framesWanted++ === 0 && ws?.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ t: 'frames', on: true }));
  return () => {
    if (--framesWanted === 0 && ws?.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ t: 'frames', on: false }));
  };
}

/** Script principal cité par une page d'accueil : son nom change à chaque compilation de l'interface. */
const mainScript = (html: string) => /assets\/index-[\w-]+\.js/.exec(html)?.[0];

/**
 * Après une coupure, le moteur a pu être remplacé par une version plus récente : la page ouverte
 * serait l'ancienne interface (éléments inconnus, boutons manquants). Elle se recharge alors seule ;
 * rien n'est perdu, tout l'état est dans le moteur.
 */
async function reloadIfUpdated() {
  const mine = mainScript(document.documentElement.innerHTML);
  if (!mine) return; // interface de développement
  try {
    const served = mainScript(await (await fetch('/', { cache: 'no-store' })).text());
    if (served && served !== mine) location.reload();
  } catch {
    // Moteur de nouveau injoignable : on vérifiera à la prochaine connexion.
  }
}
let connectedOnce = false;

/**
 * Ouvre la connexion WebSocket vers le moteur (même hôte que la page, chemin /ws)
 * et se reconnecte automatiquement toutes les secondes en cas de coupure.
 * À la connexion, le moteur envoie l'état complet ; ensuite seulement les changements.
 */
export function connect() {
  const proto = location.protocol === 'https:' ? 'wss' : 'ws';
  ws = new WebSocket(`${proto}://${location.host}/ws`);
  ws.onopen = () => {
    dmx.online = true;
    if (connectedOnce) reloadIfUpdated();
    connectedOnce = true;
    if (framesWanted > 0) ws!.send(JSON.stringify({ t: 'frames', on: true })); // ré-abonnement après reconnexion
  };
  ws.onclose = () => {
    dmx.online = false;
    dmx.transport.at = 0; // état de lecture à recevoir de nouveau à la reconnexion
    setTimeout(connect, 1000);
  };
  // Chaque événement remplace un morceau de `dmx` : les vues qui le lisent se mettent à jour.
  ws.onmessage = (e) => {
    const m = JSON.parse(e.data);
    switch (m.t) {
      case 'channels':
        for (let i = 0; i < m.values.length; i++) dmx.raw[m.start + i] = m.values[i];
        break;
      case 'frame': // hors $state : éviter de relancer la réactivité 30 fois par seconde
        frame.values.set(m.values);
        frame.at = performance.now();
        break;
      case 'levels':
        dmx.levels = m.values;
        dmx.pre = m.pre;
        if (performance.now() - frame.at > 500) frame.values.set(m.values); // pas de trames : niveaux à 10 Hz
        break;
      case 'armed': dmx.armed = m.slots; break;
      case 'base': dmx.base = m.values; break;
      case 'stage': dmx.stage = m.stage; break;
      case 'universes': dmx.universes = m.count; break;
      case 'timelines': dmx.timelines = m.timelines; break;
      case 'setlist': dmx.setlist = m.setlist; break;
      case 'aiLock': dmx.aiLock = m.on; break;
      case 'startTarget': dmx.startTarget = m.target; break;
      case 'presets': dmx.presets = m.presets; break;
      case 'cueLists': dmx.cuelists = m.cuelists; break;
      case 'progRefs': dmx.progRefs = m.refs; break;
      case 'soundConfig': dmx.sound = { config: m.config, devices: m.devices, outputs: m.outputs }; break;
      case 'sound': { const { t: _t, ...st } = m; dmx.soundStatus = st; break; }
      // `at` horodate la réception : les vues extrapolent la position de lecture entre deux messages.
      case 'transport': { const { t: _t, ...tr } = m; dmx.transport = { ...tr, at: performance.now() }; break; }
      case 'project': dmx.project = { name: m.name, dirty: m.dirty }; break;
      case 'projects': dmx.projects = m.list; break;
      case 'scenes': dmx.scenes = m.scenes; break;
      case 'atmos': dmx.atmos = m.machines; break;
      case 'chasers': dmx.chasers = m.chasers; break;
      case 'playbacks': dmx.playbacks = m.playbacks; break;
      case 'fx':
        dmx.fx = m.effects;
        dmx.bpm = m.bpm;
        break;
      case 'sceneFx': dmx.sceneFx = m.list; break;
      case 'beat': dmx.beat = m.n; break;
      case 'tempo': dmx.bpm = m.bpm; break;
      case 'live': dmx.live = m.layout; dmx.livePages = m.pages; break;
      case 'midiState': dmx.midi = { page: m.page, learning: m.learning, inputs: m.inputs, outputs: m.outputs }; break;
      case 'midiMaps': dmx.midiMaps = m.maps; break;
      case 'keyMaps': dmx.keyMaps = m.keys; break;
      case 'groupMasters': dmx.groupMasters = m.levels; break;
      case 'artNet': dmx.artnet = { config: m.config, status: m.status }; break;
      case 'artNetNodes': dmx.artnetNodes = { nodes: m.nodes, searching: m.searching, done: !m.searching }; break;
      case 'quick': dmx.quick = { config: m.config, active: m.active }; break;
      case 'midiIn':
        dmx.midiLog = [{ device: m.device, kind: m.kind, channel: m.channel, number: m.number, value: m.value, at: Date.now() }, ...dmx.midiLog].slice(0, 40);
        break;
      case 'folders': dmx.folders = m.folders; break;
      case 'playbackState': {
        const pb: Record<number, PbState> = {};
        for (const s of m.list as PbState[]) pb[s.slot] = s;
        dmx.pb = pb;
        break;
      }
      case 'master': dmx.master = m.v; break;
      case 'blackout': dmx.blackout = m.on; break;
      case 'output':
        dmx.output = { connected: m.connected, device: m.device, fps: m.fps, error: m.error };
        break;
      case 'patch': dmx.patch = m.fixtures; break;
      case 'groups': dmx.groups = m.groups; break;
      case 'selection': dmx.selection = m.ids; break;
      case 'programmer': dmx.programmer = m.values; break;
      case 'library': dmx.libraryCount = m.count; break;
      case 'shapes': dmx.shapes = m.list; setShapes(m.list); break;
      case 'error': showError(m.msg); break;
    }
  };
}

// Envois « live » (faders, pad) : regroupés par clé sur une image d'animation,
// pour ne pas inonder le réseau pendant un glissé.
const pending = new Map<string, object>();
let scheduled = false;

/**
 * Commande fréquente (fader, pad XY, roue de couleur…) : au plus un envoi par clé
 * et par image (~60 Hz). Seul le dernier message d'une même `key` est envoyé ;
 * des clés différentes (ex. deux faders) partent ensemble dans la même image.
 */
export function live(key: string, msg: object) {
  pending.set(key, msg);
  if (scheduled) return;
  scheduled = true;
  requestAnimationFrame(() => {
    scheduled = false;
    for (const m of pending.values()) cmd(m);
    pending.clear();
  });
}

/** Adresse absolue (0..) du premier canal d'une fixture, tous univers confondus. */
export function startOf(f: { address: number; universe?: number }): number {
  return (f.universe ?? 0) * UNIVERSE + f.address - 1;
}

/** Adresse lisible : « 37 » avec un seul univers, « 2.37 » (univers 2, adresse 37) sinon. */
export function fmtAddr(f: { address: number; universe?: number }): string {
  return dmx.universes > 1 ? `${(f.universe ?? 0) + 1}.${f.address}` : String(f.address);
}

/** Canal absolu (0..) → texte « 37 » ou « 2.37 ». */
export function fmtChannel(abs: number): string {
  return fmtAddr({ universe: Math.floor(abs / UNIVERSE), address: (abs % UNIVERSE) + 1 });
}