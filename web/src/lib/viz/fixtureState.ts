// État visuel d'un projecteur à partir de la trame DMX : intensité, couleur, pan / tilt, gobos,
// prisme, strobe, zoom… Les noms de plages (capabilities) servent à reconnaître strobe, rotation, etc.
//
// Deux temps :
//  - fixtureInfo (au changement de patch) : analyse une fois les canaux de la fixture — adresse absolue
//    de chaque attribut, canal fin 16 bits éventuel, plages — et en déduit un type visuel
//    (spot, wash, par, dimmer, barre, blinder) avec un angle et un flux par défaut.
//  - visualState (à chaque image) : lit les octets DMX à ces adresses et calcule l'état à rendre.
//    Les effets internes du projecteur (strobe, roues qui tournent, secousse de gobo) sont simulés
//    ici à partir du temps `t`, car la trame DMX ne contient qu'une consigne (« strobe 10 Hz »).
import { startOf, type Attr, type Capability, type FixtureView } from '../dmx.svelte';

export type FixtureType = 'spot' | 'wash' | 'par' | 'dimmer' | 'bar' | 'blinder' | 'smoke';

/** Canal reconnu : adresse absolue dans la trame (tous univers à la suite), canal fin (16 bits) et plages. */
interface Ch {
  addr: number;
  fine: number | null;
  caps: Capability[];
}

/** Description d'une fixture prête pour le rendu (calculée une fois par patch). */
export interface FixtureInfo {
  id: number;
  name: string;
  type: FixtureType;
  moving: boolean;
  /** Course totale (°) du pan et du tilt : DMX 0..max ↔ −max/2..+max/2 autour du centre. */
  panMax: number;
  tiltMax: number;
  pan: Ch | null;
  tilt: Ch | null;
  dimmers: Ch[];
  /** Canaux de mélange additif (R, V, B, blanc, ambre…). */
  mix: { attr: Attr; addr: number }[];
  wheel: Ch | null;
  shutter: Ch | null;
  gobos: Ch[];
  goboRot: Ch | null;
  prism: Ch | null;
  zoom: Ch | null;
  focus: Ch | null;
  iris: Ch | null;
  frost: Ch | null;
  /** Angle de faisceau (°) et flux (lm) par défaut selon le type. */
  defBeam: number;
  defLumens: number;
  /** Barre ou blinder : nombre de cellules (optiques) et longueur (m). */
  cells: number;
  length: number;
  /** Têtes pilotées séparément (mode pixels) : couleurs et dimmers propres à chaque cellule. */
  heads: { mix: { attr: Attr; addr: number }[]; dimmers: Ch[] }[];
  /** Zone d'intervention pan / tilt (fractions de la course). */
  panRange: [number, number] | null;
  tiltRange: [number, number] | null;
}

/** Contribution RVB (linéaire, approximative) de chaque émetteur à pleine puissance. */
const MIX: Partial<Record<Attr, [number, number, number]>> = {
  red: [1, 0, 0],
  green: [0, 1, 0],
  blue: [0, 0, 1],
  white: [1, 0.97, 0.92],
  warmWhite: [1, 0.78, 0.5],
  coldWhite: [0.85, 0.92, 1],
  amber: [1, 0.55, 0],
  lime: [0.7, 1, 0],
  uv: [0.25, 0, 0.6],
  indigo: [0.3, 0, 1],
};

/** Blancs d'un blinder : aucune autre couleur. */
const WHITES: Attr[] = ['white', 'warmWhite', 'coldWhite', 'amber'];

/**
 * Optiques d'un blinder sans têtes déclarées, d'après ses canaux : « froid 1, froid 2, chaud 1,
 * chaud 2 » = 2 optiques, chacune avec un froid et un chaud. Un canal seul de son genre est commun.
 * Sinon le nom donne leur nombre (« 2 Eyes », « 4 lampes »), toutes pilotées ensemble (`eyes` seul).
 */
function blinderEyes(f: FixtureView, mix: { attr: Attr; addr: number }[]) {
  if (!mix.length || mix.some((m) => !WHITES.includes(m.attr))) return { eyes: 0, heads: [] };
  const by = WHITES.map((a) => mix.filter((m) => m.attr === a)).filter((l) => l.length);
  const n = Math.max(...by.map((l) => l.length));
  if (n > 1 && n <= 12 && by.every((l) => l.length === n || l.length === 1)) {
    return { eyes: n, heads: Array.from({ length: n }, (_, i) => ({ mix: by.map((l) => l[i] ?? l[0]), dimmers: [] as Ch[] })) };
  }
  const named = /(\d+)\s*-?\s*(?:eyes?|yeux|lamps?|lampes?)\b/i.exec(`${f.model} ${f.name}`)?.[1];
  return { eyes: Math.min(12, +(named ?? 0)), heads: [] };
}

