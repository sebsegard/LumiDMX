<script lang="ts">
  // Boutons rapides du bandeau (à côté du Blackout) : Strobe, Magic, Blinder.
  // Chaque bouton agit sur les groupes choisis (aucun = toutes les fixtures), maintenu ou en bascule.
  // Le moteur génère l'effet ; ici on envoie `quick` (on: true/false en maintenu,
  // null = bascule) et `quickSet` (réglages, stockés dans le projet). L'état allumé
  // vient de dmx.quick.active, donc tous les écrans voient le même bouton actif.
  import { dmx, cmd, type QuickKind, type QuickButton } from './dmx.svelte';

  interface Props {
    /** Télécommande : boutons plus grands, sans réglages. */
    big?: boolean;
  }
  let { big = false }: Props = $props();

  const BUTTONS: [QuickKind, string, string][] = [
    ['strobe', 'Strobe', 'Fait strober les fixtures choisies'],
    ['magic', 'Magic', 'Show automatique calé sur le tempo : couleurs, flashs et mouvements tirés au sort'],
    ['blinder', 'Blinder', 'Plein feu blanc sur les fixtures choisies'],
  ];
  let open = $state(false);

  const isOn = (k: QuickKind) => dmx.quick.active.includes(k);
  const conf = (k: QuickKind) => dmx.quick.config[k];
  // Le moteur attend la config complète : copie profonde (proxy $state → objet simple) + modification.
  function set(k: QuickKind, patch: Partial<QuickButton>) {
    cmd({ t: 'quickSet', kind: k, button: { ...JSON.parse(JSON.stringify(conf(k))), ...patch } });
  }
  function toggleGroup(k: QuickKind, g: number) {
    const cur = conf(k).groups;
    set(k, { groups: cur.includes(g) ? cur.filter((x) => x !== g) : [...cur, g] });
  }
  function down(k: QuickKind, e: PointerEvent) {
    if (e.button !== 0) return;
    if (conf(k).hold) {
      // Capture : le relâchement arrive ici même si le doigt sort du bouton.
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
      cmd({ t: 'quick', kind: k, on: true });
    } else cmd({ t: 'quick', kind: k, on: null });
  }
  function up(k: QuickKind) {
    if (conf(k).hold && isOn(k)) cmd({ t: 'quick', kind: k, on: false });
  }
  function who(k: QuickKind) {
    const g = conf(k).groups;
    if (!g.length) return 'toutes les fixtures';
    return dmx.groups.filter((x) => g.includes(x.id)).map((x) => x.name).join(', ');
  }
</script>

<div class={['quick', { big }]}>
  {#each BUTTONS as [k, label, hint] (k)}
    <button
      class={['qb', k, { on: isOn(k) }]}
      title={`${hint} — ${who(k)} (${conf(k).hold ? 'maintenir' : 'marche / arrêt'})`}
      onpointerdown={(e) => down(k, e)}
      onpointerup={() => up(k)}
      onpointercancel={() => up(k)}
      onlostpointercapture={() => up(k)}
      oncontextmenu={(e) => e.preventDefault()}
    >{label}</button>
  {/each}
  {#if !big}
    <button class="cfg" title="Régler les boutons Strobe / Magic / Blinder (groupes, maintenu ou bascule, vitesse, fondu)" onclick={() => (open = !open)}>⚙</button>
  {/if}
  {#if open}
    <div class="panel" role="dialog" aria-label="Réglages des boutons rapides">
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
      <p class="hint">Aussi affectables à une touche ou une commande MIDI (page MIDI ⌨). Réglages enregistrés avec le projet.</p>
      <button class="close" onclick={() => (open = false)}>Fermer</button>
    </div>
  {/if}
</div>

<style>
  .quick {
    position: relative;
    display: flex;
    gap: 4px;
    align-items: center;
  }
  .qb {
    user-select: none;
    touch-action: none;
    font-weight: 600;
    padding: 6px 10px;
  }
  .qb.on.strobe {
    background: #fff;
    color: #111;
    border-color: #fff;
  }
  .qb.on.magic {
    background: linear-gradient(90deg, #ff3b6b, #ffb23b, #3bff9a, #3b8bff, #c23bff);
    color: #111;
    border-color: transparent;
  }
  .qb.on.blinder {
    background: #ffd98a;
    color: #111;
    border-color: #ffd98a;
  }
  .big .qb {
    flex: 1;
    padding: 14px 8px;
    font-size: 16px;
  }
  .big {
    width: 100%;
  }
  .cfg {
    padding: 6px 8px;
  }
  .panel {
    position: absolute;
    top: calc(100% + 6px);
    right: 0;
    z-index: 20;
    width: 340px;
    max-height: 75vh;
    overflow-y: auto;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 8px;
    box-shadow: 0 8px 24px #000a;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 10px;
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
  .close {
    align-self: flex-end;
  }
</style>
