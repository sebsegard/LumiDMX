<script lang="ts">
  // Fenêtre « Sorties DMX » : état de l'interface USB et réglages Art-Net.
  // Lit dmx.output (USB : périphérique, trames/s, erreur), dmx.artnet (config + état)
  // et dmx.artnetNodes ; envoie `artNetSet` (config complète) et `artNetPoll`
  // (recherche des nœuds sur le réseau). Le moteur gère seul la reconnexion USB.
  import { dmx, cmd, type ArtNetConfig, type ArtNode } from './dmx.svelte';

  import { android, thisDevice } from './platform';

  let { onclose }: { onclose: () => void } = $props();

  // Copie locale éditable ; resynchronisée quand le moteur confirme.
  let cfg = $state<ArtNetConfig>(JSON.parse(JSON.stringify(dmx.artnet.config)));
  $effect(() => {
    cfg = JSON.parse(JSON.stringify(dmx.artnet.config));
  });
  let broadcast = $derived(cfg.target === 'broadcast');
  let ipText = $state(dmx.artnet.config.target === 'broadcast' ? '' : dmx.artnet.config.target);

  function send(patch: Partial<ArtNetConfig>) {
    cmd({ t: 'artNetSet', config: { ...cfg, ...patch } });
  }
  function setMode(bc: boolean) {
    if (bc) send({ target: 'broadcast' });
    else if (ipText.trim()) send({ target: ipText.trim() });
    else cfg.target = '';
  }
  function setIp() {
    const ip = ipText.trim();
    if (ip) send({ target: ip });
  }
  function setUniverse(v: number) {
    if (Number.isFinite(v)) send({ universe: Math.max(0, Math.min(32767, Math.round(v))) });
  }
  // Port-Address : net (0..127) / sous-réseau (0..15) / univers (0..15).
  let split = $derived(`net ${cfg.universe >> 8} · sous-réseau ${(cfg.universe >> 4) & 15} · univers ${cfg.universe & 15}`);

  function use(n: ArtNode, u?: number) {
    ipText = n.ip;
    send({ target: n.ip, universe: u ?? n.universes[0] ?? cfg.universe, enabled: true });
  }
</script>

