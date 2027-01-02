<script lang="ts">
  // Médaillon d'un emplacement d'effet : ON/OFF, aperçu, fixtures, réglages (complet) ou niveau (compact).
  // Utilisé par FxView : version complète (page d'une catégorie) et compacte (vue d'ensemble).
  // Commandes : `fxToggle` (ON/OFF), `fxUpdate` (patch partiel des paramètres ; via live()
  // pour les curseurs), `fxStop` (suppression),
  // `sceneFxAdd` (transfert dans une scène allumée). L'effet affiché vient de dmx.fx.
  import { dmx, cmd, live, type Effect, type FxCategory } from './dmx.svelte';
  import { SHAPE_LABEL, BEATS, beatLabel, COLOR_CHOICES, previewPath, colorPreview, usesTwoColors, rgbCss, CAT_COLOR } from './fxshapes';

  interface Props {
    category: FxCategory;
    slot: number;
    effect?: Effect;
    compact?: boolean;
    /** Ouvre les réglages détaillés (vue d'ensemble). */
    onopen?: () => void;
  }
  let { category, slot, effect, compact = false, onopen }: Props = $props();

  let names = $derived(new Map(dmx.patch.map((f) => [f.id, f.name])));
  const ORDERS: [string, string][] = [
    ['list', 'Fixture (ordre de sélection)'],
    ['group', 'Groupe'],
    ['number', 'N° FX du patch'],
  ];

  function fixtureList(e: Effect) {
    const n = e.fixtures.map((id) => names.get(id) ?? '?');
    return n.length <= 2 ? n.join(', ') : `${n[0]} et ${n.length - 1} autres`;
  }
  // Clé live par effet ET par paramètre : deux curseurs bougés ensemble ne s'écrasent pas.
  function update(e: Effect, patch: Record<string, unknown>) {
    live(`fx${e.id}:${Object.keys(patch).join()}`, { t: 'fxUpdate', id: e.id, patch });
  }
  function colorIndex(e: Effect, c: [number, number, number]) {
    return e.params.colors.findIndex((x) => x.join() === c.join());
  }
  function toggleColor(e: Effect, c: [number, number, number]) {
    const has = colorIndex(e, c) >= 0;
    const colors = has ? e.params.colors.filter((x) => x.join() !== c.join()) : [...e.params.colors, c];
    if (colors.length) cmd({ t: 'fxUpdate', id: e.id, patch: { colors } }); // au moins une couleur doit rester
  }
  function addTo(e: Effect, scene: number) {
    cmd({ t: 'sceneFxAdd', scene, id: e.id });
  }
  function remove(e: Effect) {
    if (confirm(`Supprimer l'effet ${SHAPE_LABEL[e.shape]} (FX ${slot + 1}) ?`)) cmd({ t: 'fxStop', id: e.id });
  }
</script>

