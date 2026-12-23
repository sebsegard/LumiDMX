<script lang="ts">
  // Bouton Reset du bandeau : arrête tout (playbacks, programmer, effets, boutons rapides,
  // timeline, faders bruts, masters de groupe, blackout) puis joue la scène de départ du projet
  // (onglet Projet). Deux appuis : le premier arme le bouton 3 s (« Confirmer »), le second
  // envoie la commande `reset` ; un clic par mégarde pendant un spectacle ne coupe donc rien.
  // Aussi dans la télécommande (`big` : cible tactile plus grande, vibration à l'appui).
  import { dmx, cmd } from './dmx.svelte';

  let { big = false }: { big?: boolean } = $props();
  let armed = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;

  let startName = $derived.by(() => {
    const t = dmx.startTarget;
    if (!t) return null;
    const list = t.kind === 'scene' ? dmx.scenes : dmx.chasers;
    return list.find((x) => x.id === t.id)?.name ?? null;
  });

  function click() {
    clearTimeout(timer);
    if (armed) {
      armed = false;
      cmd({ t: 'reset' });
      if (big) navigator.vibrate?.([30, 60, 30]);
      return;
    }
    if (big) navigator.vibrate?.(12);
    armed = true;
    timer = setTimeout(() => (armed = false), 3000);
  }
</script>

<button
  class={['reset', { armed, big }]}
  title={`Tout arrêter (playbacks, programmer, effets, boutons rapides, timeline, faders, masters) puis ${startName ? `jouer « ${startName} »` : 'rester au noir'}. Scène de départ : onglet Projet.`}
  onclick={click}
>
  {armed ? 'Confirmer ?' : 'Reset'}
</button>

<style>
  .reset {
    min-width: 9ch;
    white-space: nowrap;
  }
  .reset.big {
    font-weight: 700;
    padding: 9px 14px;
    min-width: 11ch;
  }
  .reset.armed {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
    font-weight: 600;
  }
</style>
