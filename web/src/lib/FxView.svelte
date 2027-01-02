<script lang="ts">
  // Effets live : vue d'ensemble (3 catégories × 4 emplacements) et pages Move / Beam / Couleur.
  // Les effets sont calculés par le moteur au tempo ; cette vue les crée et les pilote :
  // `select` (sélection partagée), `fxStart` (forme lancée sur la sélection, créée éteinte),
  // `fxAllOff` / `fxStopAll` (par catégorie ou tout), `bpm` et `tap` (tempo).
  // Lit dmx.fx, dmx.bpm, dmx.beat (témoin de temps), dmx.selection, dmx.patch, dmx.groups.
  // Le réglage de chaque effet est délégué à FxMedallion.
  import MusicButton from './MusicButton.svelte';
  import { android } from './platform';
  import FxMedallion from './FxMedallion.svelte';
  import SceneFxCard from './SceneFxCard.svelte';
  import { dmx, cmd, type FxCategory, type FixtureView } from './dmx.svelte';
  import { CATEGORIES, SHAPES, SHAPE_LABEL, MAX_PER_CATEGORY, previewPath, colorPreview, CAT_COLOR, categoryOf } from './fxshapes';
  import { groupActive, toggleGroup, lights, playingChasers } from './shows';
  import ChaserBeats from './ChaserBeats.svelte';

  type Page = 'overview' | FxCategory;
  let page = $state<Page>('overview');
  let cat = $derived(page === 'overview' ? null : page);
  const slots = Array.from({ length: MAX_PER_CATEGORY }, (_, i) => i);

  function effectAt(c: FxCategory, slot: number) {
    return dmx.fx.find((e) => e.category === c && e.slot === slot);
  }
  function count(c: FxCategory) {
    return dmx.fx.filter((e) => e.category === c).length;
  }
  function onCount(c: FxCategory) {
    return dmx.fx.filter((e) => e.category === c && e.on).length;
  }
  function label(c: FxCategory) {
    return CATEGORIES.find((x) => x.key === c)!.label;
  }

  function select(ids: number[]) {
    cmd({ t: 'select', ids });
  }
  function toggle(id: number) {
    select(dmx.selection.includes(id) ? dmx.selection.filter((x) => x !== id) : [...dmx.selection, id]);
  }
  /** Mêmes règles que le moteur (fx_eligible). */
  function eligible(f: FixtureView, c: FxCategory) {
    const has = (a: string) => f.channels.some((ch) => ch.attr === a && !ch.fine);
    if (c === 'move') return has('pan') || has('tilt');
    if (c === 'color') return (has('red') && has('green') && has('blue')) || (has('cyan') && has('magenta') && has('yellow'));
    return ['dimmer', 'red', 'green', 'blue', 'white', 'amber', 'uv', 'warmWhite', 'coldWhite', 'lime', 'indigo'].some(has);
  }
  let compatible = $derived(cat ? lights().filter((f) => dmx.selection.includes(f.id) && eligible(f, cat)).length : 0);
  const NEEDS = { move: 'pan/tilt', color: 'mélange RGB ou CMY', beam: 'intensité' } as const;
  function fxOf(id: number, c: FxCategory) {
    return dmx.fx.find((e) => e.category === c && e.on && e.fixtures.includes(id));
  }
  // Texte en cours de saisie du BPM (vide = afficher la valeur du moteur).
  let bpmInput = $state('');

  // Effets des scènes allumées par les playbacks (réglages temporaires, `sceneFx*`). Sur la page
  // d'une catégorie, seuls ceux de cette catégorie.
  let sceneFx = $derived(
    dmx.sceneFx
      .map((v) => ({ ...v, items: v.effects.map((spec, index) => ({ spec, index })).filter((x) => !cat || categoryOf(x.spec.shape) === cat) }))
      // Une scène sans effet n'apparaît que si on vient d'y toucher (pour pouvoir annuler).
      .filter((v) => v.items.length || v.adjusted),
  );
</script>

