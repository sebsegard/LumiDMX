<script lang="ts">
  // Zone d'intervention pan / tilt : tracer un rectangle sur la course complète, ou saisir les bornes.
  // « Voir » : les fixtures pointent réellement la limite choisie (course brute, hors zone actuelle).
  // Ouvert depuis le Programmer (panneau Position). Envoie `zonePreview` (position forcée
  // temporairement par le moteur ; pos null = fin de l'aperçu) ; la zone elle-même est
  // appliquée par le parent (`patchZone`) via onapply / onreset.
  import { onDestroy } from 'svelte';
  import { cmd, live } from './dmx.svelte';

  interface Props {
    ids: number[];
    pan: [number, number];
    tilt: [number, number];
    panMax?: number | null;
    tiltMax?: number | null;
    onapply: (pan: [number, number], tilt: [number, number]) => void;
    onreset: () => void;
    oncancel: () => void;
  }
  let { ids, pan, tilt, panMax, tiltMax, onapply, onreset, oncancel }: Props = $props();

  // Copie locale modifiable (initialisée avec la zone courante).
  // svelte-ignore state_referenced_locally
  let p = $state<[number, number]>([...pan]);
  // svelte-ignore state_referenced_locally
  let t = $state<[number, number]>([...tilt]);
  let box: HTMLDivElement;
  let start: [number, number] | null = null;
  const clamp = (v: number) => Math.max(0, Math.min(1, v));

  function pos(e: PointerEvent): [number, number] {
    const r = box.getBoundingClientRect();
    return [clamp((e.clientX - r.left) / r.width), clamp(1 - (e.clientY - r.top) / r.height)];
  }
  // Aperçu : point montré (fractions pan, tilt de la course complète), suivi du tracé, tour du contour.
  let shown = $state<[number, number] | null>(null);
  let follow = $state(false);
  let tour: ReturnType<typeof setInterval> | undefined;
  let touring = $state(false);
  function show(at: [number, number] | null, throttled = false) {
    shown = at;
    const c = { t: 'zonePreview', ids, pos: at };
    if (throttled) live('zonePreview', c);
    else cmd(c);
  }
  function stopTour() {
    clearInterval(tour);
    touring = false;
  }
  function corner(k: 'tl' | 'tr' | 'bl' | 'br' | 'c'): [number, number] {
    const [p0, p1] = [Math.min(...p), Math.max(...p)];
    const [t0, t1] = [Math.min(...t), Math.max(...t)];
    return { tl: [p0, t1], tr: [p1, t1], bl: [p0, t0], br: [p1, t0], c: [(p0 + p1) / 2, (t0 + t1) / 2] }[k] as [number, number];
  }
  function showCorner(k: 'tl' | 'tr' | 'bl' | 'br' | 'c') {
    stopTour();
    show(corner(k));
  }
  function startTour() {
    stopTour();
    const seq = ['bl', 'br', 'tr', 'tl'] as const;
    let i = 0;
    show(corner(seq[0]));
    touring = true;
    tour = setInterval(() => show(corner(seq[++i % 4])), 1500);
  }
  function endPreview() {
    stopTour();
    if (shown) show(null);
  }
  onDestroy(endPreview);

  // Saisie : près d'une bordure (ou d'un coin) on la déplace, dans la zone on la déplace entière,
  // ailleurs on trace une nouvelle zone. `edge` : bordures saisies (p0 p1 = pan min/max, t0 t1 = tilt).
  type Edges = { p0?: boolean; p1?: boolean; t0?: boolean; t1?: boolean };
  let drag: { kind: 'draw' } | { kind: 'edge'; e: Edges } | { kind: 'move'; at: [number, number]; p: [number, number]; t: [number, number] } | null = null;
  let hover = $state<Edges | 'move' | null>(null);
  function hit(e: PointerEvent): Edges | 'move' | null {
    const r = box.getBoundingClientRect();
    const tolX = 10 / r.width,
      tolY = 10 / r.height;
    const [x, y] = pos(e);
    const inY = y > t[0] - tolY && y < t[1] + tolY,
      inX = x > p[0] - tolX && x < p[1] + tolX;
    const ed: Edges = {};
    if (inY && Math.abs(x - p[0]) < tolX) ed.p0 = true;
    else if (inY && Math.abs(x - p[1]) < tolX) ed.p1 = true;
    if (inX && Math.abs(y - t[0]) < tolY) ed.t0 = true;
    else if (inX && Math.abs(y - t[1]) < tolY) ed.t1 = true;
    if (Object.keys(ed).length) return ed;
    if (x > p[0] && x < p[1] && y > t[0] && y < t[1]) return 'move';
    return null;
  }
  function cursor(h: Edges | 'move' | null): string {
    if (h === 'move') return 'move';
    if (!h) return 'crosshair';
    const hx = h.p0 || h.p1,
      hy = h.t0 || h.t1;
    if (hx && hy) return (h.p0 && h.t1) || (h.p1 && h.t0) ? 'nwse-resize' : 'nesw-resize';
    return hx ? 'ew-resize' : 'ns-resize';
  }
  // Point à montrer sur les lyres pendant le glissement : la bordure ou le coin déplacé.
  function edgePoint(ed: Edges): [number, number] {
    const x = ed.p0 ? p[0] : ed.p1 ? p[1] : (p[0] + p[1]) / 2;
    const y = ed.t0 ? t[0] : ed.t1 ? t[1] : (t[0] + t[1]) / 2;
    return [x, y];
  }

  function down(e: PointerEvent) {
    box.setPointerCapture(e.pointerId);
    const at = pos(e);
    const h = hit(e);
    if (h === 'move') drag = { kind: 'move', at, p: [...p], t: [...t] };
    else if (h) drag = { kind: 'edge', e: h };
    else {
      drag = { kind: 'draw' };
      start = at;
    }
    if (follow) {
      stopTour();
      show(drag.kind === 'edge' ? edgePoint(drag.e) : at, true);
    }
  }
  function move(e: PointerEvent) {
    if (!drag) {
      hover = hit(e);
      return;
    }
    const [x, y] = pos(e);
    if (drag.kind === 'draw' && start) {
      p = [Math.min(start[0], x), Math.max(start[0], x)];
      t = [Math.min(start[1], y), Math.max(start[1], y)];
      if (follow) show([x, y], true);
    } else if (drag.kind === 'edge') {
      const ed = drag.e;
      // Une bordure ne dépasse pas l'autre (écart mini 1 %).
      if (ed.p0) p[0] = Math.min(x, p[1] - 0.01);
      if (ed.p1) p[1] = Math.max(x, p[0] + 0.01);
      if (ed.t0) t[0] = Math.min(y, t[1] - 0.01);
      if (ed.t1) t[1] = Math.max(y, t[0] + 0.01);
      if (follow) show(edgePoint(ed), true);
    } else if (drag.kind === 'move') {
      const dx = Math.max(-drag.p[0], Math.min(1 - drag.p[1], x - drag.at[0]));
      const dy = Math.max(-drag.t[0], Math.min(1 - drag.t[1], y - drag.at[1]));
      p = [drag.p[0] + dx, drag.p[1] + dx];
      t = [drag.t[0] + dy, drag.t[1] + dy];
      if (follow) show([(p[0] + p[1]) / 2, (t[0] + t[1]) / 2], true);
    }
  }
  function up() {
    drag = null;
    start = null;
  }
  const pct = (v: number) => Math.round(v * 100);
  const deg = (v: number, max?: number | null) => (max ? ` (${Math.round(v * max)}°)` : '');
  function setNum(which: 'p' | 't', i: 0 | 1, val: number) {
    const v = clamp(val / 100);
    if (which === 'p') p[i] = v;
    else t[i] = v;
    p = [Math.min(...p), Math.max(...p)];
    t = [Math.min(...t), Math.max(...t)];
    // Montre la borne saisie (au milieu de l'autre axe).
    if (follow) {
      stopTour();
      show(which === 'p' ? [v, (t[0] + t[1]) / 2] : [(p[0] + p[1]) / 2, v]);
    }
  }
