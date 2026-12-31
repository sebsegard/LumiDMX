<script lang="ts">
  // Pad pan/tilt. Valeurs 0..1 (16 bits côté moteur si la fixture a des canaux fins).
  // Composant générique : le parent (Programmer) relaie `onchange` au moteur via live().
  // panMax / tiltMax (degrés) servent seulement à l'affichage de la lecture.
  interface Props {
    x: number;
    y: number;
    panMax?: number | null;
    tiltMax?: number | null;
    /** Zone de la fixture (0..1 de la course) : la lecture donne l'angle réel dans cette zone. */
    panZone?: [number, number] | null;
    tiltZone?: [number, number] | null;
    onchange: (x: number, y: number) => void;
  }
  let { x, y, panMax, tiltMax, panZone, tiltZone, onchange }: Props = $props();

  let pad: HTMLDivElement;
  let active = $state(false);
  let lx = $state(0);
  let ly = $state(0);
  let sx = $derived(active ? lx : x);
  let sy = $derived(active ? ly : y);

  const clamp = (v: number) => Math.max(0, Math.min(1, v));

  function at(e: PointerEvent) {
    const r = pad.getBoundingClientRect();
    lx = clamp((e.clientX - r.left) / r.width);
    ly = clamp(1 - (e.clientY - r.top) / r.height);
    onchange(lx, ly);
  }
  function down(e: PointerEvent) {
    pad.setPointerCapture(e.pointerId);
    active = true;
    at(e);
  }
  function move(e: PointerEvent) {
    if (active) at(e);
  }
  function up(e: PointerEvent) {
    active = false;
    pad.releasePointerCapture(e.pointerId);
  }
  const real = (v: number, z?: [number, number] | null) => (z ? z[0] + v * (z[1] - z[0]) : v);
  const fmt = (v: number, max?: number | null) =>
    max ? `${(v * max).toFixed(1).replace('.', ',')}°` : `${Math.round(v * 100)} %`;
</script>

<div
  class="pad"
  bind:this={pad}
  role="slider"
  tabindex="-1"
  aria-label="Pan / Tilt"
  aria-valuenow={Math.round(sx * 100)}
  onpointerdown={down}
  onpointermove={move}
  onpointerup={up}
  onpointercancel={up}
>
  <div class="h" style:top="{(1 - sy) * 100}%"></div>
  <div class="v" style:left="{sx * 100}%"></div>
  <div class="dot" style:left="{sx * 100}%" style:top="{(1 - sy) * 100}%"></div>
</div>
<div class="readout">Pan {fmt(real(sx, panZone), panMax)} · Tilt {fmt(real(sy, tiltZone), tiltMax)}</div>

<style>
  .pad {
    position: relative;
    width: 100%;
    aspect-ratio: 1;
    max-width: 260px;
    background:
      linear-gradient(var(--line) 1px, transparent 1px) 0 0 / 25% 25%,
      linear-gradient(90deg, var(--line) 1px, transparent 1px) 0 0 / 25% 25%,
      var(--track);
    border-radius: 8px;
    touch-action: none;
    cursor: crosshair;
    overflow: hidden;
  }
  .h,
  .v {
    position: absolute;
    background: var(--accent);
    opacity: 0.35;
  }
  .h {
    left: 0;
    right: 0;
    height: 1px;
  }
  .v {
    top: 0;
    bottom: 0;
    width: 1px;
  }
  .dot {
    position: absolute;
    width: 18px;
    height: 18px;
    margin: -9px 0 0 -9px;
    border-radius: 50%;
    background: var(--accent);
    box-shadow: 0 0 0 3px #0006;
  }
  .readout {
    font: 12px var(--mono);
    color: var(--muted);
    margin-top: 6px;
  }
</style>