/** Analyse les canaux d'une fixture du patch (adresses absolues, type visuel, têtes). */
export function fixtureInfo(f: FixtureView): FixtureInfo {
  // Canaux d'une machine à fumée : ils ne produisent pas de lumière.
  const chans = f.channels.map((c, i) => ({ ...c, attr: f.claimed?.includes(i) ? ('nothing' as Attr) : c.attr, addr: startOf(f) + i }));
  const fineOf = (attr: Attr, idx: number) => {
    // Canal fin du même attribut placé après le canal grossier.
    const fine = chans.find((c, j) => c.attr === attr && c.fine && j !== idx);
    return fine ? fine.addr : null;
  };
  const coarse = (attr: Attr): Ch[] =>
    chans.flatMap((c, i) => (c.attr === attr && !c.fine ? [{ addr: c.addr, fine: fineOf(attr, i), caps: c.caps }] : []));
  const one = (attr: Attr) => coarse(attr)[0] ?? null;
  const pan = one('pan');
  const tilt = one('tilt');
  const moving = !!(pan || tilt);
  const gobos = coarse('gobo');
  const mix = chans.filter((c) => !c.fine && MIX[c.attr]).map((c) => ({ attr: c.attr, addr: c.addr }));
  const cmy = chans.some((c) => c.attr === 'cyan' || c.attr === 'magenta' || c.attr === 'yellow');
  const kind = f.kind.toLowerCase();
  let type: FixtureType;
  // Barre (types QLC+ « LED Bar (Beams) » et « LED Bar (Pixels) ») : une rangée de cellules, avec un
  // moteur de tilt (barre à faisceaux) ou fixe (barre de couleur, posée ou accrochée).
  const fixedBar = kind.includes('bar') && !moving && mix.length > 0;
  if (fixedBar || (kind.includes('bar') && tilt && !pan)) type = 'bar';
  else if (moving) type = gobos.length ? 'spot' : 'wash';
  else if (mix.length || cmy || one('colorWheel')) type = 'par';
  else type = kind.includes('dimmer') || chans.length <= 2 ? 'dimmer' : 'par';
  if (f.claimed?.length && !moving && !mix.length && !cmy) type = 'smoke';
  const inHeads = (f.heads ?? []).length;
  const blinder = type === 'par' && !inHeads ? blinderEyes(f, mix) : { eyes: 0, heads: [] };
  if (blinder.eyes > 1) type = 'blinder';
  // Angle (°) et flux (lm) typiques par type, modifiables projecteur par projecteur dans le plateau.
  const defs: Record<FixtureType, [number, number]> = { spot: [16, 3500], wash: [25, 2500], par: [25, 1200], dimmer: [36, 2200], bar: [5, 3000], blinder: [60, 10000], smoke: [10, 0] };
  // Têtes (mode pixels) : chaque tête garde ses propres canaux de couleur et de dimmer.
  const inHead = new Set((f.heads ?? []).flat());
  const heads = inHeads > 1
    ? f.heads!.map((h) => ({
        mix: h.filter((p) => chans[p] && !chans[p].fine && MIX[chans[p].attr]).map((p) => ({ attr: chans[p].attr, addr: chans[p].addr })),
        dimmers: h.filter((p) => chans[p]?.attr === 'dimmer' && !chans[p].fine).map((p) => ({ addr: chans[p].addr, fine: null, caps: chans[p].caps })),
      }))
    : blinder.heads;
  // Nombre de cellules d'une barre : ses têtes si elle en a, sinon déduit du nom (« 8x… »), 8 par
  // défaut. Barre fixe d'une seule couleur : 3 cônes suffisent à dessiner la nappe de lumière.
  const cells = type === 'bar'
    ? heads.length || (fixedBar ? 3 : 0) || Math.min(24, Math.max(2, +(/(\d+)\s*[x×]/i.exec(`${f.model} ${f.name}`)?.[1] ?? 8)))
    : blinder.eyes || 1;
  return {
    id: f.id,
    name: f.name,
    type,
    moving,
    panMax: f.panMax ?? 540,
    tiltMax: f.tiltMax ?? 270,
    pan,
    tilt,
    // Dimmers et couleurs « généraux » : hors des têtes.
    dimmers: coarse('dimmer').filter((d) => !inHead.has(d.addr - startOf(f))),
    mix: blinder.heads.length ? [] : heads.length ? mix.filter((m) => !inHead.has(m.addr - startOf(f))) : mix,
    heads,
    panRange: f.panRange,
    tiltRange: f.tiltRange,
    wheel: one('colorWheel'),
    shutter: one('shutter'),
    gobos,
    goboRot: one('goboRotation'),
    prism: one('prism'),
    zoom: one('zoom'),
    focus: one('focus'),
    iris: one('iris'),
    frost: one('frost'),
    defBeam: fixedBar ? 30 : defs[type][0],
    defLumens: fixedBar ? 1500 : defs[type][1],
    cells,
    // Barre fixe : 1 m (longueur courante). À faisceaux : ≈ 10 cm par cellule.
    // Blinder : ≈ 20 cm par optique.
    length: type === 'blinder' ? cells * 0.2 + 0.03 : fixedBar ? 1 : Math.max(0.4, cells * 0.0985),
  };
}

