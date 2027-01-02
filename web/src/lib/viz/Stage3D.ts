// Visualiseur 3D : salle, décor, projecteurs pilotés par la trame DMX, faisceaux, gobos, ombres.
// Unités physiques : lumens → candelas, éclairement en 1/d², fumée réglable ; « exposition » comme une caméra.
//
// Principe :
//  - Le plateau (Stage : salle, décor, emplacements des projecteurs) et le patch (FixtureView) viennent
//    du moteur. setPatch / setStage (re)construisent la scène de façon incrémentale : chaque nœud garde
//    une signature, seul ce qui a changé est reconstruit.
//  - À chaque image (loop), updateFixtures lit la dernière trame DMX reçue (`frame.values`, tous les
//    univers à la suite), la traduit en état visuel (fixtureState.visualState) et l'applique : rotation
//    lyre / tête (vitesse limitée), SpotLight Three.js (intensité en candelas × exposition), lentilles,
//    cônes de faisceau.
//  - Rendu : RenderPass (scène HDR + profondeur) → BeamPass (faisceaux volumétriques, beam.ts) →
//    halo (bloom) → OutputPass (tonalité ACES + sRGB).
//  - Motifs (gobos, prisme, disques des barres LED) : un atlas canvas partagé (gobo.ts), lu à la fois par
//    les surfaces (materials.ts, via les coordonnées « spot light coord » des lumières à ombre) et par
//    les faisceaux. Le nombre de lumières à ombre est limité (qualité) : rerank() les attribue aux
//    projecteurs qui en profitent le plus.
//  - Deux usages : éditeur (editable = true : sélection, gizmos, grille, mode Live) et vue seule
//    (télécommande, RemoteViz).
import * as THREE from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { TransformControls } from 'three/addons/controls/TransformControls.js';
import { EffectComposer } from 'three/addons/postprocessing/EffectComposer.js';
import { RenderPass } from 'three/addons/postprocessing/RenderPass.js';
import { UnrealBloomPass } from 'three/addons/postprocessing/UnrealBloomPass.js';
import { OutputPass } from 'three/addons/postprocessing/OutputPass.js';
import type { FixtureView, Stage, StageObject, FixturePlace, Vec3 } from '../dmx.svelte';
import { frame } from '../dmx.svelte';
import { fixtureInfo, visualState, type FixtureInfo } from './fixtureState';
import { GoboAtlas, GRID } from './gobo';
import { goboUniform, luxUniforms, mat } from './materials';
import { buildObject, disposeObject, catalogItem } from './objects';
import { onShapes, userShape } from './shapes';
import { BEAM_LAYER, BeamPass, beamMaterial, coneGeometry } from './beam';

export type Sel = { type: 'object' | 'fixture'; id: number };
export type ViewPreset = 'public' | 'dessus' | 'face' | 'scene' | 'cote';

/**
 * Échelle photométrique → image (comme l'exposition d'un appareil photo) : les lumières sont
 * calculées en candelas réelles (des milliers), multipliées par ce facteur pour tomber dans la plage
 * utile du tone mapping. La vue lux fait l'opération inverse (uLuxScale) pour retrouver des lux.
 */
const EXPOSURE_BASE = 0.009;
/** Diffusion dans la fumée par mètre pour une densité de 1. */
const HAZE_SCATTER = 0.03;
/**
 * Case de l'atlas partagée par les projecteurs au-delà de 15 : faisceau ouvert (disque blanc). Elle sert
 * aussi aux cônes des cellules de barre, qui n'ont pas besoin de la rangée de disques.
 */
const OPEN_TILE = GRID * GRID - 1;

/**
 * Niveaux de qualité : résolution, finesse des faisceaux, nombre de projecteurs avec ombres
 * (et motifs projetés sur les surfaces ; 12 au plus à cause des unités de texture), anticrénelage,
 * halo et cadence. « basse » vise une tablette ou un téléphone.
 */
export type Quality = 'high' | 'medium' | 'low';
const QUALITY: Record<Quality, { ratio: number; beamScale: number; steps: number; shadows: number; shadowMap: number; samples: number; bloom: boolean; fps: number }> = {
  high: { ratio: 1.5, beamScale: 0.5, steps: 32, shadows: 12, shadowMap: 1024, samples: 4, bloom: true, fps: 0 },
  medium: { ratio: 1, beamScale: 0.4, steps: 20, shadows: 6, shadowMap: 512, samples: 2, bloom: true, fps: 0 },
  low: { ratio: 0.8, beamScale: 0.33, steps: 12, shadows: 3, shadowMap: 512, samples: 0, bloom: false, fps: 30 },
};

const rad = THREE.MathUtils.degToRad;
const deg = THREE.MathUtils.radToDeg;

/**
 * Projecteur dans la scène. Hiérarchie : root (position / orientation d'accroche sur le plateau)
 * → yoke (pan, rotation autour de y) → head (tilt, rotation autour de x) → lentilles, SpotLight et
 * cônes de faisceau. Le faisceau sort selon +y local de la tête.
 */
interface FixtureNode {
  id: number;
  /** Signature du patch (définition, mode, adresse) : si elle change, le projecteur est reconstruit. */
  sig: string;
  info: FixtureInfo;
  root: THREE.Group;
  yoke: THREE.Object3D;
  head: THREE.Object3D;
  light: THREE.SpotLight;
  beam: THREE.Mesh;
  beamMat: THREE.ShaderMaterial;
  /** Barres à faisceaux : un cône par cellule (beams[0] = beam). */
  beams: { mesh: THREE.Mesh; mat: THREE.ShaderMaterial }[];
  lenses: THREE.Mesh[];
  /** Un matériau par lentille (cellules d'une barre pilotées séparément). */
  lensMats: THREE.MeshBasicMaterial[];
  place: FixturePlace;
  /** Angles affichés (°) : ils rejoignent la consigne DMX à vitesse limitée. */
  pan: number;
  tilt: number;
  /** Priorité pour les ombres / motifs projetés (0 = allumé avec gobo ou prisme … 3 = éteint). */
  rank?: number;
  /** Barre : position des cellules le long de la barre (m) et distance à la surface visée (m). */
  cellX?: number[];
  hitDist?: number;
  /** Instant (ms) de la dernière mesure de hitDist (rayon relancé au plus toutes les 300 ms). */
  hitAt?: number;
}

/** Élément de décor ; sig = type, taille et couleur (reconstruit si l'un d'eux change). */
interface ObjectNode {
  id: number;
  sig: string;
  root: THREE.Group;
}

/** Réglages d'affichage, lus à chaque image (on peut les modifier directement). */
export interface Settings {
  exposure: number;
  /** Densité de fumée (0 = pas de faisceaux visibles). */
  haze: number;
  bloom: number;
  /** Lumière de service (éclairage d'ambiance fort pour placer le décor). */
  workLight: boolean;
  shadows: boolean;
  /** Vue lux : éclairement en fausses couleurs, relevés au clic. */
  lux: boolean;
  quality: Quality;
}

/** Relevé d'éclairement : point du plateau, valeur (mise à jour en direct) et position à l'écran. */
export interface Probe {
  id: number;
  point: THREE.Vector3;
  lux: number | null;
  x: number;
  y: number;
  visible: boolean;
}

const MAX_PROBES = 8;

/**
 * Visualiseur : possède le renderer WebGL, la scène, la caméra et la boucle d'animation. Les
 * composants Svelte le créent sur un conteneur, lui passent patch et plateau, et s'abonnent aux
 * callbacks (onSelect, onTransform, onProbes, onZones).
 */
