<script lang="ts">
  // Boutons rapides du bandeau (à côté du Blackout) : Strobe, Magic, Blinder.
  // Chaque bouton agit sur les groupes choisis (aucun = toutes les fixtures), maintenu ou en bascule
  // (réglages : QuickSettings, onglet Projet).
  // Le moteur génère l'effet ; ici on envoie `quick` (on: true/false en maintenu,
  // null = bascule). L'état allumé
  // vient de dmx.quick.active, donc tous les écrans voient le même bouton actif.
  import { dmx, cmd, type QuickKind } from './dmx.svelte';

  interface Props {
    /** Télécommande : boutons plus grands. */
    big?: boolean;
  }
  let { big = false }: Props = $props();

  const BUTTONS: [QuickKind, string, string][] = [
    ['strobe', 'Strobe', 'Fait strober les fixtures choisies'],
    ['magic', 'Magic', 'Show automatique calé sur le tempo : couleurs, flashs et mouvements tirés au sort'],
    ['blinder', 'Blinder', 'Plein feu blanc sur les fixtures choisies'],
  ];

  const isOn = (k: QuickKind) => dmx.quick.active.includes(k);
  const conf = (k: QuickKind) => dmx.quick.config[k];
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
</style>
