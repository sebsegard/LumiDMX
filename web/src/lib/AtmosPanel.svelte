<script lang="ts">
  // Machines à fumée et à brouillard : une carte par machine (marche / arrêt, jet manuel, mode
  // continu ou par cycle, débit, ventilation). Elles sont hors de l'éclairage : scènes, effets,
  // masters, blackout et Reset ne les touchent pas ; on ne les commande que d'ici (ou par MIDI).
  // Lit dmx.atmos ; commandes `atmosRun`, `atmosJet`, `atmosSet`, `atmosAdd`, `atmosRemove`.
  // `compact` : télécommande (gros boutons, sans le choix des canaux).
  import { dmx, cmd, fmtAddr, type Atmos } from './dmx.svelte';

  let { compact = false }: { compact?: boolean } = $props();
  let byId = $derived(new Map(dmx.patch.map((f) => [f.id, f])));
  /** Fixtures que l'on peut désigner à la main (machine patchée comme gradateur ou générique). */
  let candidates = $derived(dmx.patch.filter((f) => f.channels.length && !dmx.atmos.some((a) => a.fixture === f.id)));
  let add = $state<number | ''>('');

  function set(a: Atmos, patch: Partial<Atmos>) {
    const { fixture, output, fan, level, fanLevel, cycle, onS, everyS, jetS } = a;
    cmd({ t: 'atmosSet', config: { fixture, output, fan, level, fanLevel, cycle, onS, everyS, jetS, ...patch } });
  }
  const pct = (v: number) => Math.round((v / 255) * 100);
  const num = (e: Event, old: number) => {
    const v = parseFloat((e.currentTarget as HTMLInputElement).value);
    return v > 0 ? v : old;
  };
  function label(a: Atmos): string {
    if (a.jet) return 'Jet en cours';
    if (!a.on) return 'Arrêtée';
    return a.blowing ? 'Souffle' : `Prochain jet dans ${a.nextIn} s`;
  }
</script>

<div class={['list', { compact }]}>
  {#each dmx.atmos as a (a.fixture)}
    <section class={{ on: a.on, blowing: a.blowing }}>
      <div class="head">
        <strong>{byId.get(a.fixture)?.name ?? '?'}</strong>
        {#if !compact && byId.get(a.fixture)}<span class="muted">adresse {fmtAddr(byId.get(a.fixture)!)}</span>{/if}
        <span class="state">{label(a)}</span>
      </div>
      <div class="row">
        <button class={['run', { sel: a.on }]} aria-pressed={a.on} onclick={() => cmd({ t: 'atmosRun', fixture: a.fixture, on: !a.on })}>
          {a.on ? '■ Arrêter' : '▶ Mettre en marche'}
        </button>
        <button class={['jet', { sel: a.jet }]} title="Un jet tout de suite, même à l'arrêt ; nouvel appui : le couper" onclick={() => cmd({ t: 'atmosJet', fixture: a.fixture })}>
          ☁ Jet {a.jetS} s
        </button>
      </div>
      <div class="row">
        <button class={{ sel: !a.cycle }} onclick={() => set(a, { cycle: false })}>En continu</button>
        <button class={{ sel: a.cycle }} onclick={() => set(a, { cycle: true })}>Par cycle</button>
        {#if a.cycle}
          <span class="cyc">
            <input type="number" min="0.5" step="0.5" aria-label="Durée du jet (s)" value={a.onS} onchange={(e) => set(a, { onS: num(e, a.onS) })} /> s toutes les
            <input type="number" min="2" step="5" aria-label="Période (s)" value={a.everyS} onchange={(e) => set(a, { everyS: num(e, a.everyS) })} /> s
          </span>
        {/if}
      </div>
      <label class="slide">
        <span>Débit <b>{pct(a.level)} %</b></span>
        <input type="range" min="0" max="255" value={a.level} onchange={(e) => set(a, { level: +e.currentTarget.value })} />
      </label>
      {#if a.fan !== null}
        <label class="slide">
          <span>Ventilation <b>{pct(a.fanLevel)} %</b></span>
          <input type="range" min="0" max="255" value={a.fanLevel} onchange={(e) => set(a, { fanLevel: +e.currentTarget.value })} />
        </label>
      {/if}
      {#if !compact}
        <details>
          <summary>Canaux et jet manuel</summary>
          <div class="opts">
            <label>Canal de débit
              <select value={a.output} onchange={(e) => set(a, { output: +e.currentTarget.value })}>
                {#each byId.get(a.fixture)?.channels ?? [] as c, i}<option value={i}>{i + 1} · {c.name}</option>{/each}
              </select>
            </label>
            <label>Ventilation
              <select value={a.fan ?? -1} onchange={(e) => set(a, { fan: +e.currentTarget.value < 0 ? null : +e.currentTarget.value })}>
                <option value={-1}>aucune</option>
                {#each byId.get(a.fixture)?.channels ?? [] as c, i}{#if i !== a.output}<option value={i}>{i + 1} · {c.name}</option>{/if}{/each}
              </select>
            </label>
            <label>Durée du jet manuel
              <span><input type="number" min="0.5" max="30" step="0.5" value={a.jetS} onchange={(e) => set(a, { jetS: num(e, a.jetS) })} /> s</span>
            </label>
            {#if !a.auto}
              <button onclick={() => cmd({ t: 'atmosRemove', fixture: a.fixture })} title="Redevient une fixture ordinaire, pilotée par les scènes">Ne plus traiter comme une machine</button>
            {/if}
          </div>
        </details>
      {/if}
    </section>
  {/each}
  {#if !compact && candidates.length}
    <div class="row add">
      <select bind:value={add}>
        <option value="">— Autre appareil à traiter comme une machine —</option>
        {#each candidates as f (f.id)}<option value={f.id}>{f.name} ({fmtAddr(f)})</option>{/each}
      </select>
      <button disabled={add === ''} onclick={() => { cmd({ t: 'atmosAdd', fixture: add }); add = ''; }}>Ajouter</button>
    </div>
  {/if}
</div>

<style>
  .list {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  section {
    border: 1px solid var(--line);
    border-left: 4px solid var(--line);
    border-radius: 10px;
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 9px;
  }
  section.on {
    border-left-color: color-mix(in srgb, var(--ok) 45%, transparent);
  }
  section.blowing {
    border-left-color: var(--ok);
  }
  .head,
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .state {
    margin-left: auto;
    font-size: 13px;
    color: var(--muted);
  }
  .on .state,
  .blowing .state {
    color: var(--ok);
  }
  .muted {
    font-size: 12px;
    color: var(--muted);
  }
  .run,
  .jet {
    flex: 1;
    font-weight: 600;
    touch-action: manipulation;
  }
  .run.sel {
    background: var(--ok);
    border-color: var(--ok);
    color: #fff;
  }
  .sel:not(.run) {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
  }
  .compact .run,
  .compact .jet {
    padding: 14px 8px;
  }
  input[type='number'] {
    width: 7ch;
  }
  .cyc {
    font-size: 13px;
    white-space: nowrap;
  }
  .slide {
    display: grid;
    grid-template-columns: 15ch 1fr;
    align-items: center;
    gap: 8px;
    font-size: 13px;
  }
  input[type='range'] {
    width: 100%;
    accent-color: var(--accent);
    padding: 0;
    border: none;
    background: none;
  }
  summary {
    font-size: 12px;
    color: var(--muted);
    cursor: pointer;
  }
  .opts {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: 10px;
    padding-top: 8px;
  }
  .opts label {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 12px;
    color: var(--muted);
  }
  .add select {
    flex: 1;
    min-width: 0;
  }
</style>
