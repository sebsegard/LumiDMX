// Actions de projet partagées (onglet Projet, bouton Enregistrer, Ctrl+S).
// Un projet (patch, scènes, chasers, effets, timelines, mappings…) est stocké et
// sérialisé par le moteur ; l'interface ne fait que demander confirmation puis
// envoyer projectSave / projectNew / projectOpen / projectDelete. Le drapeau
// « modifié » (dmx.project.dirty) est tenu par le moteur.
import { dmx, cmd } from './dmx.svelte';

/** Demande confirmation si des modifications ne sont pas enregistrées. */
export function confirmDiscard(action: string): boolean {
  if (!dmx.project.dirty) return true;
  return confirm(`Le projet a des modifications non enregistrées.\n${action} quand même ?`);
}

/** Enregistre le projet ; demande un nom s'il n'en a pas (ou pour « Enregistrer sous »). */
export function saveProject(asNew = false) {
  if (!asNew && dmx.project.name) {
    cmd({ t: 'projectSave', name: null }); // null = sous le nom actuel
    return;
  }
  const name = prompt('Nom du projet ?', dmx.project.name ?? '')?.trim();
  if (!name) return;
  const exists = dmx.projects.some((p) => p.name === name);
  if (exists && name !== dmx.project.name && !confirm(`Le projet « ${name} » existe déjà. L'écraser ?`)) return;
  cmd({ t: 'projectSave', name });
}

/** Nouveau projet vide (après confirmation si modifications en cours). */
export function newProject() {
  if (confirmDiscard('Créer un nouveau projet')) cmd({ t: 'projectNew' });
}

/** Ouvre un projet enregistré : le moteur rediffuse alors tout l'état. */
export function openProject(name: string) {
  if (confirmDiscard(`Ouvrir « ${name} »`)) cmd({ t: 'projectOpen', name });
}

/** Supprime un projet enregistré (après confirmation). */
export function deleteProject(name: string) {
  if (confirm(`Supprimer définitivement le projet « ${name} » ?`)) cmd({ t: 'projectDelete', name });
}

/** Éléments d'un paquet : à l'export (ce qu'il contient) ou à l'import (ce qui a été ajouté). */
export interface Items { fixtures: number; audio: number; gobos: number; shapes: number }

/** « 9 modèles de fixtures, 6 musiques » ; vide s'il n'y a rien. */
export function describe(i: Items): string {
  const n = (k: number, one: string, many: string) => (k ? [`${k} ${k > 1 ? many : one}`] : []);
  return [
    ...n(i.fixtures, 'modèle de fixture', 'modèles de fixtures'),
    ...n(i.audio, 'musique', 'musiques'),
    ...n(i.gobos, 'gobo', 'gobos'),
    ...n(i.shapes, 'forme 3D', 'formes 3D'),
  ].join(', ');
}

/** Ce que contiendra le paquet du projet en cours, et ce qui manque sur ce PC. */
export async function packageContents(): Promise<Items & { bytes: number; missing: string[] }> {
  const r = await fetch('/api/project/contents');
  if (!r.ok) throw new Error(await r.text());
  return r.json();
}

export type ImportResult = { name: string; added: Items; missing: string[] } | { conflicts: string[] };

/** Importe un paquet .lumidmx ou un projet .json par HTTP ; le moteur l'ouvre et diffuse l'état.
    `replace` : réponse de l'utilisateur quand ce PC a des éléments différents (`conflicts`). */
export async function importProject(file: File, replace?: boolean): Promise<ImportResult> {
  const q = new URLSearchParams({ name: file.name });
  if (replace !== undefined) q.set('replace', replace ? '1' : '0');
  const r = await fetch(`/api/project/import?${q}`, { method: 'POST', body: file });
  if (r.status === 409) return { conflicts: await r.json() };
  if (r.status === 413) throw new Error('Fichier trop gros (1 Go maximum)');
  if (!r.ok) throw new Error(await r.text());
  return r.json();
}
