<script lang="ts">
  // Fenêtre de visualisation seule (2e écran) : /?viz. Vue 3D en direct, sans édition.
  // Comme StageView mais en lecture : suit dmx.stage et dmx.patch, s'abonne aux trames
  // temps réel (wantFrames) et ne renvoie au moteur que la fumée (`stageSet`, plateau
  // complet avec haze modifié). Réglages d'affichage locaux ; enregistrement vidéo
  // via viz/RecordButton.
  import { onMount } from 'svelte';
  import { dmx, cmd, wantFrames } from './dmx.svelte';
  import { Stage3D } from './viz/Stage3D';
  import { loadViewSettings, saveViewSettings, VIEWS, QUALITIES } from './viz/settings';
  import LuxOverlay from './viz/LuxOverlay.svelte';
  import ZoneLegend from './viz/ZoneLegend.svelte';
  import RecordButton from './viz/RecordButton.svelte';

  let host: HTMLDivElement;
  let s3d: Stage3D | null = null;
  let s3dRef = $state.raw<Stage3D | null>(null);
  let lux = $state(false);
  let zones = $state(false);
  let zoneLegend = $state<{ id: number; name: string; color: string }[]>([]);
  let view = $state(loadViewSettings());
  let bar = $state(true);
  let hideTimer: ReturnType<typeof setTimeout> | undefined;

  onMount(() => {
    document.title = 'LumiDMX — 3D';
    s3d = new Stage3D(host, false);
    s3d.settings = { ...s3d.settings, ...view, haze: dmx.stage.haze };
    s3d.setPatch(dmx.patch);
    s3d.setStage(JSON.parse(JSON.stringify(dmx.stage)));
    s3d.setView('public');
    s3d.onZones = (l) => (zoneLegend = l);
    s3dRef = s3d;
    const unsub = wantFrames();
    poke();
    return () => {
      unsub();
      s3d?.dispose();
    };
  });
  $effect(() => {
    s3d?.setPatch(dmx.patch);
  });
  $effect(() => {
    const st = JSON.parse(JSON.stringify(dmx.stage));
    s3d?.setStage(st);
    if (s3d) s3d.settings.haze = st.haze;
  });
  $effect(() => {
    if (s3d) Object.assign(s3d.settings, view);
    saveViewSettings(view);
  });
  $effect(() => {
    if (s3dRef) s3dRef.settings.lux = lux;
  });
  $effect(() => {
    s3dRef?.setZones(zones);
  });

  /** La barre d'outils se cache après 3 s sans mouvement de souris. */
  function poke() {
    bar = true;
    clearTimeout(hideTimer);
    hideTimer = setTimeout(() => (bar = false), 3000);
  }
  function fullscreen() {
    if (document.fullscreenElement) document.exitFullscreen();
    else document.documentElement.requestFullscreen();
  }
  function haze(v: number) {
    cmd({ t: 'stageSet', stage: { ...JSON.parse(JSON.stringify(dmx.stage)), haze: v } });
  }
</script>

<div class="viz" role="presentation" onpointermove={poke}>
  <div class="canvas" bind:this={host}></div>
  {#if lux}<LuxOverlay s3d={s3dRef} />{/if}
  {#if zones && zoneLegend.length}
    <ZoneLegend legend={zoneLegend} s3d={s3dRef} />
  {/if}
  <div class={['bar', { hidden: !bar }]}>
    {#each VIEWS as [v, label]}<button onclick={() => s3d?.setView(v)}>{label}</button>{/each}
    <label>Fumée <input type="range" min="0" max="1" step="0.01" value={dmx.stage.haze} oninput={(e) => haze(+e.currentTarget.value)} /></label>
    <label>Exposition <input type="range" min="-2" max="2" step="0.05" value={Math.log2(view.exposure)} oninput={(e) => (view.exposure = 2 ** +e.currentTarget.value)} /></label>
    <button class={{ on: view.workLight }} onclick={() => (view.workLight = !view.workLight)}>💡 Service</button>
    <button class={{ on: lux }} onclick={() => (lux = !lux)}>◑ Lux</button>
    <button class={{ on: zones }} onclick={() => (zones = !zones)} title="Zones d'intervention des lyres">⌖ Zones</button>
    <label>Qualité
      <select bind:value={view.quality}>{#each QUALITIES as [q, l]}<option value={q}>{l}</option>{/each}</select>
    </label>
    <button onclick={fullscreen}>⛶ Plein écran</button>
    <RecordButton s3d={s3dRef} />
    {#if !dmx.online}<span class="off">Moteur déconnecté</span>{/if}
    {#if !dmx.stage.fixtures.length}<span class="off">Plateau vide : préparez-le dans l'onglet 3D de la console.</span>{/if}
  </div>
</div>

<style>
  .viz {
    position: fixed;
    inset: 0;
    background: #000;
  }
  .canvas {
    position: absolute;
    inset: 0;
  }
  .bar {
    position: absolute;
    left: 10px;
    right: 10px;
    top: 10px;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
    transition: opacity 0.4s;
  }
  .bar.hidden {
    opacity: 0;
    pointer-events: none;
  }
  .bar button {
    padding: 4px 10px;
    font-size: 12px;
    background: #16161bcc;
  }
  .bar button.on {
    background: var(--accent);
    color: #111;
  }
  label {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: #ccc;
    background: #16161bcc;
    padding: 3px 8px;
    border-radius: 6px;
  }
  .zone-legend {
    position: absolute;
    left: 10px;
    bottom: 10px;
    display: flex;
    flex-wrap: wrap;
    gap: 4px 12px;
    padding: 6px 10px;
    border-radius: 6px;
    background: rgb(0 0 0 / 0.55);
    font-size: 12px;
    color: #ddd;
  }
  .zone-legend i {
    display: inline-block;
    width: 10px;
    height: 10px;
    border-radius: 2px;
    margin-right: 5px;
  }
  .off {
    color: var(--warn);
    font-size: 12px;
    background: #16161bcc;
    padding: 4px 8px;
    border-radius: 6px;
  }
</style>
