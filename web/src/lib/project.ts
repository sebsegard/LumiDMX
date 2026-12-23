// Actions de projet partagées (onglet Projet, bouton Enregistrer, Ctrl+S).
// Un projet (patch, scènes, chasers, effets, timelines, mappings…) est stocké et
// sérialisé par le moteur ; l'interface ne fait que demander confirmation puis
// envoyer projectSave / projectNew / projectOpen / projectDelete. Le drapeau
// « modifié » (dmx.project.dirty) est tenu par le moteur.
import { dmx, cmd, showError } from './dmx.svelte';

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

/** Importe un fichier projet par HTTP (trop gros pour la WebSocket) ; le moteur l'ouvre et diffuse l'état. */
export async function importProject(file: File): Promise<void> {
  if (!confirmDiscard(`Importer « ${file.name} »`)) return;
  const r = await fetch(`/api/project/import?name=${encodeURIComponent(file.name)}`, { method: 'POST', body: file });
  if (!r.ok) showError(await r.text());
}
