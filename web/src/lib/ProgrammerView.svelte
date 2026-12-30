<script lang="ts">
  // Programmer : sélection de fixtures et de groupes, intensité, couleur, position, autres canaux.
  // Le programmer est la couche d'édition du moteur (priorité sur les playbacks) : on y
  // pose des valeurs, puis on les enregistre en scène. La sélection est partagée par le
  // moteur (`select` → dmx.selection) ; les commandes « prog* » s'appliquent à toutes les
  // fixtures sélectionnées et le moteur traduit vers les bons canaux de chacune :
  // `progAttr` (attribut normalisé 0..1 : dimmer, pan, tilt), `progColor` (RGB, converti en
  // RGB/CMY/roue selon la fixture ; heads = cellules visées), `progChannel` (canal brut),
  // `progClear`, `groupSave` / `groupDelete`, `patchZone` (limiter la course pan/tilt).
  // Les valeurs affichées sont relues dans dmx.programmer (fixtures.ts).
  import Fader from './Fader.svelte';
  import XYPad from './XYPad.svelte';
  import { dmx, cmd, live, fmtAddr, type FixtureView } from './dmx.svelte';
  import { has, shown, fromScene, value, value16, previewColor, capAt, DEDICATED, ATTR_LABEL } from './fixtures';
  import SaveCurrent from './SaveCurrent.svelte';
  import { recordScene, nothingToRecord, groupActive, toggleGroup } from './shows';
  import ColorWheel from './ColorWheel.svelte';
  import ZoneEditor from './ZoneEditor.svelte';
  import PresetBar from './PresetBar.svelte';

  let zoneEdit = $state(false);
  let posIds = $derived(dmx.patch.filter((f) => dmx.selection.includes(f.id) && (has(f, 'pan') || has(f, 'tilt'))).map((f) => f.id));
  const zoneText = (r: [number, number] | null) => (r ? `${Math.round(r[0] * 100)}–${Math.round(r[1] * 100)} %` : 'complet');

  let selected = $derived(dmx.patch.filter((f) => dmx.selection.includes(f.id)));
  let first = $derived(selected[0] as FixtureView | undefined);

  // Première fixture sélectionnée ayant chaque capacité : sert de référence d'affichage
  // et décide quels panneaux montrer.
  let dimF = $derived(selected.find((f) => has(f, 'dimmer')));
  let rgbF = $derived(selected.find((f) => has(f, 'red') || has(f, 'cyan')));
  let colorF = $derived(rgbF ?? selected.find((f) => has(f, 'colorWheel')));
  let posF = $derived(selected.find((f) => has(f, 'pan') || has(f, 'tilt')));

  // Fixtures à cellules (barres LED) : couleur sur toutes les cellules (null) ou sur celles choisies.
  let cellF = $derived(selected.find((f) => (f.heads?.length ?? 0) > 1));
  let nCells = $derived(Math.max(0, ...selected.map((f) => ((f.heads?.length ?? 0) > 1 ? f.heads!.length : 0))));
  let cells = $state<number[] | null>(null);
  $effect(() => {
    if (!cellF) cells = null;
  });
  /** Couleur d'une cellule de la première fixture à cellules (programmer, sinon scène en cours). */
  function cellRgb(k: number): [number, number, number] {
    const f = cellF;
    const h = f?.heads?.[k];
    if (!f || !h) return [0, 0, 0];
    const at = (a: string) => {
      const p = h.find((p) => f.channels[p]?.attr === a);
      return p === undefined ? 0 : shown(f, p);
    };
    const w = at('white');
    return [at('red'), at('green'), at('blue')].map((v) => Math.min(255, v + w)) as [number, number, number];
  }
  function toggleCell(k: number) {
    const cur = cells ?? [];
    const next = cur.includes(k) ? cur.filter((x) => x !== k) : [...cur, k].sort((a, b) => a - b);
    cells = next.length ? next : null;
  }
  function cellPreset(kind: 'all' | 'odd' | 'even' | 'first' | 'second' | 'invert') {
    const all = [...Array(nCells).keys()];
    const half = Math.ceil(nCells / 2);
    const pick = {
      all: null,
      odd: all.filter((k) => k % 2 === 0), // cellules 1, 3, 5…
      even: all.filter((k) => k % 2 === 1), // cellules 2, 4, 6…
      first: all.slice(0, half),
      second: all.slice(half),
      invert: cells ? all.filter((k) => !cells!.includes(k)) : null,
    }[kind];
    cells = pick && pick.length ? pick : null;
  }

  // Couleur affichée (roue, faders RVB) : relue du programmer (ou de la scène), CMY inversé en RGB.
  let rgb = $derived.by(() => {
    if (cellF && cells) return cellRgb(cells[0]);
    if (!rgbF) return [0, 0, 0];
    if (has(rgbF, 'cyan')) return ['cyan', 'magenta', 'yellow'].map((a) => 255 - value(rgbF!, a as any));
    const w = value(rgbF, 'white');
    return [value(rgbF, 'red'), value(rgbF, 'green'), value(rgbF, 'blue')].map((v) => Math.min(255, v + w));
  });

  const SWATCHES: [string, number, number, number][] = [
    // Ambre : la LED ambre des fixtures qui en ont une (moteur, color_targets_in), sinon le mélange RGB.
    ['Rouge', 255, 0, 0], ['Orange', 255, 110, 0], ['Ambre', 255, 170, 0], ['Jaune', 255, 220, 0], ['Vert', 0, 255, 0],
    ['Cyan', 0, 255, 255], ['Bleu', 0, 0, 255], ['Violet', 130, 0, 255], ['Magenta', 255, 0, 255],
    ['Rose', 255, 70, 140], ['Blanc', 255, 255, 255],
  ];

  function select(ids: number[]) {
    cmd({ t: 'select', ids });
  }
  function toggle(id: number) {
    select(dmx.selection.includes(id) ? dmx.selection.filter((x) => x !== id) : [...dmx.selection, id]);
  }
  function saveGroup() {
    const name = prompt('Nom du nouveau groupe ?');
    if (name) cmd({ t: 'groupSave', id: null, name, fixtures: dmx.selection });
  }
  function deleteGroup(e: MouseEvent, id: number, name: string) {
    e.stopPropagation();
    if (confirm(`Supprimer le groupe « ${name} » ?`)) cmd({ t: 'groupDelete', id });
  }

  function setColor(r: number, g: number, b: number) {
    live('color', { t: 'progColor', r, g, b, heads: cells });
  }

  // Autres canaux : ceux de la première fixture, appliqués aux fixtures sélectionnées du même modèle et mode.
  let others = $derived.by(() => {
    const f = first;
    if (!f) return [];
    return f.channels
      .map((c, p) => {
        const v = shown(f, p);
        return { c, p, v, cap: capAt(c, v) };
      })
      .filter(({ c }) => !c.fine && !DEDICATED.has(c.attr));
  });
  function setOther(p: number, v: number) {
    if (!first) return;
    for (const f of selected) {
      if (f.def === first.def && f.mode === first.mode) live(`ch${f.id}:${p}`, { t: 'progChannel', fixture: f.id, pos: p, v });
    }
  }
