/** Application Android (WebView de packaging/android) : ni USB, ni MIDI, ni télécommande, ni assistant IA. */
export const android = navigator.userAgent.includes('LumiDMXAndroid');
/** Appareil où tourne LumiDMX, dans les textes de l'interface. */
export const thisDevice = android ? 'cette tablette' : 'ce PC';

/** Fenêtre 3D (`/?viz`) déjà ouverte depuis cette page. */
let viz: Window | null = null;

/** Ouvre la vue 3D dans sa propre fenêtre (2e écran) ; déjà ouverte, elle revient au premier plan. */
export function openViz() {
  if (viz && !viz.closed) viz.focus();
  else viz = window.open('/?viz', 'lumidmx-viz', 'popup,width=1280,height=760');
}
