<script lang="ts">
  // Enregistrement vidéo de la vue 3D (MP4 si le navigateur sait l'encoder, sinon WebM), avec le son
  // de la musique de la timeline : la musique est relue ici, calée sur la position du moteur, et
  // envoyée seulement dans le fichier (pas sur les haut-parleurs : le PC du moteur la joue déjà).
  //
  // Chaîne : canvas WebGL → captureStream(30 i/s) → MediaStream (+ piste audio d'un
  // MediaStreamAudioDestinationNode) → MediaRecorder → morceaux (Blob) → fichier téléchargé.
  // Le moteur reste maître du temps : la musique est un AudioBuffer décodé localement, (re)lancé à
  // la position du transport à chaque lecture / pause / saut, et recalé s'il dérive de plus de 120 ms.
  import { dmx, cmd, showError } from '../dmx.svelte';
  import type { Stage3D } from './Stage3D';

  let { s3d }: { s3d: Stage3D | null } = $props();

  // Formats par ordre de préférence : MP4 H.264 + AAC (Chrome / Edge récents, Safari), sinon WebM.
  const TYPES = [
    'video/mp4;codecs=avc1.640028,mp4a.40.2',
    'video/mp4;codecs=avc1.42E01E,mp4a.40.2',
    'video/mp4;codecs=avc1,opus',
    'video/mp4',
    'video/webm;codecs=vp9,opus',
    'video/webm;codecs=vp8,opus',
    'video/webm',
  ];
  const mime = typeof MediaRecorder !== 'undefined' ? (TYPES.find((t) => MediaRecorder.isTypeSupported(t)) ?? '') : '';
  const ext = mime.startsWith('video/mp4') ? 'mp4' : 'webm';

  let menu = $state(false);
  let withSound = $state(localStorage.getItem('lumidmx.rec.sound') !== '0');
  $effect(() => localStorage.setItem('lumidmx.rec.sound', withSound ? '1' : '0'));
  let quality = $state<'hd' | 'max'>((localStorage.getItem('lumidmx.rec.quality') as 'hd' | 'max') ?? 'hd');
  $effect(() => localStorage.setItem('lumidmx.rec.quality', quality));

  let recording = $state(false);
  let started = $state(0);
  let now = $state(0);
  let wholeShow = $state(false);
  let sawPlaying = false;
  let rec: MediaRecorder | null = null;
  let chunks: Blob[] = [];
  let tracks: MediaStreamTrack[] = [];
  let tick: ReturnType<typeof setInterval> | undefined;
  let fileTitle = '';

  // ---- Son : musique de la timeline relue en suivant le moteur
  let actx: AudioContext | null = null;
  let dest: MediaStreamAudioDestinationNode | null = null;
  let buffer: AudioBuffer | null = null;
  let bufferFor = '';
  let src: AudioBufferSourceNode | null = null;
  let srcPos = 0; // position du morceau au démarrage de la source
  let srcAt = 0; // actx.currentTime au démarrage

  let tl = $derived(dmx.timelines.find((t) => t.id === dmx.transport.current));

  /** Télécharge et décode la musique de la timeline courante (gardée en cache tant qu'elle ne change pas). */
  async function loadMusic(): Promise<boolean> {
    const name = tl?.audio;
    if (!name || !actx) return false;
    if (bufferFor === name && buffer) return true;
    const data = await (await fetch(`/audio/${encodeURIComponent(name)}`)).arrayBuffer();
    buffer = await actx.decodeAudioData(data);
    bufferFor = name;
    return true;
  }
  function stopSource() {
    try {
      src?.stop();
    } catch {
      /* déjà arrêtée */
    }
    src?.disconnect();
    src = null;
  }
  /** Position actuelle du moteur (interpolée depuis le dernier message). */
  const enginePos = () => {
    const t = dmx.transport;
    return t.playing ? t.pos + (performance.now() - t.at) / 1000 : t.pos;
  };
  /**
   * Cale la source audio sur le moteur. Un AudioBufferSourceNode ne se démarre qu'une fois : pour
   * sauter ou reprendre, on en recrée un à la bonne position.
   */
  function syncSound() {
    if (!recording || !actx || !dest || !buffer || bufferFor !== tl?.audio) return stopSource();
    if (!dmx.transport.playing) return stopSource();
    const want = enginePos();
    const have = src ? srcPos + (actx.currentTime - srcAt) : -1;
    if (src && Math.abs(have - want) < 0.12) return; // calé
    stopSource();
    if (want >= buffer.duration) return;
    src = actx.createBufferSource();
    src.buffer = buffer;
    src.connect(dest);
    srcPos = want;
    srcAt = actx.currentTime;
    src.start(0, Math.max(0, want));
  }
  $effect(() => {
    // À chaque message de lecture du moteur (lecture, pause, recherche, autre morceau).
    void [dmx.transport.playing, dmx.transport.pos, dmx.transport.current, dmx.transport.at];
    if (!recording) return;
    if (tl?.audio && bufferFor !== tl.audio && actx) loadMusic().then(syncSound).catch(() => {});
    else syncSound();
    // « Tout le morceau » : arrêt automatique à la fin (pause du moteur après la lecture).
    if (wholeShow) {
      if (dmx.transport.playing) sawPlaying = true;
      else if (sawPlaying) setTimeout(stop, 1200); // une seconde de plus pour le fondu final
    }
  });

  /** Démarre l'enregistrement ; `whole` : tout le morceau (retour au début, lecture, arrêt automatique). */
  async function start(whole: boolean) {
    menu = false;
    if (!s3d) return;
    if (!mime) return showError('Ce navigateur ne sait pas enregistrer de vidéo (MediaRecorder).');
    if (whole && !tl) return showError("Choisissez d'abord une timeline (onglet Timeline).");
    const canvas = s3d.renderer.domElement;
    const video = canvas.captureStream(30);
    tracks = [...video.getVideoTracks()];
    const stream = new MediaStream(tracks);
    if (withSound && tl?.audio) {
      try {
        actx = new AudioContext();
        dest = actx.createMediaStreamDestination();
        await loadMusic();
        // Piste muette tant que rien ne joue : le fichier garde une piste son continue.
        for (const t of dest.stream.getAudioTracks()) {
          stream.addTrack(t);
          tracks.push(t);
        }
      } catch {
        showError('Son indisponible : la vidéo sera muette.');
      }
    }
    const px = canvas.width * canvas.height;
    const bits = (quality === 'max' ? 0.25 : 0.12) * px * 30; // ≈ bits par pixel et par image
    chunks = [];
    try {
      rec = new MediaRecorder(stream, { mimeType: mime, videoBitsPerSecond: Math.round(Math.min(40e6, Math.max(4e6, bits))), audioBitsPerSecond: 192000 });
    } catch (e) {
      cleanup();
      return showError(`Enregistrement impossible : ${(e as Error).message}`);
    }
    // Un morceau par seconde (rec.start(1000)) : rien de perdu si l'enregistrement est long.
    rec.ondataavailable = (e) => e.data.size && chunks.push(e.data);
    rec.onstop = save;
    fileTitle = whole && tl ? tl.name : (tl?.name ?? 'Vue 3D');
    rec.start(1000);
    recording = true;
    wholeShow = whole;
    sawPlaying = false;
    started = performance.now();
    now = started;
    tick = setInterval(() => (now = performance.now()), 250);
    if (whole) {
      // Du début : on se place à 0, puis lecture (la vidéo commence au noir du début du show).
      cmd({ t: 'tlSeek', at: 0 });
      setTimeout(() => cmd({ t: 'tlPlay' }), 400);
    } else {
      syncSound();
    }
  }

  /** Arrête ; le fichier est assemblé et téléchargé dans rec.onstop (save). */
  function stop() {
    if (!recording) return;
    recording = false;
    wholeShow = false;
    clearInterval(tick);
    stopSource();
    if (rec && rec.state !== 'inactive') rec.stop();
  }

  function cleanup() {
    for (const t of tracks) t.stop();
    tracks = [];
    stopSource();
    actx?.close();
    actx = null;
    dest = null;
    buffer = null;
    bufferFor = '';
    rec = null;
  }

  /** Assemble les morceaux et déclenche le téléchargement (lien temporaire sur une URL blob). */
  function save() {
    const blob = new Blob(chunks, { type: mime.split(';')[0] });
    chunks = [];
    cleanup();
    if (!blob.size) return showError('Vidéo vide : la vue 3D était-elle visible pendant l’enregistrement ?');
    const d = new Date();
    const stamp = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')} ${String(d.getHours()).padStart(2, '0')}h${String(d.getMinutes()).padStart(2, '0')}`;
    const name = `LumiDMX 3D - ${fileTitle.replace(/[\\/:*?"<>|]/g, '-')} - ${stamp}.${ext}`;
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download = name;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(a.href), 60000);
  }

  $effect(() => () => {
    // Composant retiré (changement d'onglet) : on termine proprement l'enregistrement en cours.
    if (recording) stop();
  });

  const clock = (ms: number) => {
    const s = Math.floor(ms / 1000);
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
  };
