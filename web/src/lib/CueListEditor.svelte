<script lang="ts">
  // Éditeur de liste de cues (conduite), dans l'onglet Scènes. Une cue = une scène, avec son
  // fondu (depuis la cue précédente), un délai avant le fondu et, si on veut, un enchaînement
  // automatique sur la cue suivante. Options : suivi (tracking : ce qu'une cue ne règle pas garde
  // la valeur des cues précédentes) et rebouclage. Brouillon local jusqu'à « Enregistrer »
  // (`cueListSave`, id null = nouvelle liste ; `cueListDelete`).
  // Jouée par un playback : chaque GO passe à la cue suivante (vue Live, télécommande, MIDI).
  import { dmx, cmd, showError, type CueList, type Cue } from './dmx.svelte';
  import { sceneName } from './shows';

  let { current, editId = $bindable(null) }: { current: string; editId?: number | null } = $props();

  type Row = { scene: number; name: string; fade: number; delay: number; follow: number | null };
  type Draft = { id: number | null; name: string; tracking: boolean; wrap: boolean; cues: Row[] };
  const blank = (): Draft => ({ id: null, name: '', tracking: true, wrap: false, cues: [] });
  let draft = $state<Draft>(blank());
  let addScene = $state<number | ''>('');

  // Liste choisie dans l'arborescence : chargée dans le brouillon.
  $effect(() => {
    const id = editId;
    if (id === null) return;
    const l = dmx.cuelists.find((x) => x.id === id);
    if (l && draft.id !== id) draft = load(l);
  });
  function load(l: CueList): Draft {
    return {
      id: l.id,
      name: l.name,
      tracking: l.tracking,
      wrap: l.wrap,
      cues: l.cues.map((c) => ({ scene: c.scene, name: c.name ?? '', fade: c.fadeMs / 1000, delay: c.delayMs / 1000, follow: c.followMs == null ? null : c.followMs / 1000 })),
    };
  }
  function reset() {
    draft = blank();
    editId = null;
  }
  function add(ids: number[]) {
    for (const scene of ids) draft.cues.push({ scene, name: '', fade: 1, delay: 0, follow: null });
  }
  function moveCue(i: number, d: number) {
    const j = i + d;
    if (j < 0 || j >= draft.cues.length) return;
    [draft.cues[i], draft.cues[j]] = [draft.cues[j], draft.cues[i]];
  }
  const ms = (s: number | null) => Math.max(0, Math.round((s ?? 0) * 1000));
  function save() {
    if (draft.cues.length === 0) return showError('Ajoutez au moins une cue.');
    const cues: Cue[] = draft.cues.map((r) => ({ scene: r.scene, name: r.name.trim() || null, fadeMs: ms(r.fade), delayMs: ms(r.delay), followMs: r.follow === null || Number.isNaN(r.follow) ? null : ms(r.follow) }));
    cmd({ t: 'cueListSave', id: draft.id, name: draft.name.trim() || `Conduite ${dmx.cuelists.length + 1}`, cues, tracking: draft.tracking, wrap: draft.wrap, folder: draft.id === null ? current : null });
    reset();
  }
  const fullName = (s: { folder: string; name: string }) => (s.folder ? `${s.folder} / ${s.name}` : s.name);
</script>

