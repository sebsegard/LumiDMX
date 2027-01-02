<script lang="ts">
  // MIDI et clavier : contrôleurs, page MIDI, construction d'une action, apprentissage (commande MIDI ou
  // touche), affectations groupées par commande (plusieurs actions possibles), modèles, moniteur.
  // Les ports MIDI sont ouverts par le MOTEUR (pas par le navigateur) : les commandes
  // MIDI fonctionnent même sans interface ouverte. Cette vue construit une MidiAction puis :
  // `midiLearn` (le moteur affecte la prochaine commande reçue ; état dans dmx.midi.learning),
  // `midiMapAdd` / `midiMapDelete` / `midiMapsClear`, `midiTemplate` (modèle de contrôleur),
  // `midiPage`, `keyMapAdd` / `keyMapDelete`. L'apprentissage de touche est local
  // (dmx.keyLearn, voir keys.ts). Moniteur : dmx.midiLog (événements `midiIn`).
  import { dmx, cmd, UNIVERSE, fmtChannel, type MidiAction, type MidiMap, type KeyMap, type FxCategory, type Target } from './dmx.svelte';
  import { targetName } from './shows';

  type ActType = MidiAction['type'] | 'quickStrobe' | 'quickMagic' | 'quickBlinder';
  const ACTIONS: { type: ActType; label: string; group: string }[] = [
    { type: 'targetGo', label: 'Lancer une scène / un chaser (GO)', group: 'Scènes et chasers' },
    { type: 'targetFlash', label: "Flash d'une scène / d'un chaser", group: 'Scènes et chasers' },
    { type: 'armedGo', label: 'Lancer les scènes en attente (arrête les autres)', group: 'Scènes et chasers' },
    { type: 'cueBack', label: 'Liste de cues : cue précédente', group: 'Scènes et chasers' },
    { type: 'playbackLevel', label: 'Niveau de playback (fader)', group: 'Playbacks de la page MIDI' },
    { type: 'playbackGo', label: 'GO de playback', group: 'Playbacks de la page MIDI' },
    { type: 'playbackFlash', label: 'Flash de playback', group: 'Playbacks de la page MIDI' },
    { type: 'playbackNext', label: 'Pas suivant (chaser)', group: 'Playbacks de la page MIDI' },
    { type: 'releaseAll', label: 'Tout relâcher', group: 'Playbacks de la page MIDI' },
    { type: 'pagePrev', label: 'Page MIDI précédente', group: 'Pages' },
    { type: 'pageNext', label: 'Page MIDI suivante', group: 'Pages' },
    { type: 'fxToggle', label: 'Effet ON/OFF', group: 'Effets' },
    { type: 'fxLevel', label: "Niveau d'un effet", group: 'Effets' },
    { type: 'fxAllOff', label: 'Tous les effets OFF', group: 'Effets' },
    { type: 'groupDimmer', label: "Dimmer d'un groupe (niveau direct)", group: 'Canaux et groupes' },
    { type: 'groupMaster', label: "Master d'un groupe (proportion)", group: 'Canaux et groupes' },
    { type: 'dmxChannels', label: 'Canaux DMX (valeur directe)', group: 'Canaux et groupes' },
    { type: 'master', label: 'Grand master', group: 'Général' },
    { type: 'blackout', label: 'Blackout (bascule)', group: 'Général' },
    { type: 'tap', label: 'TAP tempo', group: 'Général' },
    { type: 'reset', label: 'Reset (tout arrêter, scène de départ)', group: 'Général' },
    { type: 'atmosRun', label: 'Machines à fumée : marche / arrêt', group: 'Fumée' },
    { type: 'atmosJet', label: 'Machines à fumée : jet', group: 'Fumée' },
    { type: 'quickStrobe', label: 'Bouton Strobe', group: 'Boutons rapides' },
    { type: 'quickMagic', label: 'Bouton Magic', group: 'Boutons rapides' },
    { type: 'quickBlinder', label: 'Bouton Blinder', group: 'Boutons rapides' },
    { type: 'timelinePlay', label: 'Timeline : lecture / pause', group: 'Timeline' },
    { type: 'timelineStop', label: 'Timeline : arrêt (retour au début)', group: 'Timeline' },
    { type: 'setlistNext', label: 'Enchaînement : morceau suivant', group: 'Timeline' },
  ];
  const GROUPS = [...new Set(ACTIONS.map((a) => a.group))];
  const CATS: { key: FxCategory; label: string }[] = [
    { key: 'move', label: 'Move' },
    { key: 'beam', label: 'Beam' },
    { key: 'color', label: 'Couleur' },
  ];

  // ---- Action en construction
  let type = $state<ActType>('targetGo');
  let index = $state(1);
  let category = $state<FxCategory>('move');
  let fxSlot = $state(1);
  let targetValue = $state('');
  let groupId = $state(0);
  let channelsText = $state('');

  const needsIndex = (t: ActType) => t.startsWith('playback');
  const needsFx = (t: ActType) => t === 'fxToggle' || t === 'fxLevel';
  const needsTarget = (t: ActType) => t === 'targetGo' || t === 'targetFlash' || t === 'cueBack';
  const needsGroup = (t: ActType) => t === 'groupDimmer' || t === 'groupMaster';

  /** « 1-4, 10, 2.1-8 » → canaux absolus 1.. (univers × 512 + adresse ; « 2.1-8 » = univers 2,
   *  adresses 1 à 8 ; sans univers : univers 1). Sans doublon, 64 au plus. */
  function parseChannels(s: string): number[] {
    const out = new Set<number>();
    for (const part of s.split(/[\s,;]+/).filter(Boolean)) {
      const m = part.match(/^(?:(\d+)\.)?(\d+)(?:-(\d+))?$/);
      if (!m) return [];
      const u = m[1] ? +m[1] : 1;
      const a = +m[2], b = m[3] ? +m[3] : a;
      if (u < 1 || u > dmx.universes || a < 1 || b > UNIVERSE || b < a) return [];
      for (let c = a; c <= b && out.size < 64; c++) out.add((u - 1) * UNIVERSE + c);
    }
    return [...out];
  }
  /** [1, 2, 3, 4, 10] → « 1-4, 10 » ; autres univers : « 2.1-8 ». */
  function channelsLabel(chs: number[]): string {
    const s = [...chs].sort((a, b) => a - b);
    const name = (c: number) => fmtChannel(c - 1);
    const parts: string[] = [];
    for (let i = 0; i < s.length; ) {
      let j = i;
      // Une plage ne traverse pas deux univers.
      while (j + 1 < s.length && s[j + 1] === s[j] + 1 && s[j] % UNIVERSE !== 0) j++;
      parts.push(j > i ? `${name(s[i])}-${((s[j] - 1) % UNIVERSE) + 1}` : name(s[i]));
      i = j + 1;
    }
    return parts.join(', ');
  }
  const groupName = (id: number) => dmx.groups.find((g) => g.id === id)?.name ?? `groupe ${id} (supprimé)`;

  function parseTarget(v: string): Target | null {
    const [kind, id] = v.split(':');
    return kind && id ? { kind: kind as Target['kind'], id: +id } : null;
  }
  /** Action construite, ou null si incomplète (scène non choisie). */
  function build(): MidiAction | null {
    if (needsIndex(type)) return { type, index: Math.max(0, index - 1) } as MidiAction;
    if (needsFx(type)) return { type, category, slot: Math.max(0, fxSlot - 1) } as MidiAction;
    if (needsTarget(type)) {
      const target = parseTarget(targetValue);
      return target ? ({ type, target } as MidiAction) : null;
    }
    if (needsGroup(type)) return dmx.groups.some((g) => g.id === groupId) ? ({ type, group: groupId } as MidiAction) : null;
    if (type === 'dmxChannels') {
      const channels = parseChannels(channelsText);
      return channels.length ? { type, channels } : null;
    }
    if (type.startsWith('quick')) return { type: 'quick', kind: type.slice(5).toLowerCase() } as MidiAction;
    return { type } as MidiAction;
  }
  let action = $derived.by(() => {
    // Lecture explicite des dépendances : build() les lit via des fonctions.
    void [type, index, category, fxSlot, targetValue, groupId, channelsText, dmx.groups];
    return build();
  });
  /** Pourquoi l'action n'est pas prête (boutons « Apprendre » grisés). */
  let missing = $derived.by(() => {
    if (action) return '';
    if (needsTarget(type))
      return dmx.scenes.length || dmx.chasers.length
        ? 'Choisissez d’abord la scène ou le chaser ci-dessus.'
        : 'Aucune scène ni chaser : enregistrez-en une (Programmer → Nouvelle scène), ou choisissez un autre type d’action.';
    if (needsGroup(type)) return dmx.groups.length ? 'Choisissez d’abord le groupe ci-dessus.' : 'Aucun groupe : créez-en un dans l’onglet Programmer.';
    if (type === 'dmxChannels') return 'Saisissez d’abord les canaux DMX (ex. 1-4, 10).';
    return '';
  });

  let per = $derived(dmx.live.rows * dmx.live.cols);
  function describe(a: MidiAction): string {
    if (a.type === 'quick') return `Bouton ${a.kind[0].toUpperCase()}${a.kind.slice(1)}`;
    const base = ACTIONS.find((x) => x.type === a.type)?.label ?? a.type;
    if ('index' in a) {
      const slot = dmx.midi.page * per + a.index;
      const pb = dmx.playbacks.find((p) => p.slot === slot);
      return `${base} n°${a.index + 1}${pb ? ` → ${targetName(pb.target)}` : ''}`;
    }
    if ('category' in a) return `${base} ${CATS.find((c) => c.key === a.category)?.label} FX ${a.slot + 1}`;
    if ('target' in a) {
      const what = a.target.kind === 'chaser' ? 'chaser' : a.target.kind === 'cueList' ? 'liste de cues' : 'scène';
      const verb = a.type === 'targetGo' ? 'GO' : a.type === 'cueBack' ? 'Cue précédente,' : 'Flash';
      return `${verb} ${what} « ${targetName(a.target)} »`;
    }
    if ('group' in a) return `${a.type === 'groupDimmer' ? 'Dimmer' : 'Master'} du groupe « ${groupName(a.group)} »`;
    if ('channels' in a) return `Canal${a.channels.length > 1 ? 'aux' : ''} DMX ${channelsLabel(a.channels)}`;
    return base;
  }
  const control = (m: { kind: string; channel: number; number: number }) =>
    `${m.kind === 'cc' ? 'CC' : 'Note'} ${m.number} · canal ${m.channel + 1}`;

  // ---- Affectations MIDI groupées par contrôleur puis par commande
  type Ctl = { key: string; device: string; kind: 'cc' | 'note'; channel: number; number: number; maps: MidiMap[] };
  let byDevice = $derived.by(() => {
    const ctls = new Map<string, Ctl>();
    for (const m of dmx.midiMaps) {
      if (m.device === SOUND_DEVICE) continue; // affichés dans « Son en direct »
      const key = `${m.device}|${m.kind}|${m.channel}|${m.number}`;
      const c = ctls.get(key) ?? { key, device: m.device, kind: m.kind, channel: m.channel, number: m.number, maps: [] };
      c.maps.push(m);
      ctls.set(key, c);
    }
    const sorted = [...ctls.values()].sort((a, b) => a.kind.localeCompare(b.kind) || a.channel - b.channel || a.number - b.number);
    const g = new Map<string, Ctl[]>();
    for (const c of sorted) g.set(c.device || '(tous)', [...(g.get(c.device || '(tous)') ?? []), c]);
    return [...g.entries()];
  });
  let byKey = $derived.by(() => {
    const g = new Map<string, KeyMap[]>();
    for (const k of dmx.keyMaps) g.set(k.key, [...(g.get(k.key) ?? []), k]);
    return [...g.entries()].sort((a, b) => a[0].localeCompare(b[0]));
  });

  // ---- Son en direct : contrôleur virtuel du moteur (src/sound.rs), canal 1.
  const SOUND_DEVICE = 'Son (entrée audio)';
  const SOUND_SOURCES: { key: string; name: string; kind: 'cc' | 'note'; number: number; hint: string }[] = [
    { key: 'lvl', name: 'Niveau', kind: 'cc', number: 1, hint: 'Volume global (continu)' },
    { key: 'bass', name: 'Graves', kind: 'cc', number: 2, hint: 'Sous 150 Hz : grosse caisse, basse (continu)' },
    { key: 'mid', name: 'Médiums', kind: 'cc', number: 3, hint: '150 Hz à 2,5 kHz : voix, guitares (continu)' },
    { key: 'high', name: 'Aigus', kind: 'cc', number: 4, hint: 'Au-dessus de 3 kHz : cymbales, charleston (continu)' },
    { key: 'kick', name: 'Kick', kind: 'note', number: 36, hint: 'Chaque coup de grosse caisse détecté' },
    { key: 'beat', name: 'Temps', kind: 'note', number: 37, hint: 'Chaque temps, selon le tempo détecté' },
  ];
  const soundMaps = (src: { kind: string; number: number }) => dmx.midiMaps.filter((m) => m.device === SOUND_DEVICE && m.kind === src.kind && m.number === src.number);
  function addToSound(src: { kind: 'cc' | 'note'; number: number }) {
    if (action) cmd({ t: 'midiMapAdd', device: SOUND_DEVICE, kind: src.kind, channel: 0, number: src.number, action });
  }
  // Liste des entrées audio : demandée à l'ouverture de l'onglet (le moteur ne la fait pas seul).
  $effect(() => {
    if (dmx.online) cmd({ t: 'soundScan' });
  });
  // Source écoutée, en une seule valeur : « in: » ou « out: » suivi du nom (vide : par défaut).
  let soundSource = $derived(`${dmx.sound.config.output ? 'out' : 'in'}:${dmx.sound.config.device ?? ''}`);
  function setSource(v: string) {
    setSound({ output: v.startsWith('out:'), device: v.slice(v.indexOf(':') + 1) || null });
  }
  function setSound(patch: Partial<typeof dmx.sound.config>) {
    cmd({ t: 'soundSet', config: { ...dmx.sound.config, ...patch } });
  }

  function addToControl(c: Ctl) {
    if (action) cmd({ t: 'midiMapAdd', device: c.device, kind: c.kind, channel: c.channel, number: c.number, action });
  }
  function addToKey(key: string) {
    if (action) cmd({ t: 'keyMapAdd', key, action });
  }
  function template(name: string, label: string) {
    if (confirm(`Ajouter le modèle ${label} ? Ses actions s'ajoutent à celles déjà affectées.`)) cmd({ t: 'midiTemplate', name });
  }
  // Nom de port réduit à l'essentiel (« MIDIIN2 (APC mini) » ≈ « APC mini ») pour
  // reconnaître un appareil malgré les noms différents selon l'OS / le port.
  const normalize = (port: string) => {
    const l = port.trim().toLowerCase();
    const m = l.match(/^midi(in|out)\d*\s*\((.*)\)$/);
    return (m ? m[2] : l.split(':')[0]).replace(/[^a-z0-9]/gi, '');
  };
  let connected = $derived(new Set(dmx.midi.inputs.map(normalize)));
  function mappedLabel(m: { device: string; kind: string; channel: number; number: number }) {
    const xs = dmx.midiMaps.filter((x) => (!x.device || x.device === m.device) && x.kind === m.kind && x.channel === m.channel && x.number === m.number);
    return xs.length ? xs.map((x) => describe(x.action)).join(' + ') : '—';
  }
  const ago = (t: number) => `${Math.max(0, Math.round((Date.now() - t) / 1000))} s`;
