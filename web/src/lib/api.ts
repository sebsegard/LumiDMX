// Appels HTTP (REST) au moteur, pour ce qui ne passe pas par la WebSocket :
// lecture de la bibliothèque de fixtures, édition de définitions, envoi de
// fichiers (gobos, fixtures importées, musiques). Toutes les routes sont sous /api.

import type { Vec3 } from './dmx.svelte';
import type { UserShape } from './viz/shapes';

/** Entrée de la bibliothèque de fixtures (résumé, sans les canaux). */
export interface LibraryEntry {
  key: string;
  manufacturer: string;
  model: string;
  kind: string;
  source: string;
  modes: { name: string; channels: number }[];
}

/** Liste complète de la bibliothèque (pour le patch). */
export async function fetchLibrary(): Promise<LibraryEntry[]> {
  const r = await fetch('/api/library');
  if (!r.ok) throw new Error(`bibliothèque indisponible (${r.status})`);
  return r.json();
}

import type { Attr, Capability } from './dmx.svelte';

// Définition de fixture éditable (FixtureEditor) : canaux nommés + modes
// (un mode = liste ordonnée de noms de canaux).
export interface EditChannel { name: string; attr: Attr; fine: boolean; default: number; caps: Capability[] }
export interface EditMode { name: string; channels: string[] }
export interface EditDef {
  manufacturer: string; model: string; kind: string;
  panMax: number | null; tiltMax: number | null;
  channels: EditChannel[]; modes: EditMode[];
}

/** Définition complète d'une fixture de la bibliothèque, pour l'éditer. */
export async function fetchDef(key: string): Promise<EditDef> {
  const r = await fetch(`/api/library/def?key=${encodeURIComponent(key)}`);
  if (!r.ok) throw new Error(await r.text());
  return r.json();
}

/** Enregistre une définition (bibliothèque utilisateur) ; renvoie sa clé. */
export async function saveDef(def: EditDef): Promise<string> {
  const r = await fetch('/api/library/save', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(def),
  });
  const text = await r.text();
  if (!r.ok) throw new Error(text);
  return JSON.parse(text).key;
}

/** Chemins des images de gobos disponibles (liste vide en cas d'erreur). */
export async function fetchGobos(): Promise<string[]> {
  const r = await fetch('/api/gobos');
  return r.ok ? r.json() : [];
}

/** Envoie une image de gobo ; renvoie son chemin côté moteur. */
export async function uploadGobo(file: File): Promise<string> {
  const r = await fetch(`/api/gobos/upload?name=${encodeURIComponent(file.name)}`, { method: 'POST', body: file });
  const text = await r.text();
  if (!r.ok) throw new Error(text);
  return JSON.parse(text).path;
}

/** Importe un fichier de fixture externe dans la bibliothèque ; renvoie sa clé. */
export async function importFixture(file: File): Promise<string> {
  const r = await fetch(`/api/library/import?name=${encodeURIComponent(file.name)}`, {
    method: 'POST',
    body: file,
  });
  const text = await r.text();
  if (!r.ok) throw new Error(text);
  return JSON.parse(text).key;
}

/** Envoie une musique (mp3…) au moteur ; renvoie le nom de fichier enregistré. */
export async function uploadAudio(file: File): Promise<string> {
  const r = await fetch(`/api/audio/upload?name=${encodeURIComponent(file.name)}`, { method: 'POST', body: file });
  const text = await r.text();
  if (!r.ok) throw new Error(text || `envoi impossible (${r.status})`);
  return JSON.parse(text).name;
}

/** Importe une forme 3D (.glb avec nom et dimensions, ou .json complet). */
export async function importShape(file: File, q: { label: string; group?: string; size?: Vec3; replace: boolean }): Promise<UserShape> {
  const p = new URLSearchParams({ label: q.label, group: q.group ?? '', replace: q.replace ? '1' : '0' });
  q.size?.forEach((x, i) => p.set('whd'[i], String(x)));
  const r = await fetch(`/api/shapes?${p}`, { method: 'POST', body: file });
  const text = await r.text();
  if (!r.ok) throw new Error(text || `envoi impossible (${r.status})`);
  return JSON.parse(text);
}

/** Supprime une forme 3D de l'utilisateur. */
export async function removeShape(kind: string) {
  const r = await fetch(`/api/shapes?kind=${encodeURIComponent(kind)}`, { method: 'DELETE' });
  if (!r.ok) throw new Error(await r.text());
}
