<script lang="ts">
  // Shows timecodés : une timeline par morceau (musique MP3 jouée par le moteur, sur la carte son du
  // PC), des clips (scène, chaser, bouton rapide) posés sur des pistes, fondus d'entrée / de sortie.
  // ● Rec : pendant la lecture, les playbacks et boutons rapides joués en live deviennent des clips.
  // La lecture (horloge, audio, déclenchement des clips) est entièrement faite par le
  // moteur : la vue ne fait qu'éditer et commander. Elle lit dmx.timelines, dmx.setlist et
  // dmx.transport (position reçue + horodatage `at`, extrapolée ici à chaque image).
  // Commandes : `timelineSelect` / `timelineCreate` / `timelineUpdate` / `timelineDelete`,
  // `clipSave` (id 0 = nouveau clip) / `clipDelete`, transport `tlToggle` / `tlStop` /
  // `tlSeek` / `tlRecord` / `tlVolume`, enchaînement `setlistSave` / `setlistPlay` /
  // `setlistPrev` / `setlistNext`. La musique est envoyée par HTTP (uploadAudio) ; sa
  // forme d'onde est décodée dans le navigateur pour l'affichage seulement.
  // Zoom, aimantation et panneau d'enchaînement sont mémorisés localement (localStorage).
  import { dmx, cmd, showError, type Clip, type ClipTarget, type Timeline, type QuickKind } from './dmx.svelte';
  import { uploadAudio } from './api';

  const QUICK: [QuickKind, string][] = [
    ['strobe', 'Strobe'],
    ['blinder', 'Blinder'],
    ['magic', 'Magic'],
  ];
  const LANE_H = 40;

  // ---- Timeline choisie
  let tl = $derived<Timeline | undefined>(dmx.timelines.find((t) => t.id === dmx.transport.current));
  $effect(() => {
    // Rien de choisi mais des timelines existent : la première.
    // (seulement une fois l'état de lecture reçu du moteur, sinon on écraserait son choix)
    if (dmx.online && dmx.transport.at > 0 && !dmx.transport.current && dmx.timelines.length) cmd({ t: 'timelineSelect', id: dmx.timelines[0].id });
  });
  function create() {
    cmd({ t: 'timelineCreate', name: null }); // « Morceau N », renommable dans le champ
  }
  function rename(name: string) {
    if (tl && name.trim() && name.trim() !== tl.name) cmd({ t: 'timelineUpdate', id: tl.id, patch: { name: name.trim() } });
  }
  function remove() {
    if (tl && confirm(`Supprimer la timeline « ${tl.name} » et ses ${tl.clips.length} clips ?`)) cmd({ t: 'timelineDelete', id: tl.id });
  }
  const update = (patch: object) => tl && cmd({ t: 'timelineUpdate', id: tl.id, patch });

  // ---- Enchaînement (setlist) : timelines jouées à la suite
  let showSet = $state(localStorage.getItem('lumidmx.tl.setlist') === '1');
  $effect(() => localStorage.setItem('lumidmx.tl.setlist', showSet ? '1' : '0'));
  let addId = $state<number | null>(null);
  const tlName = (id: number) => dmx.timelines.find((t) => t.id === id)?.name ?? '?';
  const tlDur = (id: number) => dmx.timelines.find((t) => t.id === id)?.duration ?? 0;
  let setTotal = $derived(dmx.setlist.items.reduce((s, id) => s + tlDur(id), 0) + Math.max(0, dmx.setlist.items.length - 1) * (dmx.setlist.auto ? dmx.setlist.gap : 0));
  function saveSet(patch: Partial<{ items: number[]; gap: number; auto: boolean }>) {
    cmd({ t: 'setlistSave', setlist: { ...dmx.setlist, ...patch } });
  }
  function moveItem(i: number, d: number) {
    const items = [...dmx.setlist.items];
    const j = i + d;
    if (j < 0 || j >= items.length) return;
    [items[i], items[j]] = [items[j], items[i]];
    saveSet({ items });
  }
  function addItem() {
    const id = addId ?? tl?.id;
    if (id) saveSet({ items: [...dmx.setlist.items, id] });
  }

  // ---- Musique
  let fileInput = $state<HTMLInputElement>()!;
  let uploading = $state(false);
  /** Après un envoi : régler la durée du show sur celle de la musique, une fois décodée. */
  let fitDurationFor = '';
  async function onAudio(ev: Event) {
    const f = (ev.currentTarget as HTMLInputElement).files?.[0];
    fileInput.value = '';
    if (!f || !tl) return;
    uploading = true;
    try {
      const name = await uploadAudio(f);
      fitDurationFor = name;
      update({ audio: name });
    } catch (e) {
      showError((e as Error).message);
    } finally {
      uploading = false;
    }
  }

  // Forme d'onde : décodée dans le navigateur (affichage seulement ; le son sort du PC du moteur).
  let peaks = $state<Float32Array | null>(null);
  const PEAKS_PER_SEC = 100;
  /** Fin réelle du son (secondes) : dernier échantillon au-dessus de 1 % du maximum, plus 0,3 s
   *  de marge. Beaucoup de MP3 finissent par plusieurs secondes de silence : le show (et son arrêt
   *  automatique) s'arrête alors avec la musique, pas au bout du fichier. */
  function soundEnd(data: Float32Array, rate: number, total: number): number {
    let max = 0;
    for (let i = 0; i < data.length; i += 8) max = Math.max(max, Math.abs(data[i]));
    if (max <= 0) return total;
    let i = data.length - 1;
    while (i > 0 && Math.abs(data[i]) < max * 0.01) i--;
    return Math.max(1, Math.min(total, i / rate + 0.3));
  }
  let decoded = '';
  $effect(() => {
    const name = tl?.audio ?? '';
    if (name === decoded) return;
    decoded = name;
    peaks = null;
    if (!name) return;
    (async () => {
      try {
        const buf = await (await fetch(`/audio/${encodeURIComponent(name)}`)).arrayBuffer();
        const ctx = new OfflineAudioContext(1, 1, 44100);
        const audio = await ctx.decodeAudioData(buf);
        if (decoded !== name) return;
        const data = audio.getChannelData(0);
        const n = Math.ceil(audio.duration * PEAKS_PER_SEC);
        const step = data.length / n;
        const p = new Float32Array(n);
        for (let i = 0; i < n; i++) {
          let m = 0;
          const a = Math.floor(i * step), b = Math.min(data.length, Math.floor((i + 1) * step));
          for (let j = a; j < b; j += 4) m = Math.max(m, Math.abs(data[j]));
          p[i] = m;
        }
        peaks = p;
        if (fitDurationFor === name && tl) {
          fitDurationFor = '';
          update({ duration: Math.round(soundEnd(data, audio.sampleRate, audio.duration) * 100) / 100 });
        }
      } catch {
        showError('Forme d’onde indisponible (fichier illisible par le navigateur).');
      }
    })();
  });

  // ---- Lecture : position interpolée entre deux messages du moteur
  let now = $state(performance.now());
  $effect(() => {
    let raf = 0;
    const loop = () => {
      now = performance.now();
      raf = requestAnimationFrame(loop);
    };
    raf = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(raf);
  });
  let pos = $derived.by(() => {
    const tr = dmx.transport;
    const p = tr.playing ? tr.pos + (now - tr.at) / 1000 : tr.pos;
    return Math.max(0, Math.min(p, tl?.duration ?? p));
  });
  const fmt = (t: number) => {
    const m = Math.floor(t / 60);
    const s = t - m * 60;
    return `${m}:${s.toFixed(2).padStart(5, '0')}`;
  };
  let beatLabel = $derived.by(() => {
    if (!tl?.bpm) return '';
    const b = ((pos - tl.offset) * tl.bpm) / 60;
    if (b < 0) return '—';
    return `mesure ${Math.floor(b / 4) + 1} · temps ${(Math.floor(b) % 4) + 1}`;
  });
  const seek = (t: number) => cmd({ t: 'tlSeek', at: Math.max(0, Math.min(t, tl?.duration ?? t)) });

  // ---- Zoom, aimantation
  let pxs = $state(Number(localStorage.getItem('lumidmx.tl.zoom')) || 40);
  $effect(() => localStorage.setItem('lumidmx.tl.zoom', String(pxs)));
  let follow = $state(true);
  type Snap = 'off' | 'beat' | 'half' | 'bar' | 'tenth';
  let snapMode = $state<Snap>((localStorage.getItem('lumidmx.tl.snap') as Snap) ?? 'beat');
  $effect(() => localStorage.setItem('lumidmx.tl.snap', snapMode));
  let gridStep = $derived.by(() => {
    const beat = tl?.bpm ? 60 / tl.bpm : 0;
    if (snapMode === 'tenth') return 0.1;
    if (!beat || snapMode === 'off') return 0;
    return snapMode === 'half' ? beat / 2 : snapMode === 'bar' ? beat * 4 : beat;
  });
  const snap = (t: number) => {
    if (!gridStep) return Math.round(t * 100) / 100;
    const o = snapMode === 'tenth' ? 0 : (tl?.offset ?? 0);
    return Math.max(0, Math.round(((t - o) / gridStep) * 1) * gridStep + o);
  };
  let width = $derived((tl?.duration ?? 60) * pxs);

  // Défilement : suivre la tête de lecture.
  let scroller = $state<HTMLDivElement>();
  $effect(() => {
    const x = pos * pxs;
    if (!follow || !dmx.transport.playing || !scroller) return;
    const view = scroller.clientWidth;
    if (x < scroller.scrollLeft + 40 || x > scroller.scrollLeft + view - 80) scroller.scrollLeft = x - view * 0.25;
  });

  // ---- Règle : graduations
  let ticks = $derived.by(() => {
    const out: { x: number; label: string; major: boolean }[] = [];
    if (!tl) return out;
    if (tl.bpm) {
      const bar = (60 / tl.bpm) * 4;
      const every = Math.max(1, Math.ceil(60 / (bar * pxs))); // une étiquette toutes les ~60 px
      for (let i = 0, t = tl.offset; t <= tl.duration; i++, t = tl.offset + i * bar) {
        if (i % every === 0) out.push({ x: t * pxs, label: String(i + 1), major: true });
        else out.push({ x: t * pxs, label: '', major: false });
      }
    } else {
      const step = [1, 2, 5, 10, 15, 30, 60].find((s) => s * pxs >= 60) ?? 60;
      for (let t = 0; t <= tl.duration; t += step) out.push({ x: t * pxs, label: fmt(t).replace(/\.\d+$/, ''), major: true });
    }
    return out;
  });

  // Forme d'onde dessinée dans un canvas (largeur plafonnée, étirée en CSS).
  let canvas = $state<HTMLCanvasElement>();
  $effect(() => {
    const c = canvas;
    if (!c || !tl) return;
    const w = Math.min(Math.ceil(width), 16000);
    const h = 64;
    c.width = w;
    c.height = h;
    const g = c.getContext('2d')!;
    g.clearRect(0, 0, w, h);
    if (!peaks) return;
    g.fillStyle = '#5b8fd9';
    const secPerPx = (tl.duration / w);
    for (let x = 0; x < w; x++) {
      const a = Math.floor(x * secPerPx * PEAKS_PER_SEC), b = Math.max(a + 1, Math.floor((x + 1) * secPerPx * PEAKS_PER_SEC));
      let m = 0;
      for (let i = a; i < b && i < peaks.length; i++) m = Math.max(m, peaks[i]);
      const y = m * (h / 2);
      g.fillRect(x, h / 2 - y, 1, Math.max(1, y * 2));
    }
  });

  // ---- Clips
  let selected = $state<number | null>(null);
  let sel = $derived(tl?.clips.find((c) => c.id === selected) ?? null);
  /** Clip en cours de déplacement (copie locale jusqu'au relâchement). */
  let draft = $state<Clip | null>(null);
  let lanes = $derived(Math.min(16, Math.max(4, ...(tl?.clips.map((c) => c.lane + 2) ?? [0]))));
  let shown = $derived((tl?.clips ?? []).map((c) => (draft && draft.id === c.id ? draft : c)));

  function targetName(t: ClipTarget): string {
    if (t.kind === 'quick') return `⚡ ${QUICK.find((q) => q[0] === t.id)?.[1] ?? t.id}`;
    if (t.kind === 'chaser') return `↻ ${dmx.chasers.find((c) => c.id === t.id)?.name ?? '?'}`;
    return dmx.scenes.find((s) => s.id === t.id)?.name ?? '?';
  }
  function clipColor(t: ClipTarget): string {
    if (t.kind === 'quick') return t.id === 'blinder' ? '#c9a227' : t.id === 'strobe' ? '#9aa0a6' : '#b05ad6';
    const h = ((t.id as number) * 67) % 360;
    return t.kind === 'chaser' ? `hsl(${h} 45% 38%)` : `hsl(${h} 55% 42%)`;
  }
  const save = (c: Clip) => tl && cmd({ t: 'clipSave', timeline: tl.id, clip: c });
  function freeLane(start: number, len: number, skip = -1): number {
    for (let l = 0; l < 16; l++) {
      if (!tl?.clips.some((c) => c.id !== skip && c.lane === l && c.start < start + len && c.start + c.len > start)) return l;
    }
    return 0;
  }
  function defaultLen() {
    return tl?.bpm ? (60 / tl.bpm) * 4 : 4;
  }
  function addClip(target: ClipTarget, start = snap(pos), lane?: number) {
    if (!tl) return;
    const len = defaultLen();
    save({ id: 0, lane: lane ?? freeLane(start, len), start, len, target, fadeIn: 0, fadeOut: 0, level: 1 });
  }
  function delSelected() {
    if (tl && selected !== null) {
      cmd({ t: 'clipDelete', timeline: tl.id, ids: [selected] });
      selected = null;
    }
  }
  function duplicate() {
    if (!sel) return;
    save({ ...sel, id: 0, start: sel.start + sel.len, lane: freeLane(sel.start + sel.len, sel.len) });
  }

  // Déplacement / redimensionnement à la souris ou au doigt.
  let drag: { mode: 'move' | 'start' | 'end'; x0: number; y0: number; orig: Clip; id: number } | null = null;
  function clipDown(e: PointerEvent, c: Clip) {
    e.stopPropagation();
    selected = c.id;
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    const r = el.getBoundingClientRect();
    const edge = Math.min(8, r.width / 4);
    const mode = e.clientX - r.left < edge ? 'start' : r.right - e.clientX < edge ? 'end' : 'move';
    drag = { mode, x0: e.clientX, y0: e.clientY, orig: { ...c, target: { ...c.target } as ClipTarget }, id: e.pointerId };
  }
  function clipMove(e: PointerEvent) {
    if (!drag || drag.id !== e.pointerId) return;
    const dt = (e.clientX - drag.x0) / pxs;
    const o = drag.orig;
    if (drag.mode === 'move') {
      const start = snap(o.start + dt);
      const lane = Math.max(0, Math.min(15, o.lane + Math.round((e.clientY - drag.y0) / LANE_H)));
      draft = { ...o, start, lane };
    } else if (drag.mode === 'start') {
      const start = Math.min(snap(o.start + dt), o.start + o.len - 0.05);
      draft = { ...o, start, len: o.start + o.len - start };
    } else {
      const end = Math.max(snap(o.start + o.len + dt), o.start + 0.05);
      draft = { ...o, len: end - o.start };
    }
  }
  function clipUp(e: PointerEvent) {
    if (!drag || drag.id !== e.pointerId) return;
    const moved = draft && (draft.start !== drag.orig.start || draft.len !== drag.orig.len || draft.lane !== drag.orig.lane);
    if (moved && draft) save(draft);
    drag = null;
    // Garde l'aperçu jusqu'à la confirmation du moteur.
    setTimeout(() => (draft = null), moved ? 300 : 0);
  }
  function cursorFor(e: PointerEvent) {
    if (drag) return;
    const el = e.currentTarget as HTMLElement;
    const r = el.getBoundingClientRect();
    const edge = Math.min(8, r.width / 4);
    el.style.cursor = e.clientX - r.left < edge || r.right - e.clientX < edge ? 'ew-resize' : 'grab';
  }

  // Règle / forme d'onde : cliquer ou glisser = aller à cette date.
  let scrubbing = false;
  function timeAt(e: PointerEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    return (e.clientX - r.left) / pxs;
  }
  function scrubDown(e: PointerEvent) {
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    scrubbing = true;
    seek(timeAt(e));
  }
  function scrubMove(e: PointerEvent) {
    if (scrubbing) seek(timeAt(e));
  }

  // Glisser une scène de la palette sur une piste.
  function onDragStart(e: DragEvent, target: ClipTarget) {
    e.dataTransfer?.setData('application/x-lumidmx-target', JSON.stringify(target));
  }
  function onLaneDrop(e: DragEvent, lane: number) {
    const raw = e.dataTransfer?.getData('application/x-lumidmx-target');
    if (!raw) return;
    e.preventDefault();
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    addClip(JSON.parse(raw), snap((e.clientX - r.left) / pxs), lane);
  }

  // Clavier : espace = lecture / pause, Suppr = supprimer le clip choisi.
  function onKey(e: KeyboardEvent) {
    const tag = (e.target as HTMLElement)?.tagName;
    if (tag === 'INPUT' || tag === 'SELECT' || tag === 'TEXTAREA') return;
    if (e.ctrlKey || e.metaKey || e.altKey || e.repeat) return;
    // Espace, sauf s'il est déjà affecté à un raccourci (onglet MIDI ⌨).
    if (e.code === 'Space' && !dmx.keyMaps.some((k) => k.key === 'Espace')) {
      e.preventDefault();
      e.stopImmediatePropagation();
      cmd({ t: 'tlToggle' });
    } else if ((e.key === 'Delete' || e.key === 'Backspace') && selected !== null) {
      e.preventDefault();
      delSelected();
    }
  }

  // Tap tempo pour régler le BPM du morceau.
  let taps: number[] = [];
  function tap() {
    const t = performance.now();
    if (taps.length && t - taps[taps.length - 1] > 2000) taps = [];
    taps.push(t);
    if (taps.length > 8) taps.shift();
    if (taps.length >= 3) update({ bpm: Math.round((60000 / ((taps[taps.length - 1] - taps[0]) / (taps.length - 1))) * 10) / 10 });
  }

  let volume = $state(Number(localStorage.getItem('lumidmx.tl.volume') ?? 1));
  $effect(() => {
    localStorage.setItem('lumidmx.tl.volume', String(volume));
    if (dmx.online) cmd({ t: 'tlVolume', v: volume });
  });
  const num = (v: string, d = 0) => (Number.isFinite(+v) && v.trim() !== '' ? +v : d);
