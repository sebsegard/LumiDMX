<script lang="ts">
  // Choix des fixtures du Programmer. Les fixtures sont rangées en blocs repliables : par groupe,
  // par modèle ou par univers ; replié, un bloc ne montre que son nom, son nombre et ses voyants.
  // Toucher le nom d'un bloc sélectionne tout son contenu. La recherche filtre blocs et fixtures.
  // Une fixture présente dans plusieurs groupes apparaît dans chacun ; la sélection est partagée
  // par le moteur (`select` → dmx.selection). Le rangement et les plis sont propres au navigateur.
  import { dmx, cmd, fmtAddr, type FixtureView } from './dmx.svelte';
  import { previewColor } from './fixtures';
  import { groupActive, toggleGroup } from './shows';

  type Sort = 'group' | 'model' | 'universe';
  interface Block { key: string; name: string; group: number | null; list: FixtureView[]; all: FixtureView[] }

  const SORTS: [Sort, string][] = [['group', 'Groupe'], ['model', 'Modèle'], ['universe', 'Univers']];
  const KEY = 'lumidmx.picker';
  /** Au-delà, les blocs sont repliés au premier affichage. */
  const MANY = 24;
  const stored = ((): { sort?: Sort; open?: Record<string, boolean> } => {
    try {
      return JSON.parse(localStorage.getItem(KEY) ?? '{}') ?? {};
    } catch {
      return {};
    }
  })();

  let sort = $state<Sort>(stored.sort ?? 'group');
  /** Blocs dépliés ou repliés à la main ; absents : selon le nombre de fixtures. */
  let open = $state<Record<string, boolean>>(stored.open ?? {});
  let query = $state('');
  $effect(() => localStorage.setItem(KEY, JSON.stringify({ sort, open })));

  // Recherche sans accents ni majuscules ; plusieurs mots : tous présents.
  const plain = (s: string) => s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();
  let words = $derived(plain(query).split(/\s+/).filter(Boolean));
  const match = (text: string) => words.every((w) => plain(text).includes(w));

  let byId = $derived(new Map(dmx.patch.map((f) => [f.id, f])));
  let blocks = $derived.by<Block[]>(() => {
    const out: Block[] = [];
    const add = (key: string, name: string, group: number | null, all: FixtureView[]) => {
      // Nom du bloc trouvé : tout son contenu reste ; sinon, seulement les fixtures trouvées.
      const list = match(name) ? all : all.filter((f) => match(`${name} ${f.name} ${f.manufacturer} ${f.model} ${fmtAddr(f)}`));
      if (list.length || (!words.length && group !== null)) out.push({ key, name, group, list, all });
    };
    const split = (prefix: string, name: (f: FixtureView) => string) => {
      const m = new Map<string, FixtureView[]>();
      for (const f of dmx.patch) m.set(name(f), [...(m.get(name(f)) ?? []), f]);
      for (const [n, l] of m) add(`${prefix}:${n}`, n, null, l);
    };
    if (sort === 'model') split('m', (f) => f.model);
    else if (sort === 'universe') split('u', (f) => `Univers ${f.universe + 1}`);
    else {
      const seen = new Set<number>();
      for (const g of dmx.groups) {
        const all = g.fixtures.map((i) => byId.get(i)).filter((f) => !!f) as FixtureView[];
        for (const f of all) seen.add(f.id);
        add(`g:${g.id}`, g.name, g.id, all);
      }
      const rest = dmx.patch.filter((f) => !seen.has(f.id));
      if (rest.length) add('g:-', dmx.groups.length ? 'Sans groupe' : 'Toutes les fixtures', null, rest);
    }
    return out;
  });

  const isOpen = (b: Block) => words.length > 0 || (open[b.key] ?? dmx.patch.length <= MANY);
  let anyOpen = $derived(blocks.some(isOpen));
  function foldAll(v: boolean) {
    open = { ...open, ...Object.fromEntries(blocks.map((b) => [b.key, v])) };
  }

  const ids = (l: FixtureView[]) => l.map((f) => f.id);
  const picked = (l: FixtureView[]) => l.filter((f) => dmx.selection.includes(f.id)).length;
  function select(list: number[]) {
    cmd({ t: 'select', ids: list });
  }
  function toggle(id: number) {
    select(dmx.selection.includes(id) ? dmx.selection.filter((x) => x !== id) : [...dmx.selection, id]);
  }
  function saveGroup() {
    const name = prompt('Nom du nouveau groupe ?');
    if (name) cmd({ t: 'groupSave', id: null, name, fixtures: dmx.selection });
  }
  function deleteGroup(b: Block) {
    if (confirm(`Supprimer le groupe « ${b.name} » ?`)) cmd({ t: 'groupDelete', id: b.group });
  }
</script>

