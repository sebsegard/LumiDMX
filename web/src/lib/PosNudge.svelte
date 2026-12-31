<script lang="ts">
  // Réglage fin de la position : quatre flèches qui décalent le pan ou le tilt des fixtures
  // sélectionnées d'un petit angle (`progNudge`), chacune depuis sa position. Maintenir répète.
  import { cmd } from './dmx.svelte';

  const STEPS = [0.1, 0.5, 2];
  const DIRS: [string, string, 'pan' | 'tilt', number, string][] = [
    ['up', '▲', 'tilt', 1, 'Tilt +'],
    ['left', '◀', 'pan', -1, 'Pan −'],
    ['right', '▶', 'pan', 1, 'Pan +'],
    ['down', '▼', 'tilt', -1, 'Tilt −'],
  ];
  const fmt = (d: number) => `${String(d).replace('.', ',')}°`;
  let step = $state(0.5);
  let timer: ReturnType<typeof setTimeout> | undefined;

  function press(attr: 'pan' | 'tilt', sign: number) {
    stop();
    const go = () => cmd({ t: 'progNudge', attr, deg: sign * step });
    const again = () => {
      go();
      timer = setTimeout(again, 100);
    };
    go();
    timer = setTimeout(again, 400);
  }
  function stop() {
    clearTimeout(timer);
  }
  $effect(() => stop); // panneau fermé pendant un appui
</script>

<svelte:window onblur={stop} />
<div class="nudge">
  <div class="cross">
    {#each DIRS as [area, sign, attr, dir, title]}
      <button
        style:grid-area={area}
        title={`${title} ${fmt(step)} (maintenir pour répéter)`}
        aria-label={title}
        onpointerdown={(e) => {
          if (e.button !== 0) return;
          e.currentTarget.setPointerCapture(e.pointerId);
          press(attr, dir);
        }}
        onpointerup={stop}
        onpointercancel={stop}
        oncontextmenu={(e) => e.preventDefault()}
        onclick={(e) => e.detail === 0 && cmd({ t: 'progNudge', attr, deg: dir * step })}>{sign}</button>
    {/each}
  </div>
  <div class="steps" title="Angle d'un appui sur une flèche">

    {#each STEPS as d}<button class={{ sel: step === d }} onclick={() => (step = d)}>{fmt(d)}</button>{/each}
  </div>
</div>

<style>
  .nudge {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .cross {
    display: grid;
    grid-template: '. up .' 26px 'left down right' 26px / 30px 30px 30px;
    gap: 3px;
  }
  .cross button {
    padding: 0;
    font-size: 10px;
    touch-action: none;
    user-select: none;
  }
  .cross button:active {
    background: var(--accent);
    color: #111;
  }
  .steps {
    display: flex;
    gap: 3px;
  }
  .steps button {
    padding: 4px 5px;
    font-size: 11px;
  }
  .steps .sel {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
  }
</style>