/** État à rendre pour une image : ce que « fait » physiquement le projecteur à cet instant. */
export interface VisualState {
  /** 0..1, strobe compris. */
  intensity: number;
  /** Couleur normalisée (composante max = 1), linéaire. */
  color: [number, number, number];
  /** Angles (°) par rapport au centre. */
  pan: number;
  tilt: number;
  /** Images de gobo superposées (chemins /gobos/…), angle de l'image en degrés. */
  gobos: string[];
  goboAngle: number;
  /** Nombre de facettes du prisme (0 : pas de prisme) et angle de rotation (°). */
  prism: number;
  prismAngle: number;
  /** Multiplicateur d'angle (zoom, iris) et flou (0..1 : focus, frost). */
  angleMul: number;
  blur: number;
  /** Fixtures à têtes : intensité et couleur de chaque cellule (sinon absent). */
  cells?: { intensity: number; color: [number, number, number] }[];
}

/** Couleur additive (non normalisée) d'une liste de canaux de mélange. */
function mixColor(f: Uint8Array, mix: { attr: Attr; addr: number }[]): [number, number, number] {
  let rgb: [number, number, number] = [0, 0, 0];
  for (const m of mix) {
    const k = f[m.addr] / 255;
    const c = MIX[m.attr]!;
    rgb = [rgb[0] + c[0] * k, rgb[1] + c[1] * k, rgb[2] + c[2] * k];
  }
  return rgb;
}

// Outils de lecture : plage active pour une valeur, avancement dans la plage (0..1), valeur 8 bits,
// valeur 16 bits normalisée (grossier × 256 + fin) si un canal fin existe.
const lc = (s: string) => s.toLowerCase();
const capAt = (caps: Capability[], v: number) => caps.find((c) => v >= c.min && v <= c.max);
const progress = (c: Capability, v: number) => (c.max > c.min ? (v - c.min) / (c.max - c.min) : 0);
const val8 = (f: Uint8Array, c: Ch) => f[c.addr];
const val16 = (f: Uint8Array, c: Ch) => (c.fine !== null ? (f[c.addr] * 256 + f[c.fine]) / 65535 : f[c.addr] / 255);

function hex(c: string): [number, number, number] | null {
  const m = /^#?([0-9a-f]{6})$/i.exec(c.trim());
  if (!m) return null;
  const n = parseInt(m[1], 16);
  // sRGB → linéaire
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255].map((x) => Math.pow(x / 255, 2.2)) as [number, number, number];
}

// Reconnaissance par mots-clés (français / anglais) dans les noms de plages des définitions.
const isAnti = (n: string) => /anti|counter|ccw|inverse/.test(n);
const isRot = (n: string) => /rotat|rot\b|tourn|spin|scroll|défil|defil/.test(n);
const isShake = (n: string) => /secou|shak|vibr/.test(n);

/** Vitesse en tours / s d'une plage de rotation (« lent → rapide » ou l'inverse). */
function rotSpeed(c: Capability, v: number, max = 1.2): number {
  const n = lc(c.name);
  let p = progress(c, v);
  if (/rapide\s*(→|->|-|à|a)\s*lent|fast\s*(→|->|-|to)\s*slow/.test(n)) p = 1 - p;
  return (0.05 + p * max) * (isAnti(n) ? -1 : 1);
}

