// Lecture des valeurs du programmer pour une fixture, ou à défaut de celles de la scène en cours.
// Le programmer (dmx.programmer) stocke, par fixture, une valeur par POSITION de
// canal dans son mode (null = canal non touché). Ces aides retrouvent la position
// d'un attribut (dimmer, pan…) pour lire la valeur correspondante.
import { dmx, startOf, type Attr, type ChannelView, type FixtureView } from './dmx.svelte';

/** Position (0..) du canal ayant cet attribut dans le mode de la fixture, −1 si absent. */
export function pos(f: FixtureView, attr: Attr, fine = false): number {
  return f.channels.findIndex((c) => c.attr === attr && c.fine === fine);
}

/** La fixture possède-t-elle un canal (grossier) de cet attribut ? */
export function has(f: FixtureView, attr: Attr): boolean {
  return pos(f, attr) >= 0;
}

/** Valeur du programmer à une position de canal (null = non touchée). */
export function prog(f: FixtureView, p: number): number | null {
  return dmx.programmer[f.id]?.[p] ?? null;
}

/** Valeur à une position de canal : celle du programmer, sinon celle de la scène en cours. */
export function shown(f: FixtureView, p: number): number {
  return prog(f, p) ?? dmx.base[startOf(f) + p] ?? 0;
}

/** Un de ces attributs est montré d'après un playback en cours, sans être réglé dans le programmer. */
export function fromScene(f: FixtureView, attrs: Attr[]): boolean {
  if (!Object.values(dmx.pb).some((s) => s.on)) return false;
  const ps = attrs.map((a) => pos(f, a)).filter((p) => p >= 0);
  return ps.length > 0 && ps.every((p) => prog(f, p) === null);
}

/** Valeur 8 bits (programmer, sinon scène en cours). */
export function value(f: FixtureView, attr: Attr): number {
  const p = pos(f, attr);
  return p < 0 ? 0 : shown(f, p);
}

/** Valeur normalisée 0..1 sur 16 bits si un canal fin existe. */
export function value16(f: FixtureView, attr: Attr): number {
  const coarse = value(f, attr);
  const pf = pos(f, attr, true);
  const fine = pf < 0 ? 0 : shown(f, pf);
  return (coarse * 256 + fine) / 65535;
}

/** Couleur approximative de la fixture d'après le programmer ou la scène (aperçu des tuiles). */
export function previewColor(f: FixtureView): string | null {
  const dim = has(f, 'dimmer') ? value(f, 'dimmer') / 255 : 1;
  let r = 0, g = 0, b = 0, lit = false;
  if (has(f, 'red') || has(f, 'white')) {
    const w = value(f, 'white');
    r = Math.min(255, value(f, 'red') + w);
    g = Math.min(255, value(f, 'green') + w);
    b = Math.min(255, value(f, 'blue') + w);
    lit = r + g + b > 0;
  } else {
    const p = pos(f, 'colorWheel');
    const cap = p >= 0 ? capAt(f.channels[p], shown(f, p)) : undefined;
    if (cap?.color) {
      [r, g, b] = [1, 3, 5].map((i) => parseInt(cap.color!.slice(i, i + 2), 16));
      lit = true;
    } else if (has(f, 'dimmer')) {
      [r, g, b] = [255, 240, 220]; // projecteur blanc sans couleur : blanc chaud
      lit = true;
    }
  }
  if (!lit || dim === 0) return null;
  return `rgba(${r}, ${g}, ${b}, ${0.25 + 0.75 * dim})`;
}

/** Plage nommée (capability) du canal contenant la valeur v. */
export function capAt(c: ChannelView, v: number) {
  return c.caps.find((k) => v >= k.min && v <= k.max);
}

/** Attributs gérés par les panneaux dédiés (intensité, couleur, position). */
export const DEDICATED = new Set<Attr>([
  'dimmer', 'red', 'green', 'blue', 'white', 'cyan', 'magenta', 'yellow', 'pan', 'tilt', 'nothing',
]);

/** Libellés français des attributs, pour l'affichage. */
export const ATTR_LABEL: Partial<Record<Attr, string>> = {
  dimmer: 'Intensité', red: 'Rouge', green: 'Vert', blue: 'Bleu', white: 'Blanc',
  warmWhite: 'Blanc chaud', coldWhite: 'Blanc froid', amber: 'Ambre', uv: 'UV', lime: 'Lime',
  indigo: 'Indigo', cyan: 'Cyan', magenta: 'Magenta', yellow: 'Jaune', pan: 'Pan', tilt: 'Tilt',
  panTiltSpeed: 'Vitesse P/T', colorWheel: 'Roue couleurs', gobo: 'Gobo', goboRotation: 'Rot. gobo',
  shutter: 'Shutter', prism: 'Prisme', zoom: 'Zoom', focus: 'Focus', iris: 'Iris', frost: 'Frost',
  speed: 'Vitesse', effect: 'Effet', maintenance: 'Maintenance', nothing: '—', generic: 'Autre',
};