export class Stage3D {
  readonly renderer: THREE.WebGLRenderer;
  readonly scene = new THREE.Scene();
  readonly camera = new THREE.PerspectiveCamera(50, 1, 0.1, 300);
  private orbit: OrbitControls;
  private gizmo: TransformControls | null = null;
  private composer: EffectComposer;
  private bloom: UnrealBloomPass;
  private atlas = new GoboAtlas();
  // Trois groupes : salle (sol, murs), décor, projecteurs. L'ordre des enfants de fixturesGroup
  // compte : il fixe l'ordre des SpotLight dans les shaders (voir rerank).
  private room = new THREE.Group();
  private objectsGroup = new THREE.Group();
  private fixturesGroup = new THREE.Group();
  /** Ambiance quasi nulle (salle noire) ou lumière de service. */
  private hemi = new THREE.HemisphereLight(0xaab4c8, 0x202020, 0.02);
  private fixtures = new Map<number, FixtureNode>();
  private objects = new Map<number, ObjectNode>();
  private infos = new Map<number, FixtureInfo>();
  private patchSig = new Map<number, string>();
  private stage: Stage | null = null;
  private selected: Sel | null = null;
  private selBounds = new THREE.Box3();
  private selBox = new THREE.Box3Helper(this.selBounds, 0xf0a020);
  private raf = 0;
  private last = performance.now();
  private resizeObs: ResizeObserver;
  private dragging = false;
  settings: Settings = { exposure: 1, haze: 0.35, bloom: 0.6, workLight: false, shadows: true, lux: false, quality: 'high' };
  private q = QUALITY.high;
  private qApplied: Quality | null = null;
  private lastRender = 0;
  private beamPass: BeamPass;
  /** Cible 1 × 1 en flottants pour lire une valeur de lux non bornée (relevés). */
  private probeRT = new THREE.WebGLRenderTarget(1, 1, { type: THREE.FloatType });
  private probes: Probe[] = [];
  private probeSeq = 0;
  private probeAt = 0;
  private marker: THREE.InstancedMesh;
  /** Zones d'intervention des lyres (contours au sol / sur le décor). */
  private zoneGroup = new THREE.Group();
  private zonesOn = false;
  private zonesDirty = false;
  private zonesAt = 0;
  /** Forme de l'utilisateur ajoutée, modifiée ou chargée : le décor concerné est redessiné. */
  private offShapes = onShapes(() => this.stage && this.setStage(this.stage));
  onZones: ((legend: { id: number; name: string; color: string }[]) => void) | null = null;
  onProbes: ((p: Probe[]) => void) | null = null;
  onSelect: ((s: Sel | null) => void) | null = null;
  onTransform: ((s: Sel, pos: Vec3, rot: Vec3 | null) => void) | null = null;

