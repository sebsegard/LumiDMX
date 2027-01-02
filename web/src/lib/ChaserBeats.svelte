<script lang="ts">
  // Durée des pas d'un chaser calé sur le tempo : mêmes valeurs que le cycle des effets, avec le
  // moyen de le caler s'il est encore réglé en millisecondes. Agit aussitôt, même pendant qu'il joue
  // (`chaserBeats`), et reste enregistré dans le chaser.
  // `small` : seulement ÷2 et ×2 (tuiles du Live).
  import { cmd, type Chaser } from './dmx.svelte';
  import { BEATS, beatLabel } from './fxshapes';

  let { chaser, small = false }: { chaser: Chaser; small?: boolean } = $props();
  const set = (beats: number | null) => cmd({ t: 'chaserBeats', id: chaser.id, beats });
  let b = $derived(chaser.beats ?? null);
</script>

{#if small}
  {#if b !== null}
    <span class="small">
      <button disabled={b <= BEATS[0]} title="Deux fois plus vite" onclick={() => set(b! / 2)}>÷2</button>
      <span title="Temps par pas">{beatLabel(b)} t</span>
      <button disabled={b >= BEATS[BEATS.length - 1]} title="Deux fois plus lent" onclick={() => set(b! * 2)}>×2</button>
    </span>
  {/if}
{:else}
  <div class="beats">
    <button class={{ sel: b === null }} title="Durées fixes, en millisecondes, sans suivre le tempo" onclick={() => set(null)}>ms</button>
    {#each BEATS as v}
      <button class={{ sel: b === v }} title="{beatLabel(v)} temps par pas" onclick={() => set(v)}>{beatLabel(v)}</button>
    {/each}
  </div>
{/if}

<style>
  .beats {
    display: flex;
    gap: 3px;
  }
  .beats button {
    flex: 1;
    padding: 5px 0;
    min-width: 30px;
    font: 12px var(--mono);
    touch-action: manipulation;
  }
  .sel {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
  }
  .small {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
    margin-top: 3px;
    font: 11px var(--mono);
    white-space: nowrap;
  }
  .small button {
    flex: 1;
    padding: 3px 5px;
    font: 11px var(--mono);
  }
</style>
