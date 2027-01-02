<script lang="ts">
  // Patch : bibliothèque de fixtures (intégrées, QLC+, OFL), ajout, adresses, carte de l'univers.
  // La bibliothèque est lue par HTTP (api.ts : /api/library…, rechargée quand
  // dmx.libraryCount change) ; le patch lui-même vit dans le moteur (dmx.patch).
  // Commandes : `patchAdd` (adresse/univers null = premier emplacement libre choisi par le
  // moteur), `patchRemove`, `patchUpdate` (nom, mode, adresse, univers), `patchFxPos`
  // (numéro FX), `universes` (nombre d'univers du projet). FixtureEditor édite les définitions.
  import { dmx, cmd, showError, UNIVERSE, MAX_UNIVERSES, fmtAddr, startOf } from './dmx.svelte';
  import { fetchLibrary, importFixture, fetchDef, type LibraryEntry, type EditDef } from './api';
  import FixtureEditor from './FixtureEditor.svelte';

  let editor = $state<{ def: EditDef; title: string } | null>(null);

  async function openEditor(key: string, duplicate: boolean) {
    try {
      const def = await fetchDef(key);
      if (duplicate) def.model = `${def.model} (copie)`;
      editor = { def, title: duplicate ? `Dupliquer « ${def.model.replace(/ \(copie\)$/, '')} »` : `Modifier « ${def.model} »` };
    } catch (e) {
      showError((e as Error).message);
    }
  }
  function newFixture() {
    editor = {
      title: 'Nouvelle fixture',
      def: {
        manufacturer: '',
        model: '',
        kind: 'Moving Head',
        panMax: null,
        tiltMax: null,
        channels: [{ name: 'Dimmer', attr: 'dimmer', fine: false, default: 0, caps: [] }],
        modes: [],
      },
    };
  }
  async function onSaved(key: string) {
    editor = null;
    library = await fetchLibrary();
    const e = library.find((x) => x.key === key);
    if (e) {
      choose(e);
      setOpen(makerOf(e), true);
    }
  }

  let library = $state<LibraryEntry[]>([]);
  let query = $state('');
  let chosen = $state<LibraryEntry | null>(null);
  let mode = $state('');
  let count = $state(1);
  let address = $state<number | null>(null);
  let name = $state('');
  let importLog = $state<string[]>([]);
  let fileInput: HTMLInputElement;

  $effect(() => {
    void dmx.libraryCount; // recharge quand la bibliothèque change
    fetchLibrary().then((l) => (library = l)).catch((e) => showError(e.message));
  });

  // Bibliothèque rangée par fabricant (clé « fabricant/modèle » : la casse du nom ne compte pas).
  // Une recherche ouvre les dossiers trouvés ; sinon chacun garde son état, retenu sur ce poste.
  const makerOf = (e: LibraryEntry) => e.key.split('/')[0];
  const searching = $derived(query.trim() !== '');
  let makers = $derived.by(() => {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    const by = new Map<string, { id: string; name: string; entries: LibraryEntry[] }>();
    for (const e of library) {
      const hay = `${e.manufacturer} ${e.model} ${e.kind}`.toLowerCase();
      if (!words.every((w) => hay.includes(w))) continue;
      const id = makerOf(e);
      if (!by.has(id)) by.set(id, { id, name: e.manufacturer || 'Sans fabricant', entries: [] });
      by.get(id)!.entries.push(e);
    }
    const cmp = (a: string, b: string) => a.localeCompare(b, 'fr', { numeric: true, sensitivity: 'base' });
    const list = [...by.values()].sort((a, b) => cmp(a.name, b.name));
    for (const m of list) m.entries.sort((a, b) => cmp(a.model, b.model));
    return list;
  });
  const OPEN_KEY = 'lumidmx.patch.makers';
  let openMakers = $state<string[]>((localStorage.getItem(OPEN_KEY) ?? '').split(' ').filter(Boolean));
  function setOpen(id: string, on: boolean) {
    openMakers = on ? [...new Set([...openMakers, id])] : openMakers.filter((x) => x !== id);
    localStorage.setItem(OPEN_KEY, openMakers.join(' '));
  }

  let footprint = $derived(chosen?.modes.find((m) => m.name === mode)?.channels ?? 0);

  function choose(e: LibraryEntry) {
    chosen = e;
    mode = e.modes[0]?.name ?? '';
  }

  // Univers affiché sur la carte ; univers du formulaire d'ajout (null = auto).
  let mapUni = $state(0);
  let addUni = $state<number | null>(null);
  $effect(() => {
    if (mapUni >= dmx.universes) mapUni = 0;
    if (addUni !== null && addUni >= dmx.universes) addUni = null;
  });
  let uniList = $derived(Array.from({ length: dmx.universes }, (_, u) => u));

  function setUniverses(n: number) {
    cmd({ t: 'universes', count: Math.max(1, Math.min(MAX_UNIVERSES, n)) });
  }

  function add() {
    if (!chosen) return;
    cmd({
      t: 'patchAdd',
      def: chosen.key,
      mode,
      count: Math.max(1, count || 1),
      address: address || null,
      // Adresse donnée sans univers : celui affiché sur la carte.
      universe: addUni ?? (address ? mapUni : null),
      name: name.trim() || null,
    });
    name = '';
    address = null;
  }

  async function onFiles(ev: Event) {
    const files = Array.from((ev.currentTarget as HTMLInputElement).files ?? []);
    const log: string[] = [];
    for (const f of files) {
      try {
        log.push(`✓ ${f.name} → ${await importFixture(f)}`);
      } catch (e) {
        log.push(`✗ ${f.name} : ${(e as Error).message}`);
      }
    }
    importLog = log;
    fileInput.value = '';
  }

  function remove(id: number, label: string) {
    if (confirm(`Retirer « ${label} » du patch ?`)) cmd({ t: 'patchRemove', ids: [id] });
  }

  // Carte de l'univers affiché : fixture propriétaire de chaque canal.
  let map = $derived.by(() => {
    const m: (number | null)[] = new Array(UNIVERSE).fill(null);
    dmx.patch.forEach((f, i) => {
      if ((f.universe ?? 0) !== mapUni) return;
      for (let c = 0; c < f.footprint; c++) if (f.address - 1 + c < UNIVERSE) m[f.address - 1 + c] = i;
    });
    return m;
  });
  const usedIn = (u: number) => dmx.patch.some((f) => (f.universe ?? 0) === u);
  const hue = (i: number) => `hsl(${(i * 47) % 360} 55% 45%)`;
