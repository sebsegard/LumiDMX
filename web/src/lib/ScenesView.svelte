<script lang="ts">
  // Scènes et chasers rangés dans des dossiers (2 niveaux), éditeur de chasers.
  // Le contenu des scènes reste dans le moteur ; la vue n'en voit que le résumé
  // (dmx.scenes), plus dmx.chasers et dmx.folders (chemins « A/B »).
  // Commandes : `targetPlay` (jouer / arrêter) et `targetArm` (mettre en attente), qui placent au besoin
  // l'élément dans le Live, `sceneLoad` (charger dans le programmer pour la modifier), `sceneRecord`
  // (mettre à jour depuis le programmer), `sceneCapture` (scène allumée : y enregistrer ce qui joue), `sceneRename`, `sceneDelete`, `chaserSave`
  // (id null = nouveau), `chaserDelete`, `folderCreate` / `folderRename` / `folderDelete`,
  // `itemMove`, et `playbackAssign` (envoi vers la vue Live, via shows.ts).
  // Le brouillon de chaser est local jusqu'à « Enregistrer ».
  import { dmx, cmd, showError, type Chaser, type ChaserMode, type SceneSummary, type CueList, type Target } from './dmx.svelte';
  import { MODE_LABEL, stepLabel, assignToFreeSlot, programmerEmpty, sceneName, recordScene, nothingToRecord, askWithFx, playingScenes, captureScene } from './shows';
  import SaveCurrent from './SaveCurrent.svelte';
  import LaunchArmed from './LaunchArmed.svelte';
  import QueueIcon from './QueueIcon.svelte';
  import { BEATS, beatLabel } from './fxshapes';
  import CueListEditor from './CueListEditor.svelte';

  /** Liste de cues en cours de modification (éditeur de droite). */
  let cueEdit = $state<number | null>(null);
  let cuelistsIn = $derived((p: string) => dmx.cuelists.filter((c) => c.folder === p));
  function removeCueList(l: CueList) {
    if (confirm(`Supprimer la liste de cues « ${l.name} » ? Son playback sera libéré.`)) {
      cmd({ t: 'cueListDelete', id: l.id });
      if (cueEdit === l.id) cueEdit = null;
    }
  }

  /** Dossier courant : destination des nouvelles scènes et des nouveaux chasers. */
  let current = $state('');
  let collapsed = $state<Set<string>>(new Set());

  const parentOf = (p: string) => (p.includes('/') ? p.slice(0, p.lastIndexOf('/')) : '');
  const leaf = (p: string) => p.slice(p.lastIndexOf('/') + 1);
  const depth = (p: string) => (p ? p.split('/').length : 0);
  let subfolders = $derived((p: string) => dmx.folders.filter((f) => parentOf(f) === p));
  let scenesIn = $derived((p: string) => dmx.scenes.filter((s) => s.folder === p));
  let chasersIn = $derived((p: string) => dmx.chasers.filter((c) => c.folder === p));
  const count = (p: string): number =>
    dmx.scenes.filter((s) => s.folder === p || s.folder.startsWith(p + '/')).length +
    dmx.chasers.filter((c) => c.folder === p || c.folder.startsWith(p + '/')).length +
    dmx.cuelists.filter((c) => c.folder === p || c.folder.startsWith(p + '/')).length;

  function toggleFold(p: string) {
    const s = new Set(collapsed);
    s.has(p) ? s.delete(p) : s.add(p);
    collapsed = s;
  }
  function newFolder(under: string) {
    if (depth(under) >= 2) return showError('2 niveaux de dossiers au maximum.');
    const name = prompt(under ? `Nouveau sous-dossier dans « ${under} » :` : 'Nom du nouveau dossier :')?.trim();
    if (!name) return;
    if (name.includes('/')) return showError('Le nom ne peut pas contenir « / ».');
    const path = under ? `${under}/${name}` : name;
    cmd({ t: 'folderCreate', path });
    current = path;
  }
  function renameFolder(p: string) {
    const name = prompt('Nouveau nom du dossier :', leaf(p))?.trim();
    if (!name || name === leaf(p)) return;
    cmd({ t: 'folderRename', path: p, name });
    const parent = parentOf(p);
    if (current === p || current.startsWith(p + '/')) current = (parent ? `${parent}/` : '') + name + current.slice(p.length);
  }
  function deleteFolder(p: string) {
    const n = count(p);
    const msg = n ? `Supprimer le dossier « ${p} » ? Ses ${n} élément(s) remonteront d'un niveau.` : `Supprimer le dossier vide « ${p} » ?`;
    if (!confirm(msg)) return;
    cmd({ t: 'folderDelete', path: p });
    if (current === p || current.startsWith(p + '/')) current = parentOf(p);
  }
  function move(kind: 'scene' | 'chaser' | 'cueList', id: number, folder: string) {
    cmd({ t: 'itemMove', kind, id, folder });
  }

  // ---- Scènes
  function rename(id: number, cur: string) {
    const name = prompt('Nouveau nom ?', cur)?.trim();
    if (name && name !== cur) cmd({ t: 'sceneRename', id, name });
  }
  let playing = $derived(new Set(playingScenes().map((s) => s.id)));
  function update(s: SceneSummary) {
    // Scène allumée : elle garde son contenu et prend ce qui joue par-dessus, effets compris.
    if (playing.has(s.id)) return captureScene(s);
    if (nothingToRecord()) return showError('Rien à enregistrer : lancez la scène (ou chargez-la), modifiez-la, puis mettez à jour.');
    if (!confirm(`Remplacer le contenu de « ${s.name} » par le programmer actuel ?`)) return;
    const withFx = askWithFx();
    if (withFx === null) return;
    // Sans effets inclus : ceux déjà enregistrés dans la scène sont conservés.
    cmd({ t: 'sceneRecord', id: s.id, name: null, folder: null, with_fx: withFx });
  }
  function removeScene(s: SceneSummary) {
    if (confirm(`Supprimer la scène « ${s.name} » ? Elle sera retirée des chasers et des playbacks.`)) cmd({ t: 'sceneDelete', id: s.id });
  }
  // ---- Lecture depuis la bibliothèque
  const slotsOf = (t: Target) => dmx.playbacks.filter((p) => p.target.kind === t.kind && p.target.id === t.id).map((p) => p.slot);
  const isOn = (t: Target) => slotsOf(t).some((s) => dmx.pb[s]?.on);
  const isWaiting = (t: Target) => slotsOf(t).some((s) => dmx.armed.includes(s));
  const placed = (t: Target) => (slotsOf(t).length ? '' : ' (ajoute au Live, au premier emplacement libre)');

  function toLive(kind: 'scene' | 'chaser' | 'cueList', id: number) {
    if (assignToFreeSlot({ kind, id }) === null) showError('Plus d’emplacement de playback libre.');
  }

  // ---- Éditeur de chaser
  type Draft = { id: number | null; name: string; steps: number[]; holdMs: number; fadeMs: number; mode: ChaserMode; folder: string; beats: number | null; beatFade: number };
  const blank = (): Draft => ({ id: null, name: '', steps: [], holdMs: 1000, fadeMs: 0, mode: 'loop', folder: current, beats: 1, beatFade: 0 });
  let draft = $state<Draft>(blank());
  let addScene = $state<number | ''>('');

  function edit(c: Chaser) {
    draft = { id: c.id, name: c.name, steps: [...c.steps], holdMs: c.holdMs, fadeMs: c.fadeMs, mode: c.mode, folder: c.folder, beats: c.beats ?? null, beatFade: c.beatFade };
  }
  function moveStep(i: number, d: number) {
    const j = i + d;
    if (j < 0 || j >= draft.steps.length) return;
    [draft.steps[i], draft.steps[j]] = [draft.steps[j], draft.steps[i]];
  }
  function save() {
    const name = draft.name.trim() || `Chaser ${dmx.chasers.length + 1}`;
    if (draft.steps.length === 0) return showError('Ajoutez au moins une scène au chaser.');
    cmd({
      t: 'chaserSave',
      id: draft.id,
      name,
      steps: draft.steps,
      hold_ms: Math.max(0, Math.round(draft.holdMs || 0)),
      fade_ms: Math.max(0, Math.round(draft.fadeMs || 0)),
      mode: draft.mode,
      folder: draft.id === null ? current : null,
      beats: draft.beats,
      beat_fade: draft.beatFade,
    });
    draft = blank();
  }
  function removeChaser(c: Chaser) {
    if (confirm(`Supprimer le chaser « ${c.name} » ?`)) {
      cmd({ t: 'chaserDelete', id: c.id });
      if (draft.id === c.id) draft = blank();
    }
  }
  let bpm = $derived(draft.holdMs + draft.fadeMs > 0 ? Math.round(60000 / (draft.holdMs + draft.fadeMs)) : 0);
  const fullName = (s: SceneSummary) => (s.folder ? `${s.folder} / ${s.name}` : s.name);