  constructor(private container: HTMLElement, private editable: boolean) {
    this.renderer = new THREE.WebGLRenderer({ antialias: false, powerPreference: 'high-performance' });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio, 1.5));
    this.renderer.shadowMap.enabled = true;
    this.renderer.shadowMap.type = THREE.PCFShadowMap;
    // Cartes d'ombre recalculées explicitement dans loop() (needsUpdate), pas à chaque render() :
    // la mesure lux (rendu 1 × 1) ne les recalcule donc pas.
    this.renderer.shadowMap.autoUpdate = false;
    this.renderer.toneMapping = THREE.ACESFilmicToneMapping;
    this.renderer.toneMappingExposure = 1;
    container.appendChild(this.renderer.domElement);
    this.renderer.domElement.style.display = 'block';

    this.scene.background = new THREE.Color(0x020203);
    this.scene.add(this.room, this.objectsGroup, this.fixturesGroup, this.hemi);
    // Uniform partagé par tous les matériaux du décor (materials.ts) : il pointe sur l'atlas de ce visualiseur.
    goboUniform.value = this.atlas.texture;

    this.camera.position.set(0, 3, 12);
    this.orbit = new OrbitControls(this.camera, this.renderer.domElement);
    this.orbit.enableDamping = true;
    this.orbit.target.set(0, 1.5, -6);
    this.orbit.maxDistance = 120;

    // Post-traitement : rendu HDR (avec profondeur), faisceaux, halo, tonalité.
    // La texture de profondeur du rendu principal sert à BeamPass pour couper les faisceaux derrière les objets.
    const rt = new THREE.WebGLRenderTarget(1, 1, { type: THREE.HalfFloatType, samples: 4 });
    rt.depthTexture = new THREE.DepthTexture(1, 1);
    this.composer = new EffectComposer(this.renderer, rt);
    this.composer.addPass(new RenderPass(this.scene, this.camera));
    this.beamPass = new BeamPass(this.scene, this.camera, () => [...this.fixtures.values()].flatMap((f) => f.beams.map((b) => b.mat)));
    this.composer.addPass(this.beamPass);
    // Repères des relevés lux : une seule géométrie instanciée (au plus MAX_PROBES boules).
    this.marker = new THREE.InstancedMesh(new THREE.SphereGeometry(0.05, 12, 8), new THREE.MeshBasicMaterial({ color: 0xffffff }), MAX_PROBES);
    this.marker.count = 0;
    this.marker.frustumCulled = false;
    this.scene.add(this.marker);
    this.zoneGroup.visible = false;
    this.scene.add(this.zoneGroup);
    this.bloom = new UnrealBloomPass(new THREE.Vector2(256, 256), 0.6, 0.5, 1.0);
    this.composer.addPass(this.bloom);
    this.composer.addPass(new OutputPass());

    if (editable) {
      // Gizmo de déplacement / rotation : pendant le glisser, l'orbite est coupée et setStage ne
      // réécrit pas la position de l'objet saisi ; la nouvelle position est émise au lâcher.
      const g = new TransformControls(this.camera, this.renderer.domElement);
      g.setTranslationSnap(0.05);
      g.setRotationSnap(rad(15));
      g.setSize(0.8);
      g.addEventListener('dragging-changed', (e) => {
        this.orbit.enabled = !e.value;
        this.dragging = !!e.value;
        if (!e.value) this.emitTransform();
      });
      g.addEventListener('objectChange', () => this.updateSelBox());
      this.scene.add(g.getHelper());
      this.gizmo = g;
      this.selBox.visible = false;
      this.scene.add(this.selBox);
    }
    // Clic : sélection (éditeur) ou relevé d'éclairement (vue lux, partout).
    this.renderer.domElement.addEventListener('pointerdown', this.onDown);
    this.renderer.domElement.addEventListener('pointerup', this.onUp);

    (window as unknown as { lumidmx3d: Stage3D }).lumidmx3d = this; // diagnostic depuis la console
    this.resizeObs = new ResizeObserver(() => this.resize());
    this.resizeObs.observe(container);
    this.resize();
    this.loop();
  }

  // ---- Données ---------------------------------------------------------------------

  /** Nouveau patch : informations de chaque fixture (canaux reconnus) et signatures ; le plateau est réappliqué. */
  setPatch(patch: FixtureView[]) {
    this.infos = new Map(patch.map((f) => [f.id, fixtureInfo(f)]));
    this.patchSig = new Map(patch.map((f) => [f.id, `${f.def}|${f.mode}|${f.universe}.${f.address}`]));
    if (this.stage) this.setStage(this.stage);
  }

  /** Affiche les zones d'intervention (pan / tilt limités) des lyres. */
  setZones(on: boolean) {
    this.zonesOn = on;
    this.zoneGroup.visible = on;
    this.zonesDirty = true;
    if (!on) this.onZones?.([]);
  }

  /**
   * Trace, pour chaque lyre dont la course est limitée, le contour de sa zone : on parcourt le bord
   * du rectangle pan × tilt, on oriente la tête comme le ferait le DMX et on lance un rayon jusqu'au
   * sol, aux murs ou au décor. Les quatre coins sont reliés à la lentille.
   */
  private buildZones() {
    for (const c of [...this.zoneGroup.children]) {
      this.zoneGroup.remove(c);
      const l = c as THREE.Line;
      l.geometry.dispose();
      (l.material as THREE.Material).dispose();
    }
    const legend: { name: string; color: string }[] = [];
    const targets = [...this.room.children, ...this.objectsGroup.children];
    const ray = new THREE.Raycaster();
    ray.far = 60;
    const o = new THREE.Vector3();
    const tgt = new THREE.Vector3();
    const dir = new THREE.Vector3();
    const nrm = new THREE.Vector3();
    const PALETTE = ['#ff5a5a', '#4fc3ff', '#7dff6a', '#ffd84a', '#ff7af0', '#62ffe0', '#ffa04a', '#b48cff'];
    const EDGE = 18;
    this.scene.updateMatrixWorld();
    for (const n of this.fixtures.values()) {
      const info = this.infos.get(n.id) ?? n.info;
      if (!info.moving || (!info.panRange && !info.tiltRange)) continue;
      const bar = info.type === 'bar';
      if (bar && !info.tiltRange) continue;
      const [p0, p1] = bar ? [0.5, 0.5] : (info.panRange ?? [0, 1]);
      const [t0, t1] = info.tiltRange ?? [0, 1];
      const keep = [n.yoke.rotation.y, n.head.rotation.x];
      // Oriente temporairement la tête (fractions de course pan / tilt) et renvoie le point visé.
      const aim = (pf: number, tf: number) => {
        if (!bar) n.yoke.rotation.y = rad((pf - 0.5) * info.panMax);
        n.head.rotation.x = rad((tf - 0.5) * info.tiltMax);
        n.root.updateMatrixWorld(true);
        n.light.getWorldPosition(o);
        n.light.target.getWorldPosition(tgt);
        dir.subVectors(tgt, o).normalize();
        ray.set(o, dir);
        const hit = ray.intersectObjects(targets, true).find((h) => (h.object as THREE.Mesh).isMesh && h.object.visible);
        if (!hit) return o.clone().addScaledVector(dir, 25);
        // Légèrement décollé de la surface pour rester visible.
        nrm.copy(hit.face?.normal ?? dir.clone().negate()).transformDirection(hit.object.matrixWorld);
        return hit.point.clone().addScaledVector(nrm, 0.03);
      };
      // Bord du rectangle (sens horaire), ou simple segment pour une barre (tilt seul).
      const corners: [number, number][] = [[p0, t0], [p1, t0], [p1, t1], [p0, t1]];
      const border: THREE.Vector3[] = [];
      const sides = bar ? 1 : 4;
      for (let s = 0; s < sides; s++) {
        const [a, b] = bar ? [[0.5, t0], [0.5, t1]] : [corners[s], corners[(s + 1) % 4]];
        for (let i = 0; i < EDGE; i++) {
          const f = i / EDGE;
          border.push(aim(a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f));
        }
      }
      if (bar) border.push(aim(0.5, t1));
      // Rayons lentille → coins (aim() laisse la position de la lentille dans `o`).
      const rays: THREE.Vector3[] = [];
      for (const [pf, tf] of bar ? [[0.5, t0], [0.5, t1]] : corners) {
        const p = aim(pf, tf);
        rays.push(o.clone(), p);
      }
      // Remet la tête où le DMX l'avait mise.
      n.yoke.rotation.y = keep[0];
      n.head.rotation.x = keep[1];
      n.root.updateMatrixWorld(true);

      const color = PALETTE[legend.length % PALETTE.length];
      legend.push({ id: n.id, name: info.name, color });
      const lineMat = () => new THREE.LineBasicMaterial({ color, toneMapped: false, transparent: true, opacity: 0.95 });
      const outline = bar
        ? new THREE.Line(new THREE.BufferGeometry().setFromPoints(border), lineMat())
        : new THREE.LineLoop(new THREE.BufferGeometry().setFromPoints(border), lineMat());
      const spokes = new THREE.LineSegments(
        new THREE.BufferGeometry().setFromPoints(rays),
        new THREE.LineBasicMaterial({ color, toneMapped: false, transparent: true, opacity: 0.35 }),
      );
      outline.renderOrder = spokes.renderOrder = 10;
      outline.userData.fid = spokes.userData.fid = n.id;
      outline.visible = spokes.visible = this.zoneShown(n.id);
      this.zoneGroup.add(outline, spokes);
    }
    this.onZones?.(legend);
  }

  /** Lyres dont on montre la zone (null = toutes). */
  private zoneOnly: Set<number> | null = null;
  private zoneShown(id: number) {
    return !this.zoneOnly || this.zoneOnly.has(id);
  }
  /** Filtre d'affichage des zones (légende) : simple visibilité, sans recalcul. */
  setZoneFilter(ids: number[] | null) {
    this.zoneOnly = ids ? new Set(ids) : null;
    for (const c of this.zoneGroup.children) c.visible = this.zoneShown(c.userData.fid);
  }

  /**
   * Applique le plateau : salle, décor et projecteurs placés. Mise à jour incrémentale (réconciliation
   * par id + signature) : appelée à chaque modification du plateau, elle ne reconstruit que ce qui a
   * changé et se contente sinon de replacer les objets.
   */
  setStage(stage: Stage) {
    // Vue choisie avant l'arrivée du plateau (ouverture de la page) : à recaler sur la vraie scène.
    const recenter = !this.stage?.objects.length && stage.objects.length > 0 ? this.lastView : null;
    if (recenter) queueMicrotask(() => this.setView(recenter));
    this.stage = stage;
    this.zonesDirty = true;
    this.buildRoom(stage.room);
    // Décor
    const seen = new Set<number>();
    for (const o of stage.objects) {
      seen.add(o.id);
      const sig = `${o.kind}|${o.size.join(',')}|${o.color ?? ''}|${userShape(o.kind)?.rev ?? ''}`;
      let n = this.objects.get(o.id);
      if (n && n.sig !== sig) {
        this.objectsGroup.remove(n.root);
        disposeObject(n.root);
        n = undefined;
      }
      if (!n) {
        const root = buildObject(o.kind, o.size, o.color ?? catalogItem(o.kind)?.color ?? '#555', o.id);
        root.userData.sel = { type: 'object', id: o.id } satisfies Sel;
        n = { id: o.id, sig, root };
        this.objects.set(o.id, n);
        this.objectsGroup.add(root);
      }
      if (!(this.dragging && this.isSel('object', o.id))) this.applyTransform(n.root, o.pos, o.rot);
    }
    for (const [id, n] of this.objects) {
      if (!seen.has(id)) {
        this.objectsGroup.remove(n.root);
        disposeObject(n.root);
        this.objects.delete(id);
      }
    }
    // Projecteurs (dans l'ordre du plateau : il fixe l'ordre des lumières et des cases de l'atlas)
    const seenF = new Set<number>();
    const order: THREE.Object3D[] = [];
    stage.fixtures.forEach((p) => {
      const info = this.infos.get(p.fixture);
      if (!info) return;
      seenF.add(p.fixture);
      const sig = `${this.patchSig.get(p.fixture)}`;
      let n = this.fixtures.get(p.fixture);
      if (n && n.sig !== sig) {
        this.removeFixture(n);
        n = undefined;
      }
      if (!n) {
        n = this.buildFixture(info, p, sig);
        this.fixtures.set(p.fixture, n);
      }
      n.place = p;
      order.push(n.root);
      if (!(this.dragging && this.isSel('fixture', p.fixture))) this.applyTransform(n.root, p.pos, p.rot);
    });
    for (const [id, n] of this.fixtures) if (!seenF.has(id)) this.removeFixture(n);
    // Ordre des enfants = ordre du plateau (réécrit directement, sans remove/add, pour ne pas
    // déclencher d'événements ni de recompilation ; rerank() le réordonnera ensuite).
    this.fixturesGroup.children.length = 0;
    for (const o of order) {
      this.fixturesGroup.children.push(o);
      o.parent = this.fixturesGroup;
    }
    this.applyShadows();
    if (this.selected && !this.nodeOf(this.selected)) this.select(null);
    else if (this.selected) this.updateSelBox();
  }

  /**
   * Ombres (et donc motifs projetés) sur les premiers projecteurs, selon la qualité.
   * Three.js range les SpotLight à ombre en tête et ne calcule les coordonnées projetées
   * (vSpotLightCoord) que pour elles : c'est par là que materials.ts lit le motif. Les autres
   * éclairent sans motif ni ombre (disque uniforme).
   */
  private shadowsApplied: boolean | null = null;
  private applyShadows() {
    this.shadowsApplied = this.settings.shadows;
    this.renderer.shadowMap.enabled = true;
    let k = 0;
    for (const c of this.fixturesGroup.children) {
      const n = this.fixtures.get(c.userData.sel?.id);
      if (!n) continue;
      // Sans ombres, on garde la projection des motifs (qui passe par la carte d'ombre) mais sans obstacles.
      n.light.castShadow = k++ < this.q.shadows;
      n.light.shadow.intensity = this.settings.shadows ? 1 : 0;
      // Taille changée : on libère la carte, Three.js la recrée à la bonne taille au prochain rendu.
      if (n.light.shadow.mapSize.x !== this.q.shadowMap) {
        n.light.shadow.mapSize.set(this.q.shadowMap, this.q.shadowMap);
        n.light.shadow.map?.dispose();
        n.light.shadow.map = null;
      }
    }
  }

  /** Applique le niveau de qualité (résolution, faisceaux, ombres, anticrénelage). */
  private applyQuality() {
    this.qApplied = this.settings.quality;
    this.q = QUALITY[this.settings.quality] ?? QUALITY.high;
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio, this.q.ratio));
    this.beamPass.scale = this.q.beamScale;
    for (const n of this.fixtures.values()) {
      for (const b of n.beams) {
        // STEPS est une constante de compilation du shader (boucle déroulable) : recompilation.
        b.mat.defines.STEPS = this.q.steps;
        b.mat.needsUpdate = true;
      }
    }
    for (const rt of [this.composer.renderTarget1, this.composer.renderTarget2]) {
      if (rt.samples !== this.q.samples) {
        rt.samples = this.q.samples;
        rt.dispose();
      }
    }
    this.applyShadows();
    this.resize();
  }

  /** Position (m) et orientation (degrés, ordre YXZ comme dans le fichier plateau). */
  private applyTransform(o: THREE.Object3D, pos: Vec3, rot: Vec3) {
    o.position.set(pos[0], pos[1], pos[2]);
    o.rotation.set(rad(rot[0]), rad(rot[1]), rad(rot[2]), 'YXZ');
  }

  /** Salle (largeur, profondeur, hauteur en m) : sol, murs et plafond qui reçoivent ombres et motifs. */
  private buildRoom([w, d, h]: Vec3) {
    const key = `${w}|${d}|${h}`;
    if (this.room.userData.key === key) return;
    this.room.userData.key = key;
    this.room.children.forEach((c) => (c as THREE.Mesh).geometry?.dispose());
    this.room.clear();
    const floor = new THREE.Mesh(new THREE.PlaneGeometry(w, d), mat('#232327', 0.85));
    floor.rotation.x = -Math.PI / 2;
    floor.receiveShadow = true;
    this.room.add(floor);
    // Murs et plafond vus de l'intérieur seulement (on voit dans la salle depuis l'extérieur).
    const walls = new THREE.Mesh(new THREE.BoxGeometry(w, h, d), mat('#1a1a1e', 0.9, 0, THREE.BackSide));
    walls.position.y = h / 2 - 0.001;
    walls.receiveShadow = true;
    this.room.add(walls);
    if (!this.editable) return;
    const grid = new THREE.GridHelper(Math.max(w, d), Math.max(w, d), 0x303038, 0x26262c);
    grid.position.y = 0.002;
    grid.scale.set(w / Math.max(w, d), 1, d / Math.max(w, d));
    (grid.material as THREE.Material).transparent = true;
    (grid.material as THREE.Material).opacity = 0.5;
    grid.visible = !this.liveMode;
    this.grid = grid;
    this.room.add(grid);
  }

  /** Mode live (éditeur) : pas de sélection, de poignées ni de grille, la vue seule. */
  private liveMode = false;
  private grid: THREE.GridHelper | null = null;
  setLive(on: boolean) {
    this.liveMode = on;
    if (on) this.select(null);
    if (this.grid) this.grid.visible = !on;
  }

  // ---- Projecteurs -----------------------------------------------------------------

  /**
   * Construit le modèle d'un projecteur selon son type (barre, lyre, PAR / découpe) : corps simplifié,
   * lentilles (disques émissifs, un par cellule), une SpotLight et un cône de faisceau par cellule.
   */
  private buildFixture(info: FixtureInfo, place: FixturePlace, sig: string): FixtureNode {
    const root = new THREE.Group();
    root.userData.sel = { type: 'fixture', id: info.id } satisfies Sel;
    const body = mat('#16161a', 0.5, 0.3);
    const yoke = new THREE.Group();
    const head = new THREE.Group();
    let lensY: number;
    let lensR: number;
    /** Positions x des cellules (barre à faisceaux), sinon une seule lentille au centre. */
    let cells = [0];
    if (info.type === 'bar') {
      // Barre motorisée : axe de tilt le long de la barre (x), faisceaux vers +y au centre.
      const L = info.length;
      for (const s of [-1, 1]) {
        const end = new THREE.Mesh(new THREE.BoxGeometry(0.06, 0.16, 0.14), body);
        end.position.set(s * (L / 2 + 0.03), 0.08, 0);
        root.add(end);
      }
      const foot = new THREE.Mesh(new THREE.BoxGeometry(L * 0.6, 0.04, 0.12), body);
      foot.position.y = 0.02;
      root.add(foot);
      yoke.position.y = 0.11;
      root.add(yoke);
      yoke.add(head);
      head.add(new THREE.Mesh(new THREE.BoxGeometry(L, 0.08, 0.15), body));
      lensY = 0.041;
      lensR = 0.028;
      cells = Array.from({ length: info.cells }, (_, i) => (i - (info.cells - 1) / 2) * (L / info.cells));
    } else if (info.type === 'blinder') {
      // Blinder : boîtier rectangulaire dans une lyre en U, une grande optique ronde par COB.
      const L = info.length;
      const W = 0.22;
      for (const s of [-1, 1]) {
        const arm = new THREE.Mesh(new THREE.BoxGeometry(0.012, 0.19, 0.04), body);
        arm.position.set(s * (L / 2 + 0.016), 0.095, 0);
        root.add(arm);
      }
      const plate = new THREE.Mesh(new THREE.BoxGeometry(L + 0.044, 0.012, 0.04), body);
      plate.position.y = 0.006;
      root.add(plate);
      yoke.position.y = 0.17;
      root.add(yoke);
      yoke.add(head);
      head.add(new THREE.Mesh(new THREE.BoxGeometry(L, 0.16, W), body));
      cells = Array.from({ length: info.cells }, (_, i) => (i - (info.cells - 1) / 2) * 0.2);
      // Collerette claire autour de chaque optique : les deux yeux se voient aussi éteints.
      const rim = mat('#8a8a92', 0.35, 0.8);
      for (const x of cells) {
        const ring = new THREE.Mesh(new THREE.TorusGeometry(0.088, 0.006, 8, 32), rim);
        ring.rotation.x = Math.PI / 2;
        ring.position.set(x, 0.081, 0);
        head.add(ring);
      }
      lensY = 0.083;
      lensR = 0.082;
    } else if (info.type === 'smoke') {
      // Machine à fumée : une caisse, sa buse et sa poignée ; aucune lumière.
      const box = new THREE.Mesh(new THREE.BoxGeometry(0.28, 0.2, 0.42), body);
      box.position.y = 0.1;
      const nozzle = new THREE.Mesh(new THREE.CylinderGeometry(0.03, 0.04, 0.06, 16), mat('#8a8a92', 0.35, 0.8));
      nozzle.rotation.x = Math.PI / 2;
      nozzle.position.set(0, 0.11, 0.24);
      const handle = new THREE.Mesh(new THREE.TorusGeometry(0.09, 0.01, 6, 16, Math.PI), body);
      handle.rotation.y = Math.PI / 2;
      handle.position.y = 0.2;
      root.add(box, nozzle, handle, yoke);
      yoke.add(head);
      lensY = 0.1;
      lensR = 0.01;
    } else if (info.moving) {
      const base = new THREE.Mesh(new THREE.BoxGeometry(0.36, 0.12, 0.28), body);
      base.position.y = 0.06;
      root.add(base);
      yoke.position.y = 0.12;
      root.add(yoke);
      for (const s of [-1, 1]) {
        const arm = new THREE.Mesh(new THREE.BoxGeometry(0.04, 0.34, 0.12), body);
        arm.position.set(s * 0.17, 0.17, 0);
        yoke.add(arm);
      }
      const plate = new THREE.Mesh(new THREE.BoxGeometry(0.38, 0.03, 0.12), body);
      plate.position.y = 0.015;
      yoke.add(plate);
      head.position.y = 0.26;
      yoke.add(head);
      const can = new THREE.Mesh(new THREE.CylinderGeometry(info.type === 'wash' ? 0.14 : 0.11, 0.12, 0.34, 24), body);
      head.add(can);
      lensY = 0.171;
      lensR = info.type === 'wash' ? 0.12 : 0.07;
    } else {
      // Lyre de fixation et boîtier.
      const bracket = new THREE.Mesh(new THREE.TorusGeometry(0.15, 0.012, 6, 16, Math.PI), body);
      bracket.rotation.z = Math.PI;
      bracket.position.y = 0.17;
      root.add(bracket);
      yoke.position.y = 0.17;
      root.add(yoke);
      yoke.add(head);
      const can = new THREE.Mesh(new THREE.CylinderGeometry(0.12, 0.1, info.type === 'dimmer' ? 0.32 : 0.2, 24), body);
      head.add(can);
      lensY = info.type === 'dimmer' ? 0.161 : 0.101;
      lensR = 0.1;
    }
    root.traverse((o) => {
      if ((o as THREE.Mesh).isMesh) o.castShadow = true;
    });
    // Lentilles : MeshBasicMaterial (non éclairé) dont la couleur HDR > 1 fait briller le halo (bloom).
    const lensMats = cells.map(() => new THREE.MeshBasicMaterial({ color: 0x000000 }));
    const lenses = cells.map((x, i) => {
      const lens = new THREE.Mesh(new THREE.CircleGeometry(lensR, 24), lensMats[i]);
      lens.rotation.x = -Math.PI / 2;
      lens.position.set(x, lensY, 0);
      head.add(lens);
      return lens;
    });

    // Une seule SpotLight par projecteur (même une barre) : distance 0 = portée infinie, decay 2 =
    // décroissance physique en 1/d², penumbra faible (bord net, le motif de l'atlas l'adoucit).
    const light = new THREE.SpotLight(0xffffff, 0, 0, rad(10), 0.05, 2);
    light.position.y = lensY + 0.01;
    light.target.position.set(0, lensY + 5, 0);
    light.shadow.mapSize.set(1024, 1024);
    light.shadow.bias = -0.0004;
    light.shadow.normalBias = 0.02;
    light.shadow.camera.near = 0.2;
    light.shadow.camera.far = 60;
    head.add(light, light.target);

    // Cônes de faisceau : géométrie unité partagée, mise à l'échelle par image ; calque BEAM_LAYER pour
    // n'être dessinés que par BeamPass. Pas de frustum culling : la boîte englobante du cône unité
    // ne correspond pas au cône mis à l'échelle.
    const beams = cells.map((x) => {
      const mat = beamMaterial(this.atlas.texture, this.q.steps);
      const mesh = new THREE.Mesh(coneGeometry, mat);
      mesh.layers.set(BEAM_LAYER);
      mesh.position.set(x, lensY, 0);
      mesh.frustumCulled = false;
      head.add(mesh);
      return { mesh, mat };
    });

    this.fixturesGroup.add(root);
    return {
      id: info.id, sig, info, root, yoke, head, light, beam: beams[0].mesh, beamMat: beams[0].mat, beams, lenses, lensMats, place, pan: 0, tilt: 0,
      cellX: cells.length > 1 ? cells : undefined,
    };
  }

  private removeFixture(n: FixtureNode) {
    this.fixturesGroup.remove(n.root);
    n.beams.forEach((b) => b.mat.dispose());
    n.lensMats.forEach((m) => m.dispose());
    n.light.dispose();
    n.root.traverse((o) => {
      const m = o as THREE.Mesh;
      if (m.isMesh && m.geometry !== coneGeometry) m.geometry.dispose();
    });
    this.fixtures.delete(n.id);
  }

  /**
   * Met à jour les projecteurs d'après la dernière trame (appelée à chaque image).
   * `dt` : durée de l'image (s), pour limiter la vitesse des moteurs ; `t` : temps (s), pour les
   * effets animés côté fixture (strobe, rotation de roue, de gobo, de prisme).
   */
  private updateFixtures(dt: number, t: number) {
    const k = EXPOSURE_BASE * this.settings.exposure;
    const scatter = this.settings.haze * HAZE_SCATTER;
    // Longueur des cônes : la diagonale de la salle (un faisceau traverse toujours toute la salle ;
    // le shader coupe ce qui est derrière un mur grâce à la profondeur).
    const len = this.stage ? Math.hypot(...this.stage.room) : 30;
    let idx = 0;
    this.atlas.set(OPEN_TILE, { gobos: [], goboAngle: 0, prism: 0, prismAngle: 0, blur: 0.1 });
    for (const c of this.fixturesGroup.children) {
      const n = this.fixtures.get(c.userData.sel?.id);
      if (!n) continue;
      // Case de l'atlas = rang du projecteur (15 au plus, les suivants partagent la case « ouvert »).
      // Les projecteurs avec ombre sont les premiers : les matériaux lisent la case du même rang.
      const own = idx < OPEN_TILE;
      const tile = own ? idx++ : OPEN_TILE;
      const s = visualState(n.info, frame.values, t);
      // Rang pour l'attribution des ombres : 0 gobo / prisme, 1 lyre allumée, 2 autre allumé, 3 éteint.
      n.rank = s.intensity < 0.01 ? 3 : s.gobos.length || s.prism > 1 ? 0 : n.info.moving ? 1 : 2;
      // Mouvement : vitesse limitée comme un vrai moteur (≈ 360°/s en pan, 250°/s en tilt).
      const step = (cur: number, target: number, max: number) => cur + Math.max(-max * dt, Math.min(max * dt, target - cur));
      n.pan = step(n.pan, s.pan, 360);
      n.tilt = step(n.tilt, s.tilt, 250);
      if (n.info.moving) {
        if (n.info.type !== 'bar') n.yoke.rotation.y = rad(n.pan);
        n.head.rotation.x = rad(n.tilt);
      }
      // Angle : réglage du plateau ou valeur par défaut du type, × zoom / iris ; le prisme élargit le
      // cône (copies écartées). Marge de 8 % : le bord adouci du motif reste dans le cône.
      const beamDeg = (n.place.beam ?? n.info.defBeam) * s.angleMul;
      const half = rad(Math.min(170, beamDeg * (s.prism > 1 ? 1.9 : 1)) / 2) * 1.08;
      // Photométrie : intensité (cd) = flux (lm) / angle solide du cône, Ω = 2π(1 − cos θ) ; 85 % du
      // flux dans le faisceau. À flux égal, fermer le zoom concentre donc la lumière (plus de lux).
      const lumens = n.place.lumens ?? n.info.defLumens;
      const cd = (lumens * 0.85) / (2 * Math.PI * (1 - Math.cos(half)));
      const I = cd * s.intensity;
      n.light.angle = half;
      n.light.intensity = I * k;
      n.light.color.setRGB(s.color[0], s.color[1], s.color[2]);
      n.light.visible = true;
      // Lentille (halo) et faisceau.
      for (const l of n.lenses) l.visible = !this.settings.lux;
      // Rayon du cône à la distance `len` (le cône unité est mis à l'échelle r × len × r).
      const r = Math.tan(half) * len;
      // La rangée de disques passe par les coordonnées d'ombre : sans ombre (au-delà du quota), la lumière
      // blanche du motif éclairerait à plein même éteinte ; on garde alors la lumière simple ci-dessus.
      const dots = own && n.light.castShadow && n.cellX && n.cellX.length > 1;
      if (dots) this.barProjection(n, s, tile, half, cd, k);
      else if (own) this.atlas.set(tile, s);
      // Barre : le flux est partagé entre les cellules ; en mode pixels chaque cellule a sa couleur
      // et son intensité (effets appliqués cellule par cellule).
      const share = 1 / n.beams.length;
      n.beams.forEach((b, i) => {
        const c = s.cells?.[i] ?? { intensity: s.intensity, color: s.color };
        const Ic = cd * c.intensity;
        // Luminance de la lentille (empirique, bornée) : plus le projecteur est intense, plus le halo est fort.
        const glow = Math.min(60, 4 + Ic / 400) * c.intensity;
        n.lensMats[i]?.color.setRGB(c.color[0] * glow, c.color[1] * glow, c.color[2] * glow);
        b.mesh.visible = c.intensity > 0.001 && scatter > 0;
        b.mesh.scale.set(r, len, r);
        // Barre : chaque cône est déjà une cellule, il lit le disque ouvert (pas la rangée de disques).
        const bt = dots ? OPEN_TILE : tile;
        b.mat.uniforms.uCell.value.set(bt % GRID, Math.floor(bt / GRID));
        // Lumière diffusée par la fumée : intensité (cd) × exposition × coefficient de diffusion ; le
        // shader ajoute le 1/d² et la longueur traversée.
        b.mat.uniforms.uColor.value.set(c.color[0], c.color[1], c.color[2]).multiplyScalar(Ic * k * scatter * share);
      });
    }
    // Une seule mise à jour de texture par image (si une case a changé).
    this.atlas.flush();
    this.rerank();
  }

  private ray = new THREE.Raycaster();
  private tmpV = new THREE.Vector3();
  private tmpW = new THREE.Vector3();

  /**
   * Projection d'une barre à faisceaux sur le décor : une seule lumière (cône élargi qui englobe les
   * cellules) dont le motif dessine les disques des cellules, chacun avec sa couleur et son
   * intensité. Les faisceaux sont parallèles : l'écart entre les disques dépend de la distance à la
   * surface visée (mesurée par un rayon, au plus toutes les 300 ms).
   */
  private barProjection(n: FixtureNode, s: ReturnType<typeof visualState>, tile: number, half: number, cd: number, k: number) {
    const xs = n.cellX!;
    const now = performance.now();
    const origin = n.light.getWorldPosition(this.tmpV);
    const dir = n.light.target.getWorldPosition(this.tmpW).sub(origin).normalize();
    if (!n.hitAt || now - n.hitAt > 300) {
      n.hitAt = now;
      this.ray.set(origin, dir);
      this.ray.far = 80;
      const hit = this.ray.intersectObjects([this.room, this.objectsGroup], true)[0];
      n.hitDist = hit ? Math.max(0.3, hit.distance) : 10;
    }
    // Géométrie dans le plan de la surface à la distance D : une cellule à x (m) de l'axe garde cet
    // écart (faisceaux parallèles) ; son disque a pour rayon D·tan(half). On exprime tout en fraction
    // du rayon du cône englobant (D·tan(halfL)), qui correspond au bord de la case de l'atlas.
    const D = n.hitDist ?? 10;
    const tanH = Math.tan(half);
    const span = Math.max(...xs.map(Math.abs));
    // Cône englobant : demi-largeur = écart de la cellule la plus éloignée + rayon d'un disque.
    const tanL = (span + D * tanH) / D;
    const halfL = Math.min(rad(85), Math.atan(tanL));
    const tL = Math.tan(halfL);
    n.light.angle = halfL;
    // Lumière blanche à pleine intensité (toutes cellules) : le motif porte la couleur et le niveau de
    // chaque cellule, à 1/n chacune (flux partagé) ; là où les n disques se recouvrent, la somme
    // retrouve le plein éclairement sans saturer la texture.
    const share = 1 / xs.length;
    n.light.intensity = cd * k;
    n.light.color.setRGB(1, 1, 1);
    // Axe de la barre (x local de la tête) dans le repère de la caméra d'ombre de la lumière : c'est ce
    // repère qui donne les coordonnées de texture du motif projeté, la rangée de disques doit le suivre.
    const axis = new THREE.Vector3(1, 0, 0).transformDirection(n.head.matrixWorld);
    const cam = n.light.shadow.camera;
    cam.updateMatrixWorld();
    const a = axis.transformDirection(cam.matrixWorldInverse);
    const len2 = Math.hypot(a.x, a.y) || 1;
    const ax = a.x / len2, ay = a.y / len2;
    const rr = tanH / tL;
    this.atlas.setDots(
      tile,
      xs.map((x, i) => {
        const c = s.cells?.[i] ?? { intensity: s.intensity, color: s.color };
        const o = x / (D * tL);
        const v = c.intensity * share;
        return { x: o * ax, y: o * ay, r: rr, c: [c.color[0] * v, c.color[1] * v, c.color[2] * v] };
      }),
    );
  }

  /**
   * Les ombres (et donc les gobos projetés sur le décor) sont limitées par la qualité (12 / 6 / 3).
   * On les réserve aux projecteurs qui en profitent : allumés avec un gobo ou un prisme, puis lyres
   * allumées, puis autres projecteurs allumés. L'ordre des enfants fixe celui des lumières et des
   * cases de l'atlas ; il est revu au plus toutes les 300 ms (tri stable : pas de va-et-vient).
   */
  private rankAt = 0;
  private rerank() {
    const now = performance.now();
    if (now - this.rankAt < 300) return;
    this.rankAt = now;
    const kids = this.fixturesGroup.children;
    const rank = (o: THREE.Object3D) => this.fixtures.get(o.userData.sel?.id)?.rank ?? 3;
    const sorted = [...kids].sort((a, b) => rank(a) - rank(b));
    if (sorted.every((o, i) => o === kids[i])) return;
    kids.length = 0;
    kids.push(...sorted);
    this.applyShadows();
  }

  // ---- Rendu -------------------------------------------------------------------------

  /**
   * Boucle d'animation (requestAnimationFrame) : applique réglages et qualité, met à jour les
   * projecteurs depuis la trame DMX, puis rend la chaîne de post-traitement.
   */
  private loop = () => {
    this.raf = requestAnimationFrame(this.loop);
    const now = performance.now();
    if (this.qApplied !== this.settings.quality) this.applyQuality();
    // Cadence limitée en qualité basse (batterie des tablettes).
    if (this.q.fps && now - this.lastRender < 1000 / this.q.fps - 4) return;
    this.lastRender = now;
    const dt = Math.min(0.1, (now - this.last) / 1000);
    this.last = now;
    this.orbit.update();
    this.hemi.intensity = this.settings.workLight ? 2.5 : 0.06;
    this.bloom.strength = this.settings.bloom;
    if (this.shadowsApplied !== this.settings.shadows) this.applyShadows();
    // Vue lux : les matériaux sortent l'éclairement en fausses couleurs ; pas de tonalité, de halo ni
    // de faisceaux (ils fausseraient la lecture).
    const lux = this.settings.lux;
    luxUniforms.uLux.value = lux ? 1 : 0;
    luxUniforms.uLuxScale.value = 1 / (EXPOSURE_BASE * this.settings.exposure);
    this.renderer.toneMapping = lux ? THREE.NoToneMapping : THREE.ACESFilmicToneMapping;
    this.bloom.enabled = !lux && this.q.bloom;
    this.beamPass.enabled = !lux;
    this.marker.visible = lux;
    this.updateFixtures(dt, now / 1000);
    // Zones : recalculées quand le plateau ou le patch change (et au plus 2 fois par seconde).
    this.zoneGroup.visible = this.zonesOn && !lux;
    if (this.zonesOn && this.zonesDirty && now - this.zonesAt > 500) {
      this.zonesDirty = false;
      this.zonesAt = now;
      this.buildZones();
    }
    this.scene.updateMatrixWorld();
    // Le shader de faisceau travaille dans le repère du cône unité : il lui faut la matrice monde et son inverse.
    for (const n of this.fixtures.values()) {
      for (const b of n.beams) {
        b.mat.uniforms.uModel.value.copy(b.mesh.matrixWorld);
        b.mat.uniforms.uModelInv.value.copy(b.mesh.matrixWorld).invert();
      }
    }
    this.renderer.shadowMap.needsUpdate = true;
    this.composer.render();
    if (lux && this.probes.length) this.updateProbes(now);
  };

  // ---- Vue lux : relevés -------------------------------------------------------------

  /**
   * Éclairement (lux) au pixel (x, y) de la vue : rendu 1 × 1 en mode lux, valeur lue dans l'alpha.
   * setViewOffset réduit le champ de la caméra à ce seul pixel : le rendu ne coûte presque rien et
   * la cible flottante garde la valeur exacte (pas de bornage à 1 ni de tone mapping).
   */
  private luxAtPixel(x: number, y: number): number | null {
    const w = this.container.clientWidth;
    const h = this.container.clientHeight;
    if (x < 0 || y < 0 || x >= w || y >= h) return null;
    const hidden: THREE.Object3D[] = [];
    for (const o of [this.gizmo?.getHelper(), this.selBox, this.marker]) if (o?.visible) (o.visible = false), hidden.push(o);
    const prevLux = luxUniforms.uLux.value;
    luxUniforms.uLux.value = 1;
    this.camera.setViewOffset(w, h, x, y, 1, 1);
    this.renderer.setRenderTarget(this.probeRT);
    this.renderer.render(this.scene, this.camera);
    const px = new Float32Array(4);
    this.renderer.readRenderTargetPixels(this.probeRT, 0, 0, 1, 1, px);
    this.renderer.setRenderTarget(null);
    this.camera.clearViewOffset();
    luxUniforms.uLux.value = prevLux;
    hidden.forEach((o) => (o.visible = true));
    return Number.isFinite(px[3]) ? Math.max(0, px[3]) : null;
  }

  /** Point 3D sous le curseur (salle, décor ou projecteur), par lancer de rayon depuis la caméra. */
  private hitPoint(clientX: number, clientY: number): THREE.Vector3 | null {
    const r = this.renderer.domElement.getBoundingClientRect();
    const ray = new THREE.Raycaster();
    ray.setFromCamera(new THREE.Vector2(((clientX - r.left) / r.width) * 2 - 1, -((clientY - r.top) / r.height) * 2 + 1), this.camera);
    const hit = ray.intersectObjects([...this.room.children, ...this.objectsGroup.children, ...this.fixturesGroup.children], true).find((h) => (h.object as THREE.Mesh).isMesh);
    return hit ? hit.point.clone() : null;
  }

  /** Ajoute un relevé au point cliqué (les plus anciens sont retirés au-delà de MAX_PROBES). */
  addProbe(clientX: number, clientY: number) {
    const p = this.hitPoint(clientX, clientY);
    if (!p) return;
    this.probes.push({ id: ++this.probeSeq, point: p, lux: null, x: 0, y: 0, visible: true });
    if (this.probes.length > MAX_PROBES) this.probes.shift();
    this.probeAt = 0;
    this.updateMarkers();
  }

  removeProbe(id: number) {
    this.probes = this.probes.filter((p) => p.id !== id);
    this.updateMarkers();
    this.onProbes?.(this.probes);
  }

  clearProbes() {
    this.probes = [];
    this.updateMarkers();
    this.onProbes?.([]);
  }

  private updateMarkers() {
    const m = new THREE.Matrix4();
    this.probes.forEach((p, i) => this.marker.setMatrixAt(i, m.makeTranslation(p.point.x, p.point.y, p.point.z)));
    this.marker.count = this.probes.length;
    this.marker.instanceMatrix.needsUpdate = true;
  }

  /** Position à l'écran à chaque image ; valeurs remesurées 5 fois par seconde (elles suivent le show). */
  private updateProbes(now: number) {
    const w = this.container.clientWidth;
    const h = this.container.clientHeight;
    const remeasure = now - this.probeAt > 200;
    if (remeasure) this.probeAt = now;
    for (const p of this.probes) {
      const v = p.point.clone().project(this.camera);
      p.visible = v.z < 1 && Math.abs(v.x) <= 1 && Math.abs(v.y) <= 1;
      p.x = ((v.x + 1) / 2) * w;
      p.y = ((1 - v.y) / 2) * h;
      if (remeasure && p.visible) {
        // Le point peut être caché par un objet : on mesure la surface vue à ce pixel si elle est au même endroit.
        p.lux = this.luxAtPixel(Math.round(p.x), Math.round(p.y));
      }
    }
    this.onProbes?.(this.probes);
  }

  private resize() {
    const w = Math.max(1, this.container.clientWidth);
    const h = Math.max(1, this.container.clientHeight);
    this.renderer.setSize(w, h);
    this.composer.setSize(w, h);
    this.camera.aspect = w / h;
    this.camera.updateProjectionMatrix();
  }

  // ---- Vues --------------------------------------------------------------------------

  /** Dernière vue prédéfinie choisie (null : pas encore). */
  private lastView: ViewPreset | null = null;

  /**
   * Emprise de la scène : praticables contigus en partant du fond (des gradins, plus loin, n'en font
   * pas partie). Sans praticable : une scène de 6 × 4 m contre le mur du fond.
   */
  private stageBounds() {
    const d = this.stage?.room[1] ?? 20;
    const decks = (this.stage?.objects ?? []).filter((o) => o.kind === 'deck').sort((a, b) => a.pos[2] - a.size[2] / 2 - (b.pos[2] - b.size[2] / 2));
    if (!decks.length) return { back: -d / 2 + 0.5, front: -d / 2 + 4.5, half: 3, top: 0.8 };
    const back = decks[0].pos[2] - decks[0].size[2] / 2;
    const r = { back, front: back, half: 2, top: 0 };
    for (const o of decks) {
      if (o.pos[2] - o.size[2] / 2 > r.front + 1.5) break;
      r.front = Math.max(r.front, o.pos[2] + o.size[2] / 2);
      r.half = Math.max(r.half, Math.abs(o.pos[0]) + o.size[0] / 2);
      r.top = Math.max(r.top, o.pos[1] + o.size[1]);
    }
    return r;
  }

  /** Vues prédéfinies : [position caméra, point visé], calées sur la scène, le public et la salle. */
  setView(v: ViewPreset) {
    this.lastView = v;
    const [w, d] = this.stage?.room ?? [10, 20, 6];
    const { back, front, half, top } = this.stageBounds();
    const mid = (back + front) / 2;
    // Public en gradins : regard au-dessus du dernier rang.
    const crowd = Math.max(0, ...(this.stage?.objects ?? []).filter((o) => o.kind === 'crowd').map((o) => o.pos[1]));
    // Côtés fermés par des pendrillons : vue de trois quarts devant la scène.
    const masked = (this.stage?.objects ?? []).some((o) => o.kind === 'curtain');
    const views: Record<ViewPreset, [Vec3, Vec3]> = {
      public: [[0, crowd > 0 ? crowd + 2.4 : 1.7, d / 2 - 1], [0, top + 1.2, mid]],
      face: [[0, top + 2.1, front + Math.max(4.5, half * 1.1)], [0, top + 1.2, mid]],
      dessus: [[0, Math.max(w, d) * 1.15, 0.01], [0, 0, 0]],
      scene: [[0, top + 2.2, back + 0.8], [0, top + 0.4, d / 4]],
      cote: masked ? [[Math.min(half + 5, w / 2 - 0.4), top + 5, front + 6], [0, top + 1, mid]] : [[w / 2 - 0.4, 3.2, mid - 0.5], [-w / 4, top + 1.2, mid + 0.5]],
    };
    const [p, t] = views[v];
    this.camera.position.set(...p);
    this.orbit.target.set(...t);
    this.orbit.update();
  }

  // ---- Édition -----------------------------------------------------------------------

  // Un clic n'est pris en compte que si le pointeur n'a presque pas bougé (sinon c'est une rotation de vue).
  private down: { x: number; y: number } | null = null;
  private onDown = (e: PointerEvent) => {
    this.down = { x: e.clientX, y: e.clientY };
  };
  private onUp = (e: PointerEvent) => {
    if (!this.down || this.dragging || this.gizmo?.dragging) return;
    const moved = Math.hypot(e.clientX - this.down.x, e.clientY - this.down.y);
    this.down = null;
    if (moved > 5 || e.button !== 0) return;
    if (this.settings.lux) {
      this.addProbe(e.clientX, e.clientY);
      return;
    }
    if (!this.editable || this.liveMode) return;
    const r = this.renderer.domElement.getBoundingClientRect();
    const ray = new THREE.Raycaster();
    ray.setFromCamera(new THREE.Vector2(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1), this.camera);
    const hits = ray.intersectObjects([...this.objectsGroup.children, ...this.fixturesGroup.children], true);
    let sel: Sel | null = null;
    // On remonte du maillage touché jusqu'au groupe racine qui porte userData.sel.
    for (const h of hits) {
      let o: THREE.Object3D | null = h.object;
      while (o && !o.userData.sel) o = o.parent;
      if (o) {
        sel = o.userData.sel;
        break;
      }
    }
    this.select(sel);
    this.onSelect?.(sel);
  };

  private isSel(type: Sel['type'], id: number) {
    return this.selected?.type === type && this.selected.id === id;
  }

  private nodeOf(s: Sel): THREE.Object3D | null {
    return (s.type === 'object' ? this.objects.get(s.id)?.root : this.fixtures.get(s.id)?.root) ?? null;
  }

  /** Sélectionne un objet ou un projecteur (gizmo attaché + cadre), ou désélectionne (null). */
  select(s: Sel | null) {
    this.selected = s;
    const node = s ? this.nodeOf(s) : null;
    if (!this.gizmo) return;
    if (node) {
      this.gizmo.attach(node);
      this.updateSelBox();
      this.selBox.visible = true;
    } else {
      this.gizmo.detach();
      this.selBox.visible = false;
    }
  }

  /** Cadre de sélection : maillages visibles seulement (pas le cône du faisceau). */
  private updateSelBox() {
    const node = this.selected ? this.nodeOf(this.selected) : null;
    this.selBounds.makeEmpty();
    if (!node) return;
    node.updateMatrixWorld(true);
    const b = new THREE.Box3();
    node.traverse((o) => {
      const m = o as THREE.Mesh;
      if (m.isMesh && m.layers.isEnabled(0)) {
        if (!m.geometry.boundingBox) m.geometry.computeBoundingBox();
        b.copy(m.geometry.boundingBox!).applyMatrix4(m.matrixWorld);
        this.selBounds.union(b);
      }
    });
    this.selBounds.expandByScalar(0.03);
  }

  /** Mode du gizmo ; magnétisme 5 cm / 15° si `snap`. Rotation en repère local, déplacement en repère monde. */
  setGizmo(mode: 'translate' | 'rotate', snap: boolean) {
    if (!this.gizmo) return;
    this.gizmo.setMode(mode);
    this.gizmo.setSpace(mode === 'rotate' ? 'local' : 'world');
    this.gizmo.setTranslationSnap(snap ? 0.05 : null);
    this.gizmo.setRotationSnap(snap ? rad(15) : null);
  }

  /** Fin de glisser : renvoie la nouvelle position (mm près) / orientation (0,1° près) au composant, qui l'envoie au moteur. */
  private emitTransform() {
    if (!this.selected) return;
    const node = this.nodeOf(this.selected);
    if (!node) return;
    const e = new THREE.Euler().setFromQuaternion(node.quaternion, 'YXZ');
    const r2 = (x: number) => Math.round(x * 1000) / 1000;
    const r1 = (x: number) => Math.round(x * 10) / 10;
    // En déplacement, l'orientation saisie est conservée telle quelle (pas de réécriture équivalente).
    const rot: Vec3 | null = this.gizmo?.mode === 'rotate' ? [r1(deg(e.x)), r1(deg(e.y)), r1(deg(e.z))] : null;
    this.onTransform?.(this.selected, [r2(node.position.x), r2(node.position.y), r2(node.position.z)], rot);
  }

  /**
   * Orientation (degrés, ordre YXZ) qui dirige le faisceau (axe +y local) de `from` vers `to`, en
   * gardant le projecteur d'aplomb : sa largeur (x local) reste horizontale, tournée vers la droite.
   */
  static aim(from: Vec3, to: Vec3): Vec3 {
    const d = new THREE.Vector3(to[0] - from[0], to[1] - from[1], to[2] - from[2]).normalize();
    const r1 = (x: number) => Math.round(deg(x) * 10) / 10 + 0;
    const s = d.z < 0 ? -1 : 1;
    const flat = Math.hypot(d.x, d.z) < 1e-4;
    return [r1(s * Math.acos(Math.max(-1, Math.min(1, d.y)))), flat ? 0 : r1(Math.atan2(s * d.x, s * d.z)), 0];
  }

  /** Mesure : temps moyen (ms) de calcul d'une image, en forçant la fin du rendu à chaque image. */
  bench(frames = 30): number {
    const gl = this.renderer.getContext();
    const px = new Uint8Array(4);
    const t0 = performance.now();
    for (let i = 0; i < frames; i++) {
      this.updateFixtures(1 / 60, performance.now() / 1000);
      this.renderer.shadowMap.needsUpdate = true;
      this.composer.render();
      gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, px);
    }
    return (performance.now() - t0) / frames;
  }

  /** Capture de l'image courante (PNG). */
  snapshot(): string {
    this.composer.render();
    return this.renderer.domElement.toDataURL('image/png');
  }

  /** Libère tout (boucle, écouteurs, géométries, textures, contexte WebGL) : à appeler au démontage du composant. */
  dispose() {
    this.offShapes();
    cancelAnimationFrame(this.raf);
    this.resizeObs.disconnect();
    this.renderer.domElement.removeEventListener('pointerdown', this.onDown);
    this.renderer.domElement.removeEventListener('pointerup', this.onUp);
    for (const n of [...this.fixtures.values()]) this.removeFixture(n);
    for (const n of this.objects.values()) disposeObject(n.root);
    this.gizmo?.dispose();
    this.orbit.dispose();
    this.atlas.dispose();
    this.probeRT.dispose();
    this.composer.dispose();
    this.renderer.dispose();
    this.renderer.domElement.remove();
  }
}

export type { StageObject };
