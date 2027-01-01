<script lang="ts">
  // Projets : nouveau, ouvrir, enregistrer, enregistrer sous, exporter, importer, supprimer.
  // Lit dmx.project (nom, modifié) et dmx.projects (liste) ; les actions passent par
  // project.ts (commandes projectSave / projectNew / projectOpen / projectDelete).
  // Export et import passent par HTTP (/api/project/export, /api/project/import) : un paquet
  // .lumidmx contient le projet, ses fixtures, ses musiques, ses gobos et ses formes 3D.
  import { android } from './platform';
  import { dmx, cmd } from './dmx.svelte';
  import { saveProject, newProject, openProject, deleteProject, importProject, confirmDiscard, packageContents, describe } from './project';

  import AssistantPanel from './AssistantPanel.svelte';
  import QuickSettings from './QuickSettings.svelte';
  import PhonePanel from './PhonePanel.svelte';
  import { view3d, setView3d } from './use3d.svelte';

  let phonePanel = $state(false);

  let fileInput: HTMLInputElement;

  const fmt = new Intl.DateTimeFormat('fr-FR', { dateStyle: 'medium', timeStyle: 'short' });

  // Version du moteur, affichée en bas de l'onglet.
  let version = $state('');
  $effect(() => {
    fetch('/api/info').then((r) => r.json()).then((i) => (version = i.version ?? ''), () => {});
  });

  // Export / import : opération en cours, compte rendu, ou choix à faire (éléments différents sur ce PC).
  let busy = $state('');
  let report = $state<{ text: string; missing: string[]; error?: boolean } | null>(null);
  let choice = $state<{ file: File; conflicts: string[] } | null>(null);

  async function run(label: string, work: () => Promise<void>) {
    busy = label;
    report = null;
    choice = null;
    try {
      await work();
    } catch (e) {
      report = { text: e instanceof TypeError ? 'Moteur injoignable, ou fichier illisible.' : (e as Error).message, missing: [], error: true };
    }
    busy = '';
  }

  const exportPackage = () =>
    run('Préparation du paquet…', async () => {
      const c = await packageContents();
      const a = document.createElement('a');
      a.href = '/api/project/export';
      a.download = '';
      a.click();
      const size = c.bytes >= 1e5 ? ` (${(c.bytes / 1e6).toLocaleString('fr-FR', { maximumFractionDigits: 1 })} Mo)` : '';
      report = { text: `Paquet : le projet${describe(c) ? `, ${describe(c)}` : ''}${size}. Le téléchargement démarre.`, missing: c.missing };
    });

  const doImport = (file: File, replace?: boolean) =>
    run(`Import de « ${file.name} »…`, async () => {
      const r = await importProject(file, replace);
      if ('conflicts' in r) {
        choice = { file, conflicts: r.conflicts };
        return;
      }
      const added = describe(r.added);
      report = { text: `« ${r.name} » est importé et ouvert. ${added ? `Ajouté sur ce PC : ${added}.` : 'Rien d’autre à ajouter sur ce PC.'}`, missing: r.missing };
    });

  function onFile(e: Event) {
    const f = (e.currentTarget as HTMLInputElement).files?.[0];
    if (f && confirmDiscard(`Importer « ${f.name} »`)) doImport(f);
    fileInput.value = '';
  }
</script>

