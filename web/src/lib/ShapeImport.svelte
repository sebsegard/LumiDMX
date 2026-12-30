<script lang="ts">
  // Import d'une forme 3D (onglet 3D) : fichier .glb (nom, rubrique et dimensions à confirmer)
  // ou forme LumiDMX .json (recette, déjà complète). Le fichier est lu ici avant l'envoi : une
  // erreur s'affiche tout de suite, et rien n'est enregistré avant « Importer ».
  import { importShape } from './api';
  import { inspectModel, type ModelInfo } from './viz/models';
  import type { Vec3 } from './dmx.svelte';

  let { groups, taken, ondone }: { groups: string[]; taken: (label: string) => boolean; ondone: (kind: string) => void } = $props();

  let input: HTMLInputElement;
  let file = $state.raw<File | null>(null);
  let info = $state.raw<ModelInfo | null>(null);
  let label = $state('');
  let group = $state('Mes formes');
  let size = $state<Vec3>([1, 1, 1]);
  let busy = $state(false);
  let error = $state('');

  const round = (x: number) => Math.max(0.01, Math.round(x * 100) / 100);

  function close() {
    file = null;
    info = null;
    error = '';
  }

  async function pick(f: File | undefined) {
    input.value = '';
    if (!f) return;
    close();
    busy = true;
    try {
      if (/\.json$/i.test(f.name)) {
        let name = '';
        try {
          name = String(JSON.parse(await f.text()).label ?? '');
        } catch {
          throw new Error('fichier .json illisible');
        }
        await send(f, { label: name });
      } else {
        if ((await f.slice(0, 4).text()) !== 'glTF') throw new Error('ce n’est pas un modèle .glb (dans Blender : Exporter → glTF 2.0, format « glTF binaire »)');
        info = await inspectModel(f);
        file = f;
        label = f.name.replace(/\.[^.]+$/, '').replace(/[_-]+/g, ' ').slice(0, 60);
        size = info.size.map(round) as Vec3;
      }
    } catch (e) {
      error = `Fichier non importé : ${(e as Error).message}`;
    }
    busy = false;
  }

  async function send(f: File, q: { label: string; group?: string; size?: Vec3 }) {
    const replace = taken(q.label);
    if (replace && !confirm(`La forme « ${q.label} » existe déjà. La remplacer partout où elle est utilisée ?`)) return;
    const s = await importShape(f, { ...q, replace });
    close();
    ondone(s.kind);
  }

  async function submit() {
    if (!file || busy) return;
    busy = true;
    error = '';
    try {
      await send(file, { label, group, size });
    } catch (e) {
      error = (e as Error).message;
    }
    busy = false;
  }

  /** Change une dimension en gardant les proportions du modèle. */
  function resize(i: number, v: number) {
    if (!info || !(v > 0)) return;
    const k = v / Math.max(info.size[i], 1e-4);
    size = info.size.map((x) => round(x * k)) as Vec3;
  }
</script>

<input bind:this={input} type="file" accept=".glb,.json" hidden onchange={(e) => pick(e.currentTarget.files?.[0])} />
<button class="wide" disabled={busy} title="Modèle .glb (Blender, bibliothèques 3D) ou forme LumiDMX .json" onclick={() => input.click()}>
  {busy ? 'Lecture…' : 'Importer une forme…'}
</button>
{#if file && info}
  <form onsubmit={(e) => (e.preventDefault(), submit())}>
    <label>Nom <input bind:value={label} maxlength="60" required /></label>
    <label>Rubrique <input bind:value={group} maxlength="40" list="shape-groups" /></label>
    <datalist id="shape-groups">{#each groups as g}<option value={g}></option>{/each}</datalist>
    <div class="dims">
      {#each ['Largeur', 'Hauteur', 'Prof.'] as l, i}
        <label>{l} <input type="number" min="0.01" max="200" step="0.01" value={size[i]} onchange={(e) => resize(i, +e.currentTarget.value)} /></label>
      {/each}
    </div>
    <p class="hint">En mètres ; les proportions sont gardées.</p>
    {#if info.triangles > 100000}
      <p class="hint warn">Modèle lourd ({Math.round(info.triangles / 1000)} 000 triangles) : la vue 3D peut ralentir. L'alléger si possible.</p>
    {/if}
    <div class="row">
      <button type="submit" class="primary" disabled={busy || !label.trim()}>Importer</button>
      <button type="button" onclick={close}>Annuler</button>
    </div>
  </form>
{/if}
{#if error}<p class="hint err">{error}</p>{/if}

<style>
  button.wide { width: 100%; margin-top: 6px; }
  form { display: flex; flex-direction: column; gap: 6px; margin-top: 8px; }
  label { display: flex; flex-direction: column; gap: 2px; font-size: 11px; }
  input { width: 100%; min-width: 0; box-sizing: border-box; }
  .dims { display: grid; grid-template-columns: repeat(3, 1fr); gap: 4px; }
  .row { display: flex; gap: 6px; }
  .hint { font-size: 11px; opacity: 0.75; margin: 4px 0 0; }
  .warn { color: #f0b45a; opacity: 1; }
  .err { color: #ff8a80; opacity: 1; }
</style>
