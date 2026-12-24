<script lang="ts">
  // Barre de presets d'une famille (intensité, couleur, position, faisceau), dans les panneaux du
  // Programmer (et donc de la télécommande).
  // - Toucher un preset : `presetApply` sur les fixtures sélectionnées.
  // - « + » : `presetRecord` (nouveau) avec les valeurs de cette famille dans le programmer.
  // - ✎ : mode édition, avec pour chaque preset ⟳ (le compléter / corriger depuis le programmer :
  //   les scènes qui l'utilisent suivent), renommer et supprimer.
  // Ne sont proposés que les presets qui valent pour au moins une fixture sélectionnée (la même,
  // ou une fixture du même modèle et du même mode). Allumé : preset intact dans le programmer.
  import { dmx, cmd, type PresetKind, type Preset } from './dmx.svelte';

  let { kind }: { kind: PresetKind } = $props();
  let edit = $state(false);

  let selected = $derived(dmx.patch.filter((f) => dmx.selection.includes(f.id)));
  /** Le preset vaut-il pour au moins une fixture sélectionnée ? */
  function fits(p: Preset): boolean {
    return selected.some((f) => {
      if (p.values[f.id]) return true;
      return Object.keys(p.values).some((id) => {
        const o = dmx.patch.find((x) => x.id === +id);
        return o && o.def === f.def && o.mode === f.mode;
      });
    });
  }
  let list = $derived(dmx.presets.filter((p) => p.kind === kind && fits(p)));
  const active = (p: Preset) => selected.some((f) => dmx.progRefs[f.id]?.includes(p.id));

  const LABEL: Record<PresetKind, string> = { intensity: 'intensité', color: 'couleur', position: 'position', beam: 'faisceau' };

  function record() {
    const name = prompt(`Nom du preset de ${LABEL[kind]} ?`, '');
    if (name !== null) cmd({ t: 'presetRecord', id: null, name: name || null, kind });
  }
  function update(p: Preset) {
    if (confirm(`Mettre à jour « ${p.name} » avec le programmer ? Les scènes qui l'utilisent suivront.`)) cmd({ t: 'presetRecord', id: p.id, name: null, kind });
  }
  function rename(p: Preset) {
    const name = prompt('Nouveau nom ?', p.name);
    if (name) cmd({ t: 'presetRename', id: p.id, name });
  }
  function remove(p: Preset) {
    if (confirm(`Supprimer le preset « ${p.name} » ? Les scènes gardent leurs valeurs.`)) cmd({ t: 'presetDelete', id: p.id });
  }
</script>

<div class="presets">
  {#each list as p (p.id)}
    {#if edit}
      <span class="pe">
        <span class="pn">{p.name}</span>
        <button title="Compléter / corriger avec le programmer (les scènes suivent)" onclick={() => update(p)}>⟳</button>
        <button title="Renommer" onclick={() => rename(p)}>✎</button>
        <button title="Supprimer" onclick={() => remove(p)}>✕</button>
      </span>
    {:else}
      <button class={['pb', { on: active(p) }]} title="Appliquer aux fixtures sélectionnées" onclick={() => cmd({ t: 'presetApply', id: p.id })}>{p.name}</button>
    {/if}
  {/each}
  <button class="add" title={`Nouveau preset de ${LABEL[kind]} avec les valeurs du programmer`} onclick={record}>+</button>
  {#if list.length}
    <button class={['tool', { sel: edit }]} title="Modifier les presets" onclick={() => (edit = !edit)}>{edit ? 'OK' : '✎'}</button>
  {/if}
</div>

<style>
  .presets {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    align-items: center;
  }
  .pb {
    padding: 4px 9px;
    font-size: 12px;
  }
  .pb.on {
    border-color: var(--accent);
    box-shadow: inset 0 -2px var(--accent);
  }
  .add,
  .tool {
    padding: 4px 8px;
    font-size: 12px;
    color: var(--muted);
  }
  .tool.sel {
    color: var(--accent);
  }
  .pe {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    border: 1px dashed var(--line);
    border-radius: 6px;
    padding: 1px 2px 1px 7px;
    font-size: 12px;
  }
  .pe button {
    padding: 2px 5px;
    font-size: 11px;
  }
  .pn {
    margin-right: 2px;
  }
</style>
