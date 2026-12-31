/** Application Android (WebView de packaging/android) : ni USB, ni MIDI, ni télécommande, ni assistant IA. */
export const android = navigator.userAgent.includes('LumiDMXAndroid');
/** Appareil où tourne LumiDMX, dans les textes de l'interface. */
export const thisDevice = android ? 'cette tablette' : 'ce PC';
