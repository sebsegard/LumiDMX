<script lang="ts">
  // Fader vertical tactile. Mode relatif : le doigt déplace la valeur sans la faire sauter
  // (pas de saut brutal en live). Molette : ±1 (±10 avec Maj). Double-clic : 0 ↔ 255.
  // Pendant un glissé, la valeur locale prime sur l'écho du serveur.
  // Composant générique sans lien direct avec le moteur : le parent reçoit `onchange`
  // et l'envoie en général via live() (Canaux, Live, Programmer, télécommande).
  interface Props {
    value: number;
    label: string;
    sub?: string;
    accent?: string;
    onchange: (v: number) => void;
  }
  let { value, label, sub, accent = 'var(--accent)', onchange }: Props = $props();

  let track: HTMLDivElement;
  let active = $state(false);
  let local = $state(0);
  let startY = 0;
  let startV = 0;

  let shown = $derived(active ? local : value);
  let pct = $derived((shown / 255) * 100);

  const clamp = (v: number) => Math.max(0, Math.min(255, Math.round(v)));

  function down(e: PointerEvent) {
    track.setPointerCapture(e.pointerId);
    active = true;
    startY = e.clientY;
    startV = value;
    local = value;
  }
  function move(e: PointerEvent) {
    if (!active) return;
    const h = track.getBoundingClientRect().height;
    const v = clamp(startV + ((startY - e.clientY) / h) * 255);
    if (v !== local) {
      local = v;
      onchange(v);
    }
  }
  function up(e: PointerEvent) {
    if (!active) return;
    active = false;
    track.releasePointerCapture(e.pointerId);
  }
  function wheel(e: WheelEvent) {
    e.preventDefault();
    const step = e.shiftKey ? 10 : 1;
    onchange(clamp(value + (e.deltaY < 0 ? step : -step)));
  }
  function dbl() {
    onchange(value > 0 ? 0 : 255);
  }
</script>

<div class={['fader', { active, lit: shown > 0 }]}>
  <div class="val">{shown}</div>
  <div
    class="track"
    bind:this={track}
    role="slider"
    tabindex="-1"
    aria-label={label}
    aria-valuemin={0}
    aria-valuemax={255}
    aria-valuenow={shown}
    onpointerdown={down}
    onpointermove={move}
    onpointerup={up}
    onpointercancel={up}
    onwheel={wheel}
    ondblclick={dbl}
  >
    <div class="fill" style:height="{pct}%" style:background={accent}></div>
    <div class="knob" style:bottom="calc({pct}% - 9px)"></div>
  </div>
  <div class="label" title={label}>{label}</div>
  {#if sub !== undefined}<div class="sub" title={sub}>{sub}</div>{/if}
</div>

<style>
  .fader {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    width: 100%;
    height: 100%;
    min-width: 0;
    user-select: none;
  }
  .val {
    font: 600 12px/1 var(--mono);
    color: var(--muted);
    height: 14px;
  }
  .lit .val {
    color: var(--text);
  }
  .track {
    position: relative;
    width: 100%;
    max-width: 44px;
    flex: 1;
    min-height: 110px;
    background: var(--track);
    border-radius: 6px;
    touch-action: none;
    cursor: ns-resize;
    overflow: hidden;
  }
  .fill {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    opacity: 0.55;
  }
  .knob {
    position: absolute;
    left: 2px;
    right: 2px;
    height: 18px;
    border-radius: 4px;
    background: #d9dde4;
    box-shadow: 0 1px 3px #0008;
  }
  .active .knob {
    background: #fff;
  }
  .label,
  .sub {
    font: 500 11px/1.2 var(--mono);
    color: var(--muted);
    max-width: 100%;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .sub {
    color: var(--accent);
    font-size: 10px;
  }
</style>
