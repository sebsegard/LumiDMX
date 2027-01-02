// Aides pour scènes, chasers et playbacks.
// Partagées entre plusieurs vues (Programmer, Scènes, Live, télécommande) ;
// elles lisent `dmx` et envoient les commandes correspondantes au moteur.
import { dmx, cmd, type Chaser, type FixtureView, type SceneSummary, type Target } from './dmx.svelte';
import { beatLabel } from './fxshapes';

/** Nombre de pages de playbacks de la vue Live (slot absolu = page × perPage() + index). */
export const PAGES = 8;
/** Emplacements par page selon la disposition Live (lignes × colonnes). */
export const perPage = () => dmx.live.rows * dmx.live.cols;

/** Libellés des modes de chaser. */
export const MODE_LABEL = {
  loop: 'Boucle',
  pingPong: 'Aller-retour',
  random: 'Aléatoire',
  once: 'Une fois',
} as const;

/** Projecteurs du patch : sans les machines à fumée, que rien dans l'éclairage ne pilote. */
export const lights = (): FixtureView[] => dmx.patch.filter((f) => !f.claimed?.length || f.claimed.length < f.channels.length);

/** Durée d'un pas de chaser : « ½ temps » ou « 400 ms ». */
export const stepLabel = (c: Chaser): string => (c.beats ? `${beatLabel(c.beats)} temps` : `${c.holdMs + c.fadeMs} ms`);

/** Chasers allumés par les playbacks, avec leur pas en cours. */
export function playingChasers(): { chaser: Chaser; step: number }[] {
  return dmx.playbacks.flatMap((p) => {
    const st = dmx.pb[p.slot];
    const chaser = p.target.kind === 'chaser' && st?.on ? dmx.chasers.find((c) => c.id === p.target.id) : undefined;
    return chaser ? [{ chaser, step: st.step }] : [];
  });
}

/** Nom de la scène, du chaser ou de la liste de cues visé (« ? » s'il a été supprimé). */
export function targetName(t: Target): string {
  if (t.kind === 'scene') return dmx.scenes.find((s) => s.id === t.id)?.name ?? '?';
  if (t.kind === 'cueList') return dmx.cuelists.find((c) => c.id === t.id)?.name ?? '?';
  return dmx.chasers.find((c) => c.id === t.id)?.name ?? '?';
}

/** Cue courante d'un playback de liste : « 3/12 · Refrain » (null si ce n'est pas une liste). */
export function cueLabel(t: Target, step: number | undefined, on: boolean): string | null {
  if (t.kind !== 'cueList') return null;
  const l = dmx.cuelists.find((c) => c.id === t.id);
  if (!l) return null;
  if (!on) return `${l.cues.length} cues · GO pour démarrer`;
  const c = l.cues[step ?? 0];
  return c ? `${(step ?? 0) + 1}/${l.cues.length} · ${c.name ?? sceneName(c.scene)}` : null;
}

export function sceneName(id: number): string {
  return dmx.scenes.find((s) => s.id === id)?.name ?? '?';
}

/** Affecte au premier emplacement libre ; renvoie l'emplacement ou null si tout est pris. */
export function assignToFreeSlot(target: Target): number | null {
  const used = new Set(dmx.playbacks.map((p) => p.slot));
  for (let s = 0; s < perPage() * PAGES; s++) {
    if (!used.has(s)) {
      cmd({ t: 'playbackAssign', slot: s, target, fade_in_ms: null, fade_out_ms: null, button: null });
      return s;
    }
  }
  return null;
}

/** Groupe entièrement compris dans la sélection (plusieurs groupes peuvent l'être en même temps). */
export function groupActive(ids: number[]): boolean {
  return ids.length > 0 && ids.every((i) => dmx.selection.includes(i));
}

/** Ajoute le groupe à la sélection, ou le retire s'il y est déjà (les autres groupes restent). */
export function toggleGroup(ids: number[]) {
  const sel = groupActive(ids) ? dmx.selection.filter((i) => !ids.includes(i)) : [...dmx.selection, ...ids.filter((i) => !dmx.selection.includes(i))];
  cmd({ t: 'select', ids: sel });
}

/** Effets live allumés (pouvant être inclus dans une scène). */
export function fxOnCount(): number {
  return dmx.fx.filter((e) => e.on).length;
}

/** Demande s'il faut inclure les effets allumés (true / false), ou null si annulé. */
export function askWithFx(): boolean | null {
  const n = fxOnCount();
  if (n === 0) return false;
  if (programmerEmpty()) return confirm(`Le programmer est vide : enregistrer les ${n} effet(s) allumé(s) dans la scène ?`) ? true : null;
  return confirm(`Inclure aussi les ${n} effet(s) allumé(s) dans la scène ?\n(OK = oui, Annuler = valeurs du programmer seules)`);
}

/** Enregistre le programmer (et éventuellement les effets allumés) dans une nouvelle scène. */
export function recordScene(folder: string | null = null) {
  const withFx = askWithFx();
  if (withFx === null) return;
  const name = prompt(`Nom de la nouvelle scène${folder ? ` (dans « ${folder} »)` : ''} :`, `Scène ${dmx.scenes.length + 1}`)?.trim();
  if (name) cmd({ t: 'sceneRecord', id: null, name, folder, with_fx: withFx });
}

/** Scènes allumées par les playbacks (scène directe, ou cue en cours) ; les chasers n'y sont pas. */
export function playingScenes(): SceneSummary[] {
  const ids = new Set<number>();
  for (const p of dmx.playbacks) {
    const st = dmx.pb[p.slot];
    if (!st?.on) continue;
    if (p.target.kind === 'scene') ids.add(p.target.id);
    if (p.target.kind === 'cueList') {
      const cue = dmx.cuelists.find((l) => l.id === p.target.id)?.cues[st.step];
      if (cue) ids.add(cue.scene);
    }
  }
  return dmx.scenes.filter((s) => ids.has(s.id));
}

/** Enregistre ce qui joue maintenant dans la scène en cours (après confirmation). */
export function captureScene(s: SceneSummary) {
  const msg =
    `Mettre à jour « ${s.name} » avec ce qui joue maintenant ?\n\n` +
    'Le programmer, les dimmers de groupe, les réglages FX et les effets live allumés entrent dans la scène, puis sont relâchés.';
  if (confirm(msg)) cmd({ t: 'sceneCapture', scene: s.id, name: null, folder: null });
}

/** Enregistre ce qui joue maintenant dans une nouvelle scène ; la scène en cours reste intacte. */
export function captureCopy(s: SceneSummary, folder: string | null = null) {
  const name = prompt('Nom de la nouvelle scène :', `${s.name} (copie)`)?.trim();
  if (name) cmd({ t: 'sceneCapture', scene: s.id, name, folder: folder ?? s.folder });
}

/** Aucune valeur posée dans le programmer. */
export function programmerEmpty(): boolean {
  return !Object.values(dmx.programmer).some((v) => v.some((x) => x !== null));
}

/** Rien à enregistrer : ni valeurs dans le programmer, ni effet allumé. */
export function nothingToRecord(): boolean {
  return programmerEmpty() && fxOnCount() === 0;
}