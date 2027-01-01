<script lang="ts">
  // Onglet 3D : visualiseur et éditeur de plateau (salle, décor, position des projecteurs).
  // Le rendu Three.js est encapsulé dans viz/Stage3D (chargé à la demande par App).
  // Données : dmx.stage (plateau, partagé et enregistré dans le projet), dmx.patch
  // (fixtures et leurs canaux) et les trames DMX temps réel (wantFrames → `frame`),
  // lues par Stage3D à chaque image pour animer faisceaux, couleurs et mouvements.
  // Une seule commande : `stageSet` (plateau complet), regroupée 250 ms après la dernière
  // modification. Copie locale `stage` éditée directement pour un rendu immédiat.
  // Réglages d'affichage (qualité, vue, lux, zones) : locaux au poste (viz/settings).
  import { onMount } from 'svelte';
  import { dmx, cmd, wantFrames, fmtAddr, type Stage, type StageObject, type FixturePlace, type Vec3 } from './dmx.svelte';
  import { Stage3D, type Sel, type ViewPreset } from './viz/Stage3D';
  import { CATALOG } from './viz/objects';
  import ShapeImport from './ShapeImport.svelte';
  import { openViz } from './platform';
  import { removeShape } from './api';
  import { defaultStage } from './viz/defaultStage';
  import { fixtureInfo } from './viz/fixtureState';
  import { loadViewSettings, saveViewSettings, VIEWS, QUALITIES } from './viz/settings';
  import LuxOverlay from './viz/LuxOverlay.svelte';
  import ZoneLegend from './viz/ZoneLegend.svelte';
  import RecordButton from './viz/RecordButton.svelte';

  let host: HTMLDivElement;
  let s3d: Stage3D | null = null;
  const clone = <T,>(v: T): T => JSON.parse(JSON.stringify(v));
  let stage = $state<Stage>(clone(dmx.stage));
  let sel = $state<Sel | null>(null);
  let mode = $state<'translate' | 'rotate'>('translate');
  let snap = $state(true);
  let view = $state(loadViewSettings());
  let addKind = $state('deck');
  let lux = $state(false);
  let zones = $state(false);
  let zoneLegend = $state<{ id: number; name: string; color: string }[]>([]);
  let s3dRef = $state.raw<Stage3D | null>(null);
  /** Mode « live » : la vue seule, sans panneaux d'édition (mémorisé sur ce poste). */
  let liveView = $state(localStorage.getItem('lumidmx.stage.live') === '1');
  $effect(() => {
    localStorage.setItem('lumidmx.stage.live', liveView ? '1' : '0');
    s3dRef?.setLive(liveView);
    if (liveView) sel = null;
  });
  // Jusqu'à cet instant, l'écho du moteur est ignoré (évite un retour en arrière pendant un glissé).
  let localUntil = 0;
  let sendTimer: ReturnType<typeof setTimeout> | undefined;

  onMount(() => {
    s3d = new Stage3D(host, true);
    s3d.settings = { ...s3d.settings, ...view, haze: stage.haze };
    s3d.setPatch(dmx.patch);
    s3d.setStage(clone(stage));
    s3d.setView('face');
    s3d.onSelect = (s) => (sel = s);
    s3d.onZones = (l) => (zoneLegend = l);
    s3dRef = s3d;
    s3d.onTransform = (s, pos, rot) => {
      const item = s.type === 'object' ? stage.objects.find((o) => o.id === s.id) : stage.fixtures.find((f) => f.fixture === s.id);
      if (item) {
        item.pos = pos;
        if (rot) item.rot = rot;
        changed();
      }
    };
    const unsub = wantFrames();
    return () => {
      unsub();
      clearTimeout(sendTimer);
      s3d?.dispose();
      s3d = null;
    };
  });

  // Plateau reçu du moteur (autre fenêtre, ouverture de projet…) ; ignoré juste après une modification locale.
  $effect(() => {
    const st = dmx.stage;
    if (performance.now() < localUntil) return;
    stage = clone(st);
    s3d?.setStage(clone(st));
    if (s3d) s3d.settings.haze = st.haze;
  });
  $effect(() => {
    s3d?.setPatch(dmx.patch);
  });
  $effect(() => {
    s3d?.setGizmo(mode, snap);
  });
  $effect(() => {
    if (s3d) Object.assign(s3d.settings, view);
    saveViewSettings(view);
  });
  $effect(() => {
    if (!s3d) return;
    s3d.settings.lux = lux;
    if (lux) select(null); // en vue lux, le clic sert aux relevés
  });
  $effect(() => {
    s3d?.setZones(zones);
  });

  /** Modification locale : rendu immédiat, envoi au moteur regroupé. */
  function changed() {
    localUntil = performance.now() + 800;
    const snapshot = $state.snapshot(stage) as Stage;
    s3d?.setStage(clone(snapshot));
    if (s3d) s3d.settings.haze = snapshot.haze;
    clearTimeout(sendTimer);
    sendTimer = setTimeout(() => cmd({ t: 'stageSet', stage: $state.snapshot(stage) }), 250);
  }

  function select(s: Sel | null) {
    sel = s;
    s3d?.select(s);
  }

  let selObject = $derived(sel?.type === 'object' ? stage.objects.find((o) => o.id === sel!.id) : undefined);
  let selFixture = $derived(sel?.type === 'fixture' ? stage.fixtures.find((f) => f.fixture === sel!.id) : undefined);
  let f = $derived(selFixture ? dmx.patch.find((p) => p.id === selFixture!.fixture) : undefined);
  let info = $derived(f ? fixtureInfo(f) : null);
  let placed = $derived(new Set(stage.fixtures.map((f) => f.fixture)));
  let patchById = $derived(new Map(dmx.patch.map((f) => [f.id, f])));
  // Types proposés : intégrés, puis formes de l'utilisateur.
  let catalog = $derived([...CATALOG, ...dmx.shapes.map((s) => ({ ...s, color: s.color ?? '#8a8f99', hint: undefined as string | undefined }))]);
  let groups = $derived([...new Set(catalog.map((c) => c.group))]);
  let addShape = $derived(dmx.shapes.find((s) => s.kind === addKind));
  const catalogItem = (k: string) => catalog.find((c) => c.kind === k);

  async function deleteShape() {
    if (!addShape) return;
    const n = stage.objects.filter((o) => o.kind === addKind).length;
    const used = n ? ` ${n} élément(s) de ce plateau l'utilisent et deviendront des boîtes.` : '';
    if (!confirm(`Supprimer définitivement la forme « ${addShape.label} » de ce PC ?${used} Les autres projets qui l'utilisent sont aussi concernés.`)) return;
    try {
      await removeShape(addKind);
      addKind = 'deck';
    } catch (e) {
      alert((e as Error).message);
    }
  }

  const stageTop = () => stage.objects.find((o) => o.kind === 'deck')?.size[1] ?? 1;
  const stageZ = () => {
    const d = stage.objects.find((o) => o.kind === 'deck');
    return d ? d.pos[2] : -stage.room[1] / 2 + 2;
  };

  function addObject() {
    const c = catalogItem(addKind);
    if (!c) return;
    const id = Math.max(stage.nextId, ...stage.objects.map((o) => o.id), 0) + 1;
    stage.nextId = id;
    const onStage = ['drums', 'amp', 'bassamp', 'keyboard', 'mic', 'guitar', 'monitor', 'person', 'choir', 'violin', 'cello', 'flute', 'clarinet', 'trumpet', 'mallets', 'bassdrum', 'timpani'].includes(c.kind) || ['Instruments', 'Public et musiciens', 'Son'].includes(addShape?.group ?? '');
    const y = onStage ? stageTop() : c.kind === 'truss' ? 4.5 : 0;
    const z = onStage ? stageZ() : 0;
    // Micro et retour : tournés vers le musicien, qui fait face au public (+z).
    const ry = ['mic', 'monitor'].includes(c.kind) ? 180 : 0;
    stage.objects.push({ id, kind: c.kind, name: c.label, pos: [0, y, z], rot: [0, ry, 0], size: [...c.size] as Vec3 });
    changed();
    setTimeout(() => select({ type: 'object', id }));
  }

  function placeFixture(id: number) {
    const truss = stage.objects.find((o) => o.kind === 'truss');
    const y = truss ? truss.pos[1] - 0.02 : 4;
    const z = truss ? truss.pos[2] : stageZ() + 2;
    const n = stage.fixtures.length;
    stage.fixtures.push({ fixture: id, pos: [((n % 7) - 3) * 0.8, y, z], rot: [180, 0, 0] });
    changed();
    setTimeout(() => select({ type: 'fixture', id }));
  }

  function placeAll() {
    for (const f of dmx.patch) if (!placed.has(f.id)) placeFixture(f.id);
  }

  function removeSelected() {
    if (!sel) return;
    if (sel.type === 'object') stage.objects = stage.objects.filter((o) => o.id !== sel!.id);
    else stage.fixtures = stage.fixtures.filter((f) => f.fixture !== sel!.id);
    select(null);
    changed();
  }

  function duplicate() {
    if (selObject) {
      const id = Math.max(stage.nextId, ...stage.objects.map((o) => o.id)) + 1;
      stage.nextId = id;
      const o: StageObject = { ...clone($state.snapshot(selObject) as StageObject), id };
      o.pos = [o.pos[0] + 0.5, o.pos[1], o.pos[2]];
      stage.objects.push(o);
      changed();
      setTimeout(() => select({ type: 'object', id }));
    }
  }

  /** Vise la zone des musiciens (1,3 m en retrait du nez de scène), à hauteur de visage. */
  function aimAtStage(f: FixturePlace) {
    const d = stage.objects.find((o) => o.kind === 'deck');
    const z = d ? d.pos[2] + d.size[2] / 2 - 1.3 : stageZ();
    f.rot = Stage3D.aim(f.pos, [f.pos[0] * 0.45, stageTop() + 1.5, z]);
    changed();
  }

  function resetDefault() {
    const has = stage.objects.length || stage.fixtures.length;
    if (has && !confirm('Remplacer le plateau actuel par le plateau de départ (scène 6 × 4 m, ponts, public) ?')) return;
    const room = stage.room;
    stage = defaultStage(dmx.patch, { room, stage: [6, 4, 1] });
    select(null);
    changed();
  }

  function setVec(target: { pos: Vec3; rot: Vec3; size?: Vec3 }, key: 'pos' | 'rot' | 'size', i: number, v: number) {
    if (!Number.isFinite(v)) return;
    const arr = [...target[key]!] as Vec3;
    arr[i] = key === 'size' ? Math.max(0.01, v) : v;
    target[key] = arr;
    changed();
  }



  function setViewPreset(v: ViewPreset) {
    s3d?.setView(v);
  }

  const kindLabel = (k: string) => catalogItem(k)?.label ?? k;
  const typeLabel: Record<string, string> = { spot: 'lyre spot', wash: 'lyre wash', par: 'PAR', dimmer: 'trad.', bar: 'barre', blinder: 'blinder' };
  const fxInfo = (id: number) => {
    const f = patchById.get(id);
    return f ? fixtureInfo(f) : null;
  };
