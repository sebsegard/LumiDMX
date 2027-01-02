<script lang="ts">
  // Effet d'une scène allumée par un playback, réglable pendant qu'elle joue (FxView).
  // Les réglages sont temporaires : le moteur les oublie quand la scène s'éteint, sauf
  // « Enregistrer dans la scène » (commande sceneFxSave, dans FxView).
  // Commandes : `sceneFxAdjust` (patch partiel ; via live() pour les curseurs), `sceneFxRemove`.
  import { dmx, cmd, live, type FxSpec } from './dmx.svelte';
  import { SHAPES, BEATS, beatLabel, previewPath, colorPreview, CAT_COLOR, categoryOf } from './fxshapes';

  interface Props {
    scene: number;
    index: number;
    spec: FxSpec;
  }
  let { scene, index, spec }: Props = $props();

  let names = $derived(new Map(dmx.patch.map((f) => [f.id, f.name])));
  let category = $derived(categoryOf(spec.shape));
  /** Absent = allumé (le moteur n'envoie `on` que s'il est éteint). */
  let on = $derived(spec.on !== false);
  let fixtures = $derived.by(() => {
    const n = spec.fixtures.map((id) => names.get(id) ?? '?');
    return n.length <= 2 ? n.join(', ') : `${n[0]} et ${n.length - 1} autres`;
  });

  // Clé live par scène, effet et paramètre : deux curseurs bougés ensemble ne s'écrasent pas.
  function slide(patch: Record<string, unknown>) {
    live(`sfx${scene}:${index}:${Object.keys(patch).join()}`, { t: 'sceneFxAdjust', scene, index, patch });
  }
  const set = (patch: Record<string, unknown>) => cmd({ t: 'sceneFxAdjust', scene, index, patch });
</script>

<div class={['card', { off: !on }]} style:--cat={CAT_COLOR[category]}>
  <div class="head">
    {#if category === 'color'}
      <span class="cprev" style:background={colorPreview(spec.shape, spec.params.colors)}></span>
    {:else}
      <svg class="prev" viewBox="0 0 100 60" aria-hidden="true"><path d={previewPath(spec.shape, category)} /></svg>
    {/if}
    <select value={spec.shape} title="Forme (même catégorie)" onchange={(e) => set({ shape: e.currentTarget.value })}>
      {#each SHAPES[category] as s}<option value={s.shape}>{s.label}</option>{/each}
    </select>
    <button class={['onoff', { on }]} aria-pressed={on} title="Allumer / éteindre cet effet pendant la scène" onclick={() => set({ on: !on })}>
      {on ? 'ON' : 'OFF'}
    </button>
  </div>
  <div class="fixtures" title={spec.fixtures.map((id) => names.get(id)).join(', ')}>{fixtures}</div>
  <label class="row">
    <span class="lbl">Niveau <em>{Math.round(spec.params.level * 100)} %</em></span>
    <input type="range" min="0" max="100" value={spec.params.level * 100} oninput={(e) => slide({ level: +e.currentTarget.value / 100 })} />
  </label>
  <div class="row">
    <span class="lbl">Cycle (temps)</span>
    <div class="beats">
      {#each BEATS as b}
        <button class={{ sel: spec.params.beats === b }} onclick={() => set({ beats: b })}>{beatLabel(b)}</button>
      {/each}
    </div>
  </div>
  {#if category !== 'color'}
    <label class="row">
      <span class="lbl">{category === 'move' ? 'Taille' : 'Profondeur'} <em>{Math.round(spec.params.size * 100)} %</em></span>
      <input type="range" min="0" max="100" value={spec.params.size * 100} oninput={(e) => slide({ size: +e.currentTarget.value / 100 })} />
    </label>
  {/if}
  <label class="row">
    <span class="lbl">Décalage <em>{Math.round(spec.params.spread * 100)} %</em></span>
    <input type="range" min="0" max="100" value={spec.params.spread * 100} oninput={(e) => slide({ spread: +e.currentTarget.value / 100 })} />
  </label>
  <div class="foot">
    <button class={['rev', { sel: spec.params.reverse }]} onclick={() => set({ reverse: !spec.params.reverse })}>⇄ Sens inverse</button>
    <button class="rev" title="Retirer cet effet de la scène (« Annuler » le remet)" onclick={() => cmd({ t: 'sceneFxRemove', scene, index })}>✕ Retirer</button>
  </div>
</div>

<style>
  .card {
    background: var(--panel);
    border: 1px solid var(--line);
    border-left: 4px solid var(--cat);
    border-radius: 10px;
    padding: 8px 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }
  .card.off {
    border-left-color: color-mix(in srgb, var(--cat) 30%, transparent);
  }
  .card.off > :not(.head) {
    opacity: 0.45;
  }
  .onoff {
    flex: none;
    min-width: 52px;
    padding: 5px 8px;
    font: 800 13px var(--mono);
    border-radius: 7px;
    border: 2px solid var(--line);
    background: var(--track);
    color: var(--muted);
    touch-action: manipulation;
  }
  .onoff.on {
    background: var(--ok);
    border-color: var(--ok);
    color: #fff;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .head select {
    flex: 1;
    min-width: 0;
    font-weight: 700;
  }
  .prev {
    width: 36px;
    height: 22px;
    flex: none;
  }
  .prev path {
    fill: none;
    stroke: var(--cat);
    stroke-width: 5;
    stroke-linejoin: round;
  }
  .cprev {
    width: 36px;
    height: 18px;
    border-radius: 4px;
    flex: none;
  }
  .fixtures {
    font-size: 12px;
    color: var(--muted);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .row {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .lbl {
    font-size: 12px;
    color: var(--muted);
  }
  .lbl em {
    font-style: normal;
    color: var(--text);
    font-family: var(--mono);
  }
  input[type='range'] {
    width: 100%;
    accent-color: var(--accent);
    padding: 0;
    border: none;
    background: none;
  }
  .beats {
    display: flex;
    gap: 3px;
  }
  .beats button {
    flex: 1;
    padding: 4px 0;
    font: 11px var(--mono);
  }
  .sel {
    background: var(--accent) !important;
    border-color: var(--accent) !important;
    color: #111 !important;
  }
  .rev {
    font-size: 12px;
    padding: 4px 10px;
  }
  .foot {
    display: flex;
    justify-content: space-between;
    gap: 6px;
  }
</style>
