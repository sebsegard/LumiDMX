<script lang="ts">
  // Légende des zones d'intervention (vue 3D) : un clic masque / affiche la zone d'une lyre.
  // Les zones se superposent souvent (même réglage sur toutes les lyres) : au départ, seules les
  // lyres sélectionnées dans le Programmer sont montrées s'il y en a.
  // La légende (nom, couleur) est fournie par Stage3D.onZones ; le filtre est renvoyé par setZoneFilter.
  import { dmx } from '../dmx.svelte';
  import type { Stage3D } from './Stage3D';

  interface Props {
    legend: { id: number; name: string; color: string }[];
    s3d: Stage3D | null;
  }
  let { legend, s3d }: Props = $props();

  // null = toutes les lyres.
  let only = $state<number[] | null>(null);
  let inited = false;
  $effect(() => {
    if (inited || !legend.length) return;
    inited = true;
    const sel = legend.filter((z) => dmx.selection.includes(z.id)).map((z) => z.id);
    only = sel.length ? sel : null;
  });
  $effect(() => {
    s3d?.setZoneFilter(only ? [...only] : null);
  });
  const shown = (id: number) => !only || only.includes(id);
  function toggle(id: number) {
    const cur = only ?? legend.map((z) => z.id);
    only = cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id];
    if (only.length === legend.length) only = null;
  }
  function selection() {
    const sel = legend.filter((z) => dmx.selection.includes(z.id)).map((z) => z.id);
    only = sel.length ? sel : null;
  }
</script>

<div class="zone-legend">
  {#each legend as z (z.id)}
    <button class={{ off: !shown(z.id) }} onclick={() => toggle(z.id)} ondblclick={() => (only = [z.id])} title="Clic : masquer / afficher · double-clic : seule">
      <i style:background={z.color}></i>{z.name}
    </button>
  {:else}
    <span>Aucune lyre n'a de zone limitée : réglez-la dans Programmer → Position.</span>
  {/each}
  {#if legend.length > 1}
    <span class="sep"></span>
    <button class="act" onclick={() => (only = null)}>Toutes</button>
    <button class="act" onclick={selection} title="Lyres sélectionnées dans le Programmer">Sélection</button>
  {/if}
</div>

<style>
  .zone-legend {
    position: absolute;
    left: 8px;
    bottom: 8px;
    right: 8px;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 6px;
    padding: 6px 10px;
    border-radius: 6px;
    background: rgb(0 0 0 / 0.55);
    font-size: 12px;
  }
  button {
    font-size: 12px;
    padding: 2px 7px;
    background: transparent;
    border-color: transparent;
  }
  button.off {
    opacity: 0.35;
    text-decoration: line-through;
  }
  button.act {
    border-color: var(--line);
  }
  i {
    display: inline-block;
    width: 10px;
    height: 10px;
    border-radius: 2px;
    margin-right: 5px;
    vertical-align: -1px;
  }
  .sep {
    flex: 1;
  }
</style>