</script>

<div class="midi">
  <section class="col">
    <div class="panel builder">
      <h3>Action</h3>
      <label>Type
        <select bind:value={type}>
          {#each GROUPS as g}
            <optgroup label={g}>
              {#each ACTIONS.filter((a) => a.group === g) as a}<option value={a.type}>{a.label}</option>{/each}
            </optgroup>
          {/each}
        </select>
      </label>
      {#if needsTarget(type)}
        <label>Scène ou chaser
          <select bind:value={targetValue}>
            <option value="">— choisir —</option>
            {#if dmx.scenes.length}
              <optgroup label="Scènes">
                {#each dmx.scenes as s}<option value="scene:{s.id}">{s.folder ? `${s.folder} / ` : ''}{s.name}{s.effects ? ` (${s.effects} FX)` : ''}</option>{/each}
              </optgroup>
            {/if}
            {#if dmx.chasers.length}
              <optgroup label="Chasers">
                {#each dmx.chasers as c}<option value="chaser:{c.id}">{c.folder ? `${c.folder} / ` : ''}{c.name}</option>{/each}
              </optgroup>
            {/if}
            {#if dmx.cuelists.length}
              <optgroup label="Listes de cues (GO = cue suivante)">
                {#each dmx.cuelists as c}<option value="cueList:{c.id}">{c.folder ? `${c.folder} / ` : ''}{c.name}</option>{/each}
              </optgroup>
            {/if}
          </select>
        </label>
        <p class="hint">Une scène qui n'est sur aucun emplacement Live est placée automatiquement sur le premier libre.</p>
      {/if}
      {#if needsGroup(type)}
        <label>Groupe
          <select bind:value={groupId}>
            <option value={0}>— choisir —</option>
            {#each dmx.groups as g}<option value={g.id}>{g.name} ({g.fixtures.length})</option>{/each}
          </select>
        </label>
        {#if dmx.groups.length === 0}<p class="hint">Aucun groupe : créez-en dans l'onglet Programmer.</p>{/if}
        <p class="hint">
          {#if type === 'groupDimmer'}
            C'est le dimmer du programmer pour les fixtures du groupe : même valeur que le fader Intensité
            (retour sur le fader motorisé). À 0, le programmer relâche le dimmer et les scènes reprennent la main.
            Fixtures sans canal dimmer (barres LED…) : le fader dose l'intensité de leurs couleurs.
          {:else}
            Proportion de l'intensité des fixtures du groupe (100 % = sans effet) : baisse aussi ce que jouent les
            scènes, chasers et effets. Agit sur les couleurs des fixtures sans dimmer.
          {/if}
        </p>
      {/if}
      {#if type === 'dmxChannels'}
        <label>Canaux DMX <input placeholder={dmx.universes > 1 ? 'ex. 1-4, 10, 2.1-8' : 'ex. 1-4, 10, 12'} bind:value={channelsText} /></label>
        {#if channelsText.trim() && !action}
          <p class="hint err">
            Format attendu : 1-4, 10, 12 (adresses 1 à 512){dmx.universes > 1 ? ` ; autre univers : 2.1-8 (univers 2, adresses 1 à 8), jusqu'à l'univers ${dmx.universes}` : ''}.
          </p>
        {/if}
        <p class="hint">Même valeur sur tous ces canaux, comme les faders de la vue Canaux. Une touche les met à fond tant qu'elle est appuyée.</p>
      {/if}
      {#if needsIndex(type)}
        <label>Playback n° (dans la page MIDI) <input type="number" min="1" max={per} bind:value={index} /></label>
      {/if}
      {#if needsFx(type)}
        <div class="row2">
          <label>Catégorie
            <select bind:value={category}>{#each CATS as c}<option value={c.key}>{c.label}</option>{/each}</select>
          </label>
          <label>FX n° <input type="number" min="1" max="4" bind:value={fxSlot} /></label>
        </div>
      {/if}

      {#if dmx.midi.learning}
        <div class="waiting" role="status">
          <span class="pulse"></span>
          Touchez la commande du contrôleur pour : <strong>{describe(dmx.midi.learning)}</strong>
          <button onclick={() => cmd({ t: 'midiLearn', action: null })}>Annuler</button>
        </div>
      {:else if dmx.keyLearn}
        <div class="waiting" role="status">
          <span class="pulse"></span>
          Appuyez sur une touche du clavier pour : <strong>{describe(dmx.keyLearn)}</strong>
          <button onclick={() => (dmx.keyLearn = null)}>Annuler</button>
        </div>
      {:else}
        <div class="row">
          <button class="primary" disabled={!action} onclick={() => cmd({ t: 'midiLearn', action })}>Apprendre (MIDI)</button>
          <button class="primary" disabled={!action} onclick={() => (dmx.keyLearn = action)}>Apprendre (touche)</button>
        </div>
        {#if missing}<p class="hint need">⚠ {missing}</p>{/if}
      {/if}
      <p class="hint">
        Une commande ou une touche peut porter plusieurs actions : l'apprentissage ajoute l'action, et « + » ajoute
        l'action ci-dessus à une commande ou une touche existante.
      </p>
    </div>

    <div class="panel">
      <h3>Page MIDI</h3>
      <div class="pagebar">
        <button onclick={() => cmd({ t: 'midiPage', page: Math.max(0, dmx.midi.page - 1) })} disabled={dmx.midi.page === 0}>◀</button>
        <span class="page">Page {dmx.midi.page + 1}</span>
        <button onclick={() => cmd({ t: 'midiPage', page: Math.min(7, dmx.midi.page + 1) })} disabled={dmx.midi.page === 7}>▶</button>
      </div>
      <p class="hint">Les playbacks n°1, 2… suivent la page MIDI ({per} par page, comme la page Live) : n°1 = emplacement {dmx.midi.page * per + 1}.</p>
    </div>

    <div class="panel">
      <h3>Contrôleurs</h3>
      {#if dmx.midi.inputs.length === 0}
        <p class="hint">Aucun contrôleur MIDI détecté. Branchez le BCF2000 ou le MPD218 : ils sont détectés automatiquement (toutes les 2 secondes).</p>
      {:else}
        <ul class="devs">
          {#each dmx.midi.inputs as d}<li><span class="dot ok"></span> {d} <small>entrée · {normalize(d)}</small></li>{/each}
          {#each dmx.midi.outputs as d}<li><span class="dot"></span> {d} <small>sortie (retour LED / faders)</small></li>{/each}
        </ul>
      {/if}
      <div class="row">
        <button onclick={() => template('bcf2000', 'Behringer BCF2000')}>Modèle BCF2000</button>
        <button onclick={() => template('mpd218', 'Akai MPD218')}>Modèle MPD218</button>
      </div>
      <p class="hint">Modèles d'après les presets d'usine : vérifiez avec le moniteur et complétez par « Apprendre ».</p>
    </div>
  </section>

  <section class="col wide">
    <div class="panel">
      <div class="head">
        <h3>Son en direct <span class="count">{dmx.sound.config.enabled ? (dmx.soundStatus.device ?? '…') : 'arrêté'}</span></h3>
        <button class={[{ sel: dmx.sound.config.enabled }]} onclick={() => setSound({ enabled: !dmx.sound.config.enabled })}>{dmx.sound.config.enabled ? 'Arrêter' : 'Activer'}</button>
      </div>
      <div class="row sound">
        <label>Écouter
          <select value={soundSource} onchange={(e) => setSource(e.currentTarget.value)}>
            <optgroup label="Entrées (micro, ligne)">
              <option value="in:">Entrée par défaut du système</option>
              {#each dmx.sound.devices as d}<option value={`in:${d}`}>{d}</option>{/each}
            </optgroup>
            {#if dmx.sound.outputs.length || dmx.sound.config.output}
              <optgroup label="Sorties (ce que joue ce PC)">
                <option value="out:">Sortie par défaut du système</option>
                {#each dmx.sound.outputs as d}<option value={`out:${d}`}>{d}</option>{/each}
              </optgroup>
            {/if}
          </select>
          <button title="Relire la liste des entrées et sorties audio (carte son branchée après coup)" onclick={() => cmd({ t: 'soundScan' })}>↻</button>
        </label>
        <label title="Amplifie ou atténue les bandes (niveaux trop faibles ou saturés)">Sensibilité
          <input type="range" min="0.2" max="3" step="0.1" value={dmx.sound.config.gain} onchange={(e) => setSound({ gain: +e.currentTarget.value })} />
          <span class="mono">×{dmx.sound.config.gain.toFixed(1)}</span>
        </label>
        <label class="chk" title="Le tempo des effets suit la musique (sauf pendant une timeline qui a son propre tempo)">
          <input type="checkbox" checked={dmx.sound.config.follow} onchange={(e) => setSound({ follow: e.currentTarget.checked })} /> Suivre le tempo
        </label>
      </div>
      {#if dmx.sound.config.enabled}
        {#if dmx.soundStatus.error}<p class="hint err">{dmx.soundStatus.error}</p>{/if}
        <div class="meters">
          {#each ['Niveau', 'Graves', 'Médiums', 'Aigus'] as name, i}
            <div class="meter"><span>{name}</span><div class="bar"><div style:width={`${(dmx.soundStatus.levels[i] ?? 0) * 100}%`}></div></div></div>
          {/each}
        </div>
        <p class="tempo">
          Tempo détecté : <b>{dmx.soundStatus.bpm ? `${dmx.soundStatus.bpm.toFixed(1)} BPM` : '—'}</b>
          <small>(confiance {Math.round((dmx.soundStatus.confidence ?? 0) * 100)} %){dmx.sound.config.follow && dmx.soundStatus.bpm ? ' · les effets suivent' : ''}</small>
        </p>
      {/if}
      <table>
        <tbody>
          {#each SOUND_SOURCES as src (src.key)}
            <tr>
              <td class="ctl" title={src.hint}>{src.name}</td>
              <td class="acts">
                {#each soundMaps(src) as m (m.id)}
                  <span class="chip">{describe(m.action)}<button title="Retirer cette action" onclick={() => cmd({ t: 'midiMapDelete', id: m.id })}>✕</button></span>
                {/each}
              </td>
              <td class="x"><button title="Ajouter l'action construite à gauche" disabled={!action} onclick={() => addToSound(src)}>+</button></td>
            </tr>
          {/each}
        </tbody>
      </table>
      <p class="hint">
        Les bandes se comportent comme des faders (niveau continu : master de groupe, niveau de playback, d'effet…) ou
        comme des boutons au-delà de la moitié ; Kick et Temps comme des boutons brefs (flash, bouton rapide, pas suivant…).
        Construisez une action à gauche, puis « + ».
      </p>
    </div>

    <div class="panel">
      <div class="head">
        <h3>Clavier <span class="count">{dmx.keyMaps.length}</span></h3>
      </div>
      {#if byKey.length === 0}
        <p class="hint">Aucun raccourci : construisez une action à gauche, puis « Apprendre (touche) ». Les raccourcis marchent sur tous les onglets, sauf pendant la saisie dans un champ (et pas avec Ctrl / Alt).</p>
      {:else}
        <table>
          <tbody>
            {#each byKey as [key, maps] (key)}
              <tr>
                <td class="ctl"><kbd>{key}</kbd></td>
                <td class="acts">
                  {#each maps as m (m.id)}
                    <span class="chip">{describe(m.action)}<button title="Retirer cette action" onclick={() => cmd({ t: 'keyMapDelete', id: m.id })}>✕</button></span>
                  {/each}
                </td>
                <td class="x"><button title="Ajouter l'action construite à gauche" disabled={!action} onclick={() => addToKey(key)}>+</button></td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
    </div>

    <div class="panel">
      <div class="head">
        <h3>MIDI <span class="count">{dmx.midiMaps.length}</span></h3>
        <button disabled={dmx.midiMaps.length === 0} onclick={() => confirm('Supprimer tous les mappings MIDI ?') && cmd({ t: 'midiMapsClear' })}>Tout supprimer</button>
      </div>
      {#if dmx.midiMaps.length === 0}
        <p class="hint">Aucun mapping : chargez un modèle ou utilisez « Apprendre (MIDI) ».</p>
      {/if}
      {#each byDevice as [dev, ctls] (dev)}
        <div class="dev">
          <h4>
            <span class={['dot', { ok: connected.has(dev) }]}></span>
            {dev} <small>{connected.has(dev) ? 'connecté' : 'non branché'} · {ctls.length} commandes</small>
          </h4>
          <table>
            <tbody>
              {#each ctls as c (c.key)}
                <tr>
                  <td class="ctl">{control(c)}</td>
                  <td class="acts">
                    {#each c.maps as m (m.id)}
                      <span class="chip">{describe(m.action)}<button title="Retirer cette action" onclick={() => cmd({ t: 'midiMapDelete', id: m.id })}>✕</button></span>
                    {/each}
                  </td>
                  <td class="x"><button title="Ajouter l'action construite à gauche" disabled={!action} onclick={() => addToControl(c)}>+</button></td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/each}
    </div>

    <div class="panel">
      <div class="head">
        <h3>Moniteur MIDI</h3>
        <button disabled={dmx.midiLog.length === 0} onclick={() => (dmx.midiLog = [])}>Effacer</button>
      </div>
      {#if dmx.midiLog.length === 0}
        <p class="hint">Les messages reçus s'affichent ici : touchez une commande pour voir ce qu'elle envoie.</p>
      {:else}
        <table class="log">
          <tbody>
            {#each dmx.midiLog as m, i (m.at + ':' + i)}
              <tr>
                <td class="dim">{m.device}</td>
                <td class="ctl">{control(m)}</td>
                <td class="val">{m.value}</td>
                <td>{mappedLabel(m)}</td>
                <td class="dim">{ago(m.at)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
    </div>
  </section>
</div>

<style>
  .sound {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
    align-items: center;
    font-size: 13px;
  }
  .sound label {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .sound select {
    max-width: 260px;
  }
  .meters {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 10px;
    margin: 8px 0 4px;
  }
  .meter span {
    font-size: 11px;
    color: var(--muted);
  }
  .meter .bar {
    height: 8px;
    background: var(--line);
    border-radius: 4px;
    overflow: hidden;
  }
  .meter .bar div {
    height: 100%;
    background: var(--ok);
    transition: width 0.08s linear;
  }
  .tempo {
    font-size: 13px;
    margin: 4px 0 8px;
  }
  .err {
    color: var(--warn);
  }
  .sel {
    border-color: var(--accent);
    color: var(--accent);
  }
  .midi {
    flex: 1;
    display: grid;
    grid-template-columns: minmax(300px, 380px) 1fr;
    gap: 14px;
    padding: 12px 14px;
    overflow-y: auto;
    align-items: start;
  }
  .col {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }
  .panel {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .builder {
    border-color: var(--accent);
  }
  h3 {
    margin: 0;
    font-size: 14px;
  }
  h4 {
    margin: 4px 0;
    font-size: 13px;
    display: flex;
    align-items: center;
    gap: 6px;
  }
  small,
  .count {
    color: var(--muted);
    font-weight: 400;
    font-size: 12px;
  }
  .hint.err {
    color: var(--danger, #e5534b);
  }
  .hint.need {
    color: var(--accent);
  }
  .hint {
    font-size: 12px;
    color: var(--muted);
    margin: 0;
  }
  .devs {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 13px;
  }
  .dot {
    display: inline-block;
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--muted);
  }
  .dot.ok {
    background: var(--ok);
  }
  .pagebar {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .page {
    font: 700 16px var(--mono);
    color: var(--accent);
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 12px;
    color: var(--muted);
  }
  .row2 {
    display: grid;
    grid-template-columns: 1fr 90px;
    gap: 6px;
  }
  .row {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  .row button {
    flex: 1;
  }
  .primary {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
    font-weight: 700;
  }
  .waiting {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    padding: 8px;
    border: 1px dashed var(--accent);
    border-radius: 8px;
  }
  .pulse {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: var(--accent);
    animation: pulse 1s infinite;
  }
  @keyframes pulse {
    50% {
      opacity: 0.2;
    }
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
  }
  td {
    padding: 4px 6px;
    border-bottom: 1px solid var(--line);
    vertical-align: middle;
  }
  .ctl {
    font-family: var(--mono);
    white-space: nowrap;
    color: var(--accent);
    width: 1%;
  }
  kbd {
    display: inline-block;
    min-width: 28px;
    text-align: center;
    padding: 3px 8px;
    border: 1px solid var(--line);
    border-bottom-width: 3px;
    border-radius: 6px;
    background: var(--track);
    color: var(--text);
    font: 700 13px var(--mono);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    background: var(--track);
    border: 1px solid var(--line);
    border-radius: 6px;
    padding: 2px 4px 2px 8px;
    font-size: 12px;
  }
  .chip button {
    border: none;
    background: none;
    padding: 0 4px;
    color: var(--muted);
    font-size: 11px;
  }
  .val {
    font-family: var(--mono);
    text-align: right;
    width: 4ch;
  }
  .dim {
    color: var(--muted);
    font-size: 12px;
    white-space: nowrap;
  }
  .x {
    width: 1%;
  }
  .x button {
    padding: 2px 9px;
  }
  .log {
    max-height: 340px;
    display: block;
    overflow-y: auto;
  }
  @media (max-width: 900px) {
    .midi {
      grid-template-columns: 1fr;
    }
  }
</style>