{#if effect}
  {@render filled(effect)}
{:else}
  <div class={['med', 'empty', { compact }]} style:--cat={CAT_COLOR[category]}>
    <div class="head"><span class="num">FX {slot + 1}</span><span class="free">libre</span></div>
    {#if compact}
      <button class="add" onclick={onopen}>+ Ajouter</button>
    {:else}
      <p class="hint">Sélectionnez des fixtures, puis touchez une forme ci-dessus.</p>
    {/if}
  </div>
{/if}

{#snippet filled(e: Effect)}
  <div class={['med', { compact, on: e.on }]} style:--cat={CAT_COLOR[category]}>
    <div class="head">
      <span class="num">FX {slot + 1}</span>
      {#if category === 'color'}
        <span class="cprev" style:background={colorPreview(e.shape, e.params.colors)}></span>
      {:else}
        <svg class="prev" viewBox="0 0 100 60" aria-hidden="true"><path d={previewPath(e.shape, category)} /></svg>
      {/if}
      <button class="name" onclick={onopen} disabled={!onopen} title={onopen ? 'Réglages' : undefined}>
        {SHAPE_LABEL[e.shape]}{#if onopen}<span class="go"> ›</span>{/if}
      </button>
      <button
        class={['onoff', { on: e.on }]}
        aria-pressed={e.on}
        onclick={() => cmd({ t: 'fxToggle', id: e.id, on: !e.on })}
      >
        {e.on ? 'ON' : 'OFF'}
      </button>
    </div>
    <div class="fixtures" title={e.fixtures.map((id) => names.get(id)).join(', ')}>{fixtureList(e)}</div>
    {#if dmx.sceneFx.length === 1}
      <button class="toscene" title="L'effet passe dans la scène « {dmx.sceneFx[0].name} » avec ses réglages. Il y reste si vous l'enregistrez ensuite dans la scène." onclick={() => addTo(e, dmx.sceneFx[0].scene)}>
        ＋ Ajouter à « {dmx.sceneFx[0].name} »
      </button>
    {:else if dmx.sceneFx.length > 1}
      <select
        class="toscene"
        title="L'effet passe dans la scène choisie avec ses réglages"
        value=""
        onchange={(ev) => {
          addTo(e, +ev.currentTarget.value);
          ev.currentTarget.value = '';
        }}
      >
        <option value="" disabled>＋ Ajouter à la scène…</option>
        {#each dmx.sceneFx as v (v.scene)}<option value={v.scene}>{v.name}</option>{/each}
      </select>
    {/if}

    <label class="row">
      <span class="lbl">Niveau <em>{Math.round(e.params.level * 100)} %</em></span>
      <input type="range" min="0" max="100" value={e.params.level * 100} oninput={(ev) => update(e, { level: +ev.currentTarget.value / 100 })} />
    </label>

    {#if !compact}
      <div class="row">
        <span class="lbl">Cycle (temps)</span>
        <div class="beats">
          {#each BEATS as b}
            <button class={{ sel: e.params.beats === b }} onclick={() => cmd({ t: 'fxUpdate', id: e.id, patch: { beats: b } })}>
              {beatLabel(b)}
            </button>
          {/each}
        </div>
      </div>
      {#if category !== 'color'}
        <label class="row">
          <span class="lbl">{category === 'move' ? 'Taille' : 'Profondeur'} <em>{Math.round(e.params.size * 100)} %</em></span>
          <input type="range" min="0" max="100" value={e.params.size * 100} oninput={(ev) => update(e, { size: +ev.currentTarget.value / 100 })} />
        </label>
      {/if}
      <label class="row">
        <span class="lbl">Décalage <em>{Math.round(e.params.spread * 100)} %</em></span>
        <input type="range" min="0" max="100" value={e.params.spread * 100} oninput={(ev) => update(e, { spread: +ev.currentTarget.value / 100 })} />
      </label>
      <label class="row" title="Ordre du décalage. Fixture : l'effet passe d'un projecteur (ou d'une tête) au suivant. Groupe : toutes les fixtures d'un groupe font le même motif, l'effet passe d'un groupe à l'autre. N° FX : numéros saisis dans le Patch.">
        <span class="lbl">Ordre</span>
        <select value={e.params.order ?? 'list'} onchange={(ev) => cmd({ t: 'fxUpdate', id: e.id, patch: { order: ev.currentTarget.value } })}>
          {#each ORDERS as [k, l]}<option value={k}>{l}</option>{/each}
        </select>
      </label>
      {#if category === 'color' && e.shape !== 'rainbow'}
        <div class="row">
          <span class="lbl">Couleurs ({e.params.colors.length}){usesTwoColors(e.shape) ? ' — les 2 premières' : ''}</span>
          <div class="swatches">
            {#each COLOR_CHOICES as [n, c]}
              <button class={['sw', { sel: colorIndex(e, c) >= 0 }]} title={n} style:background={rgbCss(c)} onclick={() => toggleColor(e, c)}>
                {#if colorIndex(e, c) >= 0}<span>{colorIndex(e, c) + 1}</span>{/if}
              </button>
            {/each}
          </div>
        </div>
      {/if}
      <div class="foot">
        {#if category === 'move'}
          <label class="fine" title="Décoché : seuls les canaux pan et tilt principaux sont pilotés, les canaux fins (16 bits) gardent leur valeur">
            <input type="checkbox" checked={e.params.fine} onchange={(ev) => cmd({ t: 'fxUpdate', id: e.id, patch: { fine: ev.currentTarget.checked } })} />
            Canaux fins
          </label>
        {/if}
        <button class={['rev', { sel: e.params.reverse }]} onclick={() => cmd({ t: 'fxUpdate', id: e.id, patch: { reverse: !e.params.reverse } })}>
          ⇄ Sens inverse
        </button>
        <span class="spacer"></span>
        <button class="del" onclick={() => remove(e)}>✕ Supprimer</button>
      </div>
    {/if}
  </div>
{/snippet}

<style>
  .med {
    background: var(--panel);
    border: 1px solid var(--line);
    /* Couleur repère de la catégorie (atténuée quand l'effet est éteint). */
    border-left: 4px solid color-mix(in srgb, var(--cat) 35%, transparent);
    border-radius: 10px;
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }
  .med.on {
    border-left-color: var(--cat);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--cat) 30%, transparent);
  }
  .med.empty {
    border-style: dashed;
    opacity: 0.7;
  }
  .compact {
    gap: 6px;
    padding: 8px 10px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .num {
    font: 600 11px var(--mono);
    color: var(--cat);
    flex: none;
  }
  .free {
    font-size: 12px;
    color: var(--muted);
  }
  .prev {
    width: 40px;
    height: 24px;
    flex: none;
  }
  .prev path {
    fill: none;
    stroke: var(--cat);
    stroke-width: 5;
    stroke-linejoin: round;
  }
  .med:not(.on) .prev path {
    stroke: var(--muted);
  }
  .cprev {
    width: 40px;
    height: 20px;
    border-radius: 4px;
    flex: none;
  }
  .med:not(.on) .cprev {
    opacity: 0.4;
  }
  .name {
    flex: 1;
    min-width: 0;
    text-align: left;
    background: none;
    border: none;
    padding: 0;
    font-weight: 700;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .name:disabled {
    opacity: 1;
    cursor: default;
  }
  .go {
    color: var(--accent);
  }
  .onoff {
    flex: none;
    min-width: 64px;
    padding: 8px 10px;
    font: 800 14px var(--mono);
    letter-spacing: 0.06em;
    border-radius: 8px;
    border: 2px solid var(--line);
    background: var(--track);
    color: var(--muted);
    touch-action: manipulation;
  }
  .onoff.on {
    background: var(--ok);
    border-color: var(--ok);
    color: #fff;
    box-shadow: 0 0 12px #30a46c88;
  }
  .compact .onoff {
    min-width: 56px;
    padding: 6px 8px;
  }
  .fixtures {
    font-size: 12px;
    color: var(--muted);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .toscene {
    width: 100%;
    min-width: 0;
    padding: 8px 10px;
    font-size: 13px;
    font-weight: 600;
    border-color: var(--accent);
    color: var(--accent);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    touch-action: manipulation;
  }
  .row {
    display: flex;
    flex-direction: column;
    gap: 4px;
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
    padding: 5px 0;
    font: 12px var(--mono);
  }
  .sel {
    background: var(--accent) !important;
    border-color: var(--accent) !important;
    color: #111 !important;
  }
  .swatches {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
  }
  .sw {
    width: 30px;
    height: 30px;
    padding: 0;
    border-radius: 6px;
    opacity: 0.35;
    font: 700 11px var(--mono);
  }
  .sw.sel {
    opacity: 1;
    box-shadow: 0 0 0 2px var(--text);
  }
  .sw span {
    background: #fffc;
    color: #000;
    border-radius: 6px;
    padding: 0 4px;
  }
  .foot {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .spacer {
    flex: 1;
  }
  .fine {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 12px;
    color: var(--text);
  }
  .rev,
  .del {
    font-size: 12px;
    padding: 5px 10px;
  }
  .add {
    font-size: 12px;
    padding: 6px 10px;
    align-self: flex-start;
  }
  .hint {
    font-size: 12px;
    color: var(--muted);
    margin: 0;
  }
</style>