</script>

<svelte:window onkeydown={onKey} />

<div class="tlv">
  <div class="bar">
    <select value={dmx.transport.current ?? ''} onchange={(e) => cmd({ t: 'timelineSelect', id: e.currentTarget.value ? +e.currentTarget.value : null })}>
      {#if !dmx.timelines.length}<option value="">— aucune timeline —</option>{/if}
      {#each dmx.timelines as t}<option value={t.id}>{t.name}</option>{/each}
    </select>
    <button onclick={create}>+ Nouvelle</button>
    <button class={['setbtn', { sel: showSet, live: dmx.transport.setlist !== null }]} onclick={() => (showSet = !showSet)}
      title="Enchaînement : plusieurs timelines jouées à la suite">📜 Enchaînement{dmx.setlist.items.length ? ` (${dmx.setlist.items.length})` : ''}</button>
    {#if tl}
      <input class="tname" value={tl.name} title="Nom du morceau" onchange={(e) => rename(e.currentTarget.value)} />
      <button onclick={remove} title="Supprimer la timeline">🗑</button>
      <span class="sep"></span>
      <button onclick={() => fileInput.click()} disabled={uploading}>{uploading ? 'Envoi…' : tl.audio ? '🎵 Changer la musique' : '🎵 Charger une musique (MP3)'}</button>
      {#if tl.audio}
        <span class="music" title={tl.audio}>{tl.audio}</span>
        <button class="small" onclick={() => update({ audio: null })} title="Retirer la musique (show sans musique)">✕</button>
      {/if}
      <input bind:this={fileInput} type="file" accept=".mp3,.wav,.flac" hidden onchange={onAudio} />
      <span class="sep"></span>
      <label title="Tempo du morceau : cale les effets des scènes et la grille">BPM
        <input class="n" type="number" min="20" max="300" step="0.1" placeholder="libre" value={tl.bpm ?? ''}
          onchange={(e) => update({ bpm: e.currentTarget.value.trim() ? num(e.currentTarget.value, 120) : null })} />
      </label>
      <button class="small" onclick={tap} title="Tapez en rythme (3 fois ou plus) pour régler le BPM">TAP</button>
      <button class="small" onclick={() => update({ offset: Math.round(pos * 1000) / 1000 })} title="Le premier temps du morceau tombe à la position actuelle">1er temps ici</button>
      <label title="Durée du show (réglée sur la musique quand on la charge)">Durée
        <input class="n" type="number" min="1" step="0.1" value={tl.duration} onchange={(e) => update({ duration: num(e.currentTarget.value, tl!.duration) })} />s
      </label>
    {/if}
  </div>

  {#if showSet}
    <div class="setlist">
      <div class="setctl">
        <button class="primary" onclick={() => cmd({ t: 'setlistPlay', index: null })} disabled={!dmx.setlist.items.length} title="Relâche d'abord tout ce qui joue en live (playbacks, programmer, effets, boutons rapides)">▶ Jouer l'enchaînement</button>
        <button onclick={() => cmd({ t: 'setlistPrev' })} disabled={dmx.transport.setlist === null} title="Morceau précédent">⏮</button>
        <button onclick={() => cmd({ t: 'setlistNext' })} disabled={!dmx.setlist.items.length} title="Morceau suivant (lancé aussitôt)">⏭ Suivant</button>
        <button onclick={() => cmd({ t: 'tlStop' })} disabled={dmx.transport.setlist === null} title="Arrête l'enchaînement">⏹</button>
        <span class="sep"></span>
        <label title="Le morceau suivant démarre tout seul ; sinon il est prêt et attend ▶ (ou l'action MIDI « Timeline : lecture / pause »)">
          <input type="checkbox" checked={dmx.setlist.auto} onchange={(e) => saveSet({ auto: e.currentTarget.checked })} /> Enchaîner automatiquement
        </label>
        {#if dmx.setlist.auto}
          <label>pause <input class="n" type="number" min="0" max="600" step="0.5" value={dmx.setlist.gap} onchange={(e) => saveSet({ gap: num(e.currentTarget.value, 2) })} />s</label>
        {/if}
        <span class="spacer"></span>
        <span class="hint">Durée totale {fmt(setTotal).replace(/\.\d+$/, '')}</span>
      </div>
      {#if dmx.transport.nextIn !== null}
        <div class="countdown">Morceau suivant dans {dmx.transport.nextIn.toFixed(1)} s — ▶ pour lancer tout de suite</div>
      {/if}
      <ol class="items">
        {#each dmx.setlist.items as id, i}
          <li class={{ cur: dmx.transport.setlist === i, done: dmx.transport.setlist !== null && i < dmx.transport.setlist }}>
            <span class="num">{dmx.transport.setlist === i ? (dmx.transport.playing ? '▶' : '❚❚') : i + 1}</span>
            <button class="tname2" onclick={() => cmd({ t: 'timelineSelect', id })} title="Ouvrir cette timeline (sans la jouer)">{tlName(id)}</button>
            <span class="dur">{fmt(tlDur(id)).replace(/\.\d+$/, '')}</span>
            <button class="small" onclick={() => cmd({ t: 'setlistPlay', index: i })} title="Jouer l'enchaînement à partir d'ici">▶ d'ici</button>
            <button class="small" onclick={() => moveItem(i, -1)} disabled={i === 0} title="Monter">↑</button>
            <button class="small" onclick={() => moveItem(i, 1)} disabled={i === dmx.setlist.items.length - 1} title="Descendre">↓</button>
            <button class="small" onclick={() => saveSet({ items: dmx.setlist.items.filter((_, j) => j !== i) })} title="Retirer de l'enchaînement">✕</button>
          </li>
        {/each}
      </ol>
      <div class="setctl">
        <select bind:value={addId}>
          <option value={null}>{tl ? `${tl.name} (affichée)` : '— timeline —'}</option>
          {#each dmx.timelines as t}<option value={t.id}>{t.name}</option>{/each}
        </select>
        <button onclick={addItem} disabled={!dmx.timelines.length}>+ Ajouter à l'enchaînement</button>
        {#if !dmx.setlist.items.length}<span class="hint">Ajoutez vos morceaux dans l'ordre de passage.</span>{/if}
      </div>
    </div>
  {/if}

  {#if !tl}
    <div class="empty">
      <p>Un show timecodé par morceau : chargez la musique, posez des scènes, chasers et effets dans le temps (ou enregistrez-les en jouant en live), puis lancez la lecture.</p>
      <button class="primary" onclick={create}>+ Nouvelle timeline</button>
    </div>
  {:else}
    <div class="transport">
      <button onclick={() => cmd({ t: 'tlStop' })} title="Arrêt : retour au début, la timeline ne joue plus">⏹</button>
      <button class="play" onclick={() => cmd({ t: 'tlToggle' })} title="Lecture / pause (espace). Au lancement, tout ce qui joue en live est relâché : playbacks, programmer, effets live (éteints), boutons rapides">{dmx.transport.playing ? '⏸' : '▶'}</button>
      <button class={['rec', { on: dmx.transport.recording }]} onclick={() => cmd({ t: 'tlRecord', on: !dmx.transport.recording })}
        title="Enregistrement : pendant la lecture, les playbacks (GO, flash, faders) et boutons rapides joués deviennent des clips">● Rec</button>
      <span class="time">{fmt(pos)} <small>/ {fmt(tl.duration)}</small></span>
      {#if beatLabel}<span class="beat">{beatLabel}</span>{/if}
      {#if dmx.transport.active && !dmx.transport.playing}<span class="hint">sortie figée sur cette date</span>{/if}
      {#if dmx.transport.error}<span class="err" title={dmx.transport.error}>Audio : {dmx.transport.error}</span>{/if}
      <span class="spacer"></span>
      <label title="Aimanter les clips">Aimant
        <select bind:value={snapMode}>
          <option value="off">non</option>
          <option value="tenth">0,1 s</option>
          {#if tl.bpm}<option value="half">½ temps</option><option value="beat">temps</option><option value="bar">mesure</option>{/if}
        </select>
      </label>
      <label>Zoom <input type="range" min="5" max="300" bind:value={pxs} /></label>
      <label><input type="checkbox" bind:checked={follow} /> Suivre</label>
      <label title="Volume de la musique (sortie son du PC)">🔊 <input type="range" min="0" max="1.5" step="0.05" bind:value={volume} /></label>
    </div>

    <div class="scroller" bind:this={scroller}>
      <div class="inner" style:width="{width}px">
        <div class="ruler" role="slider" aria-label="Position" aria-valuenow={pos} tabindex="-1"
          onpointerdown={scrubDown} onpointermove={scrubMove} onpointerup={() => (scrubbing = false)}>
          {#each ticks as t}
            <span class={['tick', { major: t.major }]} style:left="{t.x}px">{t.label}</span>
          {/each}
        </div>
        <div class="wave" role="presentation" onpointerdown={scrubDown} onpointermove={scrubMove} onpointerup={() => (scrubbing = false)}>
          <!-- Largeur = durée du show (pas 100 % : la zone s'élargit à la fenêtre quand le show est court). -->
          <canvas bind:this={canvas} style:width="{width}px"></canvas>
          {#if !tl.audio}<span class="nowave">Pas de musique : le show suit l'horloge interne.</span>{/if}
        </div>
        <div class="lanes" style:height="{lanes * LANE_H}px">
          {#if gridStep && gridStep * pxs >= 6}
            <div class="grid" style:background-size="{gridStep * pxs}px 100%" style:background-position-x="{((snapMode === 'tenth' ? 0 : tl.offset) % gridStep) * pxs}px"></div>
          {/if}
          {#each Array.from({ length: lanes }, (_, l) => l) as l}
            <div class="lane" role="list" style:top="{l * LANE_H}px"
              ondragover={(e) => e.preventDefault()} ondrop={(e) => onLaneDrop(e, l)}
              onpointerdown={() => (selected = null)}></div>
          {/each}
          {#each shown as c (c.id)}
            <div
              class={['clip', { sel: c.id === selected }]}
              role="button"
              tabindex="0"
              style:left="{c.start * pxs}px"
              style:width="{Math.max(4, c.len * pxs)}px"
              style:top="{c.lane * LANE_H + 3}px"
              style:height="{LANE_H - 6}px"
              style:background={clipColor(c.target)}
              title="{targetName(c.target)} — {fmt(c.start)} → {fmt(c.start + c.len)}"
              onpointerdown={(e) => clipDown(e, c)}
              onpointermove={(e) => (drag ? clipMove(e) : cursorFor(e))}
              onpointerup={clipUp}
            >
              <span class="env" style:clip-path="polygon(0 100%, {(c.fadeIn / c.len) * 100}% {100 - c.level * 100}%, {100 - (c.fadeOut / c.len) * 100}% {100 - c.level * 100}%, 100% 100%)"></span>
              <span class="cname">{targetName(c.target)}</span>
            </div>
          {/each}
          <div class="head" style:left="{pos * pxs}px"></div>
        </div>
      </div>
    </div>

    <div class="bottom">
      <section class="palette">
        <h3>Ajouter à la tête de lecture <small>(ou glisser sur une piste)</small></h3>
        <div class="items">
          {#each dmx.scenes as s (s.id)}
            <button draggable="true" ondragstart={(e) => onDragStart(e, { kind: 'scene', id: s.id })} onclick={() => addClip({ kind: 'scene', id: s.id })}
              style:border-left-color={clipColor({ kind: 'scene', id: s.id })}>{s.name}{s.effects ? ' ✺' : ''}</button>
          {/each}
          {#each dmx.chasers as c (c.id)}
            <button draggable="true" ondragstart={(e) => onDragStart(e, { kind: 'chaser', id: c.id })} onclick={() => addClip({ kind: 'chaser', id: c.id })}
              style:border-left-color={clipColor({ kind: 'chaser', id: c.id })}>↻ {c.name}</button>
          {/each}
          {#each QUICK as [k, label]}
            <button draggable="true" ondragstart={(e) => onDragStart(e, { kind: 'quick', id: k })} onclick={() => addClip({ kind: 'quick', id: k })}
              style:border-left-color={clipColor({ kind: 'quick', id: k })}>⚡ {label}</button>
          {/each}
          {#if !dmx.scenes.length}<p class="hint">Enregistrez des scènes (Programmer → Enregistrer scène ; cochez « effets » pour y inclure les FX) pour les poser ici.</p>{/if}
        </div>
      </section>
      <section class="inspector">
        {#if sel}
          <h3>{targetName(sel.target)}</h3>
          <div class="fields">
            <label>Début <input type="number" step="0.01" min="0" value={sel.start.toFixed(2)} onchange={(e) => save({ ...sel!, start: num(e.currentTarget.value, sel!.start) })} />s</label>
            <label>Durée <input type="number" step="0.01" min="0.05" value={sel.len.toFixed(2)} onchange={(e) => save({ ...sel!, len: num(e.currentTarget.value, sel!.len) })} />s</label>
            <label>Fondu entrée <input type="number" step="0.1" min="0" value={sel.fadeIn} onchange={(e) => save({ ...sel!, fadeIn: num(e.currentTarget.value) })} />s</label>
            <label>Fondu sortie <input type="number" step="0.1" min="0" value={sel.fadeOut} onchange={(e) => save({ ...sel!, fadeOut: num(e.currentTarget.value) })} />s</label>
            <label>Niveau <input type="range" min="0" max="1" step="0.01" value={sel.level} onchange={(e) => save({ ...sel!, level: +e.currentTarget.value })} />{Math.round(sel.level * 100)}%</label>
            <label>Piste <input type="number" min="1" max="16" value={sel.lane + 1} onchange={(e) => save({ ...sel!, lane: Math.max(0, num(e.currentTarget.value, 1) - 1) })} /></label>
          </div>
          <div class="actions">
            <button onclick={() => seek(sel!.start)}>⇤ Aller au début</button>
            <button onclick={duplicate}>Dupliquer après</button>
            <button class="danger" onclick={delSelected}>Supprimer</button>
          </div>
          <p class="hint">Piste du haut prioritaire (couleurs, positions) ; les intensités s'additionnent (HTP). Glisser le clip pour le déplacer, ses bords pour le raccourcir.</p>
        {:else}
          <h3>Clip</h3>
          <p class="hint">
            Cliquez un clip pour régler ses fondus et son niveau. Cliquez sur la règle ou la forme d'onde pour vous déplacer.
            Espace : lecture / pause. ● Rec + ▶ : jouez vos playbacks et boutons rapides en live, ils s'inscrivent dans la timeline.
            Les effets suivent le BPM du morceau ; les playbacks joués en live passent par-dessus la timeline.
          </p>
        {/if}
      </section>
    </div>
  {/if}
</div>

<style>
  .tlv {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .bar,
  .transport {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    padding: 8px 14px;
    border-bottom: 1px solid var(--line);
    font-size: 13px;
  }
  .bar label,
  .transport label {
    display: flex;
    align-items: center;
    gap: 4px;
    color: var(--muted);
  }
  .sep {
    width: 1px;
    height: 22px;
    background: var(--line);
  }
  .spacer {
    flex: 1;
  }
  .small {
    padding: 3px 8px;
    font-size: 12px;
  }
  .music {
    max-width: 22ch;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--accent);
  }
  .n {
    width: 70px;
  }
  .tname {
    width: 160px;
  }
  .setbtn.sel {
    border-color: var(--accent);
  }
  .setbtn.live {
    background: var(--accent);
    color: #111;
  }
  .setlist {
    border-bottom: 1px solid var(--line);
    padding: 8px 14px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    background: var(--panel);
    font-size: 13px;
  }
  .setctl {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .setctl label {
    display: flex;
    align-items: center;
    gap: 4px;
    color: var(--muted);
  }
  .countdown {
    color: var(--accent);
    font-weight: 600;
  }
  .setlist .items {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
    max-height: 30vh;
    overflow-y: auto;
  }
  .setlist li {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 3px 6px;
    border-radius: 6px;
    border: 1px solid transparent;
  }
  .setlist li.cur {
    border-color: var(--accent);
    background: #f5a62318;
  }
  .setlist li.done {
    opacity: 0.55;
  }
  .setlist .num {
    width: 2.2em;
    text-align: right;
    font-family: var(--mono);
    color: var(--muted);
  }
  .setlist li.cur .num {
    color: var(--accent);
  }
  .tname2 {
    flex: 1;
    text-align: left;
    background: transparent;
    border-color: transparent;
    font-weight: 600;
  }
  .setlist .dur {
    font-family: var(--mono);
    color: var(--muted);
    width: 5ch;
  }
  .empty {
    padding: 30px;
    max-width: 640px;
    color: var(--muted);
  }
  .transport .play {
    font-size: 18px;
    padding: 4px 16px;
  }
  .rec.on {
    background: var(--master);
    border-color: var(--master);
    color: #fff;
  }
  .time {
    font: 600 20px var(--mono);
    min-width: 9ch;
  }
  .time small {
    font-size: 12px;
    color: var(--muted);
  }
  .beat {
    font: 12px var(--mono);
    color: var(--accent);
  }
  .hint {
    color: var(--muted);
    font-size: 12px;
  }
  .err {
    color: var(--warn);
    max-width: 40ch;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .scroller {
    overflow-x: auto;
    overflow-y: auto;
    border-bottom: 1px solid var(--line);
    flex: 0 1 auto;
    max-height: 60vh;
  }
  .inner {
    position: relative;
    min-width: 100%;
  }
  .ruler {
    position: relative;
    height: 22px;
    background: var(--panel);
    border-bottom: 1px solid var(--line);
    cursor: col-resize;
    touch-action: none;
  }
  .tick {
    position: absolute;
    top: 0;
    bottom: 0;
    border-left: 1px solid #ffffff22;
    font: 10px var(--mono);
    color: var(--muted);
    padding-left: 3px;
    padding-top: 4px;
    white-space: nowrap;
  }
  .tick.major {
    border-left-color: #ffffff55;
  }
  .wave {
    position: relative;
    height: 64px;
    background: #0b1220;
    cursor: col-resize;
    touch-action: none;
  }
  .wave canvas {
    height: 100%;
    display: block;
  }
  .nowave {
    position: absolute;
    left: 10px;
    top: 22px;
    font-size: 12px;
    color: var(--muted);
  }
  .lanes {
    position: relative;
  }
  .grid {
    position: absolute;
    inset: 0;
    background-image: linear-gradient(to right, #ffffff14 1px, transparent 1px);
    pointer-events: none;
  }
  .lane {
    position: absolute;
    left: 0;
    right: 0;
    height: 40px;
    border-bottom: 1px solid #ffffff10;
  }
  .clip {
    position: absolute;
    border-radius: 5px;
    overflow: hidden;
    border: 1px solid #0006;
    touch-action: none;
    user-select: none;
    box-sizing: border-box;
  }
  .clip.sel {
    outline: 2px solid var(--accent);
    z-index: 2;
  }
  .env {
    position: absolute;
    inset: 0;
    background: #ffffff30;
    pointer-events: none;
  }
  .cname {
    position: relative;
    font-size: 12px;
    font-weight: 600;
    padding: 2px 6px;
    white-space: nowrap;
    display: block;
    text-shadow: 0 1px 2px #000a;
    pointer-events: none;
  }
  .head {
    position: absolute;
    top: -86px;
    bottom: 0;
    width: 2px;
    margin-left: -1px;
    background: #ff4d4f;
    pointer-events: none;
    z-index: 3;
  }
  .bottom {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1.3fr) minmax(0, 1fr);
    gap: 12px;
    padding: 10px 14px;
    overflow: auto;
  }
  h3 {
    margin: 0 0 8px;
    font-size: 13px;
  }
  h3 small {
    font-weight: normal;
    color: var(--muted);
  }
  .items {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .items button {
    border-left: 5px solid;
    font-size: 12px;
    padding: 5px 10px;
  }
  .fields {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 6px 12px;
    font-size: 13px;
  }
  .fields label {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--muted);
  }
  .fields input[type='number'] {
    width: 80px;
  }
  .actions {
    display: flex;
    gap: 6px;
    margin: 10px 0 6px;
    flex-wrap: wrap;
  }
</style>
