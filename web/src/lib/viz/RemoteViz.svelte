<script lang="ts">
  // Vue 3D de la télécommande (tablette, téléphone) : visualisation seule, qualité adaptée à l'appareil.
  // Stage3D en mode non éditable ; patch et plateau suivent l'état reçu du moteur. wantFrames()
  // demande au moteur d'envoyer les trames DMX tant que la vue est ouverte (économie de réseau sinon).
  import { onMount } from 'svelte';
  import { dmx, wantFrames } from '../dmx.svelte';
  import { Stage3D } from './Stage3D';
  import { loadViewSettings, saveViewSettings, VIEWS, QUALITIES } from './settings';

  let host: HTMLDivElement;
  let s3d = $state.raw<Stage3D | null>(null);
  let view = $state(loadViewSettings());
  let failed = $state('');

  onMount(() => {
    try {
      const s = new Stage3D(host, false);
      s.settings = { ...s.settings, ...view, haze: dmx.stage.haze };
      s.setPatch(dmx.patch);
      s.setStage(JSON.parse(JSON.stringify(dmx.stage)));
      s.setView('face');
      s3d = s;
    } catch (e) {
      failed = `3D indisponible sur cet appareil (${(e as Error).message}).`;
      return;
    }
    const unsub = wantFrames();
    return () => {
      unsub();
      s3d?.dispose();
      s3d = null;
    };
  });
  $effect(() => {
    s3d?.setPatch(dmx.patch);
  });
  $effect(() => {
    // Copie simple (hors proxy réactif Svelte) : Stage3D garde l'objet et ne doit pas déclencher d'effets.
    const st = JSON.parse(JSON.stringify(dmx.stage));
    s3d?.setStage(st);
    if (s3d) s3d.settings.haze = st.haze;
  });
  $effect(() => {
    if (s3d) Object.assign(s3d.settings, view);
    saveViewSettings(view);
  });
</script>

<div class="rviz">
  <div class="canvas" bind:this={host}></div>
  {#if failed}<p class="msg">{failed}</p>{/if}
  {#if !dmx.stage.fixtures.length}<p class="msg">Plateau vide : préparez-le dans l'onglet 3D de la console.</p>{/if}
  <div class="bar">
    {#each VIEWS as [v, label]}<button onclick={() => s3d?.setView(v)}>{label}</button>{/each}
    <select bind:value={view.quality} aria-label="Qualité">{#each QUALITIES as [q, l]}<option value={q}>{l}</option>{/each}</select>
  </div>
</div>

<style>
  .rviz {
    position: relative;
    flex: 1;
    min-height: 260px;
    border-radius: 12px;
    overflow: hidden;
    background: #000;
  }
  .canvas {
    position: absolute;
    inset: 0;
    touch-action: none;
  }
  .bar {
    position: absolute;
    left: 6px;
    right: 6px;
    top: 6px;
    display: flex;
    gap: 4px;
    overflow-x: auto;
  }
  .bar button,
  .bar select {
    flex: none;
    padding: 5px 9px;
    font-size: 12px;
    background: #16161bcc;
  }
  .msg {
    position: absolute;
    left: 10px;
    right: 10px;
    bottom: 10px;
    margin: 0;
    font-size: 12px;
    color: #ccc;
    background: #16161bcc;
    padding: 6px 8px;
    border-radius: 6px;
  }
</style>
