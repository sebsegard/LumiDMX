// Vue 3D affichée ou non sur ce poste (onglet Projet → Affichage). Comme les réglages du visualiseur,
// ce choix reste dans le navigateur : un PC de live modeste peut s'en passer, la tablette la garder.
const KEY = 'lumidmx.3d';

export const view3d = $state({ on: localStorage.getItem(KEY) !== 'off' });

export function setView3d(on: boolean) {
  view3d.on = on;
  localStorage.setItem(KEY, on ? 'on' : 'off');
}