</script>

{#if editor}
  <FixtureEditor initial={editor.def} title={editor.title} onclose={() => (editor = null)} onsaved={onSaved} />
{/if}

<div class="patch">
  <section class="lib">
    <h2>Bibliothèque <span class="count">{library.length}</span></h2>
    <div class="row">
      <input type="search" placeholder="Rechercher (fabricant, modèle…)" bind:value={query} />
      <button onclick={() => fileInput.click()} title="Importer des fichiers .qxf (QLC+) ou .json (Open Fixture Library)">
        Importer…
      </button>
      <input bind:this={fileInput} type="file" accept=".qxf,.json" multiple hidden onchange={onFiles} />
      <button onclick={newFixture} title="Créer une fixture dans l'éditeur">+ Nouvelle</button>
    </div>
    {#if importLog.length}
      <ul class="log">
        {#each importLog as l}<li class={{ err: l.startsWith('✗') }}>{l}</li>{/each}
      </ul>
    {/if}
    <ul class="list">
      {#each makers as m (m.id)}
        <li>
          <button
            class="maker"
            aria-expanded={searching || openMakers.includes(m.id)}
            disabled={searching}
            onclick={() => setOpen(m.id, !openMakers.includes(m.id))}
          >
            <span class="arrow">{searching || openMakers.includes(m.id) ? '▾' : '▸'}</span>
            <span class="model">{m.name}</span>
            <span class="count">{m.entries.length}</span>
          </button>
          {#if searching || openMakers.includes(m.id)}
            <ul class="models">
              {#each m.entries as e (e.key)}
                <li>
                  <button class={['entry', { on: chosen?.key === e.key }]} onclick={() => choose(e)}>
                    <span class="model">{e.model}</span>
                    <span class="meta">{e.kind || '—'} · {e.source}</span>
                  </button>
                </li>
              {/each}
            </ul>
          {/if}
        </li>
      {:else}
        <li class="none">{searching ? 'Aucun modèle trouvé.' : 'Bibliothèque vide.'}</li>
      {/each}
    </ul>

    {#if chosen}
      <div class="add">
        <div class="chead">
          <h3>{chosen.manufacturer} — {chosen.model}</h3>
          <button class="small" onclick={() => openEditor(chosen!.key, false)}>Modifier</button>
          <button class="small" onclick={() => openEditor(chosen!.key, true)}>Dupliquer</button>
        </div>
        <label>Mode
          <select bind:value={mode}>
            {#each chosen.modes as m}<option value={m.name}>{m.name} ({m.channels} can.)</option>{/each}
          </select>
        </label>
        <div class={dmx.universes > 1 ? 'grid4' : 'grid3'}>
          <label>Nombre <input type="number" min="1" max="64" bind:value={count} /></label>
          {#if dmx.universes > 1}
            <label>Univers
              <select bind:value={addUni}>
                <option value={null}>auto</option>
                {#each uniList as u}<option value={u}>{u + 1}</option>{/each}
              </select>
            </label>
          {/if}
          <label>Adresse <input type="number" min="1" max="512" placeholder="auto" bind:value={address} /></label>
          <label>Nom <input type="text" placeholder={chosen.model} bind:value={name} /></label>
        </div>
        <button class="primary" onclick={add}>
          Ajouter {count > 1 ? `${count} fixtures` : 'la fixture'} ({footprint * Math.max(1, count || 1)} canaux)
        </button>
      </div>
    {/if}
  </section>

  <section class="table">
    <h2>Patch <span class="count">{dmx.patch.length}</span></h2>
    <div class="unis">
      <span>Univers DMX</span>
      {#each uniList as u}
        <button class={{ sel: u === mapUni }} onclick={() => (mapUni = u)} title="Afficher la carte de l'univers {u + 1}">
          {u + 1}<small>{dmx.patch.filter((f) => (f.universe ?? 0) === u).length}</small>
        </button>
      {/each}
      <button onclick={() => setUniverses(dmx.universes + 1)} disabled={dmx.universes >= MAX_UNIVERSES} title="Ajouter un univers (512 canaux de plus)">+ Univers</button>
      {#if dmx.universes > 1}
        <button
          onclick={() => setUniverses(dmx.universes - 1)}
          disabled={usedIn(dmx.universes - 1)}
          title={usedIn(dmx.universes - 1) ? `L'univers ${dmx.universes} contient des fixtures` : `Retirer l'univers ${dmx.universes}`}
        >− Univers</button>
      {/if}
    </div>
    <div class="map" aria-label="Carte de l'univers {mapUni + 1}">
      {#each map as m, i}
        <i
          style:background={m === null ? undefined : hue(m)}
          title={m === null ? `${i + 1} : libre` : `${i + 1} : ${dmx.patch[m].name}`}
        ></i>
      {/each}
    </div>
    {#if dmx.patch.length === 0}
      <p class="empty">Aucune fixture. Choisissez-en une dans la bibliothèque puis « Ajouter ».</p>
    {:else}
      <div class="fxbar">
        <span>N° FX (ordre des effets, réglage « N° FX du patch ») :</span>
        <button onclick={() => cmd({ t: 'patchFxPos', items: dmx.patch.map((f, i) => [f.id, i + 1]) })}>Numéroter 1…{dmx.patch.length}</button>
        <button onclick={() => cmd({ t: 'patchFxPos', items: dmx.patch.map((f) => [f.id, null]) })}>Effacer</button>
        <button onclick={() => (dmx.atmosOpen = true)} title="Machines à fumée et à brouillard : réglages, ou désigner un appareil comme machine">☁ Fumée…</button>
      </div>
      <table>
        <thead>
          <tr><th></th><th>Nom</th><th>Modèle</th><th>Mode</th>{#if dmx.universes > 1}<th>Univ.</th>{/if}<th>Adresse</th><th>Canaux</th><th title="Ordre des effets quand l'effet est réglé sur « N° FX du patch » : même numéro = en phase">N° FX</th><th></th></tr>
        </thead>
        <tbody>
          {#each dmx.patch as f, i (f.id)}
            <tr class={{ missing: f.missing }}>
              <td><span class="sw" style:background={hue(i)}></span></td>
              <td>
                <input
                  class="name"
                  value={f.name}
                  onchange={(e) => cmd({ t: 'patchUpdate', id: f.id, name: e.currentTarget.value })}
                />
              </td>
              <td class="dim">{f.manufacturer} {f.model}{f.missing ? ' (définition absente)' : ''}</td>
              <td>
                {#if f.modes.length > 1}
                  <select value={f.mode} onchange={(e) => cmd({ t: 'patchUpdate', id: f.id, mode: e.currentTarget.value })}>
                    {#each f.modes as m}<option>{m}</option>{/each}
                  </select>
                {:else}<span class="dim">{f.mode}</span>{/if}
              </td>
              {#if dmx.universes > 1}
                <td>
                  <select
                    value={f.universe ?? 0}
                    onchange={(e) => {
                      const u = +e.currentTarget.value;
                      if (u !== (f.universe ?? 0)) cmd({ t: 'patchUpdate', id: f.id, universe: u });
                      e.currentTarget.value = String(f.universe ?? 0);
                    }}
                  >
                    {#each uniList as u}<option value={u}>{u + 1}</option>{/each}
                  </select>
                </td>
              {/if}
              <td>
                <input
                  class="addr"
                  type="number"
                  min="1"
                  max="512"
                  value={f.address}
                  onchange={(e) => {
                    const v = +e.currentTarget.value;
                    if (v !== f.address) cmd({ t: 'patchUpdate', id: f.id, address: v });
                    e.currentTarget.value = String(f.address);
                  }}
                />
              </td>
              <td class="dim mono">{fmtAddr(f)}–{f.address + Math.max(f.footprint, 1) - 1}{#if dmx.patch.some((o) => o.id !== f.id && startOf(o) === startOf(f))}<span title="Même adresse qu'un autre appareil identique : ils réagissent ensemble"> ⧉ partagée</span>{/if}</td>
              <td>
                <input
                  class="fxn"
                  type="number"
                  step="any"
                  placeholder="—"
                  value={f.fxPos ?? ''}
                  onchange={(e) => {
                    const s = e.currentTarget.value.trim();
                    cmd({ t: 'patchFxPos', items: [[f.id, s === '' ? null : +s]] });
                  }}
                />
              </td>
              <td><button class="del" onclick={() => remove(f.id, f.name)} title="Retirer">✕</button></td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </section>
</div>

<style>
  .unis {
    display: flex;
    gap: 4px;
    align-items: center;
    flex-wrap: wrap;
    font-size: 12px;
    color: var(--muted);
    margin-bottom: 6px;
  }
  .unis button {
    font-size: 12px;
    padding: 3px 10px;
  }
  .unis button small {
    margin-left: 5px;
    opacity: 0.7;
  }
  .unis .sel {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
  }
  .grid4 {
    display: grid;
    grid-template-columns: 0.7fr 0.7fr 0.8fr 1.6fr;
    gap: 8px;
  }
  .fxbar {
    display: flex;
    gap: 6px;
    align-items: center;
    flex-wrap: wrap;
    font-size: 12px;
    color: var(--muted);
    margin: 4px 0 8px;
  }
  .fxbar button {
    font-size: 12px;
    padding: 3px 8px;
  }
  .fxn {
    width: 56px;
  }
  .patch {
    flex: 1;
    display: grid;
    grid-template-columns: minmax(280px, 380px) 1fr;
    gap: 14px;
    padding: 12px 14px;
    min-height: 0;
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-height: 0;
  }
  h2 {
    font-size: 15px;
    margin: 0;
  }
  h3 {
    font-size: 13px;
    margin: 0 0 6px;
  }
  .chead {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-bottom: 6px;
  }
  .chead h3 {
    flex: 1;
    margin: 0;
  }
  .small {
    padding: 4px 9px;
    font-size: 12px;
  }
  .count {
    color: var(--muted);
    font-weight: 400;
    font-size: 13px;
  }
  .row {
    display: flex;
    gap: 6px;
  }
  .row input {
    flex: 1;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    flex: 1;
    min-height: 120px;
    border: 1px solid var(--line);
    border-radius: 6px;
  }
  .maker {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    text-align: left;
    border: none;
    border-bottom: 1px solid var(--line);
    border-radius: 0;
    padding: 8px 10px;
    background: transparent;
  }
  .maker:disabled {
    opacity: 1;
    cursor: default;
  }
  .maker .model {
    flex: 1;
  }
  .arrow {
    width: 12px;
    color: var(--muted);
  }
  .models {
    list-style: none;
    margin: 0;
    padding: 0 0 0 20px;
  }
  .none {
    padding: 10px;
    color: var(--muted);
    font-size: 13px;
  }
  .entry {
    width: 100%;
    text-align: left;
    border: none;
    border-bottom: 1px solid var(--line);
    border-radius: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 7px 10px;
    background: transparent;
  }
  .entry.on {
    background: var(--panel);
    box-shadow: inset 3px 0 var(--accent);
  }
  .model {
    font-weight: 600;
  }
  .meta {
    font-size: 11px;
    color: var(--muted);
  }
  .log {
    margin: 0;
    padding: 6px 10px;
    list-style: none;
    font: 12px var(--mono);
    background: var(--panel);
    border-radius: 6px;
    max-height: 100px;
    overflow: auto;
  }
  .log .err {
    color: var(--warn);
  }
  .add {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 12px;
    color: var(--muted);
  }
  .grid3 {
    display: grid;
    grid-template-columns: 70px 80px 1fr;
    gap: 6px;
  }
  .primary {
    background: var(--accent);
    color: #111;
    border-color: var(--accent);
    font-weight: 600;
  }
  .map {
    display: grid;
    grid-template-columns: repeat(64, 1fr);
    gap: 1px;
  }
  .map i {
    aspect-ratio: 1;
    background: var(--track);
    border-radius: 1px;
  }
  .table {
    overflow: auto;
  }
  table {
    border-collapse: collapse;
    width: 100%;
    font-size: 13px;
  }
  th {
    text-align: left;
    font-weight: 500;
    color: var(--muted);
    font-size: 12px;
    padding: 4px 6px;
    border-bottom: 1px solid var(--line);
  }
  td {
    padding: 4px 6px;
    border-bottom: 1px solid var(--line);
  }
  .missing td {
    color: var(--warn);
  }
  .sw {
    display: inline-block;
    width: 10px;
    height: 10px;
    border-radius: 2px;
  }
  .dim {
    color: var(--muted);
    white-space: nowrap;
  }
  .mono {
    font-family: var(--mono);
  }
  .name {
    width: 100%;
    min-width: 100px;
  }
  .addr {
    width: 70px;
  }
  .del {
    padding: 3px 8px;
  }
  .empty {
    color: var(--muted);
  }
  @media (max-width: 1100px) {
    .patch {
      grid-template-columns: 1fr;
      overflow-y: auto;
    }
    section {
      min-height: auto;
    }
    .list {
      flex: none;
      max-height: 260px;
    }
    .table {
      overflow: visible;
    }
  }
  @media (max-width: 800px) {
    .list {
      max-height: 240px;
    }
    .map {
      grid-template-columns: repeat(32, 1fr);
    }
  }
</style>