<div class="proj">
  <section class="current">
    <div class="title">
      <span class="label">Projet en cours</span>
      <h2>
        {dmx.project.name ?? 'Sans titre'}
        {#if dmx.project.dirty}<span class="dirty" title="Modifications non enregistrées">● modifié</span>{/if}
      </h2>
      <span class="meta">{dmx.patch.length} fixtures · {dmx.groups.length} groupes</span>
    </div>
    <div class="actions">
      <button class="primary" onclick={() => saveProject()}>Enregistrer <kbd>Ctrl+S</kbd></button>
      <button onclick={() => saveProject(true)}>Enregistrer sous…</button>
      <button onclick={newProject}>Nouveau</button>
      <span class="sep"></span>
      <button disabled={!!busy} onclick={exportPackage}>Exporter le paquet complet</button>
      <button disabled={!!busy} onclick={() => fileInput.click()}>Importer…</button>
      <input bind:this={fileInput} type="file" accept=".lumidmx,.json,.zip" hidden onchange={onFile} />
    </div>
    {#if busy}
      <p class="io" role="status">{busy}</p>
    {:else if choice}
      <div class="io warn" role="alertdialog" aria-label="Éléments différents sur ce PC">
        <p>Ce PC a déjà ces éléments, mais dans une version différente de celle du paquet :</p>
        <ul class="plain">
          {#each choice.conflicts as c}<li>{c}</li>{/each}
        </ul>
        <p>
          Ils servent à tous les projets de ce PC. Prendre ceux du paquet rend le projet identique au PC d'origine, mais
          peut changer vos autres projets.
        </p>
        <div class="actions">
          <button class="primary" onclick={() => doImport(choice!.file, true)}>Prendre ceux du paquet</button>
          <button onclick={() => doImport(choice!.file, false)}>Garder ceux de ce PC</button>
          <button onclick={() => (choice = null)}>Annuler l'import</button>
        </div>
      </div>
    {:else if report}
      <div class={['io', { warn: report.error || report.missing.length > 0 }]} role="status">
        <p>{report.text}</p>
        {#if report.missing.length}
          <p>Introuvable sur ce PC :</p>
          <ul class="plain">
            {#each report.missing as m}<li>{m}</li>{/each}
          </ul>
        {/if}
      </div>
    {/if}
    <p class="hint">
      Tout est sauvegardé automatiquement en secours : au redémarrage, vous retrouvez l'état exact, même sans avoir
      enregistré.
    </p>
    <p class="hint">
      Le paquet (<code>.lumidmx</code>) contient tout ce qu'il faut pour ouvrir le projet sur un autre PC : fixtures,
      musiques des timelines, gobos et formes 3D. Sans les fichiers :
      <a href="/api/project/export?only=project" download>projet seul (.json)</a>.
    </p>
  </section>

  <section class="current">
    <div class="ai">
      <div class="title">
        <span class="label">Bouton Reset (bandeau)</span>
        <h3>Scène de départ</h3>
      </div>
      <select
        value={dmx.startTarget ? `${dmx.startTarget.kind}:${dmx.startTarget.id}` : ''}
        onchange={(e) => {
          const [kind, id] = e.currentTarget.value.split(':');
          cmd({ t: 'startTarget', target: kind ? { kind, id: +id } : null });
        }}
      >
        <option value="">Aucune (noir)</option>
        {#if dmx.scenes.length}
          <optgroup label="Scènes">
            {#each dmx.scenes as s (s.id)}
              <option value={`scene:${s.id}`}>{s.folder ? `${s.folder} / ` : ''}{s.name}</option>
            {/each}
          </optgroup>
        {/if}
        {#if dmx.chasers.length}
          <optgroup label="Chasers">
            {#each dmx.chasers as c (c.id)}
              <option value={`chaser:${c.id}`}>{c.folder ? `${c.folder} / ` : ''}{c.name}</option>
            {/each}
          </optgroup>
        {/if}
        {#if dmx.cuelists.length}
          <optgroup label="Listes de cues (première cue)">
            {#each dmx.cuelists as c (c.id)}
              <option value={`cueList:${c.id}`}>{c.folder ? `${c.folder} / ` : ''}{c.name}</option>
            {/each}
          </optgroup>
        {/if}
      </select>
    </div>
    <p class="hint">
      Reset arrête tout : playbacks, programmer, effets (éteints, pas supprimés), boutons rapides, timeline et
      enchaînement, faders de la vue Canaux, masters de groupe, blackout ; le grand master revient à 100 %. Puis il
      lance cette scène par son playback (avec son fondu d'entrée). Deux appuis pour confirmer. Aussi disponible en
      action MIDI et clavier.
    </p>
  </section>

  <section class="current">
    <div class="title">
      <span class="label">Boutons rapides (bandeau et télécommande)</span>
      <h3>Strobe, Magic et Blinder</h3>
    </div>
    <QuickSettings />
    <p class="hint">
      Enregistrés avec le projet. Aussi affectables à une touche{android ? '' : ' ou une commande MIDI (onglet MIDI ⌨)'}.
    </p>
  </section>

  <section class="current">
    <div class="ai">
      <div class="title">
        <span class="label">Affichage sur ce poste</span>
        <h3>Vue 3D</h3>
      </div>
      <button class={[{ primary: !view3d.on }]} onclick={() => setView3d(!view3d.on)}>{view3d.on ? 'Désactiver' : 'Activer'}</button>
    </div>
    <p class="hint">
      {view3d.on ? 'Activée' : 'Désactivée'} : l'onglet 3D et le bouton « ⧉ 3D » {view3d.on ? 'sont affichés' : 'sont masqués'}. Utile à
      couper sur un PC modeste. Le choix vaut pour cet écran seulement ; le plateau reste dans le projet.
    </p>
  </section>

  {#if !android}
  <section class="current">
    <div class="ai">
      <div class="title">
        <span class="label">Téléphone ou tablette Android</span>
        <h3>Télécommande LumiRemote</h3>
      </div>
      <button onclick={() => (phonePanel = true)}>Afficher les QR codes</button>
    </div>
    <p class="hint">Pour installer la télécommande ou l'ouvrir dans le navigateur d'un appareil relié au même Wi-Fi.</p>
  </section>
  {#if phonePanel}<PhonePanel onclose={() => (phonePanel = false)} />{/if}

  <section class="current"><AssistantPanel /></section>

  <section class="current">
    <div class="ai">
      <div class="title">
        <span class="label">Assistants IA</span>
        <h3>Mode spectacle {#if dmx.aiLock}<span class="lock">● actif</span>{/if}</h3>
      </div>
      <button class={[{ primary: dmx.aiLock }]} onclick={() => cmd({ t: 'aiLock', on: !dmx.aiLock })}>
        {dmx.aiLock ? 'Désactiver' : 'Activer'}
      </button>
    </div>
    <p class="hint">
      Actif : un assistant IA connecté (Claude, ChatGPT, Gemini, Copilot…) peut seulement lire le projet ; il ne peut
      ni le modifier, ni prévisualiser, ni lancer la lecture. À activer avant un spectacle. <a
        href="https://github.com/sebsegard/LumiDMX/blob/main/docs/ASSISTANT-IA.md"
        target="_blank"
        rel="noreferrer">Mode d'emploi des assistants</a>.
    </p>
  </section>

  {/if}
  <section class="list">
    <h3>Projets enregistrés <span class="count">{dmx.projects.length}</span></h3>
    {#if dmx.projects.length === 0}
      <p class="hint">Aucun projet enregistré pour l'instant.</p>
    {:else}
      <ul>
        {#each dmx.projects as p (p.name)}
          <li class={{ on: p.name === dmx.project.name }}>
            <div class="pinfo">
              <span class="pname">{p.name}</span>
              <span class="meta">{fmt.format(new Date(p.modified * 1000))} · {p.fixtures} fixtures</span>
            </div>
            <button onclick={() => openProject(p.name)}>{p.name === dmx.project.name ? 'Recharger' : 'Ouvrir'}</button>
            <button class="del" title="Supprimer" onclick={() => deleteProject(p.name)}>✕</button>
          </li>
        {/each}
      </ul>
    {/if}
  </section>

  {#if version}
    <p class="hint">
      LumiDMX {version} ·
      <a href="https://github.com/sebsegard/LumiDMX/releases" target="_blank" rel="noreferrer">versions et nouveautés</a>
    </p>
  {/if}
</div>

<style>
  .proj {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 14px;
    overflow-y: auto;
    max-width: 900px;
  }
  .current {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 14px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .label {
    font-size: 12px;
    color: var(--muted);
  }
  h2 {
    margin: 2px 0;
    font-size: 20px;
    display: flex;
    align-items: baseline;
    gap: 10px;
    flex-wrap: wrap;
  }
  .dirty {
    font-size: 13px;
    font-weight: 500;
    color: var(--accent);
  }
  .meta {
    font-size: 12px;
    color: var(--muted);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }
  .sep {
    width: 1px;
    height: 24px;
    background: var(--line);
    margin: 0 4px;
  }
  .primary {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
    font-weight: 600;
  }
  kbd {
    font: 11px var(--mono);
    opacity: 0.7;
    margin-left: 4px;
  }
  .io {
    margin: 0;
    padding: 10px 12px;
    border: 1px solid var(--line);
    border-left: 3px solid var(--muted);
    border-radius: 6px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    font-size: 13px;
  }
  .io.warn {
    border-left-color: var(--accent);
  }
  .io p {
    margin: 0;
  }
  ul.plain {
    list-style: disc;
    border: none;
    padding-left: 20px;
    max-height: 160px;
    overflow-y: auto;
  }
  ul.plain li {
    display: list-item;
    padding: 1px 0;
    border: none;
  }
  .hint {
    font-size: 12px;
    color: var(--muted);
    margin: 0;
  }
  h3 {
    font-size: 14px;
    margin: 0 0 8px;
  }
  .count {
    color: var(--muted);
    font-weight: 400;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    border: 1px solid var(--line);
    border-radius: 8px;
  }
  li {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border-bottom: 1px solid var(--line);
  }
  li:last-child {
    border-bottom: none;
  }
  li.on {
    box-shadow: inset 3px 0 var(--accent);
  }
  .pinfo {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .pname {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .del {
    padding: 6px 9px;
  }
  .ai {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  .ai select {
    max-width: 50%;
  }
  .ai h3 {
    margin: 2px 0 0;
    font-size: 16px;
  }
  .lock {
    font-size: 13px;
    font-weight: 500;
    color: var(--accent);
    margin-left: 6px;
  }
</style>