</script>

<span class="rec">
  {#if recording}
    <button class="on" onclick={stop} title="Arrêter et télécharger la vidéo">⏹ {clock(now - started)}{wholeShow ? ' · morceau' : ''}</button>
  {:else}
    <button onclick={() => (menu = !menu)} title="Enregistrer une vidéo de la vue 3D ({ext.toUpperCase()})" disabled={!s3d}>⏺ Vidéo</button>
  {/if}
  {#if menu && !recording}
    <div class="menu" role="dialog" aria-label="Enregistrer une vidéo">
      <button class="primary" onclick={() => start(false)}>⏺ Enregistrer maintenant</button>
      <button onclick={() => start(true)} disabled={!tl} title={tl ? '' : "Choisissez d'abord une timeline"}>
        ⏺ Tout le morceau {tl ? `« ${tl.name} »` : ''} (du début, arrêt automatique)
      </button>
      <label><input type="checkbox" bind:checked={withSound} disabled={!tl?.audio} /> Avec le son{tl?.audio ? '' : ' (pas de musique sur la timeline choisie)'}</label>
      <label>Qualité
        <select bind:value={quality}><option value="hd">bonne</option><option value="max">maximale (fichier plus lourd)</option></select>
      </label>
      <p>
        Format : <b>{ext.toUpperCase()}</b>{ext === 'webm' ? ' (MP4 non pris en charge par ce navigateur ; lisible par VLC, convertible en MP4)' : ''}.
        La vidéo reprend la vue telle qu'affichée (taille de la fenêtre) : passez en ▶ Live ou en plein écran pour une image plus grande, sans sélection.
        Gardez la vue visible pendant l'enregistrement.
      </p>
    </div>
  {/if}
</span>

<style>
  .rec {
    position: relative;
    display: inline-flex;
    pointer-events: auto; /* la barre d'outils de la vue 3D laisse passer les clics vers la scène */
  }
  .on {
    background: var(--master);
    border-color: var(--master);
    color: #fff;
    font-family: var(--mono);
  }
  .menu {
    position: absolute;
    top: calc(100% + 6px);
    left: 0;
    z-index: 20;
    width: 340px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 10px;
    box-shadow: 0 6px 20px #000a;
    font-size: 13px;
  }
  .menu button {
    text-align: left;
  }
  .menu label {
    display: flex;
    gap: 6px;
    align-items: center;
    color: var(--muted);
  }
  .menu p {
    margin: 0;
    font-size: 12px;
    color: var(--muted);
  }
</style>
