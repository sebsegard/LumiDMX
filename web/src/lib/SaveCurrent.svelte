<script lang="ts">
  // Enregistrement de la scène en cours, telle qu'elle sort : son contenu plus ce qui joue
  // par-dessus (programmer, dimmers de groupe, effets ajustés, effets live allumés).
  // Une rangée par scène allumée ; rien si aucune ne joue. Commande `sceneCapture` (shows.ts).
  import { playingScenes, captureScene, captureCopy } from './shows';

  /** Dossier des copies (null : celui de la scène). */
  let { folder = null }: { folder?: string | null } = $props();
</script>

{#each playingScenes() as s (s.id)}
  <span class="cur">
    <button class="save" onclick={() => captureScene(s)} title="Met à jour « {s.name} » avec ce qui joue maintenant : programmer, dimmers de groupe et effets compris">
      ⤓ Enregistrer dans « {s.name} »
    </button>
    <button onclick={() => captureCopy(s, folder)} title="Enregistre ce qui joue maintenant dans une nouvelle scène ; « {s.name} » reste intacte">Copie…</button>
  </span>
{/each}

<style>
  .cur {
    display: inline-flex;
    gap: 4px;
    min-width: 0;
  }
  .save {
    border-color: var(--accent);
    color: var(--accent);
    font-weight: 600;
    max-width: 340px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