<div class="fx">
  <div class="top">
    <nav class="pages">
      <button class={['pg', { on: page === 'overview' }]} onclick={() => (page = 'overview')}>Vue d'ensemble</button>
      {#each CATEGORIES as c}
        <button class={['pg', 'cat', { on: page === c.key }]} style:--cat={CAT_COLOR[c.key]} onclick={() => (page = c.key)}>
          {c.label}{#if count(c.key)}<span class="badge" title="allumés / en mémoire">{onCount(c.key)}/{count(c.key)}</span>{/if}
        </button>
      {/each}
    </nav>
    <div class="tempo">
      <span class={['beat', { odd: dmx.beat % 2 === 1 }]} title="Temps"></span>
      <button onclick={() => cmd({ t: 'bpm', bpm: dmx.bpm - 1 })}>−</button>
      <input
        class="bpm"
        type="text"
        inputmode="decimal"
        value={bpmInput || dmx.bpm.toFixed(1)}
        onfocus={(e) => (bpmInput = e.currentTarget.value)}
        oninput={(e) => (bpmInput = e.currentTarget.value)}
        onchange={(e) => {
          const v = parseFloat(e.currentTarget.value.replace(',', '.'));
          if (v > 0) cmd({ t: 'bpm', bpm: v });
          bpmInput = '';
        }}
        onblur={() => (bpmInput = '')}
      />
      <span class="unit">BPM</span>
      <button onclick={() => cmd({ t: 'bpm', bpm: dmx.bpm + 1 })}>+</button>
      <button class="tap" onpointerdown={() => cmd({ t: 'tap' })}>TAP</button>
      {#if !android}<MusicButton />{/if}
    </div>
    <span class="spacer"></span>
    <button class="danger" disabled={!dmx.fx.some((e) => e.on)} onclick={() => cmd({ t: 'fxAllOff', category: null })}>
      Tout OFF
    </button>
  </div>

  {#if cat === null && playingChasers().length}
    <!-- Chasers en cours : vitesse en temps, comme le cycle des effets. -->
    <section class="scenefx">
      {#each playingChasers() as c (c.chaser.id)}
        <div class="sfx chase">
          <span class="sfxtitle">Chaser « {c.chaser.name} »</span>
          <span class="meta">pas {c.step + 1}/{c.chaser.steps.length}</span>
          <span class="meta">temps par pas</span>
          <ChaserBeats chaser={c.chaser} />
        </div>
      {/each}
    </section>
  {/if}

  {#if sceneFx.length}
    <!-- Effets des scènes en cours (playbacks) : réglables pendant qu'elles jouent. -->
    <section class="scenefx">
      {#each sceneFx as v (v.scene)}
        <div class="sfx">
          <div class="sfxhead">
            <span class="sfxtitle">Scène « {v.name} »</span>
            <span class="meta">{Math.round(v.level * 100)} %</span>
            {#if v.adjusted}
              <span class="badge" title="Réglages modifiés : oubliés quand la scène s'éteint, sauf si vous les enregistrez">modifiée</span>
              <span class="spacer"></span>
              <button class="small" onclick={() => cmd({ t: 'sceneFxReset', scene: v.scene })}>Annuler</button>
              <button class="small primary" onclick={() => cmd({ t: 'sceneFxSave', scene: v.scene })}>Enregistrer dans la scène</button>
            {:else}
              <span class="spacer"></span>
              <span class="meta">réglages temporaires, oubliés à l'extinction</span>
            {/if}
          </div>
          <div class="sfxcards">
            {#each v.items as it (it.index)}
              <SceneFxCard scene={v.scene} index={it.index} spec={it.spec} />
            {/each}
          </div>
        </div>
      {/each}
    </section>
  {/if}

  {#if cat === null}
    <!-- Vue d'ensemble -->
    <div class="overview">
      {#each CATEGORIES as c (c.key)}
        <section class="col" style:--cat={CAT_COLOR[c.key]}>
          <div class="colhead">
            <button class="coltitle" onclick={() => (page = c.key)} title="Ouvrir la page {c.label}">{c.label} ›</button>
            <span class="meta">{onCount(c.key)} ON · {count(c.key)}/{MAX_PER_CATEGORY}</span>
            <button class="small" disabled={onCount(c.key) === 0} onclick={() => cmd({ t: 'fxAllOff', category: c.key })}>OFF</button>
          </div>
          {#each slots as s (s)}
            <FxMedallion category={c.key} slot={s} effect={effectAt(c.key, s)} compact onopen={() => (page = c.key)} />
          {/each}
        </section>
      {/each}
    </div>
    <p class="hint">
      Jusqu'à {MAX_PER_CATEGORY} effets par catégorie, gardés en mémoire même éteints. Allumer un effet éteint les autres
      effets de la même catégorie qui partagent des fixtures avec lui.
    </p>
  {:else}
    <!-- Page d'une catégorie -->
    <section class="pick">
      <button onclick={() => select(lights().map((f) => f.id))}>Tout</button>
      <button onclick={() => select([])}>Aucun</button>
      {#each dmx.groups as g (g.id)}
        <button class={['chip', { on: groupActive(g.fixtures) }]} title="Ajouter / retirer ce groupe de la sélection" onclick={() => toggleGroup(g.fixtures)}>{g.name}</button>
      {/each}
      <span class="sep"></span>
      {#each lights() as f (f.id)}
        <button
          class={['fix', { on: dmx.selection.includes(f.id), busy: !!fxOf(f.id, cat), nope: !eligible(f, cat) }]}
          title={!eligible(f, cat)
            ? `${f.name} : pas de ${NEEDS[cat]}, non concernée`
            : fxOf(f.id, cat)
              ? `${f.name} : ${SHAPE_LABEL[fxOf(f.id, cat)!.shape]}`
              : f.name}
          onclick={() => toggle(f.id)}
        >
          {f.name}
        </button>
      {/each}
    </section>

    <section class="pads" style:--cat={CAT_COLOR[cat]}>
      {#each SHAPES[cat] as s (s.shape)}
        <button
          class={['pad', { active: dmx.fx.some((e) => e.category === cat && e.on && e.shape === s.shape) }]}
          disabled={compatible === 0}
          title={compatible ? `Lancer sur ${compatible} fixture(s)` : `Sélectionnez des fixtures avec ${NEEDS[cat]}`}
          onclick={() => cmd({ t: 'fxStart', shape: s.shape, fixtures: null })}
        >
          {#if cat === 'color'}
            <span class="cprev" style:background={colorPreview(s.shape)}></span>
          {:else}
            <svg viewBox="0 0 100 60" aria-hidden="true"><path d={previewPath(s.shape, cat)} /></svg>
          {/if}
          <span>{s.label}</span>
        </button>
      {/each}
    </section>
    <p class="hint">
      Touchez une forme pour la lancer sur la sélection : {compatible} fixture{compatible > 1 ? 's' : ''} compatible{compatible > 1 ? 's' : ''}
      sur {dmx.selection.length} (il faut {NEEDS[cat]}). L'effet est créé <strong>éteint</strong> : réglez-le, puis
      appuyez sur ON. Une scène est allumée : « Ajouter à… » y transfère l'effet. Même sélection qu'un effet existant : sa forme change sur place. Les groupes s'ajoutent à la sélection.
    </p>

    <section class="slots">
      {#each slots as s (s)}
        <FxMedallion category={cat} slot={s} effect={effectAt(cat, s)} />
      {/each}
    </section>
    <div class="row">
      <button disabled={onCount(cat) === 0} onclick={() => cmd({ t: 'fxAllOff', category: cat })}>Tout OFF {label(cat)}</button>
      <button
        disabled={count(cat) === 0}
        onclick={() => confirm(`Supprimer les ${count(cat)} effets ${label(cat)} ?`) && cmd({ t: 'fxStopAll', category: cat })}
      >
        Supprimer les effets {label(cat)}
      </button>
    </div>
  {/if}
</div>

<style>
  .sfx.chase {
    display: flex;
    flex-direction: row;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }
  .fx {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 12px 14px;
    overflow-y: auto;
  }
  .top {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }
  .pages {
    display: flex;
    border: 1px solid var(--line);
    border-radius: 8px;
    overflow: hidden;
  }
  .pg {
    border: none;
    border-radius: 0;
    padding: 8px 14px;
    font-weight: 600;
  }
  .pg.on {
    background: var(--accent);
    color: #111;
  }
  /* Catégories : couleur repère (CAT_COLOR) en soulignement, en fond quand la page est ouverte. */
  .pg.cat {
    box-shadow: inset 0 -3px var(--cat);
    color: var(--cat);
  }
  .pg.cat.on {
    background: var(--cat);
    color: #111;
    box-shadow: none;
  }
  .badge {
    margin-left: 6px;
    font: 11px var(--mono);
    background: #0004;
    padding: 0 6px;
    border-radius: 8px;
  }
  .tempo {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .beat {
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: var(--accent);
    margin-right: 6px;
    animation: flash 0.25s ease-out;
  }
  .beat.odd {
    animation-name: flash2;
  }
  @keyframes flash {
    from { box-shadow: 0 0 0 6px #f5a62366; background: #fff; }
  }
  @keyframes flash2 {
    from { box-shadow: 0 0 0 6px #f5a62366; background: #fff; }
  }
  .bpm {
    width: 64px;
    text-align: center;
    font: 600 15px var(--mono);
  }
  .unit {
    font-size: 11px;
    color: var(--muted);
  }
  .tap {
    padding: 8px 18px;
    font-weight: 700;
    letter-spacing: 0.08em;
    margin-left: 6px;
    touch-action: manipulation;
  }
  .tap:active {
    background: var(--accent);
    color: #111;
  }
  .spacer {
    flex: 1;
  }
  .scenefx {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .sfx {
    border: 1px solid var(--accent);
    border-radius: 10px;
    padding: 8px 10px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    background: #f5a6230d;
  }
  .sfxhead {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .sfxhead .meta {
    flex: none;
  }
  .sfxtitle {
    font-weight: 700;
  }
  .sfxhead .badge {
    background: var(--accent);
    color: #111;
  }
  .primary {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
    font-weight: 600;
  }
  .sfxcards {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: 8px;
  }
  .overview {
    display: grid;
    grid-template-columns: repeat(3, minmax(240px, 1fr));
    gap: 14px;
    align-items: start;
  }
  .col {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .colhead {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .coltitle {
    background: none;
    border: none;
    padding: 0;
    font-size: 16px;
    font-weight: 700;
    color: var(--cat);
  }
  .meta {
    flex: 1;
    font: 12px var(--mono);
    color: var(--muted);
  }
  .small {
    padding: 4px 10px;
    font-size: 12px;
  }
  .hint {
    font-size: 12px;
    color: var(--muted);
    margin: 0;
  }
  .pick {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    align-items: center;
  }
  .pick button {
    padding: 5px 10px;
    font-size: 12px;
  }
  .sep {
    width: 1px;
    height: 20px;
    background: var(--line);
  }
  .chip.on,
  .fix.on {
    border-color: var(--accent);
    background: #2a2216;
  }
  .fix.busy {
    box-shadow: inset 0 -2px var(--ok);
  }
  .fix.nope {
    opacity: 0.35;
    text-decoration: line-through;
  }
  .pad:disabled {
    opacity: 0.35;
  }
  .pads {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(118px, 1fr));
    gap: 8px;
  }
  .pad {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    padding: 10px 6px;
    font-size: 13px;
    font-weight: 600;
  }
  .pad svg {
    width: 80px;
    height: 48px;
  }
  .pad path {
    fill: none;
    stroke: var(--cat, var(--accent));
    stroke-width: 3;
    stroke-linejoin: round;
  }
  .pad.active {
    border-color: var(--ok);
    box-shadow: inset 0 0 0 1px var(--ok);
  }
  .cprev {
    width: 80px;
    height: 48px;
    border-radius: 6px;
  }
  .slots {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(290px, 1fr));
    gap: 10px;
    align-items: start;
  }
  .row {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  @media (max-width: 900px) {
    .overview {
      grid-template-columns: 1fr;
    }
  }
</style>