/** Images (avec gobo) d'un canal, dans l'ordre. */
function goboImages(caps: Capability[]): Capability[] {
  return caps.filter((c) => c.image && !/ouvert|open/.test(lc(c.name)));
}

/** Filtre de la roue de couleurs (multiplicatif) : couleur de la plage, ou roue qui défile à l'instant t. */
function wheelColor(caps: Capability[], v: number, t: number): [number, number, number] {
  const c = capAt(caps, v);
  if (!c) return [1, 1, 1];
  const colored = caps.filter((k) => k.color && hex(k.color));
  if (c.color && hex(c.color)) return hex(c.color)!;
  if (isRot(lc(c.name)) && colored.length) {
    const s = rotSpeed(c, v, 1.5) * colored.length;
    const i = Math.floor(((t * s) % colored.length + colored.length) % colored.length);
    return hex(colored[i].color!)!;
  }
  // Demi-couleur ou sans couleur : la couleur précédente sur la roue.
  const prev = [...colored].reverse().find((k) => k.max < c.min);
  return prev ? hex(prev.color!)! : [1, 1, 1];
}

/** Calcule l'état visuel à l'instant t (secondes). */
export function visualState(info: FixtureInfo, f: Uint8Array, t: number): VisualState {
  // Intensité : produit des dimmers (général × dimmer de la source).
  let intensity = info.type === 'smoke' ? 0 : 1;
  for (const d of info.dimmers) intensity *= val16(f, d);

  // Couleur : mélange additif, CMY soustractif ou roue.
  let rgb: [number, number, number] = [0, 0, 0];
  if (info.heads.length) {
    // Fixture à têtes : la couleur d'ensemble est la moyenne des cellules (pour l'éclairage).
    const all = info.heads.map((h) => mixColor(f, h.mix));
    rgb = [0, 1, 2].map((j) => all.reduce((s, c) => s + c[j], 0) / all.length) as [number, number, number];
  } else if (info.mix.length) {
    rgb = mixColor(f, info.mix);
  } else {
    rgb = [1, 0.95, 0.86]; // lampe blanche
  }
  if (info.wheel) {
    const w = wheelColor(info.wheel.caps, val8(f, info.wheel), t);
    rgb = info.mix.length ? rgb : [rgb[0] * w[0], rgb[1] * w[1], rgb[2] * w[2]];
  }
  // On sépare teinte (couleur normalisée, max = 1) et niveau : le niveau des émetteurs entre dans
  // l'intensité, la teinte va à la couleur de la lumière.
  const peak = Math.max(rgb[0], rgb[1], rgb[2]);
  if (info.mix.length || info.heads.length) {
    if (!info.dimmers.length) intensity = Math.min(1, peak); // sans dimmer : l'intensité vient des couleurs
    else intensity *= Math.min(1, peak);
  }
  const color: [number, number, number] = peak > 0 ? [rgb[0] / peak, rgb[1] / peak, rgb[2] / peak] : [1, 1, 1];

  // Strobe / obturateur (facteur 0 ou 1, appliqué à l'ensemble et à chaque cellule).
  let shut = 1;
  if (info.shutter) {
    const v = val8(f, info.shutter);
    const c = capAt(info.shutter.caps, v);
    const n = c ? lc(c.name) : '';
    // « Pas de strobe », « Sans strobe », « Strobe off », « Ouvert » : obturateur ouvert.
    const open = /pas de|sans|\bno\b|aucun|\boff\b|ouvert|\bopen\b/.test(n);
    if (c && !open && /strob|flash/.test(n)) {
      const hz = /(\d+(?:[.,]\d+)?)\s*-\s*(\d+(?:[.,]\d+)?)\s*hz/.exec(n);
      const [a, b] = hz ? [parseFloat(hz[1].replace(',', '.')), parseFloat(hz[2].replace(',', '.'))] : [1, 18];
      const rate = Math.max(0.5, a + (b - a) * progress(c, v));
      const random = /random|aléa|alea/.test(n);
      // Éclair = premier quart de chaque période ; en aléatoire, phase pseudo-aléatoire par période
      // (hachage classique sin × grand nombre).
      const phase = random ? Math.sin(Math.floor(t * rate) * 12.9898) * 43758.5 % 1 : (t * rate) % 1;
      shut = Math.abs(phase) < 0.25 ? 1 : 0;
    } else if (c && !open && /ferm|clos|blackout|noir/.test(n)) {
      shut = 0;
    }
  }
  intensity *= shut;

  // Pan / tilt (degrés depuis le centre).
  const pan = info.pan ? (val16(f, info.pan) - 0.5) * info.panMax : 0;
  const tilt = info.tilt ? (val16(f, info.tilt) - 0.5) * info.tiltMax : 0;

  // Gobos (plusieurs roues superposées), défilement de roue, secousse.
  const gobos: string[] = [];
  let goboAngle = 0;
  for (const g of info.gobos) {
    const v = val8(f, g);
    const c = capAt(g.caps, v);
    if (!c) continue;
    const n = lc(c.name);
    const imgs = goboImages(g.caps);
    if (c.image) {
      if (!/ouvert|open/.test(n)) gobos.push(c.image);
    } else if (isShake(n) && imgs.length) {
      // « Gobo 3 secoué » : même numéro que la plage avec image.
      const num = /(\d+)/.exec(n)?.[1];
      const img = imgs.find((k) => num && new RegExp(`\\b${num}\\b`).test(k.name)) ?? imgs[0];
      gobos.push(img.image!);
      goboAngle += Math.sin(t * 14) * 12;
    } else if (isRot(n) && imgs.length) {
      const s = rotSpeed(c, v, 2) * imgs.length;
      const i = Math.floor(((t * s) % imgs.length + imgs.length) % imgs.length);
      gobos.push(imgs[i].image!);
    }
  }
  if (info.goboRot) {
    const v = val8(f, info.goboRot);
    const c = capAt(info.goboRot.caps, v);
    if (c) {
      const n = lc(c.name);
      if (/index|position|angle/.test(n)) goboAngle += progress(c, v) * (/(\d+)\s*°/.exec(n) ? +/(\d+)\s*°/.exec(n)![1] : 360);
      else if (isRot(n) || isAnti(n)) goboAngle += (t * rotSpeed(c, v, 1.5) * 360) % 360;
    } else if (v > 4) {
      goboAngle += (t * (v / 255) * 1.5 * 360) % 360;
    }
  }

  // Prisme.
  let prism = 0;
  let prismAngle = 0;
  if (info.prism) {
    const v = val8(f, info.prism);
    const c = capAt(info.prism.caps, v);
    const n = c ? lc(c.name) : v > 10 ? 'prism' : '';
    if (n && !/sans|\bno\b|without|ouvert|open|\boff\b|aucun/.test(n) && (/prism|facet/.test(n) || !c)) {
      const digits = (s: string) => {
        const m = /(\d+)\s*(facet|face|-?\s*prism|x\b)/.exec(s) ?? /\b([2-9]|1[0-6])\b/.exec(s);
        return m ? +m[1] : 0;
      };
      prism = digits(n) || Math.max(0, ...info.prism.caps.map((k) => digits(lc(k.name)))) || 3;
      if (isRot(n) && c) prismAngle = (t * rotSpeed(c, v, 0.8) * 360) % 360;
    }
  }

  // Zoom, iris, focus, frost (approximations : zoom ×0,55 à ×1,85, iris ferme jusqu'à 25 % de
  // l'angle ; focus loin de sa valeur nette et frost floutent le motif).
  let angleMul = 1;
  if (info.zoom) angleMul *= 0.55 + (val8(f, info.zoom) / 255) * 1.3;
  if (info.iris) angleMul *= 1 - (val8(f, info.iris) / 255) * 0.75;
  let blur = 0;
  if (info.focus) blur = Math.max(blur, Math.abs(val8(f, info.focus) / 255 - 0.15) * 0.6);
  if (info.frost) blur = Math.max(blur, val8(f, info.frost) / 255);

  // Cellules : dimmer général × strobe (déjà dans `master`) × couleur et dimmer propres à la tête.
  let cells: VisualState['cells'];
  if (info.heads.length) {
    let master = shut;
    for (const d of info.dimmers) master *= val16(f, d);
    cells = info.heads.map((h) => {
      const c = mixColor(f, h.mix);
      const pk = Math.max(c[0], c[1], c[2]);
      let k = master * Math.min(1, pk);
      for (const d of h.dimmers) k *= val8(f, d) / 255;
      return { intensity: Math.max(0, Math.min(1, k)), color: pk > 0 ? [c[0] / pk, c[1] / pk, c[2] / pk] : [1, 1, 1] };
    });
  }

  return { intensity: Math.max(0, Math.min(1, intensity)), color, pan, tilt, gobos, goboAngle, prism, prismAngle, angleMul, blur, cells };
}