<div class="backdrop" role="presentation" onclick={onclose}></div>
<div class="panel" role="dialog" aria-label="Sorties DMX">
  <header>
    <h2>Sorties DMX</h2>
    <button onclick={onclose} aria-label="Fermer">✕</button>
  </header>

  {#if !android}
  <section>
    <h3>
      <span class={['dot', !cfg.usb_enabled ? '' : dmx.output.connected ? 'ok' : 'err']}></span>Interface USB (OpenDMX)
      <label class="switch"><input type="checkbox" checked={cfg.usb_enabled} onchange={(e) => send({ usb_enabled: e.currentTarget.checked })} /> Activée</label>
    </h3>
    {#if !cfg.usb_enabled}
      <p class="muted">Rien n'est envoyé en USB, et l'interface n'est pas cherchée. Les projecteurs qui y sont reliés ne reçoivent plus de signal.</p>
    {:else if dmx.output.connected}
      <p>{dmx.output.device} — {dmx.output.fps.toFixed(0)} trames/s</p>
    {:else}
      <p class="muted">{dmx.output.error ?? 'en attente'} — nouvelle tentative toutes les 2 s.</p>
    {/if}
    {#if dmx.universes > 1 || cfg.usb_universe > 0}
      <div class="row">
        <span class="lbl">Univers</span>
        <select value={cfg.usb_universe} onchange={(e) => send({ usb_universe: +e.currentTarget.value })}>
          {#each Array.from({ length: Math.max(dmx.universes, cfg.usb_universe + 1) }, (_, u) => u) as u}
            <option value={u}>Univers {u + 1}{u >= dmx.universes ? ' (absent du projet)' : ''}</option>
          {/each}
        </select>
        <span class="muted small">L'interface USB transmet un seul univers.</span>
      </div>
    {/if}
  </section>
  {/if}

  <section>
    <h3>
      <span class={['dot', !cfg.enabled ? '' : dmx.artnet.status.sending ? 'ok' : 'err']}></span>Art-Net (réseau)
      <label class="switch"><input type="checkbox" checked={cfg.enabled} onchange={(e) => send({ enabled: e.currentTarget.checked })} /> Activé</label>
    </h3>
    <p class="muted">
      Envoie {dmx.universes > 1 ? `les ${dmx.universes} univers du projet` : "l'univers"}{android ? '' : " en même temps que l'interface USB"}, vers un nœud Art-Net (boîtier réseau → DMX) ou des projecteurs compatibles.
    </p>
    {#if cfg.enabled}
      <p class={dmx.artnet.status.error ? 'err' : 'ok'}>
        {dmx.artnet.status.error ?? (dmx.artnet.status.sending ? `Envoi en cours vers ${broadcast ? 'tous les nœuds (broadcast)' : cfg.target}` : 'Démarrage…')}
      </p>
    {/if}

    <div class="row">
      <span class="lbl">Destination</span>
      <div class="seg">
        <button class={{ sel: broadcast }} onclick={() => setMode(true)}>Tous (broadcast)</button>
        <button class={{ sel: !broadcast }} onclick={() => setMode(false)}>Adresse IP</button>
      </div>
      {#if !broadcast}
        <input class="ip" placeholder="ex. 192.168.1.50" bind:value={ipText} onchange={setIp} onkeydown={(e) => e.key === 'Enter' && setIp()} />
      {/if}
    </div>
    <div class="row">
      <span class="lbl">{dmx.universes > 1 ? 'Univers Art-Net du 1er' : 'Univers'}</span>
      <input type="number" min="0" max="32767" value={cfg.universe} onchange={(e) => setUniverse(+e.currentTarget.value)} />
      <span class="muted small">{split}</span>
    </div>
    {#if dmx.universes > 1}
      <p class="muted small">
        {#each Array.from({ length: dmx.universes }, (_, u) => u) as u}{u ? ' · ' : ''}DMX {u + 1} → Art-Net {cfg.universe + u}{/each}
      </p>
    {/if}
    <p class="muted small">Univers 0 = le premier. Certains nœuds numérotent à partir de 1 : si rien ne s'allume, essayez 1.</p>

    <div class="row">
      <button onclick={() => cmd({ t: 'artNetPoll' })} disabled={dmx.artnetNodes.searching}>
        {dmx.artnetNodes.searching ? 'Recherche…' : '🔍 Rechercher les nœuds'}
      </button>
    </div>
    {#if dmx.artnetNodes.nodes.length}
      <table>
        <thead><tr><th>Nœud</th><th>IP</th><th>Sorties</th><th></th></tr></thead>
        <tbody>
          {#each dmx.artnetNodes.nodes as n}
            <tr>
              <td title={n.long_name}>{n.name || n.long_name || '—'}</td>
              <td class="mono">{n.ip}</td>
              <td>
                {#each n.universes as u}
                  <button class="chip" title="Utiliser ce nœud, univers {u}" onclick={() => use(n, u)}>U {u}</button>
                {:else}<span class="muted">—</span>{/each}
              </td>
              <td><button onclick={() => use(n)}>Utiliser</button></td>
            </tr>
          {/each}
        </tbody>
      </table>
    {:else if dmx.artnetNodes.done}
      <p class="muted small">Aucun nœud n'a répondu. {android
          ? 'Vérifiez que la tablette est sur le même Wi-Fi que le nœud.'
          : 'Vérifiez que le PC est sur le même réseau que le nœud (câble ou Wi-Fi) et que le pare-feu Windows autorise LumiDMX (UDP 6454).'}</p>
    {/if}
  </section>
  <p class="muted small">Réglages enregistrés sur {thisDevice} (pas dans le projet).</p>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: #0009;
    z-index: 20;
  }
  .panel {
    position: fixed;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    width: min(620px, 94vw);
    max-height: 92vh;
    overflow-y: auto;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 12px;
    padding: 16px 18px;
    z-index: 21;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  h2 {
    margin: 0;
    font-size: 17px;
  }
  h3 {
    margin: 0;
    font-size: 14px;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 8px;
    background: var(--bg);
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 12px;
  }
  p {
    margin: 0;
    font-size: 13px;
  }
  .muted {
    color: var(--muted);
  }
  .small {
    font-size: 12px;
  }
  .err {
    color: var(--warn);
  }
  .ok {
    color: var(--ok);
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
  .switch {
    margin-left: auto;
    display: flex;
    gap: 6px;
    align-items: center;
    font-weight: normal;
    font-size: 13px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .lbl {
    width: 80px;
    font-size: 13px;
  }
  .seg {
    display: flex;
    gap: 4px;
  }
  .seg .sel {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
  }
  .ip {
    width: 150px;
    font-family: var(--mono);
  }
  input[type='number'] {
    width: 90px;
  }
  table {
    border-collapse: collapse;
    font-size: 13px;
    width: 100%;
  }
  th,
  td {
    text-align: left;
    padding: 4px 6px;
    border-bottom: 1px solid var(--line);
  }
  th {
    color: var(--muted);
    font-weight: normal;
  }
  .mono {
    font-family: var(--mono);
  }
  .chip {
    padding: 2px 8px;
    border-radius: 12px;
    margin-right: 4px;
  }
</style>
