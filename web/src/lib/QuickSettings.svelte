<script lang="ts">
  // Réglages des boutons rapides Strobe / Magic / Blinder (onglet Projet) : groupes visés,
  // maintenu ou marche / arrêt, vitesse, fondu. Commande `quickSet`, stockée dans le projet.
  // Les boutons eux-mêmes sont dans le bandeau et la télécommande (QuickButtons).
  import { dmx, cmd, type QuickKind, type QuickButton } from './dmx.svelte';

  const BUTTONS: [QuickKind, string][] = [
    ['strobe', 'Strobe'],
    ['magic', 'Magic'],
    ['blinder', 'Blinder'],
  ];

  const conf = (k: QuickKind) => dmx.quick.config[k];
  // Le moteur attend la config complète : copie profonde (proxy $state → objet simple) + modification.
  function set(k: QuickKind, patch: Partial<QuickButton>) {
    cmd({ t: 'quickSet', kind: k, button: { ...JSON.parse(JSON.stringify(conf(k))), ...patch } });
  }
  function toggleGroup(k: QuickKind, g: number) {
    const cur = conf(k).groups;
    set(k, { groups: cur.includes(g) ? cur.filter((x) => x !== g) : [...cur, g] });
  }
</script>

<div class="cols">
  {#each BUTTONS as [k, label] (k)}
    <section>
      <h4>{label}</h4>
      <div class="chips">
        <button class={['chip', { on: !conf(k).groups.length }]} onclick={() => set(k, { groups: [] })}>Toutes</button>
        {#each dmx.groups as g (g.id)}
          <button class={['chip', { on: conf(k).groups.includes(g.id) }]} onclick={() => toggleGroup(k, g.id)}>{g.name}</button>
        {/each}
      </div>
      <div class="opts">
        <label><input type="radio" checked={conf(k).hold} onchange={() => set(k, { hold: true })} /> Maintenu</label>
        <label><input type="radio" checked={!conf(k).hold} onchange={() => set(k, { hold: false })} /> Marche / arrêt</label>
      </div>
      {#if k === 'strobe'}
        <div class="opts">
          <label><input type="radio" checked={conf(k).white} onchange={() => set(k, { white: true })} /> Blanc</label>
          <label><input type="radio" checked={!conf(k).white} onchange={() => set(k, { white: false })} /> Couleurs en cours</label>
        </div>
        <label class="rate">Vitesse <em>{conf(k).rate.toFixed(1)} éclairs/s</em>
          <input type="range" min="1" max="20" step="0.5" value={conf(k).rate} onchange={(e) => set(k, { rate: +e.currentTarget.value })} />
        </label>
      {/if}
      {#if k === 'blinder'}
        <label class="rate">Fondu de sortie <em>{conf(k).fadeOutMs ? `${(conf(k).fadeOutMs / 1000).toFixed(1)} s` : 'aucun (coupure nette)'}</em>
          <input type="range" min="0" max="5" step="0.1" value={(conf(k).fadeOutMs ?? 0) / 1000} onchange={(e) => set(k, { fadeOutMs: Math.round(+e.currentTarget.value * 1000) })} />
        </label>
      {/if}
      {#if k === 'magic'}<p class="hint">Suit le tempo (BPM / Tap). Un nouveau motif toutes les 8 temps.</p>{/if}
    </section>
  {/each}
</div>

<style>
  .cols {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(230px, 1fr));
    gap: 18px;
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  h4 {
    margin: 0;
    font-size: 12px;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--muted);
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .chip {
    font-size: 12px;
    padding: 3px 8px;
  }
  .chip.on {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
  }
  .opts {
    display: flex;
    gap: 12px;
    font-size: 12px;
  }
  .opts label {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .rate {
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 12px;
    color: var(--muted);
  }
  .rate em {
    font-style: normal;
    font-family: var(--mono);
  }
  .hint {
    margin: 0;
    font-size: 11px;
    color: var(--muted);
  }
</style>
