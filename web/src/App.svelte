<script lang="ts">
  // Racine de l'interface. Trois modes selon l'URL :
  //  - /?viz    : visualiseur 3D seul (VizWindow), pour un 2e écran ;
  //  - /?remote : télécommande tactile pour téléphone (RemoteApp) ;
  //  - sinon    : console complète = bandeau + une vue par onglet.
  // Le bandeau porte les commandes globales : nom du projet (clic = enregistrer),
  // état des sorties DMX (ouvre OutputPanel), grand master (live 'master'),
  // boutons rapides Strobe/Magic/Blinder, Reset (ResetButton), Blackout (cmd 'blackout') et QR code téléphone.
  // L'onglet courant est reflété dans l'ancre de l'URL (#live, #fx…) pour survivre au rechargement.
  // connect() ouvre ici l'unique WebSocket partagée par toutes les vues (via dmx.svelte.ts).
  import ProgrammerView from './lib/ProgrammerView.svelte';
  import PatchView from './lib/PatchView.svelte';
  import ChannelsView from './lib/ChannelsView.svelte';
  import ProjectView from './lib/ProjectView.svelte';
  import ScenesView from './lib/ScenesView.svelte';
  import LiveView from './lib/LiveView.svelte';
  import FxView from './lib/FxView.svelte';
  import MidiView from './lib/MidiView.svelte';
  import TimelineView from './lib/TimelineView.svelte';
  // Vues 3D chargées à la demande (Three.js pèse lourd pour le téléphone).
  const loadStage = () => import('./lib/StageView.svelte');
  const loadViz = () => import('./lib/VizWindow.svelte');
  import { dmx, connect, cmd, live } from './lib/dmx.svelte';
  import { saveProject } from './lib/project';
  import { onKeyDown, onKeyUp } from './lib/keys';
  import RemoteApp from './lib/RemoteApp.svelte';
  import PhonePanel from './lib/PhonePanel.svelte';
  import QuickButtons from './lib/QuickButtons.svelte';
  import OutputPanel from './lib/OutputPanel.svelte';
  import ResetButton from './lib/ResetButton.svelte';

  connect();

  /** Fenêtre de visualisation seule (/?viz), pour un 2e écran. */
  const vizOnly = new URLSearchParams(location.search).has('viz');
  /** Télécommande tactile (/?remote, ou application installée). */
  const remote = new URLSearchParams(location.search).has('remote');
  /** Interface complète ouverte sur un téléphone : on propose la télécommande. */
  const onPhone = matchMedia('(pointer: coarse)').matches && Math.min(screen.width, screen.height) < 820;
  let phonePanel = $state(false);
  let outputPanel = $state(false);
  let artnetOk = $derived(dmx.artnet.config.enabled && dmx.artnet.status.sending);

  const TABS = [
    ['projet', 'Projet'],
    ['live', 'Live'],
    ['fx', 'FX'],
    ['programmer', 'Programmer'],
    ['scenes', 'Scènes'],
    ['timeline', 'Timeline'],
    ['patch', 'Patch'],
    ['canaux', 'Canaux'],
    ['plateau', '3D'],
    ['midi', 'MIDI ⌨'],
  ] as const;
  type Tab = (typeof TABS)[number][0];

  const fromHash = (): Tab | null => {
    const h = location.hash.slice(1);
    return TABS.some(([k]) => k === h) ? (h as Tab) : null;
  };
  let tab = $state<Tab>(fromHash() ?? 'programmer');
  $effect(() => {
    if (!vizOnly && !remote) history.replaceState(null, '', `#${tab}`);
  });
  $effect(() => {
    const onHash = () => (tab = fromHash() ?? tab);
    window.addEventListener('hashchange', onHash);
    return () => window.removeEventListener('hashchange', onHash);
  });

  // Ctrl+S (Cmd+S sur Mac) : enregistrer le projet.
  function onKey(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
      e.preventDefault();
      saveProject(e.shiftKey);
      return;
    }
    onKeyDown(e); // raccourcis clavier (scènes, chasers, effets…)
  }
</script>

<svelte:window onkeydown={onKey} onkeyup={onKeyUp} />

