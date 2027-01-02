<script lang="ts">
  // Télécommande tactile (téléphone, tablette) : /?remote, ou l'application installée.
  // Live (pads : toucher = GO ou flash, glisser verticalement = niveau), effets, masters.
  // Même WebSocket et même état `dmx` que la console : c'est un simple client de plus
  // du moteur, tout ce qui est fait ici apparaît aussitôt sur le PC (et inversement).
  // On n'y crée rien (scènes, effets, affectations se font sur le PC) : on joue
  // (`playbackToggle` / `playbackFlash` / `playbackLevel` / `playbackReleaseAll`),
  // on pilote les effets (`fxToggle`, `fxUpdate` niveau, `fxAllOff`, `bpm`, `tap`),
  // les masters (`master`, `groupMaster`), le `blackout`, le Reset (ResetButton) et les boutons rapides.
  // Le Programmer et la vue 3D (RemoteViz, chargée à la demande) sont réutilisés.
  // Téléphone : onglets en bas ; tablette en largeur : deux colonnes. Choix mémorisés
  // dans localStorage (propres à l'appareil).
  import MusicButton from './MusicButton.svelte';
  import { dmx, cmd, live, type Playback, type PbState } from './dmx.svelte';
  import { PAGES, perPage, targetName, cueLabel, playingChasers, stepLabel } from './shows';
  import AtmosPanel from './AtmosPanel.svelte';
  import ChaserBeats from './ChaserBeats.svelte';
  import { CATEGORIES, SHAPE_LABEL } from './fxshapes';
  import QuickButtons from './QuickButtons.svelte';
  import ResetButton from './ResetButton.svelte';
  import ProgrammerView from './ProgrammerView.svelte';

  type Tab = 'live' | 'prog' | 'fx' | 'masters' | 'viz';
  // Tablette : la colonne de gauche montre le Live ou le Programmer.
  type Left = 'live' | 'prog';
  let left = $state<Left>((localStorage.getItem('lumidmx.remote.left') as Left) ?? 'live');
  $effect(() => localStorage.setItem('lumidmx.remote.left', left));
  type Side = 'viz' | 'fx' | 'masters';
  const SIDE: [Side, string][] = [
    ['viz', '3D'],
    ['fx', 'Effets'],
    ['masters', 'Masters'],
  ];
  let tab = $state<Tab>((localStorage.getItem('lumidmx.remote.tab') as Tab) ?? 'live');
  let side = $state<Side>((localStorage.getItem('lumidmx.remote.side') as Side) ?? 'viz');
  let page = $state(0);
  $effect(() => localStorage.setItem('lumidmx.remote.tab', tab));
  $effect(() => localStorage.setItem('lumidmx.remote.side', side));
  // Tablette (ou téléphone) en largeur : deux colonnes.
  let width = $state(innerWidth);
  let wide = $derived(width >= 900);

  let n = $derived(perPage());
  let pageOf = (slot: number) => Math.floor(slot / n);
  let usedPages = $derived([...new Set(dmx.playbacks.map((p) => pageOf(p.slot)))].sort((a, b) => a - b));
  let pads = $derived(dmx.playbacks.filter((p) => pageOf(p.slot) === page).sort((a, b) => a.slot - b.slot));
  $effect(() => {
    // Page vide alors que d'autres pages ont des scènes : aller sur la première utilisée.
    if (!pads.length && usedPages.length && !usedPages.includes(page)) page = usedPages[0];
  });
  const pageActive = (p: number) => dmx.playbacks.some((pb) => pageOf(pb.slot) === p && (dmx.pb[pb.slot]?.level ?? 0) > 0);

  const buzz = (ms = 12) => navigator.vibrate?.(ms);
  const gm = (id: number) => dmx.groupMasters[id] ?? 255;

  // ---- Pads : toucher = action du bouton ; glisser verticalement = niveau (sauf flash).
  let drag: { slot: number; y: number; level: number; moved: boolean; id: number } | null = null;
  function padDown(e: PointerEvent, p: Playback) {
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    if (p.button === 'flash') {
      cmd({ t: 'playbackFlash', slot: p.slot, on: true });
      buzz();
      drag = { slot: p.slot, y: e.clientY, level: 0, moved: true, id: e.pointerId };
      return;
    }
    drag = { slot: p.slot, y: e.clientY, level: dmx.pb[p.slot]?.level ?? 0, moved: false, id: e.pointerId };
  }
  function padMove(e: PointerEvent, p: Playback) {
    if (!drag || drag.id !== e.pointerId || p.button === 'flash') return;
    const dy = drag.y - e.clientY;
    if (!drag.moved && Math.abs(dy) < 14) return; // seuil : un simple toucher reste un GO
    drag.moved = true;
    const v = Math.max(0, Math.min(1, drag.level + dy / 180));
    live(`pb${p.slot}`, { t: 'playbackLevel', slot: p.slot, v });
  }
  function padUp(e: PointerEvent, p: Playback) {
    if (!drag || drag.id !== e.pointerId) return;
    if (p.button === 'flash') cmd({ t: 'playbackFlash', slot: p.slot, on: false });
    else if (!drag.moved) {
      cmd({ t: 'playbackToggle', slot: p.slot });
      buzz();
    }
    drag = null;
  }

  // ---- Effets
  let fxBy = $derived(Object.fromEntries(CATEGORIES.map((c) => [c.key, dmx.fx.filter((e) => e.category === c.key).sort((a, b) => a.slot - b.slot)])));
  function bpm(delta: number) {
    cmd({ t: 'bpm', bpm: Math.max(20, Math.min(300, Math.round(dmx.bpm + delta))) });
  }

  // ---- Écran allumé pendant l'utilisation (HTTPS seulement).
  let wake: { release(): Promise<void> } | null = null;
  async function keepAwake() {
    try {
      if (document.visibilityState === 'visible' && 'wakeLock' in navigator) {
        wake = await (navigator as unknown as { wakeLock: { request(t: string): Promise<{ release(): Promise<void> }> } }).wakeLock.request('screen');
      }
    } catch {
      wake = null;
    }
  }
  $effect(() => {
    keepAwake();
    const onVis = () => document.visibilityState === 'visible' && keepAwake();
    document.addEventListener('visibilitychange', onVis);
    return () => {
      document.removeEventListener('visibilitychange', onVis);
      wake?.release();
    };
  });

  const standalone = matchMedia('(display-mode: standalone)').matches;
  function fullscreen() {
    if (document.fullscreenElement) document.exitFullscreen();
    else document.documentElement.requestFullscreen?.();
  }
