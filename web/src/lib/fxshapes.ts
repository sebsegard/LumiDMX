// Formes d'effets : libellés et aperçus (mêmes formules que le moteur, src/fx.rs).
// Ce fichier ne sert qu'à l'AFFICHAGE (vignettes, médaillons animés) : le calcul
// réel des effets envoyés en DMX est fait par le moteur. Garder les formules
// synchronisées avec src/fx.rs pour que l'aperçu corresponde au rendu.
import type { FxCategory, FxShape } from './dmx.svelte';

const TAU = Math.PI * 2;

/** Catégories d'effets, dans l'ordre d'affichage. */
export const CATEGORIES:{ key: FxCategory; label: string }[] = [
  { key: 'move', label: 'Move' },
  { key: 'beam', label: 'Beam' },
  { key: 'color', label: 'Couleur' },
];

/** Couleur repère de chaque catégorie (onglets, médaillons, cartes d'effets de scène). */
export const CAT_COLOR: Record<FxCategory, string> = {
  move: '#4aa8ff',
  beam: '#ffb020',
  color: '#e05cff',
};

/** Catégorie d'une forme. */
export const categoryOf = (shape: FxShape): FxCategory =>
  (Object.keys(SHAPES) as FxCategory[]).find((c) => SHAPES[c].some((s) => s.shape === shape)) ?? 'beam';

/** Formes proposées par catégorie (libellés français). */
export const SHAPES:Record<FxCategory, { shape: FxShape; label: string }[]> = {
  move: [
    { shape: 'circle', label: 'Cercle' },
    { shape: 'eight', label: 'Huit' },
    { shape: 'panSweep', label: 'Balayage pan' },
    { shape: 'tiltSweep', label: 'Balayage tilt' },
    { shape: 'wave', label: 'Vague' },
    { shape: 'square', label: 'Carré' },
  ],
  beam: [
    { shape: 'pulse', label: 'Pulsation' },
    { shape: 'chase', label: 'Chenillard' },
    { shape: 'ramp', label: 'Rampe' },
    { shape: 'onOff', label: 'On / Off' },
    { shape: 'randomFlash', label: 'Flashs aléatoires' },
    { shape: 'strobe', label: 'Strobe' },
    { shape: 'alternate', label: '1/2' },
  ],
  color: [
    { shape: 'rainbow', label: 'Arc-en-ciel' },
    { shape: 'twoColors', label: '2 couleurs' },
    { shape: 'palette', label: 'Palette' },
    { shape: 'paletteFade', label: 'Palette fondue' },
    { shape: 'randomColor', label: 'Couleurs aléatoires' },
    { shape: 'alternateColors', label: '1/2' },
  ],
};

export const SHAPE_LABEL = Object.fromEntries(
  Object.values(SHAPES).flat().map((s) => [s.shape, s.label]),
) as Record<FxShape, string>;

/** Position (x, y) dans [−1, 1] d'un effet de mouvement à la phase p (0..1 sur un cycle). */
export function moveXY(shape: FxShape, p: number): [number, number] {
  const a = TAU * p;
  switch (shape) {
    case 'circle': return [Math.cos(a), Math.sin(a)];
    case 'eight': return [Math.sin(a), Math.sin(2 * a)];
    case 'panSweep': return [Math.sin(a), 0];
    case 'tiltSweep': return [0, Math.sin(a)];
    case 'wave': return [Math.sin(a), 0.5 * Math.sin(3 * a)];
    case 'square': {
      const q = p * 4, f = (q % 1) * 2 - 1;
      return [[f, -1], [1, f], [-f, 1], [-1, -f]][Math.min(3, Math.floor(q))] as [number, number];
    }
    default: return [0, 0];
  }
}

/**
 * Intensité 0..1 d'un effet beam à la phase p ; i = index de fixture et cycle = numéro
 * de cycle servent de graine pseudo-aléatoire (randomFlash) pour un tirage reproductible.
 */