{#if vizOnly}
  {#await loadViz() then m}<m.default />{/await}
{:else if remote}
  <RemoteApp />
{:else}
{#if onPhone}
  <a class="phonebar" href="/?remote">📱 Passer en mode télécommande</a>
{/if}
<header>
  <div class="brand">LumiDMX</div>
  <button
    class={['projname', { dirty: dmx.project.dirty }]}
    title={dmx.project.dirty ? 'Modifications non enregistrées — cliquer pour enregistrer (Ctrl+S)' : 'Projet enregistré'}
    onclick={() => saveProject()}
  >
    <span class="pdot"></span>{dmx.project.name ?? 'Sans titre'}
  </button>
  <nav class="tabs">
    {#each TABS as [k, label]}
      <button class={['tab', { on: tab === k }]} onclick={() => (tab = k)}>{label}</button>
    {/each}
  </nav>
  <button class="status" title="Sorties DMX (USB, Art-Net) — {dmx.output.error ?? dmx.output.device}" onclick={() => (outputPanel = true)}>
    <span class={['dot', { ok: dmx.online }]} title={dmx.online ? 'Moteur connecté' : 'Moteur déconnecté'}></span>
    <span class={['dot', dmx.output.connected || artnetOk ? 'ok' : 'err']}></span>
    {#if !dmx.online}
      <span class="error">Moteur déconnecté</span>
    {:else if dmx.output.connected}
      <span>DMX {dmx.output.fps.toFixed(0)} Hz{artnetOk ? ' + Art-Net' : ''}</span>
    {:else if artnetOk}
      <span>Art-Net</span>
    {:else}
      <span class="error">DMX : {dmx.artnet.config.enabled ? (dmx.artnet.status.error ?? 'Art-Net…') : (dmx.output.error ?? 'en attente')}</span>
    {/if}
  </button>
  <div class="spacer"></div>
  <label class="master" title="Grand master (intensités)">
    <span>Master</span>
    <input
      type="range"
      min="0"
      max="255"
      value={dmx.master}
      oninput={(e) => live('master', { t: 'master', v: +e.currentTarget.value })}
    />
    <span class="mono">{Math.round((dmx.master / 255) * 100)}%</span>
  </label>
  <QuickButtons />
  <ResetButton />
  <button class={['danger', { on: dmx.blackout }]} onclick={() => cmd({ t: 'blackout', on: !dmx.blackout })}>
    Blackout
  </button>
  <button class="phone" title="Télécommande sur téléphone (QR code)" onclick={() => (phonePanel = true)}>📱</button>
</header>
{#if phonePanel}<PhonePanel onclose={() => (phonePanel = false)} />{/if}
{#if outputPanel}<OutputPanel onclose={() => (outputPanel = false)} />{/if}

{#if tab === 'projet'}
  <ProjectView />
{:else if tab === 'live'}
  <LiveView />
{:else if tab === 'fx'}
  <FxView />
{:else if tab === 'midi'}
  <MidiView />
{:else if tab === 'programmer'}
  <ProgrammerView />
{:else if tab === 'scenes'}
  <ScenesView />
{:else if tab === 'timeline'}
  <TimelineView />
{:else if tab === 'patch'}
  <PatchView />
{:else if tab === 'plateau'}
  {#await loadStage()}
    <p class="loading">Chargement du visualiseur 3D…</p>
  {:then m}
    <m.default />
  {/await}
{:else}
  <ChannelsView />
{/if}
{/if}

{#if dmx.error}
  <div class="toast" role="alert">{dmx.error}</div>
{/if}

<style>
  header {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 8px 14px;
    border-bottom: 1px solid var(--line);
    flex-wrap: wrap;
  }
  .brand {
    font-weight: 700;
    letter-spacing: 0.04em;
  }
  .projname {
    display: flex;
    align-items: center;
    gap: 6px;
    max-width: 22ch;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: 13px;
    padding: 5px 10px;
  }
  .pdot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--ok);
    flex: none;
  }
  .projname.dirty {
    border-color: var(--accent);
  }
  .projname.dirty .pdot {
    background: var(--accent);
  }
  .tabs {
    display: flex;
    gap: 4px;
  }
  .tab {
    border-color: transparent;
    background: transparent;
  }
  .tab.on {
    background: var(--panel);
    border-color: var(--line);
    box-shadow: inset 0 -2px var(--accent);
  }
  .status {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 40ch;
    background: transparent;
    border-color: transparent;
    padding: 4px 6px;
  }
  .status:hover {
    border-color: var(--line);
  }
  .error {
    color: var(--warn);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--muted);
    flex: none;
  }
  .dot.ok {
    background: var(--ok);
  }
  .dot.err {
    background: var(--warn);
  }
  .spacer {
    flex: 1;
  }
  .master {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    color: var(--muted);
  }
  .master input {
    width: 140px;
    accent-color: var(--master);
  }
  .mono {
    font-family: var(--mono);
    width: 4ch;
    text-align: right;
  }
  .phone {
    padding: 6px 9px;
  }
  .phonebar {
    display: block;
    text-align: center;
    padding: 8px;
    background: var(--accent);
    color: #111;
    font-weight: 600;
    text-decoration: none;
  }
  .loading {
    padding: 20px;
    color: var(--muted);
  }
  .toast {
    position: fixed;
    left: 50%;
    bottom: 18px;
    transform: translateX(-50%);
    background: var(--master);
    color: #fff;
    padding: 10px 16px;
    border-radius: 8px;
    box-shadow: 0 4px 16px #0008;
    max-width: 90vw;
    z-index: 10;
  }
  @media (max-width: 1200px) {
    header {
      gap: 8px;
    }
    .brand,
    .master > span:first-child {
      display: none;
    }
    .master input {
      width: 100px;
    }
    .status {
      max-width: 14ch;
    }
    .status > span:not(.dot) {
      display: none;
    }
    .tab {
      padding: 7px 9px;
    }
  }
  @media (max-width: 800px) {
    header {
      gap: 8px;
    }
    .master input {
      width: 90px;
    }
  }
</style>
