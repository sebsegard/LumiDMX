// Raccourcis clavier : écoute globale, apprentissage d'une touche.
// Les affectations touche → action (dmx.keyMaps) sont stockées dans le projet,
// côté moteur. L'interface envoie seulement `keyPress` (appui / relâchement) et
// c'est le moteur qui exécute l'action : le relâchement permet les flashs.
import { dmx, cmd } from './dmx.svelte';

/** Nom de touche normalisé (identique à l'apprentissage et à l'usage). */
export function keyName(e: KeyboardEvent): string {
  if (e.key === ' ') return 'Espace';
  return e.key.length === 1 ? e.key.toUpperCase() : e.key;
}

function editable(t: EventTarget | null): boolean {
  const el = t as HTMLElement | null;
  if (!el) return false;
  return el.isContentEditable || ['INPUT', 'SELECT', 'TEXTAREA'].includes(el.tagName);
}

/** Les raccourcis ignorent les combinaisons avec Ctrl / Alt / Cmd (Ctrl+S…) et la saisie dans les champs. */
function usable(e: KeyboardEvent): boolean {
  if (e.ctrlKey || e.metaKey || e.altKey) return false;
  // Échap ne sert à rien dans un curseur ou une case : le raccourci (Reset…) passe quand même.
  const el = e.target as HTMLInputElement | null;
  if (e.key === 'Escape' && el?.tagName === 'INPUT' && ['range', 'checkbox', 'radio'].includes(el.type)) return true;
  return !editable(e.target);
}

/** Appui (branché sur window par App) : apprentissage en cours, ou envoi au moteur si la touche est affectée. */
export function onKeyDown(e: KeyboardEvent) {
  if (!usable(e) || e.repeat) return; // la répétition auto ne doit pas re-déclencher
  const key = keyName(e);
  if (dmx.keyLearn) {
    e.preventDefault();
    // Toute touche s'affecte, Échap comprise : l'écoute s'annule par le bouton « Annuler ».
    cmd({ t: 'keyMapAdd', key, action: dmx.keyLearn });
    dmx.keyLearn = null;
    return;
  }
  if (dmx.keyMaps.some((k) => k.key === key)) {
    e.preventDefault();
    cmd({ t: 'keyPress', key, down: true });
  }
}

/** Relâchement : fin des actions « flash » maintenues. */
export function onKeyUp(e: KeyboardEvent) {
  if (!usable(e) || dmx.keyLearn) return;
  const key = keyName(e);
  if (dmx.keyMaps.some((k) => k.key === key)) {
    e.preventDefault();
    cmd({ t: 'keyPress', key, down: false });
  }
}
