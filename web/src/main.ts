// Point d'entrée de l'interface web (servie par le moteur Rust) : monte App.svelte dans #app.
import { mount } from 'svelte';
import App from './App.svelte';
import './app.css';
import { android } from './lib/platform';

mount(App, { target: document.getElementById('app')! });

// Application installable (télécommande) : le service worker n'existe qu'en HTTPS (ou sur localhost).
if (!android && 'serviceWorker' in navigator && window.isSecureContext) {
  navigator.serviceWorker.register('/sw.js').catch(() => {});
}
