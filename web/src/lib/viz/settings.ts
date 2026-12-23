// Réglages d'affichage du visualiseur (propres à ce poste, gardés dans le navigateur).
// Ils ne font pas partie du show : chaque écran (PC, tablette) garde ses propres choix dans
// localStorage. La fumée, elle, appartient au plateau (Stage.haze) et vient du moteur.
import type { ViewPreset, Quality } from './Stage3D';

export interface ViewSettings {
  exposure: number;
  bloom: number;
  workLight: boolean;
  shadows: boolean;
  quality: Quality;
}

const KEY = 'lumidmx.viz';
/** Tablette, téléphone : qualité basse par défaut ; PC : haute. Choix gardé par appareil. */
const touch = typeof matchMedia !== 'undefined' && matchMedia('(pointer: coarse)').matches;
const DEFAULTS: ViewSettings = { exposure: 1, bloom: 0.6, workLight: false, shadows: true, quality: touch ? 'low' : 'high' };

export const QUALITIES: [Quality, string][] = [
  ['high', 'Haute'],
  ['medium', 'Moyenne'],
  ['low', 'Basse'],
];

export function loadViewSettings(): ViewSettings {
  try {
    return { ...DEFAULTS, ...JSON.parse(localStorage.getItem(KEY) ?? '{}') };
  } catch {
    return { ...DEFAULTS };
  }
}

export function saveViewSettings(s: ViewSettings) {
  localStorage.setItem(KEY, JSON.stringify(s));
}

export const VIEWS: [ViewPreset, string][] = [
  ['public', 'Public'],
  ['face', 'Face'],
  ['cote', 'Côté'],
  ['scene', 'Depuis la scène'],
  ['dessus', 'Dessus'],
];