</script>

<div class={['stage3d', { live: liveView }]}>
  {#if !liveView}
  <aside class="left">
    <section>
      <h3>Plateau</h3>
      <button class="primary wide" onclick={resetDefault}>Plateau de départ</button>
      <p class="hint">Scène 6 × 4 m dans la salle, ponts de face et de contre, public, instruments, projecteurs accrochés.</p>
    </section>
    <section>
      <h3>Ajouter un élément</h3>
      <select bind:value={addKind}>
        {#each groups as g}
          <optgroup label={g}>
            {#each catalog.filter((c) => c.group === g) as c}<option value={c.kind}>{c.label}</option>{/each}
          </optgroup>
        {/each}
      </select>
      <button class="wide" onclick={addObject}>+ Ajouter</button>
      {#if addShape}<button class="wide" onclick={deleteShape}>Supprimer cette forme…</button>{/if}
      <ShapeImport {groups} taken={(l) => dmx.shapes.some((s) => s.label.toLowerCase() === l.trim().toLowerCase())} ondone={(k) => (addKind = k)} />
    </section>
    <section class="list">
      <h3>Projecteurs <span class="count">{stage.fixtures.length}/{dmx.patch.length}</span></h3>
      {#if dmx.patch.some((f) => !placed.has(f.id))}
        <button class="wide" onclick={placeAll}>Placer tous les projecteurs</button>
      {/if}
      <ul>
        {#each dmx.patch as f (f.id)}
          <li class={{ on: sel?.type === 'fixture' && sel.id === f.id }}>
            {#if placed.has(f.id)}
              <button class="item" onclick={() => select({ type: 'fixture', id: f.id })}>
                {f.name} <small>{typeLabel[fxInfo(f.id)?.type ?? 'par']}</small>
              </button>
            {:else}
              <span class="item dim">{f.name}</span>
              <button class="mini" onclick={() => placeFixture(f.id)}>Placer</button>
            {/if}
          </li>
        {/each}
      </ul>
    </section>
    <section class="list">
      <h3>Éléments <span class="count">{stage.objects.length}</span></h3>
      <ul>
        {#each stage.objects as o (o.id)}
          <li class={{ on: sel?.type === 'object' && sel.id === o.id }}>
            <button class="item" onclick={() => select({ type: 'object', id: o.id })}>{o.name || kindLabel(o.kind)}</button>
          </li>
        {/each}
      </ul>
    </section>
  </aside>
  {/if}

  <div class="viewport">
    <div class="canvas" bind:this={host}></div>
    {#if lux}<LuxOverlay s3d={s3dRef} />{/if}
    {#if zones}<ZoneLegend legend={zoneLegend} s3d={s3dRef} />{/if}
    <div class="toolbar">
      <span class="modes">
        <button class={{ sel: !liveView }} onclick={() => (liveView = false)} title="Placer le décor et les projecteurs (panneaux latéraux)">✎ Édition</button>
        <button class={{ sel: liveView }} onclick={() => (liveView = true)} title="Vue seule, plein cadre, pour suivre le spectacle">▶ Live</button>
      </span>
      <span class="sep"></span>
      {#each VIEWS as [v, label]}<button onclick={() => setViewPreset(v)}>{label}</button>{/each}
      <span class="sep"></span>
      {#if !liveView}
        <button class={{ sel: mode === 'translate' }} onclick={() => (mode = 'translate')} title="Déplacer l'élément sélectionné">✥ Déplacer</button>
        <button class={{ sel: mode === 'rotate' }} onclick={() => (mode = 'rotate')} title="Tourner l'élément sélectionné">⟳ Tourner</button>
        <button class={{ sel: snap }} onclick={() => (snap = !snap)} title="Pas de 5 cm et de 15°">Magnétisme</button>
        <span class="sep"></span>
      {/if}
      <button class={{ sel: view.workLight }} onclick={() => (view.workLight = !view.workLight)} title="Éclairage de salle pour placer les éléments">💡 Service</button>
      <button class={{ sel: lux }} onclick={() => (lux = !lux)} title="Éclairement en lux (fausses couleurs) et relevés au clic">◑ Lux</button>
      <button class={{ sel: zones }} onclick={() => (zones = !zones)} title="Contour des zones d'intervention des lyres (Programmer → Position → zone)">⌖ Zones</button>
      <button onclick={openViz} title="Ouvrir le visualiseur dans une fenêtre (2e écran)">⧉ Fenêtre</button>
      <RecordButton s3d={s3dRef} />
    </div>
    {#if !liveView && dmx.patch.length && !stage.fixtures.length && !stage.objects.length}
      <div class="empty">
        <p>Plateau vide.</p>
        <button class="primary" onclick={resetDefault}>Créer le plateau de départ</button>
      </div>
    {/if}
  </div>

  {#if !liveView}
  <aside class="right">
    {#if selObject}
      <section>
        <h3>{kindLabel(selObject.kind)}</h3>
        <label>Nom <input value={selObject.name} onchange={(e) => ((selObject!.name = e.currentTarget.value), changed())} /></label>
        {@render vec('Position (m)', selObject, 'pos', ['x', 'hauteur', 'z'], 0.05)}
        {@render vec('Rotation (°)', selObject, 'rot', ['x', 'y', 'z'], 5)}
        {@render vec('Dimensions (m)', selObject, 'size', ['largeur', 'hauteur', 'prof.'], 0.05)}
        {#if catalogItem(selObject.kind)?.hint}<p class="hint">{catalogItem(selObject.kind)?.hint}</p>{/if}
        {#if !dmx.shapes.find((s) => s.kind === selObject!.kind)?.model}
        <label>Couleur
          <input type="color" value={selObject.color ?? catalogItem(selObject.kind)?.color ?? '#555555'} onchange={(e) => ((selObject!.color = e.currentTarget.value), changed())} />
        </label>
        {/if}
        <div class="row">
          <button onclick={duplicate}>Dupliquer</button>
          <button class="danger" onclick={removeSelected}>Supprimer</button>
        </div>
      </section>
    {:else if selFixture}
      <section>
        <h3>{f?.name}</h3>
        <p class="hint">{f?.manufacturer} {f?.model} · adresse {f ? fmtAddr(f) : ''} · {typeLabel[info?.type ?? 'par']}</p>
        {@render vec('Position (m)', selFixture, 'pos', ['x', 'hauteur', 'z'], 0.05)}
        {@render vec('Orientation (°)', selFixture, 'rot', ['x', 'y', 'z'], 5)}
        <p class="hint">Sans rotation, le faisceau part vers le haut (projecteur posé). 180° en x : accroché tête en bas.</p>
        <div class="row">
          <button onclick={() => ((selFixture!.rot = [180, 0, 0]), changed())}>Accroché</button>
          <button onclick={() => ((selFixture!.rot = [0, 0, 0]), changed())}>Posé</button>
          <button onclick={() => aimAtStage(selFixture!)}>Viser la scène</button>
        </div>
        <div class="row2">
          <label>Faisceau (°)
            <input type="number" min="1" max="120" step="1" placeholder={String(info?.defBeam ?? '')} value={selFixture.beam ?? ''}
              onchange={(e) => ((selFixture!.beam = e.currentTarget.value ? +e.currentTarget.value : undefined), changed())} />
          </label>
          <label>Flux (lm)
            <input type="number" min="10" step="100" placeholder={String(info?.defLumens ?? '')} value={selFixture.lumens ?? ''}
              onchange={(e) => ((selFixture!.lumens = e.currentTarget.value ? +e.currentTarget.value : undefined), changed())} />
          </label>
        </div>
        <p class="hint">Vide : valeur type ({info?.defBeam}°, {info?.defLumens} lm). Reportez celles de la notice pour un rendu fidèle.</p>
        <div class="row"><button class="danger" onclick={removeSelected}>Retirer du plateau</button></div>
      </section>
    {:else}
      <section>
        <h3>Sélection</h3>
        <p class="hint">Cliquez un élément ou un projecteur dans la vue (ou dans les listes) pour le déplacer, le tourner et régler ses propriétés.</p>
      </section>
    {/if}

    <section>
      <h3>Salle</h3>
      <div class="row3">
        <label>Largeur <input type="number" min="2" step="0.5" value={stage.room[0]} onchange={(e) => ((stage.room = [+e.currentTarget.value, stage.room[1], stage.room[2]]), changed())} /></label>
        <label>Long. <input type="number" min="2" step="0.5" value={stage.room[1]} onchange={(e) => ((stage.room = [stage.room[0], +e.currentTarget.value, stage.room[2]]), changed())} /></label>
        <label>Haut. <input type="number" min="2" step="0.5" value={stage.room[2]} onchange={(e) => ((stage.room = [stage.room[0], stage.room[1], +e.currentTarget.value]), changed())} /></label>
      </div>
      <label>Fumée <span class="v">{Math.round(stage.haze * 100)}%</span>
        <input type="range" min="0" max="1" step="0.01" value={stage.haze} oninput={(e) => ((stage.haze = +e.currentTarget.value), changed())} />
      </label>
      <label>Exposition <span class="v">{view.exposure.toFixed(2)}</span>
        <input type="range" min="-2" max="2" step="0.05" value={Math.log2(view.exposure)} oninput={(e) => (view.exposure = 2 ** +e.currentTarget.value)} />
      </label>
      <label>Halo <span class="v">{Math.round(view.bloom * 100)}%</span>
        <input type="range" min="0" max="1.5" step="0.05" bind:value={view.bloom} />
      </label>
      <label class="check"><input type="checkbox" bind:checked={view.shadows} /> Ombres portées</label>
      <label>Qualité (ce poste)
        <select bind:value={view.quality}>{#each QUALITIES as [q, l]}<option value={q}>{l}</option>{/each}</select>
      </label>
    </section>
  </aside>
  {/if}
</div>

{#snippet vec(title: string, target: any, key: 'pos' | 'rot' | 'size', labels: string[], step: number)}
  <div class="vec">
    <span class="vt">{title}</span>
    <div class="row3">
      {#each labels as l, i}
        <label>{l}<input type="number" {step} value={target[key][i]} onchange={(e) => setVec(target, key, i, +e.currentTarget.value)} /></label>
      {/each}
    </div>
  </div>
{/snippet}

<style>
  .stage3d {
    flex: 1;
    display: grid;
    grid-template-columns: 230px 1fr 250px;
    min-height: 0;
    gap: 0;
  }
  .stage3d.live {
    grid-template-columns: 1fr !important;
  }
  .modes {
    display: flex;
    gap: 2px;
  }
  aside {
    overflow-y: auto;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    background: var(--panel);
    min-height: 0;
  }
  .left {
    border-right: 1px solid var(--line);
  }
  .right {
    border-left: 1px solid var(--line);
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  h3 {
    margin: 0;
    font-size: 13px;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--muted);
    display: flex;
    justify-content: space-between;
  }
  .count {
    font-weight: 400;
  }
  .hint {
    font-size: 12px;
    color: var(--muted);
    margin: 0;
  }
  .wide {
    width: 100%;
  }
  .list ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .list li {
    display: flex;
    align-items: center;
    gap: 4px;
    border-radius: 6px;
  }
  .list li.on {
    background: color-mix(in srgb, var(--accent) 25%, transparent);
  }
  .item {
    flex: 1;
    text-align: left;
    background: transparent;
    border-color: transparent;
    padding: 4px 6px;
    font-size: 13px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .item small {
    color: var(--muted);
  }
  .item.dim {
    color: var(--muted);
  }
  .mini {
    padding: 2px 8px;
    font-size: 12px;
  }
  .viewport {
    position: relative;
    min-width: 0;
    min-height: 0;
  }
  .canvas {
    position: absolute;
    inset: 0;
  }
  .zone-legend {
    position: absolute;
    left: 8px;
    bottom: 8px;
    right: 8px;
    display: flex;
    flex-wrap: wrap;
    gap: 4px 12px;
    padding: 6px 10px;
    border-radius: 6px;
    background: rgb(0 0 0 / 0.55);
    font-size: 12px;
    pointer-events: none;
  }
  .zone-legend i {
    display: inline-block;
    width: 10px;
    height: 10px;
    border-radius: 2px;
    margin-right: 5px;
    vertical-align: -1px;
  }
  .toolbar {
    position: absolute;
    top: 8px;
    left: 8px;
    right: 8px;
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    pointer-events: none;
  }
  .toolbar button {
    pointer-events: auto;
    padding: 4px 9px;
    font-size: 12px;
    background: #16161bcc;
    backdrop-filter: blur(4px);
  }
  .toolbar .sep {
    width: 8px;
  }
  .sel {
    background: var(--accent) !important;
    border-color: var(--accent) !important;
    color: #111 !important;
  }
  .empty {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    pointer-events: none;
    color: var(--muted);
  }
  .empty button {
    pointer-events: auto;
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
  }
  label .v {
    float: right;
    font-family: var(--mono);
  }
  input[type='number'] {
    width: 100%;
    min-width: 0;
  }
  .row {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  .row2 {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
  }
  .row3 {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 4px;
  }
  .vec {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .vt {
    font-size: 12px;
  }
  @media (max-width: 1100px) {
    .stage3d {
      grid-template-columns: 200px 1fr 220px;
    }
  }
</style>
