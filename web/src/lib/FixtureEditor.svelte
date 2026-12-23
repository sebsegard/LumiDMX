<script lang="ts">
  // Éditeur de fixtures : général, canaux et plages (couleurs, images de gobos), modes.
  // Enregistre au format QLC+ (.qxf) dans la bibliothèque utilisateur.
  // Pas de WebSocket ici : tout passe par HTTP (api.ts : saveDef, fetchGobos, uploadGobo).
  // Après enregistrement, le moteur recharge sa bibliothèque (dmx.libraryCount change)
  // et PatchView la relit. Ouvert depuis PatchView (nouvelle, modifier, dupliquer).
  import { saveDef, fetchGobos, uploadGobo, type EditDef, type EditChannel } from './api';
  import { ATTR_LABEL } from './fixtures';
  import type { Attr } from './dmx.svelte';

  interface Props {
    initial: EditDef;
    title: string;
    onclose: () => void;
    onsaved: (key: string) => void;
  }
  let { initial, title, onclose, onsaved }: Props = $props();

  // svelte-ignore state_referenced_locally
  let d = $state<EditDef>(JSON.parse(JSON.stringify(initial)));
  // Canaux dont les plages sont dépliées (plusieurs à la fois possible).
  let opened = $state<Set<number>>(new Set());
  const isOpen = (i: number) => opened.has(i);
  function setOpen(i: number, on: boolean) {
    const s = new Set(opened);
    on ? s.add(i) : s.delete(i);
    opened = s;
  }
  let error = $state('');
  let saving = $state(false);
  let gobos = $state<string[]>([]);
  let picker = $state<{ ch: number; cap: number } | null>(null);
  let goboFile = $state<HTMLInputElement>();

  fetchGobos().then((g) => (gobos = g));

  const ATTRS = Object.keys(ATTR_LABEL) as Attr[];
  const KINDS = ['Moving Head', 'Color Changer', 'Dimmer', 'Scanner', 'Effect', 'Flower', 'Strobe', 'Laser', 'Smoke', 'Hazer', 'LED Bar (Beams)', 'Other'];
  const isGobo = (a: Attr) => a === 'gobo' || a === 'goboRotation';

  function addChannel() {
    d.channels.push({ name: `Canal ${d.channels.length + 1}`, attr: 'generic', fine: false, default: 0, caps: [] });
    setOpen(d.channels.length - 1, true);
  }
  function moveChannel(i: number, k: number) {
    const j = i + k;
    if (j < 0 || j >= d.channels.length) return;
    [d.channels[i], d.channels[j]] = [d.channels[j], d.channels[i]];
    const a = isOpen(i), b = isOpen(j);
    setOpen(i, b);
    setOpen(j, a);
  }
  function removeChannel(i: number) {
    const name = d.channels[i].name;
    if (!confirm(`Supprimer le canal « ${name} » ? Il sera retiré des modes.`)) return;
    d.channels.splice(i, 1);
    for (const m of d.modes) m.channels = m.channels.filter((n) => n !== name);
    opened = new Set([...opened].filter((k) => k !== i).map((k) => (k > i ? k - 1 : k)));
  }
  /** Garde les modes à jour quand un canal est renommé. */
  function renameChannel(c: EditChannel, name: string) {
    const old = c.name;
    c.name = name;
    for (const m of d.modes) m.channels = m.channels.map((n) => (n === old ? name : n));
  }
  function addCap(c: EditChannel) {
    const last = c.caps[c.caps.length - 1];
    const min = last ? Math.min(255, last.max + 1) : 0;
    c.caps.push({ min, max: 255, name: '' });
  }
  /** Découpe le canal en N plages égales (roues de couleurs / gobos). */
  function splitCaps(c: EditChannel) {
    const n = parseInt(prompt('Nombre de plages égales sur 0-255 ?', '8') ?? '', 10);
    if (!(n > 0 && n <= 64)) return;
    const step = 256 / n;
    c.caps = Array.from({ length: n }, (_, i) => ({
      min: Math.round(i * step),
      max: Math.round((i + 1) * step) - 1,
      name: isGobo(c.attr) ? (i === 0 ? 'Ouvert' : `Gobo ${i}`) : `Plage ${i + 1}`,
    }));
  }

  function addMode() {
    d.modes.push({ name: `Mode ${d.modes.length + 1}`, channels: d.channels.filter((c) => !c.fine).map((c) => c.name) });
  }

  async function pickUpload(e: Event) {
    const f = (e.currentTarget as HTMLInputElement).files?.[0];
    if (goboFile) goboFile.value = '';
    if (!f || !picker) return;
    try {
      const path = await uploadGobo(f);
      gobos = await fetchGobos();
      d.channels[picker.ch].caps[picker.cap].image = path;
      picker = null;
    } catch (err) {
      error = (err as Error).message;
    }
  }

  async function save() {
    error = '';
    saving = true;
    try {
      const clean: EditDef = {
        ...d,
        panMax: d.panMax || null,
        tiltMax: d.tiltMax || null,
        channels: d.channels.map((c) => ({
          ...c,
          default: Math.max(0, Math.min(255, Math.round(c.default || 0))),
          caps: c.caps.map((k) => ({
            min: Math.max(0, Math.min(255, Math.round(k.min))),
            max: Math.max(0, Math.min(255, Math.round(k.max))),
            name: k.name.trim() || `${k.min}-${k.max}`,
            ...(k.color ? { color: k.color } : {}),
            ...(k.image ? { image: k.image } : {}),
          })),
        })),
      };
      onsaved(await saveDef(clean));
    } catch (err) {
      error = (err as Error).message;
    } finally {
      saving = false;
    }
  }
  let channelNames = $derived(d.channels.map((c) => c.name));
