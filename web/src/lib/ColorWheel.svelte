<script lang="ts">
  // Roue de couleur : teinte (angle) et saturation (distance au centre), luminosité séparée.
  // Composant générique en RGB 0..255 : le parent (Programmer) convertit vers les canaux
  // de couleur de la fixture et envoie au moteur via live().
  interface Props {
    rgb: number[];
    onchange: (r: number, g: number, b: number) => void;
  }
  let { rgb, onchange }: Props = $props();

  function toHsv([r, g, b]: number[]): [number, number, number] {
    const R = r / 255, G = g / 255, B = b / 255;
    const max = Math.max(R, G, B), min = Math.min(R, G, B), d = max - min;
    let h = 0;
    if (d > 0) {
      if (max === R) h = ((G - B) / d) % 6;
      else if (max === G) h = (B - R) / d + 2;
      else h = (R - G) / d + 4;
      h /= 6;
      if (h < 0) h += 1;
    }
    return [h, max === 0 ? 0 : d / max, max];
  }
  function toRgb(h: number, s: number, v: number): [number, number, number] {
    const i = Math.floor(h * 6), f = h * 6 - i;
    const p = v * (1 - s), q = v * (1 - f * s), t = v * (1 - (1 - f) * s);
    const [r, g, b] = [[v, t, p], [q, v, p], [p, v, t], [p, q, v], [t, p, v], [v, p, q]][((i % 6) + 6) % 6];
    return [Math.round(r * 255), Math.round(g * 255), Math.round(b * 255)];
  }

  let disc: HTMLDivElement;
  let active = $state(false);
  let local = $state<[number, number, number]>([0, 0, 1]);
  let hsv = $derived(active ? local : toHsv(rgb));
  // Garde la teinte quand la couleur passe au noir ou au blanc.
  let lastHue = 0;
  let v = $state(1);
  // Luminosité mémorisée (sauf au noir) pour que la roue garde un réglage utile.
  $effect(() => {
    if (!active) {
      const [, , val] = toHsv(rgb);
      if (val > 0) v = val;
    }
  });

  function at(e: PointerEvent) {
    const r = disc.getBoundingClientRect();
    const x = (e.clientX - r.left) / r.width - 0.5;
    const y = (e.clientY - r.top) / r.height - 0.5;
    const s = Math.min(1, Math.hypot(x, y) * 2);
    let h = Math.atan2(x, -y) / (2 * Math.PI);
    if (h < 0) h += 1;
    lastHue = h;
    local = [h, s, v];
    onchange(...toRgb(h, s, v));
  }
  function setV(nv: number) {
    v = nv;
    const [h, s] = hsv;
    onchange(...toRgb(s > 0 ? h : lastHue, s, nv));
  }
  let marker = $derived.by(() => {
    const [h, s] = hsv;
    const a = h * 2 * Math.PI;
    return { left: 50 + Math.sin(a) * s * 50, top: 50 - Math.cos(a) * s * 50 };
  });
  let css = $derived(`rgb(${rgb[0]},${rgb[1]},${rgb[2]})`);
</script>

<div class="cw">
  <div
    class="disc"
    bind:this={disc}
    role="slider"
    tabindex="-1"
    aria-label="Roue de couleur"
    aria-valuenow={Math.round(hsv[0] * 360)}
    style:--v={v}
    onpointerdown={(e) => {
      disc.setPointerCapture(e.pointerId);
      active = true;
      at(e);
    }}
    onpointermove={(e) => active && at(e)}
    onpointerup={() => (active = false)}
    onpointercancel={() => (active = false)}
  >
    <div class="shade"></div>
    <span class="mark" style:left="{marker.left}%" style:top="{marker.top}%" style:background={css}></span>
  </div>
  <label class="val">
    <span>Luminosité <em>{Math.round(v * 100)} %</em></span>
    <input type="range" min="0" max="100" value={Math.round(v * 100)} oninput={(e) => setV(+e.currentTarget.value / 100)} />
  </label>
</div>

<style>
  .cw {
    display: flex;
    flex-direction: column;
    gap: 8px;
    align-items: center;
  }
  .disc {
    position: relative;
    width: 200px;
    height: 200px;
    border-radius: 50%;
    background:
      radial-gradient(circle closest-side, #fff, #fff0),
      conic-gradient(red, yellow, lime, cyan, blue, magenta, red);
    touch-action: none;
    cursor: crosshair;
    box-shadow: 0 0 0 1px var(--line);
  }
  .shade {
    position: absolute;
    inset: 0;
    border-radius: 50%;
    background: #000;
    opacity: calc(1 - var(--v));
    pointer-events: none;
  }
  .mark {
    position: absolute;
    width: 18px;
    height: 18px;
    margin: -9px 0 0 -9px;
    border-radius: 50%;
    border: 3px solid #fff;
    box-shadow: 0 0 0 1px #000, 0 2px 6px #0008;
    pointer-events: none;
  }
  .val {
    width: 200px;
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 12px;
    color: var(--muted);
  }
  .val em {
    font-style: normal;
    font-family: var(--mono);
    color: var(--text);
  }
  .val input {
    accent-color: var(--accent);
    padding: 0;
    border: none;
    background: none;
  }
</style>
