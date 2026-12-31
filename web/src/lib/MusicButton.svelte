<script lang="ts">
  // Tempo donné par la musique (« Son en direct », dmx.sound.config.follow). Taper TAP ou régler le
  // BPM reprend la main ; ce bouton la rend à la musique. Grisé si « Son en direct » est arrêté :
  // il mène alors à son réglage (onglet MIDI), ou ne fait rien sur la télécommande.
  import { dmx, cmd } from './dmx.svelte';

  let { remote = false }: { remote?: boolean } = $props();
  let on = $derived(dmx.sound.config.enabled);
  let follow = $derived(on && dmx.sound.config.follow);
  let title = $derived(
    !on
      ? `« Son en direct » est arrêté${remote ? '' : " : cliquer pour l'activer (onglet MIDI)"}`
      : follow
        ? dmx.soundStatus.bpm
          ? `Le tempo suit la musique (${dmx.soundStatus.bpm.toFixed(1)} BPM)`
          : 'Le tempo suivra la musique dès qu’elle sera reconnue'
        : 'Suivre le tempo de la musique'
  );
  function click() {
    if (on) cmd({ t: 'soundSet', config: { ...dmx.sound.config, follow: true } });
    else if (!remote) location.hash = '#midi';
  }
</script>

<button class={['music', { sel: follow, off: !on, wait: follow && !dmx.soundStatus.bpm }]} {title} aria-label="Tempo de la musique" aria-pressed={follow} disabled={remote && !on} onclick={click}>♫</button>

<style>
  .music {
    font-size: 16px;
    line-height: 1;
  }
  .sel {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
  }
  .wait {
    opacity: 0.65;
  }
  .off {
    color: var(--muted);
    opacity: 0.45;
  }
</style>