</script>

<div class="overlay" role="dialog" aria-modal="true" aria-label={title}>
  <div class="ed">
    <header>
      <h2>{title}</h2>
      <span class="spacer"></span>
      {#if error}<span class="err" role="alert">{error}</span>{/if}
      <button class="primary" disabled={saving} onclick={save}>{saving ? 'Enregistrement…' : 'Enregistrer'}</button>
      <button onclick={onclose}>Fermer</button>
    </header>

    <div class="scroll">
      <section class="general">
        <label>Fabricant <input type="text" bind:value={d.manufacturer} /></label>
        <label>Modèle <input type="text" bind:value={d.model} /></label>
        <label>Type
          <select bind:value={d.kind}>
            {#each KINDS as k}<option>{k}</option>{/each}
            {#if d.kind && !KINDS.includes(d.kind)}<option>{d.kind}</option>{/if}
          </select>
        </label>
        <label>Course pan (°) <input type="number" min="0" placeholder="—" bind:value={d.panMax} /></label>
        <label>Course tilt (°) <input type="number" min="0" placeholder="—" bind:value={d.tiltMax} /></label>
      </section>
      <p class="hint">Enregistrée dans votre bibliothèque (format QLC+). Modifier une fixture intégrée crée votre propre version, qui la remplace.</p>

      <section>
        <div class="shead">
          <h3>Canaux <span class="count">{d.channels.length}</span></h3>
          <span class="spacer"></span>
          <button onclick={() => (opened = new Set(d.channels.map((_, i) => i)))} disabled={opened.size === d.channels.length}>Tout déplier</button>
          <button onclick={() => (opened = new Set())} disabled={opened.size === 0}>Tout replier</button>
          <button onclick={addChannel}>+ Canal</button>
        </div>
        <div class="channels">
          {#each d.channels as c, i (i)}
            <div class={['ch', { open: isOpen(i) }]}>
              <div class="crow">
                <span class="num">{i + 1}</span>
                <input class="cname" type="text" value={c.name} onchange={(e) => renameChannel(c, e.currentTarget.value.trim())} />
                <select bind:value={c.attr}>
                  {#each ATTRS as a}<option value={a}>{ATTR_LABEL[a]}</option>{/each}
                </select>
                <label class="check" title="Canal fin (16 bits) de la même fonction"><input type="checkbox" bind:checked={c.fine} /> fin</label>
                <label class="defv" title="Valeur par défaut">déf. <input type="number" min="0" max="255" bind:value={c.default} /></label>
                <button class={['caps', { sel: isOpen(i) }]} onclick={() => setOpen(i, !isOpen(i))} title={isOpen(i) ? 'Masquer les plages' : 'Afficher les plages'}>
                  Plages ({c.caps.length}) {isOpen(i) ? '▴ masquer' : '▾'}
                </button>
                <button class="mini" onclick={() => moveChannel(i, -1)} disabled={i === 0} title="Monter">↑</button>
                <button class="mini" onclick={() => moveChannel(i, 1)} disabled={i === d.channels.length - 1} title="Descendre">↓</button>
                <button class="mini" onclick={() => removeChannel(i)} title="Supprimer">✕</button>
              </div>
              {#if isOpen(i)}
                <div class="capsed">
                  <button class="fold" onclick={() => setOpen(i, false)} title="Masquer les plages de ce canal">▴ Masquer les plages</button>
                  {#each c.caps as k, j (j)}
                    <div class="cap">
                      <input type="number" min="0" max="255" bind:value={k.min} title="Min" />
                      <span>–</span>
                      <input type="number" min="0" max="255" bind:value={k.max} title="Max" />
                      <input class="kname" type="text" placeholder="Description" bind:value={k.name} />
                      {#if c.attr === 'colorWheel'}
                        <input type="color" value={k.color ?? '#ffffff'} oninput={(e) => (k.color = e.currentTarget.value)} title="Couleur de l'emplacement" />
                        {#if k.color}<button class="mini" title="Sans couleur" onclick={() => (k.color = undefined)}>⌀</button>{/if}
                      {/if}
                      {#if isGobo(c.attr)}
                        <button class="gpick" title="Choisir l'image du gobo" onclick={() => (picker = { ch: i, cap: j })}>
                          {#if k.image}<img src="/gobos/{k.image}" alt="" />{:else}<span>image…</span>{/if}
                        </button>
                      {/if}
                      <button class="mini" onclick={() => c.caps.splice(j, 1)} title="Supprimer la plage">✕</button>
                    </div>
                  {/each}
                  <div class="row">
                    <button onclick={() => addCap(c)}>+ Plage</button>
                    <button onclick={() => splitCaps(c)} title="Remplace les plages par N plages égales">Découper en N…</button>
                  </div>
                </div>
              {/if}
            </div>
          {/each}
        </div>
      </section>

      <section>
        <div class="shead">
          <h3>Modes <span class="count">{d.modes.length}</span></h3>
          <button onclick={addMode}>+ Mode</button>
        </div>
        {#each d.modes as m, mi (mi)}
          <div class="mode">
            <div class="crow">
              <input class="cname" type="text" bind:value={m.name} />
              <span class="count">{m.channels.length} canaux</span>
              <span class="spacer"></span>
              <button onclick={() => (m.channels = [...channelNames])}>Tous les canaux</button>
              <button class="mini" onclick={() => d.modes.splice(mi, 1)} title="Supprimer le mode">✕</button>
            </div>
            <ol class="mchans">
              {#each m.channels as n, k (k)}
                <li class={{ bad: !channelNames.includes(n) }}>
                  <span class="num">{k + 1}</span>
                  <span class="mn">{n}</span>
                  <button class="mini" disabled={k === 0} onclick={() => ([m.channels[k - 1], m.channels[k]] = [m.channels[k], m.channels[k - 1]])}>↑</button>
                  <button class="mini" disabled={k === m.channels.length - 1} onclick={() => ([m.channels[k + 1], m.channels[k]] = [m.channels[k], m.channels[k + 1]])}>↓</button>
                  <button class="mini" onclick={() => m.channels.splice(k, 1)}>✕</button>
                </li>
              {/each}
            </ol>
            <select
              value=""
              onchange={(e) => {
                if (e.currentTarget.value) m.channels.push(e.currentTarget.value);
                e.currentTarget.value = '';
              }}
            >
              <option value="">+ Ajouter un canal au mode…</option>
              {#each channelNames as n}<option value={n}>{n}</option>{/each}
            </select>
          </div>
        {/each}
      </section>
    </div>
  </div>

  {#if picker}
    <div class="gallery" role="dialog" aria-label="Images de gobos">
      <div class="ghead">
        <strong>Image du gobo</strong>
        <span class="spacer"></span>
        <button onclick={() => goboFile?.click()}>Importer une image…</button>
        <input bind:this={goboFile} type="file" accept=".svg,.png,.jpg,.jpeg,.webp,.gif" hidden onchange={pickUpload} />
        <button
          onclick={() => {
            d.channels[picker!.ch].caps[picker!.cap].image = undefined;
            picker = null;
          }}>Aucune</button
        >
        <button onclick={() => (picker = null)}>✕</button>
      </div>
      <div class="gimgs">
        {#each gobos as g}
          <button
            class={{ sel: d.channels[picker.ch].caps[picker.cap].image === g }}
            title={g}
            onclick={() => {
              d.channels[picker!.ch].caps[picker!.cap].image = g;
              picker = null;
            }}
          >
            <img src="/gobos/{g}" alt={g} />
            <span>{g.replace(/^(builtin|user)\//, '').replace(/\.\w+$/, '')}</span>
          </button>
        {/each}
      </div>
      <p class="hint">Gobos fournis (génériques) et images importées (svg, png, jpg… 2 Mo max), stockées dans data/gobos.</p>
    </div>
  {/if}
</div>

<style>
  .overlay {
    position: fixed;
    inset: 0;
    background: #000a;
    z-index: 20;
    display: flex;
    align-items: stretch;
    justify-content: center;
    padding: 20px;
  }
  .ed {
    background: var(--bg);
    border: 1px solid var(--line);
    border-radius: 12px;
    width: min(1100px, 100%);
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 12px 16px;
    border-bottom: 1px solid var(--line);
    flex-wrap: wrap;
  }
  h2 {
    margin: 0;
    font-size: 16px;
  }
  h3 {
    margin: 0;
    font-size: 14px;
  }
  .spacer {
    flex: 1;
  }
  .err {
    color: var(--warn);
    font-size: 13px;
  }
  .primary {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
    font-weight: 600;
  }
  .scroll {
    overflow-y: auto;
    padding: 14px 16px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .general {
    display: grid;
    grid-template-columns: 1fr 1fr 160px 110px 110px;
    gap: 8px;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 12px;
    color: var(--muted);
  }
  .hint {
    font-size: 12px;
    color: var(--muted);
    margin: 0;
  }
  .shead {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .count {
    color: var(--muted);
    font-size: 12px;
    font-weight: 400;
  }
  .channels {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .ch {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 8px;
  }
  .ch.open {
    border-color: var(--accent);
  }
  .crow {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 8px;
    flex-wrap: wrap;
  }
  .num {
    font: 12px var(--mono);
    color: var(--accent);
    width: 2.5ch;
    text-align: right;
  }
  .cname {
    flex: 1;
    min-width: 140px;
  }
  label.check {
    flex-direction: row;
    align-items: center;
    gap: 4px;
  }
  label.defv {
    flex-direction: row;
    align-items: center;
    gap: 4px;
  }
  .defv input {
    width: 64px;
  }
  .caps {
    font-size: 12px;
    padding: 5px 9px;
  }
  .mini {
    padding: 3px 8px;
    font-size: 12px;
  }
  .caps.sel {
    border-color: var(--accent);
    color: var(--accent);
  }
  .fold {
    align-self: flex-end;
    font-size: 11px;
    padding: 3px 8px;
  }
  .capsed {
    border-top: 1px solid var(--line);
    padding: 8px 8px 10px 40px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .cap {
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .cap input[type='number'] {
    width: 64px;
  }
  .kname {
    flex: 1;
  }
  .cap input[type='color'] {
    width: 36px;
    height: 30px;
    padding: 1px;
  }
  .gpick {
    width: 40px;
    height: 34px;
    padding: 1px;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 10px;
  }
  .gpick img {
    height: 30px;
    border-radius: 50%;
  }
  .row {
    display: flex;
    gap: 6px;
    margin-top: 4px;
  }
  .row button {
    font-size: 12px;
    padding: 5px 10px;
  }
  .mode {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 4px 8px 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .mchans {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(230px, 1fr));
    gap: 4px;
  }
  .mchans li {
    display: flex;
    align-items: center;
    gap: 4px;
    background: var(--track);
    border-radius: 6px;
    padding: 3px 6px;
  }
  .mchans li.bad {
    outline: 1px solid var(--warn);
  }
  .mn {
    flex: 1;
    font-size: 13px;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .gallery {
    position: fixed;
    inset: 60px 10% auto 10%;
    max-height: 70vh;
    background: var(--panel);
    border: 1px solid var(--accent);
    border-radius: 12px;
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    z-index: 30;
    box-shadow: 0 10px 40px #000c;
  }
  .ghead {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .gimgs {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(88px, 1fr));
    gap: 8px;
    overflow-y: auto;
  }
  .gimgs button {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    padding: 6px;
    font-size: 11px;
  }
  .gimgs button.sel {
    border-color: var(--accent);
  }
  .gimgs img {
    width: 64px;
    height: 64px;
    border-radius: 50%;
  }
  @media (max-width: 900px) {
    .general {
      grid-template-columns: 1fr 1fr;
    }
    .overlay {
      padding: 0;
    }
  }
</style>
