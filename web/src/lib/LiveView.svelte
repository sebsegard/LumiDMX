<script lang="ts">
  // Live : playbacks en pages de « lignes × colonnes ». Deux présentations :
  // - faders : bandes avec fader, GO, Flash, pas suivant ;
  // - boutons : grille de pads (GO ou Flash selon le réglage de chaque pad).
  // Mode « Éditer » : toucher un emplacement ouvre son affectation.
  // Le moteur mélange les playbacks (fondus, pas de chaser) ; la vue lit dmx.playbacks
  // (affectations), dmx.pb (niveau / pas / état courants, ~10 Hz) et dmx.live (disposition).
  // Commandes : `playbackLevel` (fader, via live), `playbackToggle` (GO), `playbackFlash`
  // (maintenu), `playbackNext`, `playbackAssign` (affectation et réglages ; null = inchangé),
  // Bouton « Attente » ou clic droit : `playbackArm` met en attente ; `playbackArmedGo` lance l'attente et éteint le reste.
  // `playbackReleaseAll`, `liveLayout`, `livePageName`, `groupMaster` (masters de groupe).
  import Fader from './Fader.svelte';
  import LaunchArmed from './LaunchArmed.svelte';
  import QueueIcon from './QueueIcon.svelte';
  import { dmx, cmd, live, type Playback, type PbState } from './dmx.svelte';
  import { PAGES, perPage, targetName, cueLabel, stepLabel } from './shows';
  import ChaserBeats from './ChaserBeats.svelte';

  // Page affichée, retenue quand on change d'onglet (et après rechargement).
  let page = $state(Math.max(0, Math.min(PAGES - 1, Number(localStorage.getItem('lumidmx.live.page')) || 0)));
  $effect(() => localStorage.setItem('lumidmx.live.page', String(page)));
  let editMode = $state(false);
  let editing = $state<number | null>(null);
  let showLayout = $state(false);
  let showGroups = $state(false);
  /** Nombre de masters de groupe baissés (repère sur le bouton). */
  let lowered = $derived(Object.keys(dmx.groupMasters).length);
  const gm = (id: number) => dmx.groupMasters[id] ?? 255;

  let n = $derived(perPage());
  let slots = $derived(Array.from({ length: n }, (_, i) => page * n + i));
  let bySlot = $derived(new Map(dmx.playbacks.map((p) => [p.slot, p])));
  let editingPb = $derived(editing === null ? undefined : bySlot.get(editing));

  function pageActive(p: number) {
    for (let s = p * n; s < (p + 1) * n; s++) if ((dmx.pb[s]?.level ?? 0) > 0) return true;
    return false;
  }
  function pageUsed(p: number) {
    return dmx.playbacks.some((pb) => pb.slot >= p * n && pb.slot < (p + 1) * n);
  }

  function setLayout(patch: Partial<{ rows: number; cols: number; faders: boolean }>) {
    const l = { ...dmx.live, ...patch };
    cmd({ t: 'liveLayout', rows: l.rows, cols: l.cols, faders: l.faders });
  }

  function assign(slot: number, value: string) {
    if (value === '') {
      cmd({ t: 'playbackAssign', slot, target: null, fade_in_ms: null, fade_out_ms: null, button: null });
      return;
    }
    const [kind, id] = value.split(':');
    cmd({ t: 'playbackAssign', slot, target: { kind, id: +id }, fade_in_ms: null, fade_out_ms: null, button: null });
  }
  // Modifie un réglage (fondus, type de bouton) sans changer la cible : target null = garder.
  function setting(slot: number, patch: Record<string, unknown>) {
    cmd({ t: 'playbackAssign', slot, target: null, fade_in_ms: null, fade_out_ms: null, button: null, ...patch });
  }
  function value(p: Playback | undefined) {
    return p ? `${p.target.kind}:${p.target.id}` : '';
  }
  const chaserOf = (p: Playback) => (p.target.kind === 'chaser' ? dmx.chasers.find((c) => c.id === p.target.id) : undefined);
  function steps(p: Playback) {
    return p.target.kind === 'chaser' ? (dmx.chasers.find((c) => c.id === p.target.id)?.steps.length ?? 0) : 0;
  }
  function flash(slot: number, on: boolean) {
    cmd({ t: 'playbackFlash', slot, on });
  }

  // ---- Mise en attente (clic droit), puis lancement groupé.
  const isArmed = (slot: number) => dmx.armed.includes(slot);

  const pageArmed = (p: number) => dmx.armed.some((s) => s >= p * n && s < (p + 1) * n);
  function arm(e: MouseEvent, slot: number, p: Playback | undefined) {
    e.preventDefault();
    // Appui long sur un écran tactile : il a déjà lancé le pad, on ne le met pas aussi en attente.
    if (!p || editMode || (e as PointerEvent).pointerType === 'touch') return;
    cmd({ t: 'playbackArm', slot, on: null });
  }

  // Pad (mode boutons) : action selon le réglage, ou édition.
  function padDown(e: PointerEvent, slot: number, p: Playback | undefined) {
    if (e.button !== 0) return; // clic droit : mise en attente (arm)
    if (editMode || !p) {
      editing = slot;
      return;
    }
    if (p.button === 'flash') {
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
      flash(slot, true);
    } else {
      cmd({ t: 'playbackToggle', slot });
    }
  }
  function padUp(slot: number, p: Playback | undefined) {
    if (!editMode && p?.button === 'flash') flash(slot, false);
  }