</script>

<div class="ze">
  <p class="hint">Tracez la zone autorisée sur la course complète (ou saisissez les bornes). Attrapez une bordure ou un coin pour l'ajuster, l'intérieur pour déplacer la zone entière. Les commandes 0-100 % seront ramenées dans cette zone, effets compris. « Voir » envoie les lyres sélectionnées sur la limite réelle pour la régler à l'œil.</p>
  <div
    class="box"
    bind:this={box}
    role="application"
    aria-label="Tracer la zone"
    onpointerdown={down}
    onpointermove={move}
    onpointerup={up}
    onpointercancel={up}
    onpointerleave={() => (drag ? null : (hover = null))}
    style:cursor={cursor(hover)}
  >
    <div
      class="rect"
      style:border-left-color={hover && hover !== 'move' && hover.p0 ? '#fff' : null}
      style:border-right-color={hover && hover !== 'move' && hover.p1 ? '#fff' : null}
      style:border-bottom-color={hover && hover !== 'move' && hover.t0 ? '#fff' : null}
      style:border-top-color={hover && hover !== 'move' && hover.t1 ? '#fff' : null}
      style:left="{p[0] * 100}%"
      style:width="{(p[1] - p[0]) * 100}%"
      style:bottom="{t[0] * 100}%"
      style:height="{(t[1] - t[0]) * 100}%"
    ></div>
    {#if shown}<span class="dot" style:left="{shown[0] * 100}%" style:bottom="{shown[1] * 100}%"></span>{/if}
    <span class="ax x">Pan →</span>
    <span class="ax y">Tilt ↑</span>
  </div>
  <div class="see">
    <span class="lbl">Voir sur les lyres :</span>
    <div class="corners">
      <button title="Pan min, tilt max" onclick={() => showCorner('tl')}>↖</button>
      <button title="Pan max, tilt max" onclick={() => showCorner('tr')}>↗</button>
      <button title="Centre de la zone" onclick={() => showCorner('c')}>⊙</button>
      <button title="Pan min, tilt min" onclick={() => showCorner('bl')}>↙</button>
      <button title="Pan max, tilt min" onclick={() => showCorner('br')}>↘</button>
    </div>
    <button class={{ on: touring }} onclick={() => (touring ? endPreview() : startTour())}>{touring ? '■ Arrêter' : '⟲ Faire le tour'}</button>
    <label class="chk"><input type="checkbox" bind:checked={follow} /> Suivre le tracé</label>
    {#if shown}<button onclick={endPreview}>Fin de l'aperçu</button>{/if}
    <button onclick={() => cmd({ t: 'progAttr', attr: 'dimmer', v: 1 })} title="Dimmer à 100 % dans le programmer">💡 Allumer</button>
  </div>
  <div class="nums">
    <label>Pan min % <input type="number" min="0" max="100" value={pct(p[0])} onchange={(e) => setNum('p', 0, +e.currentTarget.value)} /></label>
    <label>Pan max % <input type="number" min="0" max="100" value={pct(p[1])} onchange={(e) => setNum('p', 1, +e.currentTarget.value)} /></label>
    <label>Tilt min % <input type="number" min="0" max="100" value={pct(t[0])} onchange={(e) => setNum('t', 0, +e.currentTarget.value)} /></label>
    <label>Tilt max % <input type="number" min="0" max="100" value={pct(t[1])} onchange={(e) => setNum('t', 1, +e.currentTarget.value)} /></label>
  </div>
  <p class="meta">Pan {pct(p[0])}{deg(p[0], panMax)} → {pct(p[1])} %{deg(p[1], panMax)} · Tilt {pct(t[0])}{deg(t[0], tiltMax)} → {pct(t[1])} %{deg(t[1], tiltMax)}</p>
  <div class="row">
    <button class="primary" onclick={() => onapply([Math.min(...p), Math.max(...p)] as [number, number], [Math.min(...t), Math.max(...t)] as [number, number])}>Appliquer à la sélection</button>
    <button onclick={onreset}>Course complète</button>
    <button onclick={oncancel}>Annuler</button>
  </div>
</div>

<style>
  .ze {
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-width: 280px;
  }
  .hint,
  .meta {
    font-size: 11px;
    color: var(--muted);
    margin: 0;
  }
  .meta {
    font-family: var(--mono);
  }
  .box {
    position: relative;
    width: 260px;
    aspect-ratio: 1;
    background:
      linear-gradient(var(--line) 1px, transparent 1px) 0 0 / 25% 25%,
      linear-gradient(90deg, var(--line) 1px, transparent 1px) 0 0 / 25% 25%,
      var(--track);
    border-radius: 8px;
    touch-action: none;
    cursor: crosshair;
  }
  .rect {
    position: absolute;
    background: #f5a62333;
    border: 2px solid var(--accent);
    border-radius: 3px;
  }
  .dot {
    position: absolute;
    width: 12px;
    height: 12px;
    margin: 0 0 -6px -6px;
    border-radius: 50%;
    background: #fff;
    box-shadow: 0 0 0 2px var(--accent), 0 0 8px #fff;
    pointer-events: none;
  }
  .see {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }
  .see .lbl {
    width: 100%;
    font-size: 11px;
    color: var(--muted);
  }
  .corners {
    display: grid;
    grid-template-columns: repeat(5, 30px);
    gap: 3px;
  }
  .see button {
    font-size: 12px;
    padding: 4px 6px;
  }
  .see button.on {
    background: var(--accent);
    color: #111;
  }
  .chk {
    flex-direction: row;
    align-items: center;
    gap: 4px;
  }
  .ax {
    position: absolute;
    font-size: 10px;
    color: var(--muted);
  }
  .ax.x {
    right: 4px;
    bottom: 2px;
  }
  .ax.y {
    left: 4px;
    top: 2px;
  }
  .nums {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 11px;
    color: var(--muted);
  }
  .row {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  .row button {
    font-size: 12px;
    padding: 6px 8px;
  }
  .primary {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
    font-weight: 600;
  }
</style>
