// Formes 3D de l'utilisateur (data/shapes/ côté moteur) : registre partagé entre la connexion
// (dmx.svelte.ts le remplit) et la vue 3D (objects.ts s'en sert, Stage3D se redessine).
// Sans dépendance à Three.js : ce module est chargé avec toute l'interface.
import type { Vec3 } from '../dmx.svelte';

/** Pièce d'une recette ; `pos` = centre de la pièce, depuis le centre de la base de la forme. */
export interface ShapePart {
  form: 'box' | 'cylinder' | 'cone' | 'sphere' | 'torus' | 'person' | 'seated';
  pos: Vec3;
  size: Vec3;
  rot: Vec3;
  color?: string;
  metal: boolean;
  taper?: number;
}

/** Forme : soit un modèle (`model`, fichier /shapes/<kind>.glb), soit une recette (`parts`). */
export interface UserShape {
  kind: string;
  label: string;
  group: string;
  size: Vec3;
  color?: string;
  parts: ShapePart[];
  model: boolean;
  rev: number;
}

let list: UserShape[] = [];
const listeners = new Set<() => void>();

export const userShape = (kind: string) => list.find((s) => s.kind === kind);

export function setShapes(l: UserShape[]) {
  list = l;
  shapesChanged();
}

/** Prévient les vues 3D (liste modifiée, ou modèle qui vient de finir de charger). */
export function shapesChanged() {
  for (const f of [...listeners]) f();
}

export function onShapes(f: () => void): () => void {
  listeners.add(f);
  return () => listeners.delete(f);
}
