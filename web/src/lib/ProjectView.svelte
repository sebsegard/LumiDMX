<script lang="ts">
  // Projets : nouveau, ouvrir, enregistrer, enregistrer sous, exporter, importer, supprimer.
  // Lit dmx.project (nom, modifié) et dmx.projects (liste) ; les actions passent par
  // project.ts (commandes projectSave / projectNew / projectOpen / projectDelete).
  // Export et import passent par HTTP (/api/project/export, /api/project/import).
  import { dmx, cmd } from './dmx.svelte';
  import { saveProject, newProject, openProject, deleteProject, importProject } from './project';

  import AssistantPanel from './AssistantPanel.svelte';

  let fileInput: HTMLInputElement;

  const fmt = new Intl.DateTimeFormat('fr-FR', { dateStyle: 'medium', timeStyle: 'short' });

  async function onFile(e: Event) {
    const f = (e.currentTarget as HTMLInputElement).files?.[0];
    if (f) await importProject(f);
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
      <a class="btn" href="/api/project/export" download>Exporter (fichier)</a>
      <button onclick={() => fileInput.click()}>Importer un fichier…</button>
      <input bind:this={fileInput} type="file" accept=".json" hidden onchange={onFile} />
    </div>
    <p class="hint">
      Tout est sauvegardé automatiquement en secours : au redémarrage, vous retrouvez l'état exact, même sans avoir
      enregistré. « Exporter » télécharge le projet pour le copier sur une autre machine.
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
  .btn {
    background: var(--panel);
    color: var(--text);
    border: 1px solid var(--line);
    border-radius: 6px;
    padding: 7px 12px;
    text-decoration: none;
  }
  .btn:hover {
    border-color: var(--muted);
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