<div class="editor">
  <h3>{draft.id === null ? `Nouvelle liste de cues${current ? ` (dans « ${current} »)` : ''}` : `Modifier « ${draft.name} »`}</h3>
  <div class="opts">
    <label class="nm">Nom <input type="text" bind:value={draft.name} placeholder="Conduite {dmx.cuelists.length + 1}" /></label>
    <label title="Ce qu'une cue ne règle pas garde la valeur laissée par les cues précédentes"><input type="checkbox" bind:checked={draft.tracking} /> Suivi (tracking)</label>
    <label title="Après la dernière cue, le GO repart de la première"><input type="checkbox" bind:checked={draft.wrap} /> Reboucler</label>
  </div>
  {#if draft.cues.length}
    <table>
      <thead>
        <tr><th>#</th><th>Scène</th><th title="Fondu depuis la cue précédente">Fondu s</th><th title="Attente avant le fondu, après le GO">Délai s</th><th title="Passe seule à la cue suivante après ce temps (fin du fondu comprise) ; vide : attend le GO">Suite auto s</th><th></th></tr>
      </thead>
      <tbody>
        {#each draft.cues as r, i (i)}
          <tr>
            <td class="num">{i + 1}</td>
            <td>
              <select bind:value={r.scene}>
                {#each dmx.scenes as s}<option value={s.id}>{fullName(s)}</option>{/each}
              </select>
              <input class="cname" type="text" bind:value={r.name} placeholder={sceneName(r.scene)} title="Nom de la cue (défaut : celui de la scène)" />
            </td>
            <td><input type="number" min="0" step="0.1" bind:value={r.fade} /></td>
            <td><input type="number" min="0" step="0.1" bind:value={r.delay} /></td>
            <td><input type="number" min="0" step="0.5" value={r.follow ?? ''} placeholder="GO" oninput={(e) => (r.follow = e.currentTarget.value === '' ? null : +e.currentTarget.value)} /></td>
            <td class="tools">
              <button onclick={() => moveCue(i, -1)} disabled={i === 0} title="Monter">↑</button>
              <button onclick={() => moveCue(i, 1)} disabled={i === draft.cues.length - 1} title="Descendre">↓</button>
              <button class="del" onclick={() => draft.cues.splice(i, 1)} title="Retirer">✕</button>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
  <div class="row">
    <select bind:value={addScene} disabled={dmx.scenes.length === 0}>
      <option value="">— Scène à ajouter —</option>
      {#each dmx.scenes as s}<option value={s.id}>{fullName(s)}</option>{/each}
    </select>
    <button onclick={() => addScene !== '' && add([addScene])} disabled={addScene === ''}>+ Cue</button>
    <button onclick={() => add(dmx.scenes.filter((s) => s.folder === current).map((s) => s.id))} disabled={!dmx.scenes.some((s) => s.folder === current)} title="Une cue par scène du dossier courant">+ Scènes du dossier</button>
  </div>
  <div class="row">
    <button class="primary" onclick={save}>{draft.id === null ? 'Créer la liste' : 'Enregistrer'}</button>
    {#if draft.id !== null || draft.cues.length}<button onclick={reset}>Annuler</button>{/if}
  </div>
  <p class="hint">Sur un playback, chaque GO passe à la cue suivante (la première allume la liste) ; le fader dose la liste. « ◀ » sur le pad Live revient à la cue précédente.</p>
</div>

<style>
  .editor {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  h3 {
    margin: 0;
    font-size: 14px;
  }
  .opts {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    align-items: center;
    font-size: 13px;
  }
  .nm {
    display: flex;
    gap: 6px;
    align-items: center;
    flex: 1;
    min-width: 180px;
  }
  .nm input {
    flex: 1;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 12px;
  }
  th {
    text-align: left;
    color: var(--muted);
    font-weight: 500;
    padding: 2px 4px;
  }
  td {
    padding: 3px 4px;
    border-top: 1px solid var(--line);
    vertical-align: top;
  }
  td select {
    width: 100%;
    max-width: 220px;
  }
  .cname {
    display: block;
    width: 100%;
    max-width: 220px;
    margin-top: 3px;
    font-size: 11px;
  }
  td input[type='number'] {
    width: 58px;
  }
  .num {
    color: var(--muted);
    font-family: var(--mono);
  }
  .tools {
    white-space: nowrap;
  }
  .tools button {
    padding: 3px 6px;
  }
  .row {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  .primary {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
    font-weight: 600;
  }
  .hint {
    font-size: 12px;
    color: var(--muted);
    margin: 0;
  }
</style>
