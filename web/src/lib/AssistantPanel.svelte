<script lang="ts">
  // « Connecter une IA » (onglet Projet) : inscrit LumiDMX dans les réglages de Claude ou de ChatGPT
  // (fait par le moteur, /api/assistants), montre si l'assistant est en ligne, et propose des
  // demandes toutes prêtes. Réservé au PC où tourne LumiDMX : l'assistant s'y trouve aussi.
  type State = 'absent' | 'unreadable' | 'off' | 'outdated' | 'ready';
  interface App { id: 'claude' | 'chatgpt'; state: State; online: boolean; files: string[] }
  interface Status { apps: App[]; others: string[]; command: string; args: string[] }

  const LABEL = { claude: 'Claude', chatgpt: 'ChatGPT' };
  const DOWNLOAD = { claude: 'https://claude.com/download', chatgpt: 'https://chatgpt.com/download' };
  const PROMPTS = [
    ['Découvrir', 'Avec LumiDMX, regarde mon installation et décris-moi mes projecteurs, sans rien modifier.'],
    ['Première scène', 'Avec LumiDMX, crée une ambiance bleue et calme avec tous mes projecteurs, puis montre-la-moi.'],
    ['Plan de feu', 'Voici mon plan de feu. Fais le patch et une première vue 3D dans LumiDMX. Montre-moi d’abord ce que tu as relevé, sans rien modifier.'],
    ['Show sur une musique', 'Avec LumiDMX, prépare un show pour la musique de ma timeline. Montre-moi d’abord son découpage.'],
  ];

  let open = $state(false);
  let status = $state<Status | null>(null);
  let error = $state('');
  let busy = $state('');
  /** Réglage modifié depuis l'ouverture : l'application doit être relancée. */
  let restart = $state<Record<string, boolean>>({});
  let copied = $state('');

  async function call(method: 'GET' | 'POST', query = '') {
    const r = await fetch(`/api/assistants${query}`, { method });
    const text = await r.text();
    if (!r.ok) throw new Error(text || `erreur ${r.status}`);
    status = JSON.parse(text);
    for (const a of status!.apps) if (a.online) restart[a.id] = false;
  }

  // Panneau ouvert : état relu toutes les 3 s (voyant « en ligne »).
  $effect(() => {
    if (!open) return;
    const load = () => call('GET').then(() => (error = busy ? error : ''), (e) => !busy && !status && (error = (e as Error).message));
    load();
    const timer = setInterval(load, 3000);
    return () => clearInterval(timer);
  });

  async function set(a: App, on: boolean) {
    busy = a.id;
    error = '';
    try {
      await call('POST', `?id=${a.id}&on=${on ? 1 : 0}`);
      restart[a.id] = on;
    } catch (e) {
      alert(`${LABEL[a.id]} : ${(e as Error).message}`);
    }
    busy = '';
  }

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      copied = text;
      setTimeout(() => copied === text && (copied = ''), 1500);
    } catch {
      prompt('Copier ce texte (Ctrl+C) :', text);
    }
  }

  const light = (a: App) =>
    a.online ? 'en ligne' : a.state === 'ready' ? (restart[a.id] ? 'à relancer' : 'réglé, pas en ligne') : a.state === 'outdated' ? 'à mettre à jour' : a.state === 'absent' ? 'introuvable' : a.state === 'unreadable' ? 'réglages illisibles' : 'pas connecté';
</script>

<div class="head">
  <div>
    <span class="label">Créer ses lumières en discutant</span>
    <h3>Assistant IA</h3>
  </div>
  <button class={[{ primary: !open }]} onclick={() => (open = !open)}>{open ? 'Fermer' : 'Connecter une IA'}</button>
</div>

