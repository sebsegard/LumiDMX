<script lang="ts">
  // Vue « canaux » : 512 faders par univers, qui suivent la valeur réelle de chaque canal
  // (programmer compris). Canal patché → le fader écrit dans le programmer de la fixture ;
  // canal libre → couche brute.
  // Commandes : `setOutput` (start + valeurs, via live() pendant un glissé ; c'est le
  // moteur qui aiguille vers programmer ou couche brute), `clear` + `progClear` (tout effacer).
  // Lit dmx.pre (valeurs avant master, position des faders) et dmx.levels (sortie réelle,
  // mini-barres de l'aperçu des pages). Affichage par pages de 32 canaux et par univers.
  import Fader from './Fader.svelte';
  import { dmx, cmd, live, UNIVERSE, CHANNELS, startOf, type FixtureView } from './dmx.svelte';

  const PAGE = 32;
  const pages = UNIVERSE / PAGE;
  let page = $state(0);
  let uni = $state(0);
  $effect(() => {
    if (uni >= dmx.universes) uni = 0;
  });
  /** Premier canal absolu de l'univers affiché. */
  let base = $derived(uni * UNIVERSE);
  let first = $derived(base + page * PAGE);
  let pageChannels = $derived(Array.from({ length: PAGE }, (_, i) => first + i));

  // Fixture propriétaire de chaque canal (pour l'infobulle et le repère vert).
  let owners = $derived.by(() => {
    const o = new Array(CHANNELS).fill(null);
    for (const f of dmx.patch) for (let c = 0; c < f.footprint; c++) o[startOf(f) + c] = f;
    return o as (FixtureView | null)[];
  });
  function tip(ch: number) {
    const f = owners[ch];
    return f ? `${f.name} — ${f.channels[ch - startOf(f)]?.name ?? ''}` : 'non patché';
  }
  function setRange(values: number[]) {
    values.forEach((v, i) => (dmx.pre[first + i] = v));
    cmd({ t: 'setOutput', start: first, values });
  }
  function setChannel(ch: number, v: number) {
    dmx.pre[ch] = v; // affichage immédiat, confirmé par le moteur au prochain envoi des niveaux
    live(`out${ch}`, { t: 'setOutput', start: ch, values: [v] });
  }
  function clearAll() {
    cmd({ t: 'clear' });
    cmd({ t: 'progClear' });
  }
</script>

{#if dmx.universes > 1}
  <div class="unis">
    <span>Univers</span>
    {#each Array.from({ length: dmx.universes }, (_, u) => u) as u}
      <button class={{ sel: u === uni }} onclick={() => (uni = u)}>{u + 1}</button>
    {/each}
  </div>
{/if}
<nav class="overview" aria-label="Niveaux de sortie des 512 canaux">
  {#each Array.from({ length: pages }, (_, p) => p) as p}
    <button class={['page', { current: p === page }]} onclick={() => (page = p)}>
      <span class="bars">
        {#each Array.from({ length: PAGE }, (_, i) => base + p * PAGE + i) as ch}
          <i style:height="{((dmx.levels[ch] ?? 0) / 255) * 100}%"></i>
        {/each}
      </span>
      <span class="range">{p * PAGE + 1}–{(p + 1) * PAGE}</span>
    </button>
  {/each}
</nav>

<div class="body">
  <section class="side">
    <button onclick={() => setRange(new Array(PAGE).fill(255))}>Page 100%</button>
    <button onclick={() => setRange(new Array(PAGE).fill(0))}>Page 0</button>
    <button onclick={clearAll} title="Remet à zéro les faders bruts et efface le programmer">Tout à 0</button>
    <p class="hint">
      Les faders suivent la valeur de chaque canal. Repère vert : canal patché (piloté via le programmer). Chiffre
      orange : valeur envoyée après master.
    </p>
  </section>
  <section class="faders">
    {#each pageChannels as ch (ch)}
      <div class="cell" title={tip(ch)}>
        <Fader
          value={dmx.pre[ch] ?? 0}
          label={String(ch - base + 1)}
          sub={String(dmx.levels[ch] ?? 0)}
          onchange={(v) => setChannel(ch, v)}
        />
        <span class={['patchmark', { on: !!owners[ch] }]}></span>
      </div>
    {/each}
  </section>
</div>

<style>
  .unis {
    display: flex;
    gap: 4px;
    align-items: center;
    padding: 8px 14px 0;
    font-size: 13px;
    color: var(--muted);
  }
  .unis button {
    padding: 4px 12px;
  }
  .unis .sel {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
  }
  .overview {
    display: grid;
    grid-template-columns: repeat(16, 1fr);
    gap: 4px;
    padding: 8px 14px;
    border-bottom: 1px solid var(--line);
  }
  .page {
    padding: 4px;
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .page.current {
    border-color: var(--accent);
  }
  .bars {
    display: flex;
    align-items: flex-end;
    height: 22px;
    gap: 1px;
  }
  .bars i {
    flex: 1;
    background: var(--accent);
    min-height: 1px;
    opacity: 0.8;
  }
  .range {
    font: 10px/1 var(--mono);
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
  }
  .body {
    flex: 1;
    display: flex;
    gap: 12px;
    padding: 12px 14px;
    min-height: 0;
  }
  .side {
    display: flex;
    flex-direction: column;
    gap: 6px;
    width: 90px;
    flex: none;
  }
  .side button {
    font-size: 12px;
    padding: 6px 4px;
  }
  .hint {
    font-size: 11px;
    color: var(--muted);
    margin: 6px 0 0;
  }
  .faders {
    flex: 1;
    display: grid;
    grid-template-columns: repeat(32, minmax(34px, 1fr));
    gap: 6px;
    overflow-x: auto;
  }
  .cell {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 3px;
    min-height: 0;
  }
  .patchmark {
    width: 70%;
    height: 3px;
    border-radius: 2px;
    background: transparent;
  }
  .patchmark.on {
    background: var(--ok);
  }
  @media (max-width: 800px) {
    .overview {
      grid-template-columns: repeat(8, 1fr);
    }
    .side {
      width: 70px;
    }
    .hint {
      display: none;
    }
  }
</style>