</script>

{#snippet src(on: boolean)}
  {#if on}<span class="src" title="Valeur donnée par la scène en cours ; elle passe au programmer dès que vous la réglez">scène</span>{/if}
{/snippet}

<div class="prog">
  <section class="pick">
    <div class="bar">
      <button onclick={() => select(dmx.patch.map((f) => f.id))}>Tout</button>
      <button onclick={() => select([])}>Aucun</button>
      <span class="sep"></span>
      {#each dmx.groups as g (g.id)}
        <span class={['chip', { on: groupActive(g.fixtures) }]}>
          <button class="chipbtn" title="Ajouter / retirer ce groupe de la sélection" onclick={() => toggleGroup(g.fixtures)}>{g.name} <small>{g.fixtures.length}</small></button>
          <button class="x" title="Supprimer le groupe" onclick={(e) => deleteGroup(e, g.id, g.name)}>✕</button>
        </span>
      {/each}
      <button disabled={dmx.selection.length === 0} onclick={saveGroup}>+ Groupe</button>
      <span class="spacer"></span>
      <button class="rec" disabled={nothingToRecord()} onclick={() => recordScene()} title="Enregistre le programmer (et, si vous le souhaitez, les effets allumés) dans une nouvelle scène, puis vide le programmer">
        ● Nouvelle scène
      </button>
      <SaveCurrent />
      <button class="danger" onclick={() => cmd({ t: 'progClear' })}>Effacer le programmer</button>
    </div>
    {#if dmx.patch.length === 0}
      <p class="empty">Aucune fixture patchée : passez par l'onglet Patch.</p>
    {/if}
    <div class="tiles">
      {#each dmx.patch as f (f.id)}
        <button class={['tile', { on: dmx.selection.includes(f.id), touched: !!dmx.programmer[f.id] }]} onclick={() => toggle(f.id)}>
          <span class="lamp" style:background={previewColor(f) ?? 'transparent'}></span>
          <span class="tname">{f.name}</span>
          <span class="taddr">{fmtAddr(f)}</span>
        </button>
      {/each}
    </div>
  </section>

  {#if selected.length > 0}
    <section class="panels">
      {#if dimF}
        <div class="panel narrow">
          <h3>Intensité {@render src(fromScene(dimF, ['dimmer']))}</h3>
          <PresetBar kind="intensity" />
          <div class="fh">
            <Fader
              value={value(dimF, 'dimmer')}
              label="Dimmer"
              onchange={(v) => live('dimmer', { t: 'progAttr', attr: 'dimmer', v: v / 255 })}
            />
          </div>
          <div class="quick">
            <button onclick={() => cmd({ t: 'progAttr', attr: 'dimmer', v: 1 })}>100</button>
            <button onclick={() => cmd({ t: 'progAttr', attr: 'dimmer', v: 0.5 })}>50</button>
            <button onclick={() => cmd({ t: 'progAttr', attr: 'dimmer', v: 0 })}>0</button>
          </div>
        </div>
      {/if}

      {#if colorF}
        <div class="panel">
          <h3>Couleur{cells ? ` · cellule${cells.length > 1 ? 's' : ''} ${cells.map((k) => k + 1).join(', ')}` : ''} {@render src(fromScene(colorF, ['red', 'cyan', 'colorWheel']))}</h3>
          <PresetBar kind="color" />
          {#if cellF}
            <div class="cells">
              <span class="clbl">Cellules</span>
              <div class="cgrid" style:grid-template-columns="repeat({Math.min(nCells, 12)}, 1fr)">
                {#each Array(nCells) as _, k}
                  <button
                    class={['cell', { on: !cells || cells.includes(k) }]}
                    title={`Cellule ${k + 1}`}
                    style:--c={`rgb(${cellRgb(k).join(',')})`}
                    onclick={() => toggleCell(k)}>{k + 1}</button>
                {/each}
              </div>
              <div class="cpre">
                <button class={{ sel: !cells }} onclick={() => cellPreset('all')}>Toutes</button>
                <button onclick={() => cellPreset('odd')}>Impaires</button>
                <button onclick={() => cellPreset('even')}>Paires</button>
                <button onclick={() => cellPreset('first')}>1re moitié</button>
                <button onclick={() => cellPreset('second')}>2e moitié</button>
                <button disabled={!cells} onclick={() => cellPreset('invert')}>Inverser</button>
              </div>
              <p class="hint">
                {cells
                  ? 'La couleur ne va qu’aux cellules choisies des barres sélectionnées (les autres fixtures ne changent pas).'
                  : 'Toutes les cellules ensemble. Touchez des numéros pour colorer des cellules séparément.'}
              </p>
            </div>
          {/if}
          <div class="swatches">
            {#each SWATCHES as [n, r, g, b]}
              <button class="swatch" title={n} style:background="rgb({r},{g},{b})" onclick={() => cmd({ t: 'progColor', r, g, b, heads: cells })}></button>
            {/each}
            <button class="swatch off" title="Noir (cellule éteinte)" onclick={() => cmd({ t: 'progColor', r: 0, g: 0, b: 0, heads: cells })}>✕</button>
          </div>
          {#if rgbF}
            <ColorWheel {rgb} onchange={setColor} />
            <details class="rgbd">
              <summary>Faders R V B</summary>
            <div class="rgb">
              {#each ['R', 'V', 'B'] as l, i}
                <div class="fh small">
                  <Fader
                    value={rgb[i]}
                    label={l}
                    accent={['#e5484d', '#30a46c', '#3e63dd'][i]}
                    onchange={(v) => {
                      const c = [...rgb];
                      c[i] = v;
                      setColor(c[0], c[1], c[2]);
                    }}
                  />
                </div>
              {/each}
              <span class="preview" style:background="rgb({rgb[0]},{rgb[1]},{rgb[2]})"></span>
            </div>
            </details>
          {:else}
            <p class="hint">Roue de couleurs : l'emplacement le plus proche est choisi.</p>
          {/if}
        </div>
      {/if}

      {#if posF}
        <div class="panel">
          <h3>Position {@render src(fromScene(posF, ['pan', 'tilt']))}</h3>
          <PresetBar kind="position" />
          {#if zoneEdit}
            <ZoneEditor
              ids={posIds}
              pan={posF.panRange ?? [0, 1]}
              tilt={posF.tiltRange ?? [0, 1]}
              panMax={posF.panMax}
              tiltMax={posF.tiltMax}
              onapply={(pan, tilt) => {
                cmd({ t: 'patchZone', ids: posIds, pan, tilt });
                zoneEdit = false;
              }}
              onreset={() => {
                cmd({ t: 'patchZone', ids: posIds, pan: null, tilt: null });
                zoneEdit = false;
              }}
              oncancel={() => (zoneEdit = false)}
            />
          {:else}
            <XYPad
              x={value16(posF, 'pan')}
              y={value16(posF, 'tilt')}
              panMax={posF.panMax}
              tiltMax={posF.tiltMax}
              onchange={(x, y) => {
                live('pan', { t: 'progAttr', attr: 'pan', v: x });
                live('tilt', { t: 'progAttr', attr: 'tilt', v: y });
              }}
            />
            {#if posF.panRange || posF.tiltRange}
              <p class="zone" title="Le pad couvre la zone, pas la course complète">
                Zone : pan {zoneText(posF.panRange)} · tilt {zoneText(posF.tiltRange)}              </p>
            {/if}
            <div class="quick">
              <button
                onclick={() => {
                  cmd({ t: 'progAttr', attr: 'pan', v: 0.5 });
                  cmd({ t: 'progAttr', attr: 'tilt', v: 0.5 });
                }}>Centre</button
              >
              <button onclick={() => (zoneEdit = true)} title="Limiter la zone d'intervention des fixtures sélectionnées">Zone…</button>
            </div>
          {/if}
        </div>
      {/if}

      {#if first && others.length}
        <div class="panel grow">
          <h3>Canaux — {first.model} <small>({first.mode})</small></h3>
          <div class="beamp"><span class="plbl">Faisceau</span><PresetBar kind="beam" /></div>
          <div class="others">
            {#each others as { c, p, v, cap } (p)}
              <div class="other">
                <div class="fh small">
                  <Fader value={v} label={c.name} sub={ATTR_LABEL[c.attr]} onchange={(nv) => setOther(p, nv)} />
                </div>
                {#if c.caps.some((k) => k.image)}
                  <div class="gobos">
                    {#each c.caps.filter((k) => k.image) as k}
                      <button class={['gobo', { sel: cap === k }]} title="{k.min}–{k.max} {k.name}" onclick={() => setOther(p, k.min)}>
                        <img src="/gobos/{k.image}" alt={k.name} />
                      </button>
                    {/each}
                  </div>
                {/if}
                {#if c.caps.length > 1}
                  <select
                    value={cap ? String(cap.min) : ''}
                    onchange={(e) => {
                      const k = c.caps.find((k) => String(k.min) === e.currentTarget.value);
                      if (k) setOther(p, k.min);
                    }}
                  >
                    {#each c.caps as k}<option value={String(k.min)}>{k.min}–{k.max} {k.name}</option>{/each}
                  </select>
                {:else if cap}
                  <span class="capname">{cap.name}</span>
                {/if}
              </div>
            {/each}
          </div>
        </div>
      {/if}
    </section>
  {:else if dmx.patch.length > 0}
    <p class="empty pad">Sélectionnez une ou plusieurs fixtures (ou un groupe).</p>
  {/if}
</div>

<style>
  .prog {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 12px 14px;
    min-height: 0;
    overflow-y: auto;
  }
  .bar {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }
  .sep {
    width: 1px;
    height: 22px;
    background: var(--line);
  }
  .spacer {
    flex: 1;
  }
  .src {
    font: 600 10px/1 var(--mono);
    color: var(--accent);
    border: 1px solid var(--accent);
    border-radius: 4px;
    padding: 1px 4px;
    margin-left: 4px;
  }
  .rgbd summary {
    font-size: 12px;
    color: var(--muted);
    cursor: pointer;
  }
  .rgbd[open] summary {
    margin-bottom: 6px;
  }
  .zone {
    font: 11px var(--mono);
    color: var(--accent);
    margin: 0;
  }
  .gobos {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 3px;
    width: 110px;
  }
  .gobo {
    padding: 2px;
    border-radius: 50%;
    aspect-ratio: 1;
  }
  .gobo img {
    width: 100%;
    height: 100%;
    display: block;
    border-radius: 50%;
  }
  .gobo.sel {
    border-color: var(--accent);
    box-shadow: 0 0 0 2px var(--accent);
  }
  .rec:not(:disabled) {
    border-color: var(--master);
    color: #ff8a8d;
    font-weight: 600;
  }
  .chip {
    display: inline-flex;
    border: 1px solid var(--line);
    border-radius: 6px;
    overflow: hidden;
  }
  .chip.on {
    border-color: var(--accent);
  }
  .chip button {
    border: none;
    border-radius: 0;
  }
  .chip small {
    color: var(--muted);
  }
  .x {
    padding: 7px 8px;
    color: var(--muted);
  }
  .tiles {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(120px, 1fr));
    gap: 6px;
    margin-top: 10px;
  }
  .tile {
    display: grid;
    grid-template-columns: 14px 1fr auto;
    align-items: center;
    gap: 6px;
    text-align: left;
    padding: 9px 8px;
  }
  .tile.on {
    border-color: var(--accent);
    background: #2a2216;
  }
  .tile.touched .taddr {
    color: var(--accent);
  }
  .lamp {
    width: 14px;
    height: 14px;
    border-radius: 50%;
    border: 1px solid var(--line);
  }
  .tname {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: 13px;
  }
  .taddr {
    font: 11px var(--mono);
    color: var(--muted);
  }
  .panels {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
    align-items: stretch;
  }
  .panel {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 220px;
  }
  .panel.narrow {
    min-width: 90px;
    width: 90px;
  }
  .panel.grow {
    flex: 1;
    min-width: 280px;
  }
  h3 {
    font-size: 13px;
    margin: 0;
    color: var(--muted);
    font-weight: 600;
  }
  h3 small {
    font-weight: 400;
  }
  .beamp {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .plbl {
    font-size: 12px;
    color: var(--muted);
  }
  .fh {
    height: 220px;
  }
  .fh.small {
    height: 190px;
    width: 52px;
  }
  .quick {
    display: flex;
    gap: 4px;
  }
  .quick button {
    flex: 1;
    padding: 5px 4px;
    font-size: 12px;
  }
  .swatches {
    display: grid;
    grid-template-columns: repeat(5, 36px);
    gap: 6px;
  }
  .swatch {
    width: 36px;
    height: 36px;
    padding: 0;
    border-radius: 8px;
  }
  .swatch.off {
    background: #000;
    color: var(--muted);
  }
  .cells {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-bottom: 8px;
  }
  .clbl {
    font-size: 11px;
    color: var(--muted);
  }
  .cgrid {
    display: grid;
    gap: 3px;
    max-width: 320px;
  }
  .cell {
    padding: 0;
    height: 30px;
    font-size: 11px;
    font-weight: 600;
    border-radius: 5px;
    border: 2px solid transparent;
    background: var(--c);
    color: #fff;
    text-shadow: 0 0 3px #000, 0 0 2px #000;
    opacity: 0.45;
  }
  .cell.on {
    opacity: 1;
    border-color: var(--accent);
  }
  .cpre {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .cpre button {
    font-size: 11px;
    padding: 3px 7px;
  }
  .cpre button.sel {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
  }
  .rgb {
    display: flex;
    gap: 8px;
    align-items: flex-end;
  }
  .preview {
    width: 36px;
    height: 36px;
    border-radius: 50%;
    border: 1px solid var(--line);
    align-self: center;
  }
  .others {
    display: flex;
    flex-wrap: wrap;
    gap: 14px;
  }
  .other {
    display: flex;
    flex-direction: column;
    gap: 6px;
    width: 110px;
    align-items: center;
  }
  .other select {
    width: 110px;
    font-size: 11px;
  }
  .capname {
    font-size: 11px;
    color: var(--muted);
    text-align: center;
  }
  .hint,
  .empty {
    color: var(--muted);
    font-size: 13px;
    margin: 0;
  }
</style>