</script>

<div class="live">
  <div class="bar">
    <span class="lbl">Page</span>
    {#each Array.from({ length: PAGES }, (_, p) => p) as p}
      <button
        class={['pg', { on: p === page, active: pageActive(p), used: pageUsed(p), armed: pageArmed(p) }]}
        onclick={() => (page = p)}
        ondblclick={() => (editMode = true)}
        title={dmx.livePages[p] ? `Page ${p + 1} : ${dmx.livePages[p]}` : `Page ${p + 1} (double-clic : nommer)`}
      >{p + 1}{#if dmx.livePages[p]}<span class="pgname">{dmx.livePages[p]}</span>{/if}</button>
    {/each}
    <LaunchArmed />
    <span class="spacer"></span>
    <button class={{ sel: editMode }} onclick={() => ((editMode = !editMode), (editing = null))} title="Toucher un emplacement pour l'affecter">
      ✎ Éditer
    </button>
    <button class={{ sel: showGroups, warn: lowered > 0 }} onclick={() => (showGroups = !showGroups)} title="Masters de groupe">
      ◐ Groupes{lowered ? ` (${lowered} baissé${lowered > 1 ? 's' : ''})` : ''}
    </button>
    <button class={{ sel: showLayout }} onclick={() => (showLayout = !showLayout)}>▦ Disposition</button>
    <button onclick={() => cmd({ t: 'playbackReleaseAll' })} title="Remet tous les playbacks à zéro">Tout relâcher</button>
  </div>

  {#if editMode}
    <label class="rename">Nom de la page {page + 1}
      <input
        type="text"
        maxlength="40"
        placeholder="Sans nom"
        value={dmx.livePages[page] ?? ''}
        onchange={(e) => cmd({ t: 'livePageName', page, name: e.currentTarget.value })}
        onkeydown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
      />
    </label>
  {/if}

  {#if showLayout}
    <div class="layout">
      <label>Lignes
        <select value={dmx.live.rows} onchange={(e) => setLayout({ rows: +e.currentTarget.value })}>
          {#each [1, 2, 3, 4, 5, 6, 7, 8] as r}<option value={r}>{r}</option>{/each}
        </select>
      </label>
      <label>Colonnes
        <select value={dmx.live.cols} onchange={(e) => setLayout({ cols: +e.currentTarget.value })}>
          {#each [2, 3, 4, 5, 6, 7, 8, 10, 12, 16] as c}<option value={c}>{c}</option>{/each}
        </select>
      </label>
      <label class="check">
        <input type="checkbox" checked={dmx.live.faders} onchange={(e) => setLayout({ faders: e.currentTarget.checked })} />
        Afficher les faders
      </label>
      <span class="meta">{n} emplacements par page · {n * PAGES} au total</span>
      <p class="hint">
        Les emplacements sont numérotés dans l'ordre des pages : changer la disposition redistribue les playbacks entre
        les pages.
      </p>
    </div>
  {/if}

  {#if showGroups}
    <div class="groups">
      {#each dmx.groups as g (g.id)}
        <label class={['gm', { low: gm(g.id) < 255 }]}>
          <span class="gname" title={g.name}>{g.name}</span>
          <input
            type="range"
            min="0"
            max="255"
            value={gm(g.id)}
            oninput={(e) => live(`gm${g.id}`, { t: 'groupMaster', group: g.id, v: +e.currentTarget.value })}
          />
          <span class="gval">{Math.round((gm(g.id) / 255) * 100)}%</span>
          <button title="Remettre à 100 %" disabled={gm(g.id) === 255} onclick={() => cmd({ t: 'groupMaster', group: g.id, v: 255 })}>↺</button>
        </label>
      {:else}
        <p class="hint">Aucun groupe : créez-en dans l'onglet Programmer.</p>
      {/each}
      <p class="hint">
        Master de groupe : proportion de l'intensité des fixtures du groupe, appliquée à tout ce qui est joué (scènes,
        effets, programmer). Pilotable aussi en MIDI ou au clavier (onglet MIDI ⌨). Non enregistré dans le projet.
      </p>
    </div>
  {/if}

  {#if dmx.scenes.length === 0 && dmx.chasers.length === 0}
    <p class="hint">
      Aucune scène pour l'instant : réglez des fixtures dans le Programmer, cliquez « Nouvelle scène », puis
      affectez-la ici (« ✎ Éditer » puis toucher un emplacement) ou depuis l'onglet Scènes (« → Live »).
    </p>
  {/if}

  <div class="body">
    <div
      class={['grid', dmx.live.faders ? 'faders' : 'pads']}
      style:grid-template-columns="repeat({dmx.live.cols}, minmax({dmx.live.faders ? 92 : 70}px, 1fr))"
      style:grid-template-rows={dmx.live.faders ? undefined : `repeat(${dmx.live.rows}, minmax(96px, 1fr))`}
    >
      {#each slots as slot (slot)}
        {#if dmx.live.faders}
          {@render strip(slot, bySlot.get(slot), dmx.pb[slot])}
        {:else}
          {@render pad(slot, bySlot.get(slot), dmx.pb[slot])}
        {/if}
      {/each}
    </div>

    {#if editing !== null}
      <aside class="editor">
        <div class="ehead">
          <strong>Emplacement {editing + 1}</strong>
          <button onclick={() => (editing = null)}>✕</button>
        </div>
        <label>Contenu
          <select value={value(editingPb)} onchange={(e) => assign(editing!, e.currentTarget.value)}>
            <option value="">— vide —</option>
            {#if dmx.scenes.length}
              <optgroup label="Scènes">
                {#each dmx.scenes as s}<option value="scene:{s.id}">{s.folder ? `${s.folder} / ` : ''}{s.name}</option>{/each}
              </optgroup>
            {/if}
            {#if dmx.chasers.length}
              <optgroup label="Chasers">
                {#each dmx.chasers as c}<option value="chaser:{c.id}">{c.folder ? `${c.folder} / ` : ''}{c.name}</option>{/each}
              </optgroup>
            {/if}
            {#if dmx.cuelists.length}
              <optgroup label="Listes de cues">
                {#each dmx.cuelists as c}<option value="cueList:{c.id}">{c.folder ? `${c.folder} / ` : ''}{c.name}</option>{/each}
              </optgroup>
            {/if}
          </select>
        </label>
        {#if editingPb}
          <div class="seg">
            <span class="lbl">Bouton</span>
            <button class={{ sel: editingPb.button === 'toggle' }} onclick={() => setting(editing!, { button: 'toggle' })}>GO (bascule)</button>
            <button class={{ sel: editingPb.button === 'flash' }} onclick={() => setting(editing!, { button: 'flash' })}>Flash</button>
          </div>
          <label>Fondu d'entrée (ms)
            <input type="number" min="0" step="100" value={editingPb.fadeInMs} onchange={(e) => setting(editing!, { fade_in_ms: Math.max(0, +e.currentTarget.value) })} />
          </label>
          <label>Fondu de sortie (ms)
            <input type="number" min="0" step="100" value={editingPb.fadeOutMs} onchange={(e) => setting(editing!, { fade_out_ms: Math.max(0, +e.currentTarget.value) })} />
          </label>
        {/if}
        <p class="hint">Astuce : en mode « ✎ Éditer », touchez les emplacements les uns après les autres.</p>
      </aside>
    {/if}
  </div>
</div>

{#snippet flashBtn(slot: number)}
  <button
    class="flash"
    title="Allumé tant que le bouton est appuyé"
    onpointerdown={(e) => {
      if (e.button !== 0) return;
      e.currentTarget.setPointerCapture(e.pointerId);
      flash(slot, true);
    }}
    onpointerup={() => flash(slot, false)}
    onpointercancel={() => flash(slot, false)}>⚡ Flash</button>
{/snippet}

{#snippet armBtn(slot: number)}
  <button
    class={['hold', { armed: isArmed(slot) }]}
    title={isArmed(slot) ? "Retirer de l'attente" : 'Mettre en attente : rien ne change avant « Lancer »'}
    onclick={() => cmd({ t: 'playbackArm', slot, on: null })}><QueueIcon /> Attente</button>
{/snippet}

{#snippet pad(slot: number, p: Playback | undefined, st: PbState | undefined)}
  <div class={['cell', { flashing: st?.flash }]}>
  <button
    class={['pad', { empty: !p, on: st?.on || st?.flash, armed: isArmed(slot), editsel: editing === slot, editable: editMode }]}
    title={p && !editMode ? 'Clic droit : mettre en attente' : undefined}
    oncontextmenu={(e) => arm(e, slot, p)}
    onpointerdown={(e) => padDown(e, slot, p)}
    onpointerup={() => padUp(slot, p)}
    onpointercancel={() => padUp(slot, p)}
  >
    <span class="pnum">{slot + 1}{#if p?.button === 'flash'}<em> ⚡</em>{/if}{#if isArmed(slot)}<b class="wait">en attente</b>{/if}</span>
    {#if p}
      <span class="pname">{targetName(p.target)}</span>
      {#if p.target.kind === 'chaser'}<span class="pstep">pas {(st?.step ?? 0) + 1}/{steps(p)}{chaserOf(p) ? ` · ${stepLabel(chaserOf(p)!)}` : ''}</span>{/if}
      {#if p.target.kind === 'cueList'}<span class="pstep">{cueLabel(p.target, st?.step, !!st?.on)}</span>{/if}
      <span class="plevel" style:width="{(st?.level ?? 0) * 100}%"></span>
    {:else}
      <span class="pname dim">{editMode ? '+ affecter' : ''}</span>
    {/if}
  </button>
  {#if p && !editMode}
    <div class="minis">
      <!-- Pad réglé sur Flash : le petit bouton propose l'autre action, le GO. -->
      {#if p.button === 'flash'}
        <button class={{ sel: st?.on && !st?.flash }} title="Allume ou éteint" onclick={() => cmd({ t: 'playbackToggle', slot })}>▶ GO</button>
      {:else}
        {@render flashBtn(slot)}
      {/if}
      {@render armBtn(slot)}
    </div>
    {#if st?.on && chaserOf(p)}<ChaserBeats chaser={chaserOf(p)!} small />{/if}
  {/if}
  </div>
{/snippet}

{#snippet strip(slot: number, p: Playback | undefined, st: PbState | undefined)}
  <div role="group" oncontextmenu={(e) => arm(e, slot, p)} class={['strip', { empty: !p, on: st?.on, armed: isArmed(slot), flashing: st?.flash, editsel: editing === slot }]}>
    <div class="top">
      <span class="num">{slot + 1}{#if isArmed(slot)}<b class="wait">en attente</b>{/if}</span>
      <button class="cfg" title="Affectation et réglages" onclick={() => (editing = editing === slot ? null : slot)}>⚙</button>
    </div>
    <div class="title" title={p ? targetName(p.target) : 'vide'}>
      {#if p}
        <span class="kind">{p.target.kind === 'chaser' ? 'Chaser' : p.target.kind === 'cueList' ? 'Cues' : 'Scène'}</span>
        {targetName(p.target)}
      {:else}
        <span class="kind">vide</span>
      {/if}
    </div>
    {#if p}
      <div class="fader">
        <Fader
          value={Math.round((st?.level ?? 0) * 255)}
          label={`${Math.round((st?.level ?? 0) * 100)}%`}
          onchange={(v) => live(`pb${slot}`, { t: 'playbackLevel', slot, v: v / 255 })}
        />
      </div>
      {#if p.target.kind === 'chaser'}
        <div class="step">
          pas {(st?.step ?? 0) + 1}/{steps(p)}
          <button class="next" onclick={() => cmd({ t: 'playbackNext', slot })} title="Pas suivant">▶▶</button>
        </div>
        {#if chaserOf(p)}<ChaserBeats chaser={chaserOf(p)!} small />{/if}
      {/if}
      {#if p.target.kind === 'cueList'}
        <div class="step">
          <button class="next" onclick={() => cmd({ t: 'cueBack', slot })} title="Cue précédente" disabled={!st?.on}>◀</button>
          <span class="cue">{cueLabel(p.target, st?.step, !!st?.on)}</span>
        </div>
      {/if}
      <button class="go" onclick={() => cmd({ t: 'playbackToggle', slot })}>GO</button>
      {@render flashBtn(slot)}
      {@render armBtn(slot)}
    {:else}
      <div class="placeholder"><button onclick={() => (editing = slot)}>Affecter…</button></div>
    {/if}
  </div>
{/snippet}

<style>
  .live {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 14px;
    min-height: 0;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-wrap: wrap;
  }
  .lbl {
    font-size: 12px;
    color: var(--muted);
    margin-right: 4px;
  }
  label.rename {
    flex-direction: row;
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    color: var(--muted);
  }
  .rename input {
    width: 260px;
  }
  .pgname {
    margin-left: 6px;
    max-width: 130px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pg {
    display: inline-flex;
    justify-content: center;
    min-width: 36px;
    padding: 6px 9px;
    position: relative;
  }
  .pg.used {
    color: var(--text);
  }
  .pg:not(.used) {
    color: var(--muted);
  }
  .pg.on {
    border-color: var(--accent);
    color: var(--accent);
  }
  .pg.active::after {
    content: '';
    position: absolute;
    top: 3px;
    right: 3px;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--ok);
  }
  .pg.armed {
    box-shadow: inset 0 -3px 0 #4aa8ff;
  }
  .wait {
    margin-left: 6px;
    padding: 1px 5px;
    border-radius: 4px;
    background: #4aa8ff;
    color: #08131f;
    font-size: 10px;
  }
  .spacer {
    flex: 1;
  }
  .sel {
    background: var(--accent) !important;
    border-color: var(--accent) !important;
    color: #111 !important;
  }
  .warn:not(.sel) {
    border-color: #d9a227;
    color: #f0c75e;
  }
  .groups {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
    gap: 6px 16px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 10px 12px;
  }
  .groups .hint {
    grid-column: 1 / -1;
  }
  label.gm {
    flex-direction: row;
    align-items: center;
    gap: 8px;
  }
  .gm .gname {
    width: 90px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text, #ddd);
  }
  .gm input {
    flex: 1;
    min-width: 80px;
  }
  .gm .gval {
    width: 38px;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .gm.low .gval {
    color: #f0c75e;
  }
  .gm button {
    padding: 2px 7px;
  }
  .layout {
    display: flex;
    align-items: end;
    gap: 14px;
    flex-wrap: wrap;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 10px 12px;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 12px;
    color: var(--muted);
  }
  label.check {
    flex-direction: row;
    align-items: center;
    gap: 6px;
    color: var(--text);
  }
  .meta {
    font: 12px var(--mono);
    color: var(--muted);
  }
  .hint {
    font-size: 12px;
    color: var(--muted);
    margin: 0;
    flex-basis: 100%;
  }
  .body {
    flex: 1;
    display: flex;
    gap: 10px;
    min-height: 0;
  }
  .grid {
    flex: 1;
    display: grid;
    gap: 8px;
    min-height: 0;
    overflow: auto;
  }
  /* --- Pads --- */
  .cell {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
    min-height: 0;
  }
  .cell .pad {
    flex: 1;
  }
  .minis {
    display: flex;
    gap: 3px;
  }
  .minis button {
    flex: 1;
    min-width: 0;
    padding: 6px 2px;
    font-size: 11px;
    white-space: nowrap;
    overflow: hidden;
  }
  .hold.armed {
    background: #4aa8ff;
    border-color: #4aa8ff;
    color: #08131f;
  }
  .pad {
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    justify-content: space-between;
    gap: 2px;
    padding: 8px;
    min-height: 60px;
    border-radius: 10px;
    text-align: left;
    overflow: hidden;
    user-select: none;
    touch-action: none;
  }
  .pad.empty {
    border-style: dashed;
    opacity: 0.55;
  }
  .pad.on {
    background: #3a2a10;
    border-color: var(--accent);
    box-shadow: 0 0 14px #f5a62355;
  }
  .pad.armed,
  .strip.armed {
    outline: 2px dashed #4aa8ff;
    outline-offset: -2px;
  }
  .pad.editable {
    outline: 1px dashed var(--muted);
  }
  .pad.editsel,
  .strip.editsel {
    outline: 2px solid var(--accent);
  }
  .pnum {
    font: 600 11px var(--mono);
    color: var(--muted);
  }
  .pnum em {
    font-style: normal;
    color: var(--accent);
  }
  .pname {
    font-weight: 700;
    font-size: 13px;
    line-height: 1.15;
    overflow: hidden;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
  }
  .pname.dim {
    color: var(--muted);
    font-weight: 400;
  }
  .pstep {
    font: 11px var(--mono);
    color: var(--accent);
  }
  .plevel {
    position: absolute;
    left: 0;
    bottom: 0;
    height: 4px;
    background: var(--accent);
  }
  /* --- Bandes avec fader --- */
  .strip {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 8px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-height: 330px;
    min-width: 0;
  }
  .strip.on {
    border-color: var(--accent);
  }
  .strip.flashing {
    border-color: #fff;
  }
  .strip.empty {
    opacity: 0.6;
  }
  .top {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .num {
    font: 600 12px var(--mono);
    color: var(--muted);
  }
  .cfg {
    padding: 2px 7px;
    font-size: 13px;
  }
  .title {
    font-size: 13px;
    font-weight: 600;
    min-height: 34px;
    overflow: hidden;
  }
  .kind {
    display: block;
    font-size: 10px;
    font-weight: 500;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--muted);
  }
  .fader {
    flex: 1;
    min-height: 140px;
  }
  .step {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font: 11px var(--mono);
    color: var(--accent);
  }
  .next {
    padding: 3px 7px;
    font-size: 11px;
  }
  .go {
    font-weight: 700;
    padding: 10px 0;
  }
  .strip.on .go {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
  }
  .flash {
    padding: 10px 0;
    user-select: none;
    touch-action: none;
  }
  .flashing .flash {
    background: #fff;
    color: #111;
  }
  .placeholder {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  /* --- Panneau d'affectation --- */
  .editor {
    width: 260px;
    flex: none;
    background: var(--panel);
    border: 1px solid var(--accent);
    border-radius: 10px;
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    align-self: flex-start;
  }
  .ehead {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .ehead button {
    padding: 3px 8px;
  }
  .editor select,
  .editor input {
    width: 100%;
  }
  .seg {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    align-items: center;
  }
  .seg .lbl {
    flex-basis: 100%;
  }
  .seg button {
    flex: 1;
    font-size: 12px;
    padding: 6px 4px;
  }
  @media (max-width: 800px) {
    .body {
      flex-direction: column;
    }
    .editor {
      width: auto;
      align-self: stretch;
    }
  }
</style>