{#if open}
  {#if error}
    <p class="err">{error}</p>
  {:else if status}
    <p class="hint">
      Il faut l'application de bureau de l'assistant, installée sur ce PC. Son abonnement suffit : pas de clé ni de
      paiement en plus de ce que prévoit votre formule.
    </p>
    {#each status.apps as a (a.id)}
      <div class="app">
        <div class="row">
          <span class={['dot', { on: a.online, wait: !a.online && (a.state === 'ready' || a.state === 'outdated'), bad: a.state === 'unreadable' }]}></span>
          <b>{LABEL[a.id]}</b>
          <span class="state">{light(a)}</span>
          <span class="grow"></span>
          {#if a.state === 'off'}
            <button class="primary" disabled={!!busy} onclick={() => set(a, true)}>Connecter</button>
          {:else if a.state === 'outdated'}
            <button class="primary" disabled={!!busy} onclick={() => set(a, true)}>Mettre à jour</button>
          {/if}
          {#if a.state === 'ready' || a.state === 'outdated'}
            <button disabled={!!busy} onclick={() => set(a, false)}>Déconnecter</button>
          {/if}
        </div>
        {#if a.state === 'absent'}
          <p class="hint">
            <a href={DOWNLOAD[a.id]} target="_blank" rel="noreferrer">Installer l'application {LABEL[a.id]}</a>, l'ouvrir une
            fois, puis revenir ici.
          </p>
        {:else if a.state === 'unreadable'}
          <p class="hint">
            Son fichier de réglages contient une erreur ; LumiDMX n'y touche pas. À corriger : {a.files.join(' ; ')}
          </p>
        {:else if a.state === 'off'}
          <p class="hint">
            {a.id === 'claude' ? 'Quittez d’abord Claude complètement (clic droit sur son icône près de l’horloge › Quitter), puis cliquez.' : 'Quittez d’abord ChatGPT, puis cliquez.'}
            LumiDMX s'ajoute à ses réglages, garde les autres et en fait une copie.
          </p>
        {:else if a.state === 'outdated'}
          <p class="hint">LumiDMX ou ses données ont changé de place depuis le dernier réglage.</p>
        {:else if !a.online}
          <p class="hint">
            {#if a.id === 'claude'}
              Ouvrez Claude (s'il était ouvert, quittez-le complètement avant : clic droit sur son icône près de
              l'horloge › Quitter). Ce voyant passe au vert quand il est relié.
            {:else}
              Ouvrez ChatGPT (s'il était ouvert, quittez-le avant) et commencez une conversation. Ce voyant passe au
              vert quand il est relié.
            {/if}
          </p>
        {/if}
      </div>
    {/each}
    {#if status.others.length}<p class="hint">Aussi en ligne : {status.others.join(', ')}.</p>{/if}

    <div>
      <h4>À lui demander</h4>
      {#each PROMPTS as [title, text]}
        <div class="ask">
          <span><b>{title}</b> « {text} »</span>
          <button onclick={() => copy(text)}>{copied === text ? 'Copié' : 'Copier'}</button>
        </div>
      {/each}
    </div>

    <details>
      <summary>Réglage à la main, ou autre assistant (Gemini CLI, Copilot, Cursor…)</summary>
      <p class="hint">Ajouter un serveur MCP de type STDIO, nommé « lumidmx », avec :</p>
      <div class="ask"><code>{status.command}</code><button onclick={() => copy(status!.command)}>{copied === status.command ? 'Copié' : 'Copier'}</button></div>
      <p class="hint">Arguments, un par ligne :</p>
      <div class="ask"><code class="lines">{status.args.join('\n')}</code></div>
    </details>
  {:else}
    <p class="hint">Recherche des applications…</p>
  {/if}
{/if}

<style>
  .head, .row, .ask { display: flex; align-items: center; gap: 10px; }
  .head { justify-content: space-between; }
  .label, .hint { font-size: 12px; color: var(--muted); }
  .hint, .err { margin: 0; }
  .err { color: #ff8a80; font-size: 13px; }
  h3 { margin: 2px 0 0; font-size: 16px; }
  h4 { margin: 4px 0 6px; font-size: 13px; }
  .app { border: 1px solid var(--line); border-radius: 8px; padding: 10px; display: flex; flex-direction: column; gap: 6px; }
  .grow { flex: 1; }
  .state { font-size: 12px; color: var(--muted); }
  .dot { width: 9px; height: 9px; border-radius: 50%; background: #555; flex: none; }
  .dot.on { background: #35c46a; }
  .dot.wait { background: #e0a030; }
  .dot.bad { background: #e05050; }
  .primary { background: var(--accent); border-color: var(--accent); color: #111; font-weight: 600; }
  .ask { justify-content: space-between; padding: 5px 0; font-size: 13px; }
  .ask button { flex: none; }
  code { font: 12px var(--mono); overflow-wrap: anywhere; }
  .lines { white-space: pre-wrap; }
  summary { cursor: pointer; font-size: 12px; color: var(--muted); }
</style>