export function beamW(shape: FxShape, p: number, i = 0, cycle = 0): number {
  switch (shape) {
    case 'pulse': return 0.5 - 0.5 * Math.cos(TAU * p);
    case 'chase': return (1 - p) ** 3;
    case 'ramp': return p;
    case 'onOff': return p < 0.5 ? 1 : 0;
    case 'randomFlash': return ((Math.sin(i * 12.9898 + cycle * 78.233) * 43758.5453) % 1 + 1) % 1 > 0.6 && p < 0.5 ? 1 : 0;
    case 'strobe': return p < 0.2 ? 1 : 0;
    // 1/2 : rangs pairs (appareils 1, 3…) sur la 1re moitié, impairs (2, 4…) sur la 2de.
    case 'alternate': return (i % 2 === 0) === (p < 0.5) ? 1 : 0;
    default: return 1;
  }
}

/** Tracé SVG (viewBox 0 0 100 60) de l'aperçu d'une forme. */
export function previewPath(shape: FxShape, cat: FxCategory): string {
  const pts: string[] = [];
  if (cat === 'move') {
    for (let k = 0; k <= 64; k++) {
      const [x, y] = moveXY(shape, k / 64);
      pts.push(`${(50 + x * 24).toFixed(1)},${(30 - y * 24).toFixed(1)}`);
    }
  } else {
    // Deux cycles d'intensité, avec des « cycles » différents pour l'aléatoire.
    for (let k = 0; k <= 120; k++) {
      const t = k / 60;
      const w = beamW(shape, t % 1, 3, Math.floor(t) + 1);
      pts.push(`${(5 + k * 0.75).toFixed(1)},${(52 - w * 44).toFixed(1)}`);
    }
  }
  return `M${pts.join(' L')}`;
}

/** Durées de cycle proposées, en temps (beats) au tempo courant. */
export const BEATS = [0.25, 0.5, 1, 2, 4, 8, 16, 32];
export const beatLabel = (b: number) => (b === 0.125 ? '⅛' : b === 0.25 ? '¼' : b === 0.5 ? '½' : String(b));

export const COLOR_CHOICES: [string, [number, number, number]][] = [
  ['Rouge', [255, 0, 0]], ['Orange', [255, 110, 0]], ['Jaune', [255, 220, 0]], ['Vert', [0, 255, 0]],
  ['Cyan', [0, 255, 255]], ['Bleu', [0, 0, 255]], ['Violet', [130, 0, 255]], ['Magenta', [255, 0, 255]],
  ['Rose', [255, 70, 140]], ['Blanc', [255, 255, 255]],
];

export const rgbCss = (c: [number, number, number]) => `rgb(${c[0]},${c[1]},${c[2]})`;

/** Nombre d'emplacements d'effets par catégorie (slots de la vue FX). */
export const MAX_PER_CATEGORY = 4;

const DEFAULT_PALETTE: [number, number, number][] = [
  [255, 0, 0], [255, 220, 0], [0, 255, 0], [0, 255, 255], [0, 0, 255], [255, 0, 255],
];

/** Formes qui n'utilisent que les 2 premières couleurs. */
export const usesTwoColors = (shape: FxShape) => shape === 'twoColors' || shape === 'alternateColors';

/** Dégradé CSS d'aperçu d'un effet couleur (avec ses couleurs si on les connaît). */
export function colorPreview(shape: FxShape, colors?: [number, number, number][]): string {
  if (shape === 'rainbow') return 'linear-gradient(90deg, red, yellow, lime, cyan, blue, magenta, red)';
  const list = (colors?.length ? colors : usesTwoColors(shape) ? [[255, 0, 0], [0, 0, 255]] : DEFAULT_PALETTE) as [number, number, number][];
  const two = list.slice(0, 2);
  // 1/2 : quatre bandes (un appareil sur deux), pour le distinguer de « 2 couleurs ».
  const used = shape === 'alternateColors' ? [...two, ...two] : shape === 'twoColors' ? two : list;
  const css = used.map(rgbCss);
  if (css.length === 1) return css[0];
  if (shape === 'paletteFade') return `linear-gradient(90deg, ${css.join(', ')})`;
  const step = 100 / css.length;
  const stops = css.map((c, i) => `${c} ${i * step}% ${(i + 1) * step}%`);
  if (shape === 'randomColor') stops.reverse();
  return `linear-gradient(90deg, ${stops.join(', ')})`;
}