<div class="bar">
  <button onclick={() => select(ids(dmx.patch))}>Tout</button>
  <button onclick={() => select([])} disabled={dmx.selection.length === 0}>Aucun</button>
  <span class="count"><b>{dmx.selection.length}</b> / {dmx.patch.length}</span>
  <button disabled={dmx.selection.length === 0} title="Crée un groupe avec la sélection" onclick={saveGroup}>+ Groupe</button>
  <span class="sep"></span>
  <span class="lbl">Ranger par</span>
  <div class="seg">
    {#each SORTS as [k, label]}
      {#if k !== 'universe' || dmx.universes > 1 || sort === 'universe'}
        <button class={{ sel: sort === k }} onclick={() => (sort = k)}>{label}</button>
      {/if}
    {/each}
  </div>
  <input type="search" placeholder="Rechercher…" title="Nom, modèle, groupe ou adresse" bind:value={query} onkeydown={(e) => e.key === 'Escape' && (query = '')} />
  <button disabled={words.length > 0} onclick={() => foldAll(!anyOpen)}>{anyOpen ? '▴ Tout replier' : '▾ Tout déplier'}</button>
</div>

<div class="blocks">
  {#each blocks as b (b.key)}
    <div class={['block', { open: isOpen(b), on: groupActive(ids(b.list)), part: picked(b.list) > 0 }]}>
      <div class="bhead">
        <button class="fold" title={isOpen(b) ? 'Replier' : 'Voir les fixtures une par une'} aria-expanded={isOpen(b)} onclick={() => (open = { ...open, [b.key]: !isOpen(b) })}>{isOpen(b) ? '▾' : '▸'}</button>
        <button class="bname" title={`${b.name} : ajouter à la sélection, ou retirer`} onclick={() => toggleGroup(ids(b.list))}>
          <span class="btext">{b.name}</span>
          <small>{picked(b.list) ? `${picked(b.list)}/` : ''}{b.list.length}</small>
          {#if !isOpen(b)}
            <span class="lamps">{#each b.list.slice(0, 12) as f (f.id)}<i style:background={previewColor(f) ?? 'transparent'}></i>{/each}{b.list.length > 12 ? '…' : ''}</span>
          {/if}
        </button>
        {#if b.group !== null && isOpen(b)}<button class="x" title="Supprimer le groupe (les fixtures restent)" onclick={() => deleteGroup(b)}>✕</button>{/if}
      </div>
      {#if isOpen(b)}
        <div class="tiles">
          {#each b.list as f (f.id)}
            <button class={['tile', { on: dmx.selection.includes(f.id), touched: !!dmx.programmer[f.id] }]} title={`${f.name} — ${f.model}, adresse ${fmtAddr(f)}`} onclick={() => toggle(f.id)}>
              <span class="lamp" style:background={previewColor(f) ?? 'transparent'}></span>
              <span class="tname">{f.name}</span>
              <span class="taddr">{fmtAddr(f)}</span>
            </button>
          {/each}
        </div>
      {/if}
    </div>
  {:else}
    {#if words.length}<p class="none">Rien ne correspond à « {query} ».</p>{/if}
  {/each}
</div>

<style>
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
  .count,
  .lbl {
    font-size: 12px;
    color: var(--muted);
  }
  .count b {
    color: var(--accent);
  }
  .seg {
    display: flex;
    gap: 3px;
  }
  .seg .sel {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
  }
  input {
    width: 170px;
  }
  /* Hauteur bornée : les réglages restent visibles dessous, même avec beaucoup de fixtures. */
  .blocks {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    gap: 6px;
    margin-top: 8px;
    max-height: 38vh;
    overflow-y: auto;
  }
  .block {
    border: 1px solid var(--line);
    border-radius: 8px;
    max-width: 100%;
    overflow: hidden;
  }
  .block.open {
    padding-bottom: 6px;
  }
  .block.part {
    border-color: #8a6320;
  }
  .block.on {
    border-color: var(--accent);
  }
  .bhead {
    display: flex;
    min-width: 0;
  }
  .bhead button {
    border: none;
    border-radius: 0;
    background: none;
  }
  .bhead button:hover {
    background: var(--panel);
  }
  .fold {
    width: 34px;
    padding: 6px 0;
    font-size: 17px;
    line-height: 1;
    color: var(--muted);
  }
  .bname {
    display: flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
    padding: 8px 12px 8px 2px;
    font-weight: 600;
    text-align: left;
  }
  .open .bname {
    flex: 1;
  }
  .on .btext {
    color: var(--accent);
  }
  .btext {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .bname small {
    color: var(--muted);
    font-weight: 400;
  }
  .part .bname small {
    color: var(--accent);
  }
  .lamps {
    display: flex;
    gap: 3px;
    color: var(--muted);
  }
  .lamps i {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    border: 1px solid var(--line);
    align-self: center;
  }
  .x {
    padding: 7px 12px;
    color: var(--muted);
  }
  .tiles {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    padding: 0 6px;
  }
  .tile {
    display: grid;
    width: 146px;
    grid-template-columns: 14px 1fr auto;
    align-items: center;
    gap: 6px;
    text-align: left;
    padding: 8px;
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
  .none {
    margin: 0;
    font-size: 13px;
    color: var(--muted);
  }
</style>
