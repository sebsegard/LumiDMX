<script lang="ts">
  // Lancement des playbacks mis en attente (vues Live et Scènes) : allume tout ce qui attend et
  // éteint le reste. Rien ne s'affiche quand la liste d'attente (dmx.armed) est vide.
  import { dmx, cmd } from './dmx.svelte';
  import { targetName } from './shows';

  let names = $derived(dmx.playbacks.filter((p) => dmx.armed.includes(p.slot)).map((p) => targetName(p.target)));
</script>

{#if dmx.armed.length}
  <button class="launch" onclick={() => cmd({ t: 'playbackArmedGo' })} title={`Arrête tout et lance : ${names.join(', ')}`}>
    ▶ Lancer {names.length === 1 ? names[0] : `${names.length} éléments`}
  </button>
  <button onclick={() => cmd({ t: 'playbackArmClear' })} title="Vider l'attente">✕</button>
{/if}

<style>
  .launch {
    margin-left: 8px;
    max-width: 260px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    background: #4aa8ff;
    border-color: #4aa8ff;
    color: #08131f;
    font-weight: 700;
  }
</style>
