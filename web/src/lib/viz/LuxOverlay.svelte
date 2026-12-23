<script lang="ts">
  // Vue lux : légende des fausses couleurs et étiquettes des relevés (valeurs en direct).
  // Calque HTML posé sur le canvas : Stage3D mesure les relevés et appelle onProbes avec leur
  // position à l'écran ; ce composant ne fait qu'afficher (copie des objets pour la réactivité Svelte).
  import type { Stage3D, Probe } from './Stage3D';
  import { LUX_STOPS } from './materials';

  let { s3d }: { s3d: Stage3D | null } = $props();
  let probes = $state<Probe[]>([]);

  $effect(() => {
    if (!s3d) return;
    s3d.onProbes = (p) => (probes = p.map((x) => ({ ...x })));
    return () => {
      if (s3d) s3d.onProbes = null;
    };
  });

  // Dégradé sur une échelle logarithmique, comme dans le rendu.
  const max = Math.log10(1 + LUX_STOPS[LUX_STOPS.length - 1][0]);
  const pct = (lux: number) => (Math.log10(1 + lux) / max) * 100;
  const gradient = `linear-gradient(to top, ${LUX_STOPS.map(([l, c]) => `${c} ${pct(l).toFixed(1)}%`).join(', ')})`;
  const fmt = (v: number | null) => (v === null ? '—' : v >= 100 ? Math.round(v).toLocaleString('fr-FR') : v.toFixed(v >= 10 ? 0 : 1));
</script>

<div class="legend">
  <div class="bar" style:background={gradient}>
    {#each LUX_STOPS as [l]}
      <span class="tick" style:bottom="{pct(l)}%">{l.toLocaleString('fr-FR')}</span>
    {/each}
  </div>
  <span class="unit">lux</span>
</div>

<div class="help">
  Éclairement reçu (projecteurs seuls). Cliquez une surface pour un relevé, mis à jour en direct.
  {#if probes.length}<button onclick={() => s3d?.clearProbes()}>Effacer les relevés</button>{/if}
</div>

{#each probes as p (p.id)}
  {#if p.visible}
    <div class="probe" style:left="{p.x}px" style:top="{p.y}px">
      <span>{fmt(p.lux)} lx</span>
      <button title="Retirer ce relevé" onclick={() => s3d?.removeProbe(p.id)}>✕</button>
    </div>
  {/if}
{/each}

<style>
  .legend {
    position: absolute;
    left: 12px;
    bottom: 14px;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 4px;
    pointer-events: none;
  }
  .bar {
    position: relative;
    width: 14px;
    height: 220px;
    border-radius: 3px;
    border: 1px solid #fff4;
  }
  .tick {
    position: absolute;
    left: 20px;
    transform: translateY(50%);
    font-size: 11px;
    font-family: var(--mono);
    color: #ddd;
    white-space: nowrap;
    text-shadow: 0 1px 2px #000;
  }
  .unit {
    font-size: 11px;
    color: #aaa;
  }
  .help {
    position: absolute;
    left: 50%;
    bottom: 12px;
    transform: translateX(-50%);
    background: #16161bdd;
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 6px 10px;
    font-size: 12px;
    color: #ccc;
    display: flex;
    gap: 10px;
    align-items: center;
    width: max-content;
    max-width: calc(100% - 120px);
  }
  .help button {
    padding: 2px 8px;
    font-size: 12px;
    white-space: nowrap;
  }
  .probe {
    position: absolute;
    transform: translate(-50%, calc(-100% - 8px));
    background: #000c;
    border: 1px solid #fff6;
    border-radius: 6px;
    padding: 2px 4px 2px 8px;
    font-family: var(--mono);
    font-size: 12px;
    color: #fff;
    display: flex;
    align-items: center;
    gap: 4px;
    white-space: nowrap;
  }
  .probe button {
    padding: 0 5px;
    font-size: 11px;
    background: transparent;
    border: none;
    color: #aaa;
  }
</style>
