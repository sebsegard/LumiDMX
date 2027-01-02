<script lang="ts">
  // Racine de l'interface. Trois modes selon l'URL :
  //  - /?viz    : visualiseur 3D seul (VizWindow), pour un 2e écran ;
  //  - /?remote : télécommande tactile pour téléphone (RemoteApp) ;
  //  - sinon    : console complète = bandeau + une vue par onglet.
  // Le bandeau porte les commandes globales : nom du projet (clic = enregistrer),
  // état des sorties DMX (ouvre OutputPanel), TAP tempo (cmd 'tap'), sur une seule ligne,
  // boutons rapides Strobe/Magic/Blinder, Reset (ResetButton), Blackout (cmd 'blackout') et fenêtre 3D.
  // Les réglages (boutons rapides, télécommande, vue 3D) sont dans l'onglet Projet.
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
  import { dmx, connect, cmd } from './lib/dmx.svelte';
  import { saveProject } from './lib/project';
  import { onKeyDown, onKeyUp } from './lib/keys';
  import RemoteApp from './lib/RemoteApp.svelte';
  import { view3d } from './lib/use3d.svelte';
  import MusicButton from './lib/MusicButton.svelte';
  import QuickButtons from './lib/QuickButtons.svelte';
  import OutputPanel from './lib/OutputPanel.svelte';
  import ResetButton from './lib/ResetButton.svelte';
  import AtmosPanel from './lib/AtmosPanel.svelte';
  import { android, openViz } from './lib/platform';

  connect();

  /** Fenêtre de visualisation seule (/?viz), pour un 2e écran. */
  const vizOnly = new URLSearchParams(location.search).has('viz');
  /** Télécommande tactile (/?remote, ou application installée). */
  const remote = new URLSearchParams(location.search).has('remote');
  /** Interface complète ouverte sur un téléphone : on propose la télécommande. */
  const onPhone = !android && matchMedia('(pointer: coarse)').matches && Math.min(screen.width, screen.height) < 820;

  let outputPanel = $state(false);
  let musicTempo = $derived(dmx.sound.config.enabled && dmx.sound.config.follow);
  let usbState = $derived(!dmx.artnet.config.usb_enabled ? '' : dmx.output.connected ? 'ok' : 'err');
  let netState = $derived(!dmx.artnet.config.enabled ? '' : dmx.artnet.status.sending ? 'ok' : 'err');
  let outputsTitle = $derived(
    [
      ...(android ? [] : [`USB : ${usbState === 'ok' ? `${dmx.output.device}, ${dmx.output.fps.toFixed(0)} trames/s` : usbState ? (dmx.output.error ?? 'en attente') : 'désactivée'}`]),
      `Art-Net : ${netState === 'ok' ? 'envoi en cours' : netState ? (dmx.artnet.status.error ?? 'démarrage') : 'désactivé'}`,
      'Cliquer pour activer, désactiver ou régler les sorties',
    ].join('\n')
  );

  const ALL_TABS = [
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
  type Tab = (typeof ALL_TABS)[number][0];
  let TABS = $derived(ALL_TABS.filter(([k]) => !(android && k === 'midi') && !(k === 'plateau' && !view3d.on)));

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
  <!-- Un voyant par sortie : gris = désactivée, vert = envoie, rouge = activée mais en défaut. -->
  <button class="status" title={outputsTitle} onclick={() => (outputPanel = true)}>
    {#if !dmx.online}
      <span class="dot err"></span><span class="error">Moteur déconnecté</span>
    {:else}
      {#if !android}<span class="out"><span class={['dot', usbState]}></span><span>USB</span></span>{/if}
      <span class="out"><span class={['dot', netState]}></span><span>Art-Net</span></span>
    {/if}
  </button>
  <div class="spacer"></div>
  <!-- Tempo des effets : TAP à la main, ou la musique ; puis sa valeur et ce qui la donne. -->
  <div class="tempo">
    <button class="tap" title="Tapez en rythme pour régler le tempo des effets ; il ne suit alors plus la musique" onpointerdown={() => cmd({ t: 'tap' })}>TAP</button>
    {#if !android}<MusicButton />{/if}
    <div class="bpm" title={`Tempo des effets : ${dmx.bpm.toFixed(1)} BPM, ${musicTempo ? 'donné par la musique' : 'réglé à la main'}`}>
      <span class={['beat', { odd: dmx.beat % 2 === 1 }]}></span>
      <span class="mono">{dmx.bpm.toFixed(0)}</span>
      <span class="from">{musicTempo ? '♫' : '☝'}</span>
    </div>
  </div>
  {#if dmx.master < 255}
    <!-- Le grand master n'a plus de fader ici (télécommande, MIDI) : témoin s'il est baissé. -->
    <button class="gm" title="Grand master baissé (télécommande ou MIDI) — cliquer pour le remettre à 100 %" onclick={() => cmd({ t: 'master', v: 255 })}>
      Master {Math.round((dmx.master / 255) * 100)}%
    </button>
  {/if}
  {#if dmx.atmos.length}
    <!-- Machines à fumée : témoin et accès au panneau ; absent sans machine dans le patch. -->
    <button
      class={['smoke', { run: dmx.atmos.some((a) => a.on), blow: dmx.atmos.some((a) => a.blowing) }]}
      title={`Fumée : ${dmx.atmos.some((a) => a.blowing) ? 'souffle en ce moment' : dmx.atmos.some((a) => a.on) ? 'en marche' : 'à l’arrêt'} — cliquer pour régler`}
      aria-label="Machines à fumée"
      onclick={() => (dmx.atmosOpen = true)}>☁</button>
  {/if}
  <QuickButtons />
  <ResetButton />
  <button class={['danger', { on: dmx.blackout }]} onclick={() => cmd({ t: 'blackout', on: !dmx.blackout })}>
    Blackout
  </button>
  {#if !android && view3d.on}<button class="viz" title="Ouvrir la vue 3D dans une fenêtre à part (2e écran)" onclick={openViz}>⧉ 3D</button>{/if}

</header>

{#if outputPanel}<OutputPanel onclose={() => (outputPanel = false)} />{/if}
{#if dmx.atmosOpen}
  <div class="backdrop" role="presentation" onclick={() => (dmx.atmosOpen = false)}></div>
  <div class="atmos" role="dialog" aria-label="Fumée et brouillard">
    <div class="atmoshead">
      <h2>Fumée et brouillard</h2>
      <button onclick={() => (dmx.atmosOpen = false)} aria-label="Fermer">✕</button>
    </div>
    <p>Indépendantes de l'éclairage : ni les scènes, ni le Blackout, ni le Reset ne les arrêtent.</p>
    <AtmosPanel />
  </div>
{/if}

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
  .smoke {
    font-size: 16px;
    line-height: 1;
    color: var(--muted);
  }
  .smoke.run {
    color: var(--ok);
    border-color: var(--ok);
  }
  .smoke.blow {
    background: var(--ok);
    color: #fff;
  }
  .backdrop {
    position: fixed;
    inset: 0;
    background: #0009;
    z-index: 20;
  }
  .atmos {
    position: fixed;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    width: min(520px, 94vw);
    max-height: 92vh;
    overflow-y: auto;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 12px;
    padding: 16px 18px;
    z-index: 21;
  }
  .atmoshead {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .atmoshead h2 {
    margin: 0;
    font-size: 16px;
  }
  .atmos p {
    font-size: 12px;
    color: var(--muted);
    margin: 6px 0 12px;
  }
  header {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--line);
    /* Une seule ligne : l'état des sorties se réduit d'abord à ses voyants ; sur écran étroit, les
       onglets défilent horizontalement. */
    flex-wrap: nowrap;
  }
  header > :global(*) {
    flex-shrink: 0;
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
    gap: 2px;
    flex-shrink: 1 !important;
    min-width: 0;
    overflow-x: auto;
    scrollbar-width: none;
  }
  .tabs::-webkit-scrollbar {
    display: none;
  }
  .tab {
    border-color: transparent;
    background: transparent;
    padding: 7px 10px;
    white-space: nowrap;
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
    max-width: 32ch;
    flex-shrink: 50 !important; /* se réduit bien avant les onglets */
    min-width: 34px;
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
  .out {
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .out + .out {
    margin-left: 4px;
  }
  .dot.ok {
    background: var(--ok);
    animation: sending 1.6s ease-in-out infinite;
  }
  @keyframes sending {
    50% {
      opacity: 0.45;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .dot.ok {
      animation: none;
    }
  }
  .dot.err {
    background: var(--warn);
  }
  .spacer {
    flex: 1 1 0;
    min-width: 0;
  }
  .gm {
    border-color: var(--master);
    color: var(--master);
    font-size: 12px;
    white-space: nowrap;
  }
  .tempo {
    display: flex;
    flex: none;
    gap: 3px;
  }
  .tap {
    touch-action: manipulation;
    font-weight: 700;
    letter-spacing: 0.08em;
  }
  .bpm {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 8px;
    cursor: default;
  }
  .from {
    color: var(--accent);
    font-size: 13px;
    line-height: 1;
  }
  .tap:active {
    background: var(--accent);
    color: #111;
  }
  .beat {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--accent);
    animation: flash 0.25s ease-out;
  }
  /* Deux animations identiques : changer de nom à chaque temps relance l'animation. */
  .beat.odd {
    animation-name: flash2;
  }
  @keyframes flash {
    from { box-shadow: 0 0 0 5px #f5a62366; background: #fff; }
  }
  @keyframes flash2 {
    from { box-shadow: 0 0 0 5px #f5a62366; background: #fff; }
  }
  .mono {
    font-family: var(--mono);
    font-size: 12px;
    color: var(--muted);
    width: 3ch;
    text-align: right;
  }
  .viz {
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
  @media (max-width: 1600px) {
    .brand {
      display: none;
    }
  }

  @media (max-width: 1500px) {
    .out > span:not(.dot) {
      display: none;
    }
  }
  @media (max-width: 1450px) {
    header {
      gap: 8px;
    }
    .tab {
      padding: 7px 8px;
    }
  }
  /* Écran étroit : onglets resserrés ; s'il manque encore de la place, ils défilent. */
  @media (max-width: 1300px) {
    header {
      gap: 6px;
      padding: 6px 8px;
    }
    header :global(button) {
      padding: 6px 8px;
      font-size: 13px;
    }
    header .tab {
      padding: 6px 5px;
    }
  }
  @media (max-width: 800px) {
    header {
      gap: 6px;
      padding: 6px 8px;
    }
    .bpm .from {
      display: none;
    }
  }
</style>