</script>

<div class="scenes">
  <section class="tree">
    <div class="head">
      <h2>Bibliothèque <span class="count">{dmx.scenes.length} scènes · {dmx.chasers.length} chasers{dmx.cuelists.length ? ` · ${dmx.cuelists.length} listes de cues` : ''}</span></h2>
    </div>
    <div class="toolbar">
      <button class="primary" disabled={nothingToRecord()} onclick={() => recordScene(current || null)} title="Enregistre les valeurs du programmer dans une nouvelle scène, dans le dossier courant">
        ● Enregistrer le programmer
      </button>
      <SaveCurrent folder={current || null} />
      <LaunchArmed />
      <button onclick={() => newFolder(current && depth(current) < 2 ? current : parentOf(current))}>+ Dossier</button>
      <span class="where">Destination : <strong>{current || 'Racine'}</strong></span>
    </div>

    <div class="nodes">
      <button class={['folder', 'root', { cur: current === '' }]} onclick={() => (current = '')}>⌂ Racine</button>
      {@render content('', 0)}
    </div>
    <p class="hint">
      Touchez un dossier pour y enregistrer les prochaines scènes et chasers. « ↦ » déplace un élément. Supprimer un
      dossier fait remonter son contenu d'un niveau.
    </p>
  </section>

  <section class="side">
    <div class="editor">
      <h3>{draft.id === null ? `Nouveau chaser${current ? ` (dans « ${current} »)` : ''}` : `Modifier « ${draft.name} »`}</h3>
      <div class="grid">
        <label>Nom <input type="text" bind:value={draft.name} placeholder="Chaser {dmx.chasers.length + 1}" /></label>
        <label>Mode
          <select bind:value={draft.mode}>
            {#each Object.entries(MODE_LABEL) as [k, l]}<option value={k}>{l}</option>{/each}
          </select>
        </label>
        <label>Durée des pas
          <select value={draft.beats === null ? 'ms' : 'beats'} onchange={(e) => (draft.beats = e.currentTarget.value === 'ms' ? null : 1)}>
            <option value="beats">Calée sur le tempo</option>
            <option value="ms">En millisecondes</option>
          </select>
        </label>
        {#if draft.beats === null}
          <label>Maintien (ms) <input type="number" min="0" step="50" bind:value={draft.holdMs} /></label>
          <label>Fondu (ms) <input type="number" min="0" step="50" bind:value={draft.fadeMs} /></label>
        {:else}
          <label>Fondu entre les pas
            <select bind:value={draft.beatFade}>
              <option value={0}>Aucun (coupe franche)</option>
              <option value={0.25}>¼ du pas</option>
              <option value={0.5}>½ du pas</option>
              <option value={1}>Tout le pas</option>
            </select>
          </label>
        {/if}
      </div>
      {#if draft.beats === null}
        <p class="hint">Durée d'un pas : {draft.holdMs + draft.fadeMs} ms{bpm ? ` (≈ ${bpm} BPM)` : ''}.</p>
      {:else}
        <div class="beats">
          <span class="hint">Temps par pas</span>
          {#each BEATS as b}<button class={{ sel: draft.beats === b }} onclick={() => (draft.beats = b)}>{beatLabel(b)}</button>{/each}
        </div>
        <p class="hint">
          Au tempo actuel ({dmx.bpm.toFixed(0)} BPM) : {Math.round((draft.beats * 60000) / dmx.bpm)} ms par pas{draft.steps.length > 1 && draft.mode === 'loop' ? `, tour complet en ${beatLabel(draft.beats * draft.steps.length)} temps` : ''}.
        </p>
      {/if}
      <ol class="steps">
        {#each draft.steps as id, i (i)}
          <li>
            <span class="num">{i + 1}</span>
            <span class="sname">{sceneName(id)}</span>
            <button onclick={() => moveStep(i, -1)} disabled={i === 0} title="Monter">↑</button>
            <button onclick={() => moveStep(i, 1)} disabled={i === draft.steps.length - 1} title="Descendre">↓</button>
            <button class="del" onclick={() => draft.steps.splice(i, 1)} title="Retirer">✕</button>
          </li>
        {/each}
      </ol>
      <div class="row">
        <select bind:value={addScene} disabled={dmx.scenes.length === 0}>
          <option value="">— Scène à ajouter —</option>
          {#each dmx.scenes as s}<option value={s.id}>{fullName(s)}</option>{/each}
        </select>
        <button onclick={() => addScene !== '' && draft.steps.push(addScene)} disabled={addScene === ''}>+ Pas</button>
        <button
          onclick={() => draft.steps.push(...scenesIn(current).map((s) => s.id))}
          disabled={scenesIn(current).length === 0}
          title="Ajoute les scènes du dossier courant"
        >
          + Scènes du dossier
        </button>
      </div>
      <div class="row">
        <button class="primary" onclick={save}>{draft.id === null ? 'Créer le chaser' : 'Enregistrer'}</button>
        {#if draft.id !== null || draft.steps.length}<button onclick={() => (draft = blank())}>Annuler</button>{/if}
      </div>
    </div>
    <CueListEditor {current} bind:editId={cueEdit} />
  </section>
</div>

{#snippet transport(target: Target)}
  {#if isOn(target)}
    <button class="stop" onclick={() => cmd({ t: 'targetPlay', target, on: false })} title="Arrêter (avec son fondu de sortie)">■ Arrêter</button>
  {:else}
    <button class="play" onclick={() => cmd({ t: 'targetPlay', target, on: true })} title={`Jouer maintenant, en plus de ce qui joue déjà${placed(target)}`}>▶ Jouer</button>
  {/if}
  <button
    class={['hold', { armed: isWaiting(target) }]}
    onclick={() => cmd({ t: 'targetArm', target, on: !isWaiting(target) })}
    title={isWaiting(target) ? "Retirer de l'attente" : `Mettre en attente : partira avec « Lancer », qui éteint le reste${placed(target)}`}><QueueIcon /> {isWaiting(target) ? 'En attente' : 'Attente'}</button>
{/snippet}

{#snippet moveSelect(kind: 'scene' | 'chaser' | 'cueList', id: number, folder: string)}
  <select class="mv" title="Déplacer vers…" value={folder} onchange={(e) => move(kind, id, e.currentTarget.value)}>
    <option value="">↦ Racine</option>
    {#each dmx.folders as f}<option value={f}>↦ {f}</option>{/each}
  </select>
{/snippet}

{#snippet content(path: string, level: number)}
  {#each subfolders(path) as f (f)}
    <div class="fnode" style:--lvl={level}>
      <div class={['frow', { cur: current === f }]}>
        <button class="fold" onclick={() => toggleFold(f)} title={collapsed.has(f) ? 'Déplier' : 'Replier'}>{collapsed.has(f) ? '▸' : '▾'}</button>
        <button class="folder" onclick={() => (current = f)}>📁 {leaf(f)} <span class="count">{count(f)}</span></button>
        {#if depth(f) < 2}<button class="mini" title="Nouveau sous-dossier" onclick={() => newFolder(f)}>+</button>{/if}
        <button class="mini" title="Renommer" onclick={() => renameFolder(f)}>✎</button>
        <button class="mini" title="Supprimer le dossier" onclick={() => deleteFolder(f)}>✕</button>
      </div>
      {#if !collapsed.has(f)}
        <div class="children">{@render content(f, level + 1)}</div>
      {/if}
    </div>
  {/each}
  {#each scenesIn(path) as s (s.id)}
    <div class={['item', { playing: playing.has(s.id) }]} style:--lvl={level}>
      <span class="ico" title={playing.has(s.id) ? 'Scène en cours' : 'Scène'}>{playing.has(s.id) ? '▶' : '▣'}</span>
      <div class="info">
        <span class="name">{s.name}</span>
        <span class="meta">{s.fixtures} fixtures · {s.channels} canaux{#if s.effects} · <em class="fxn">{s.effects} FX</em>{/if}</span>
      </div>
      {@render transport({ kind: 'scene', id: s.id })}
      <button onclick={() => cmd({ t: 'sceneLoad', id: s.id })} title="Mettre son contenu dans le Programmer pour le modifier ; « MàJ » l'enregistre ensuite">Modifier</button>
      <button onclick={() => update(s)} title={playing.has(s.id) ? 'Mettre à jour avec ce qui joue maintenant (programmer et effets)' : 'Remplacer par le programmer'}>MàJ</button>
      <button onclick={() => rename(s.id, s.name)} title="Renommer">✎</button>
      <button onclick={() => toLive('scene', s.id)} title="Affecter au premier playback libre">→ Live</button>
      {@render moveSelect('scene', s.id, s.folder)}
      <button class="del" onclick={() => removeScene(s)} title="Supprimer">✕</button>
    </div>
  {/each}
  {#each chasersIn(path) as c (c.id)}
    <div class={['item', { editing: draft.id === c.id }]} style:--lvl={level}>
      <span class="ico chaser" title="Chaser">↻</span>
      <div class="info">
        <span class="name">{c.name}</span>
        <span class="meta">{c.steps.length} pas · {MODE_LABEL[c.mode]} · {stepLabel(c)}</span>
      </div>
      {@render transport({ kind: 'chaser', id: c.id })}
      <button onclick={() => edit(c)}>Modifier</button>
      <button onclick={() => toLive('chaser', c.id)} title="Affecter au premier playback libre">→ Live</button>
      {@render moveSelect('chaser', c.id, c.folder)}
      <button class="del" onclick={() => removeChaser(c)} title="Supprimer">✕</button>
    </div>
  {/each}
  {#each cuelistsIn(path) as l (l.id)}
    <div class={['item', { editing: cueEdit === l.id }]} style:--lvl={level}>
      <span class="ico cue" title="Liste de cues">≣</span>
      <div class="info">
        <span class="name">{l.name}</span>
        <span class="meta">{l.cues.length} cues{l.tracking ? ' · suivi' : ''}{l.wrap ? ' · reboucle' : ''}</span>
      </div>
      {@render transport({ kind: 'cueList', id: l.id })}
      <button onclick={() => (cueEdit = l.id)}>Modifier</button>
      <button onclick={() => toLive('cueList', l.id)} title="Affecter au premier playback libre">→ Live</button>
      {@render moveSelect('cueList', l.id, l.folder)}
      <button class="del" onclick={() => removeCueList(l)} title="Supprimer">✕</button>
    </div>
  {/each}
  {#if level === 0 && dmx.folders.length === 0 && dmx.scenes.length === 0 && dmx.chasers.length === 0}
    <p class="empty">Aucune scène : réglez des fixtures dans le Programmer, puis « Enregistrer le programmer ».</p>
  {/if}
{/snippet}

<style>
  .beats {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .beats button {
    flex: 1;
    padding: 5px 0;
    font: 12px var(--mono);
  }
  .beats .sel {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
  }
  .scenes {
    flex: 1;
    display: grid;
    grid-template-columns: minmax(0, 1.4fr) minmax(320px, 1fr);
    gap: 16px;
    padding: 12px 14px;
    overflow-y: auto;
    align-items: start;
  }
  /* Écran moyen : la bibliothèque garde ses boutons sur une seule rangée. */
  @media (max-width: 1420px) and (min-width: 1100px) {
    .scenes {
      grid-template-columns: minmax(0, 1fr) 330px;
    }
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }
  h2 {
    font-size: 15px;
    margin: 0;
  }
  h3 {
    font-size: 13px;
    margin: 0;
    color: var(--muted);
  }
  .count {
    color: var(--muted);
    font-weight: 400;
    font-size: 12px;
  }
  .toolbar {
    display: flex;
    gap: 6px;
    align-items: center;
    flex-wrap: wrap;
  }
  .where {
    font-size: 12px;
    color: var(--muted);
  }
  .where strong {
    color: var(--accent);
  }
  .item.playing {
    box-shadow: inset 3px 0 var(--accent);
  }
  .item.playing .ico,
  .item.playing .name {
    color: var(--accent);
  }
  .hint,
  .empty {
    font-size: 12px;
    color: var(--muted);
    margin: 0;
  }
  .primary {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
    font-weight: 600;
  }
  .nodes {
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 6px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .folder {
    background: none;
    border: 1px solid transparent;
    text-align: left;
    padding: 4px 8px;
    font-weight: 600;
    flex: 1;
    min-width: 0;
  }
  .folder.root.cur,
  .frow.cur .folder {
    border-color: var(--accent);
    color: var(--accent);
  }
  .fnode {
    margin-left: calc(var(--lvl) * 18px);
  }
  .frow {
    display: flex;
    align-items: center;
    gap: 3px;
    border-radius: 6px;
  }
  .frow:hover {
    background: var(--panel);
  }
  .fold {
    background: none;
    border: none;
    width: 22px;
    padding: 4px 0;
    color: var(--muted);
  }
  .mini {
    padding: 2px 7px;
    font-size: 12px;
    opacity: 0.7;
  }
  .children {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 5px 8px;
    margin-left: calc(var(--lvl) * 18px + 22px);
    border-radius: 6px;
    background: var(--panel);
    flex-wrap: wrap;
  }
  .item.editing {
    box-shadow: inset 3px 0 var(--accent);
  }
  .item button {
    padding: 4px 8px;
    font-size: 12px;
  }
  .item .play {
    border-color: var(--ok);
    color: var(--ok);
    font-weight: 600;
  }
  .item .stop {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
    font-weight: 600;
  }
  .item .play,
  .item .stop {
    min-width: 74px;
  }
  .item .hold {
    min-width: 84px;
  }
  .item .hold.armed {
    background: #4aa8ff;
    border-color: #4aa8ff;
    color: #08131f;
  }
  .ico {
    color: var(--accent);
    width: 16px;
    text-align: center;
  }
  .ico.chaser {
    color: var(--ok);
  }
  .ico.cue {
    color: var(--accent);
  }
  .info {
    flex: 1;
    min-width: 120px;
    display: flex;
    flex-direction: column;
  }
  .name {
    font-weight: 600;
  }
  .meta {
    font-size: 11px;
    color: var(--muted);
  }
  .fxn {
    font-style: normal;
    color: var(--ok);
    font-weight: 600;
  }
  .mv {
    max-width: 130px;
    font-size: 12px;
    padding: 4px 6px;
  }
  .editor {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .grid input,
  .grid select {
    width: 100%;
    min-width: 0;
  }
  .grid label {
    min-width: 0;
  }
  .grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 12px;
    color: var(--muted);
  }
  .steps {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
    max-height: 300px;
    overflow-y: auto;
  }
  .steps li {
    display: flex;
    align-items: center;
    gap: 6px;
    background: var(--track);
    border-radius: 6px;
    padding: 4px 6px;
  }
  .steps button {
    padding: 3px 8px;
    font-size: 12px;
  }
  .num {
    font: 12px var(--mono);
    color: var(--accent);
    width: 2ch;
    text-align: right;
  }
  .sname {
    flex: 1;
  }
  .row {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  .row select {
    flex: 1;
    min-width: 140px;
  }
  @media (max-width: 1000px) {
    .scenes {
      grid-template-columns: 1fr;
    }
  }
</style>