</script>

<svelte:window bind:innerWidth={width} />

<div class="remote">
  <header>
    <span class={['dot', { ok: dmx.online }]}></span>
    <span class="proj">{dmx.project.name ?? 'Sans titre'}</span>
    <span class="spacer"></span>
    {#if !standalone}<button class="icon" onclick={fullscreen} aria-label="Plein écran">⛶</button>{/if}
    <ResetButton big />
    <button class={['bo', { on: dmx.blackout }]} onclick={() => (cmd({ t: 'blackout', on: !dmx.blackout }), buzz(25))}>Blackout</button>
  </header>
  <div class="quickrow"><QuickButtons big /></div>

  {#if !dmx.online}
    <div class="offline">Console injoignable — vérifiez le Wi-Fi et que LumiDMX tourne sur le PC. Nouvelle tentative…</div>
  {/if}

  {#if wide}
    <!-- Tablette en largeur : Live toujours visible, panneau latéral (3D, effets, masters). -->
    <div class={['split', { progmode: left === 'prog' }]}>
      <main class={['col', { progcol: left === 'prog' }]}>
        <div class="seg two">
          <button class={{ sel: left === 'live' }} onclick={() => (left = 'live')}>▦ Live</button>
          <button class={{ sel: left === 'prog' }} onclick={() => (left = 'prog')}>✎ Programmer</button>
        </div>
        {#if left === 'prog'}<div class="progwrap"><ProgrammerView /></div>{:else}{@render liveView()}{/if}
      </main>
      <aside class="col side">
        <div class="seg">
          {#each SIDE as [k, label]}
            <button class={{ sel: side === k }} onclick={() => (side = k)}>{label}</button>
          {/each}
        </div>
        {#if side === 'viz'}{@render vizView()}{:else if side === 'fx'}{@render fxView()}{:else}{@render mastersView()}{/if}
      </aside>
    </div>
  {:else}
    <main class={{ full3d: tab === 'viz', progcol: tab === 'prog' }}>
      {#if tab === 'live'}{@render liveView()}{:else if tab === 'prog'}<div class="progwrap"><ProgrammerView /></div>{:else if tab === 'fx'}{@render fxView()}{:else if tab === 'viz'}{@render vizView()}{:else}{@render mastersView()}{/if}
    </main>
    <nav>
      <button class={{ sel: tab === 'live' }} onclick={() => (tab = 'live')}><span>▦</span>Live</button>
      <button class={{ sel: tab === 'prog' }} onclick={() => (tab = 'prog')}><span>✎</span>Prog.</button>
      <button class={{ sel: tab === 'fx' }} onclick={() => (tab = 'fx')}><span>✺</span>Effets</button>
      <button class={{ sel: tab === 'masters' }} onclick={() => (tab = 'masters')}><span>◐</span>Masters</button>
      <button class={{ sel: tab === 'viz' }} onclick={() => (tab = 'viz')}><span>◭</span>3D</button>
    </nav>
  {/if}
</div>

{#snippet vizView()}
  {#await import('./viz/RemoteViz.svelte')}
    <p class="hint">Chargement de la vue 3D…</p>
  {:then m}
    <m.default />
  {/await}
{/snippet}

{#snippet liveView()}
      {#if usedPages.length > 1}
        <div class="pages">
          {#each Array.from({ length: PAGES }, (_, i) => i).filter((p) => usedPages.includes(p)) as p}
            <button class={['chip', { sel: p === page, active: pageActive(p) }]} onclick={() => (page = p)}>{dmx.livePages[p] || `Page ${p + 1}`}</button>
          {/each}
        </div>
      {/if}
      {#if pads.length}
        <div class="pads">
          {#each pads as p (p.slot)}
            {@render pad(p, dmx.pb[p.slot])}
          {/each}
        </div>
        <p class="hint">Toucher : GO (ou flash ⚡). Glisser vers le haut / le bas : niveau.</p>
      {:else}
        <p class="empty">Aucune scène sur les pages Live. Affectez-les depuis le PC (onglet Live ou Scènes).</p>
      {/if}
      <button class="wide" onclick={() => (cmd({ t: 'playbackReleaseAll' }), buzz(25))}>Tout relâcher</button>
{/snippet}

{#snippet fxView()}
      <section class="tempo">
        <button class="pm" onclick={() => bpm(-1)} aria-label="BPM moins">−</button>
        <div class="bpm"><span class={['beat', { on: dmx.beat % 2 === 0 }]}></span><b>{Math.round(dmx.bpm)}</b> BPM</div>
        <button class="pm" onclick={() => bpm(1)} aria-label="BPM plus">+</button>
        <button class="tap" onpointerdown={() => (cmd({ t: 'tap' }), buzz(8))}>TAP</button>
        <MusicButton remote />
      </section>
      {#each playingChasers() as c (c.chaser.id)}
        <section class="fxcat">
          <h3>Chaser « {c.chaser.name} » · {stepLabel(c.chaser)} par pas</h3>
          <ChaserBeats chaser={c.chaser} />
        </section>
      {/each}
      {#each CATEGORIES as c}
        <section class="fxcat">
          <h3>{c.label}</h3>
          {#if fxBy[c.key].length === 0}
            <p class="hint">Aucun effet — créez-les dans l'onglet FX du PC.</p>
          {/if}
          {#each fxBy[c.key] as e (e.id)}
            <div class={['fx', { on: e.on }]}>
              <button class="fxbtn" onclick={() => (cmd({ t: 'fxToggle', id: e.id, on: null }), buzz())}>
                <span class="fxname">{c.label} {e.slot + 1}</span>
                <small>{SHAPE_LABEL[e.shape] ?? e.shape} · {e.fixtures.length} proj.</small>
                <span class="state">{e.on ? 'ON' : 'OFF'}</span>
              </button>
              <input type="range" min="0" max="1" step="0.01" value={e.params.level} aria-label="Niveau"
                oninput={(ev) => live(`fx${e.id}`, { t: 'fxUpdate', id: e.id, patch: { level: +ev.currentTarget.value } })} />
            </div>
          {/each}
        </section>
      {/each}
      <button class="wide" onclick={() => (cmd({ t: 'fxAllOff', category: null }), buzz(25))}>Tous les effets OFF</button>
{/snippet}

{#snippet mastersView()}
      <section class="master">
        <label><span>Grand master <b>{Math.round((dmx.master / 255) * 100)}%</b></span>
          <input type="range" min="0" max="255" value={dmx.master} oninput={(e) => live('master', { t: 'master', v: +e.currentTarget.value })} />
        </label>
      </section>
      {#if dmx.atmos.length}
        <section class="groups">
          <h3>Fumée et brouillard</h3>
          <AtmosPanel compact />
        </section>
      {/if}
      <section class="groups">
        <h3>Groupes</h3>
        {#each dmx.groups as g (g.id)}
          <label class={{ low: gm(g.id) < 255 }}>
            <span>{g.name} <b>{Math.round((gm(g.id) / 255) * 100)}%</b></span>
            <input type="range" min="0" max="255" value={gm(g.id)} oninput={(e) => live(`gm${g.id}`, { t: 'groupMaster', group: g.id, v: +e.currentTarget.value })} />
          </label>
        {:else}
          <p class="hint">Aucun groupe.</p>
        {/each}
      </section>
      <a class="full" href="/">Ouvrir l'interface complète</a>
{/snippet}

{#snippet pad(p: Playback, st: PbState | undefined)}
  <button
    class={['pad', { on: st?.on || st?.flash, flash: p.button === 'flash' }]}
    onpointerdown={(e) => padDown(e, p)}
    onpointermove={(e) => padMove(e, p)}
    onpointerup={(e) => padUp(e, p)}
    onpointercancel={(e) => padUp(e, p)}
    oncontextmenu={(e) => e.preventDefault()}
  >
    <span class="lvl" style:height="{(st?.level ?? 0) * 100}%"></span>
    <span class="num">{p.slot + 1}{p.button === 'flash' ? ' ⚡' : ''}</span>
    <span class="name">{targetName(p.target)}</span>
    {#if p.target.kind === 'chaser'}<span class="sub">chaser · pas {(st?.step ?? 0) + 1}</span>{/if}
    {#if p.target.kind === 'cueList'}<span class="sub">{cueLabel(p.target, st?.step, !!st?.on)}</span>{/if}
    <span class="pct">{Math.round((st?.level ?? 0) * 100)}%</span>
  </button>
{/snippet}

<style>
  .quickrow {
    display: flex;
    padding: 6px 10px;
    border-bottom: 1px solid var(--line);
  }
  .remote {
    position: fixed;
    inset: 0;
    display: flex;
    flex-direction: column;
    padding: env(safe-area-inset-top) env(safe-area-inset-right) 0 env(safe-area-inset-left);
    user-select: none;
    -webkit-user-select: none;
    -webkit-tap-highlight-color: transparent;
  }
  header {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--line);
  }
  .dot {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--warn);
    flex: none;
  }
  .dot.ok {
    background: var(--ok);
  }
  .proj {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .spacer {
    flex: 1;
  }
  .icon {
    padding: 6px 10px;
  }
  .bo {
    font-weight: 700;
    padding: 9px 14px;
  }
  .bo.on {
    background: var(--master);
    border-color: var(--master);
    color: #fff;
  }
  .offline {
    background: #4a1d1f;
    color: #ffd7d7;
    padding: 8px 12px;
    font-size: 13px;
  }
  main {
    flex: 1;
    overflow-y: auto;
    padding: 10px 10px 16px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    -webkit-overflow-scrolling: touch;
  }
  main.full3d {
    padding: 6px;
  }
  .split {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1.1fr) minmax(0, 1fr);
  }
  .split .col {
    min-height: 0;
    overflow-y: auto;
  }
  .split.progmode {
    grid-template-columns: minmax(0, 1.6fr) minmax(0, 1fr);
  }
  .split .col:first-child {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 10px 10px 16px;
  }
  .seg.two {
    grid-template-columns: repeat(2, 1fr);
  }
  /* Programmer : la vue gère son propre défilement ; cibles tactiles plus grandes. */
  main.progcol,
  .split .col.progcol {
    overflow: hidden;
  }
  .progwrap {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    margin: 0 -10px -16px;
    user-select: none;
  }
  .progwrap :global(button) {
    min-height: 38px;
  }
  .progwrap :global(input[type='range']) {
    height: 34px;
  }
  .side {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 10px 10px 16px;
    border-left: 1px solid var(--line);
  }
  .seg {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 4px;
    flex: none;
  }
  .seg button {
    padding: 9px 0;
    font-weight: 600;
  }
  .seg .sel {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
  }
  nav {
    display: grid;
    grid-template-columns: repeat(5, 1fr);
    border-top: 1px solid var(--line);
    padding-bottom: env(safe-area-inset-bottom);
    background: var(--panel);
  }
  nav button {
    border: none;
    border-radius: 0;
    background: transparent;
    padding: 8px 0 10px;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    font-size: 12px;
    color: var(--muted);
  }
  nav button span {
    font-size: 20px;
    line-height: 1;
  }
  nav button.sel {
    color: var(--accent);
  }
  .pages {
    display: flex;
    gap: 6px;
    overflow-x: auto;
    flex: none;
  }
  .chip {
    flex: none;
    padding: 6px 12px;
    border-radius: 16px;
  }
  .chip.sel {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
  }
  .chip.active:not(.sel) {
    border-color: var(--accent);
  }
  .pads {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(104px, 1fr));
    gap: 8px;
  }
  .pad {
    position: relative;
    min-height: 96px;
    border-radius: 12px;
    padding: 8px;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    justify-content: flex-end;
    gap: 2px;
    overflow: hidden;
    text-align: left;
    touch-action: none;
    border-width: 2px;
  }
  .pad.on {
    border-color: var(--accent);
    box-shadow: 0 0 14px #f5a62355;
  }
  .lvl {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    background: linear-gradient(to top, #f5a62366, #f5a62322);
    pointer-events: none;
  }
  .num,
  .pct {
    position: absolute;
    top: 6px;
    font-size: 11px;
    color: var(--muted);
    font-family: var(--mono);
  }
  .num {
    left: 8px;
  }
  .pct {
    right: 8px;
  }
  .name {
    position: relative;
    font-weight: 600;
    font-size: 15px;
    line-height: 1.15;
  }
  .sub {
    position: relative;
    font-size: 11px;
    color: var(--accent);
  }
  .hint,
  .empty {
    font-size: 12px;
    color: var(--muted);
    margin: 0;
  }
  .empty {
    padding: 30px 10px;
    text-align: center;
    font-size: 14px;
  }
  .wide {
    padding: 12px;
    font-weight: 600;
  }
  .tempo {
    display: grid;
    grid-template-columns: 52px 1fr 52px 1.2fr 54px;
    gap: 8px;
    align-items: stretch;
  }
  .pm {
    font-size: 22px;
    padding: 0;
  }
  .bpm {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    font-size: 13px;
    color: var(--muted);
  }
  .bpm b {
    font-size: 26px;
    color: var(--text);
    font-family: var(--mono);
  }
  .beat {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--line);
  }
  .beat.on {
    background: var(--accent);
  }
  .tap {
    font-size: 20px;
    font-weight: 800;
    padding: 16px 0;
    background: #2b2212;
    border-color: var(--accent);
    color: var(--accent);
  }
  h3 {
    margin: 0 0 6px;
    font-size: 13px;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--muted);
  }
  .fxcat {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .fx {
    display: grid;
    grid-template-columns: 1fr;
    gap: 6px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 12px;
    padding: 8px;
  }
  .fx.on {
    border-color: var(--accent);
  }
  .fxbtn {
    display: grid;
    grid-template-columns: 1fr auto;
    grid-template-rows: auto auto;
    text-align: left;
    padding: 8px 10px;
    border: none;
    background: var(--track);
  }
  .fxname {
    font-weight: 600;
  }
  .fxbtn small {
    grid-column: 1;
    color: var(--muted);
  }
  .state {
    grid-row: 1 / span 2;
    grid-column: 2;
    align-self: center;
    font-weight: 800;
    color: var(--muted);
  }
  .fx.on .state {
    color: var(--accent);
  }
  input[type='range'] {
    width: 100%;
    height: 34px;
    padding: 0;
    accent-color: var(--accent);
    background: transparent;
    border: none;
  }
  .master label,
  .groups label {
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 14px;
  }
  .master input {
    accent-color: var(--master);
    height: 44px;
  }
  .groups {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .groups label span,
  .master label span {
    display: flex;
    justify-content: space-between;
  }
  .groups .low b {
    color: #f0c75e;
  }
  .full {
    margin-top: 10px;
    text-align: center;
    color: var(--muted);
    font-size: 13px;
  }
</style>
