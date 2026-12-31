<script lang="ts">
  // Fenêtre « Téléphone » (PC) : QR codes pour ouvrir ou installer la télécommande sur Android.
  // Aucune commande moteur : lit /api/info (adresses IP du PC, ports HTTP/HTTPS,
  // certificat d'autorité local) pour construire les URL /?remote. Le HTTPS est
  // nécessaire à l'installation en application (service worker, voir main.ts).
  import qrcode from 'qrcode-generator';

  let { onclose }: { onclose: () => void } = $props();

  interface Info { ips: string[]; port: number; httpsPort: number | null; ca: boolean }
  let info = $state<Info | null>(null);
  let error = $state('');
  let ip = $state('');

  $effect(() => {
    fetch('/api/info')
      .then((r) => r.json())
      .then((i: Info) => {
        info = i;
        ip = i.ips[0] ?? location.hostname;
      })
      .catch(() => (error = 'Informations réseau indisponibles.'));
  });

  function qr(text: string): string {
    const q = qrcode(0, 'M');
    q.addData(text);
    q.make();
    return q.createSvgTag({ cellSize: 4, margin: 2, scalable: true });
  }

  let httpUrl = $derived(info ? `http://${ip}:${info.port}/?remote` : '');
  let caUrl = $derived(info ? `http://${ip}:${info.port}/lumidmx-ca.crt` : '');
  let httpsUrl = $derived(info?.httpsPort ? `https://${ip}:${info.httpsPort}/?remote` : '');
  let mode = $state<'install' | 'simple'>('install');
</script>

<div class="backdrop" role="presentation" onclick={onclose}></div>
<div class="panel" role="dialog" aria-label="Télécommande sur téléphone">
  <header>
    <h2>📱 Télécommande sur téléphone ou tablette</h2>
    <button onclick={onclose} aria-label="Fermer">✕</button>
  </header>
  {#if error}
    <p class="err">{error}</p>
  {:else if info}
    <p class="hint">L'appareil doit être sur le même Wi-Fi que ce PC. Même démarche pour chaque téléphone ou tablette ; sur une tablette en largeur, la télécommande affiche le Live à côté de la vue 3D.</p>
    {#if info.ips.length > 1}
      <label>Adresse du PC
        <select bind:value={ip}>{#each info.ips as a}<option>{a}</option>{/each}</select>
      </label>
    {/if}
    <div class="seg">
      <button class={{ sel: mode === 'install' }} onclick={() => (mode = 'install')} disabled={!info.httpsPort}>Application installée</button>
      <button class={{ sel: mode === 'simple' }} onclick={() => (mode = 'simple')}>Dans le navigateur</button>
    </div>

    {#if mode === 'install' && info.httpsPort}
      <div class="steps">
        <section>
          <h3>1. Une seule fois : faire confiance à ce PC</h3>
          <div class="qr">{@html qr(caUrl)}</div>
          <code>{caUrl}</code>
          <ol>
            <li>Scannez : le fichier <b>lumidmx-ca.crt</b> se télécharge.</li>
            <li>Android : <b>Paramètres → Sécurité → Plus de paramètres → Chiffrement et identifiants → Installer un certificat → Certificat CA</b>, puis choisissez le fichier (Android affiche un avertissement : c'est normal, ce certificat ne sert qu'à LumiDMX sur votre réseau).</li>
          </ol>
        </section>
        <section>
          <h3>2. Ouvrir et installer la télécommande</h3>
          <div class="qr">{@html qr(httpsUrl)}</div>
          <code>{httpsUrl}</code>
          <ol>
            <li>Scannez et ouvrez dans <b>Chrome</b>.</li>
            <li>Menu <b>⋮ → Installer l'application</b> (ou « Ajouter à l'écran d'accueil »).</li>
            <li>L'icône LumiRemote ouvre la télécommande en plein écran ; l'écran reste allumé pendant l'utilisation.</li>
          </ol>
        </section>
      </div>
      <p class="hint">Si l'adresse IP du PC change (autre box, autre salle), refaites seulement l'étape 2 : le certificat reste valable.</p>
    {:else}
      <div class="steps one">
        <section>
          <h3>Ouvrir la télécommande</h3>
          <div class="qr">{@html qr(httpUrl)}</div>
          <code>{httpUrl}</code>
          <p class="hint">Rien à installer, mais la page s'ouvre dans le navigateur et l'écran peut se mettre en veille.</p>
        </section>
      </div>
    {/if}
  {:else}
    <p class="hint">Chargement…</p>
  {/if}
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: #0009;
    z-index: 20;
  }
  .panel {
    position: fixed;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    width: min(820px, 94vw);
    max-height: 92vh;
    overflow-y: auto;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 12px;
    padding: 16px 18px;
    z-index: 21;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  h2 {
    margin: 0;
    font-size: 17px;
  }
  h3 {
    margin: 0;
    font-size: 14px;
  }
  .hint {
    color: var(--muted);
    font-size: 13px;
    margin: 0;
  }
  .err {
    color: var(--warn);
  }
  label {
    display: flex;
    gap: 8px;
    align-items: center;
    font-size: 13px;
  }
  .seg {
    display: flex;
    gap: 6px;
  }
  .seg .sel {
    background: var(--accent);
    border-color: var(--accent);
    color: #111;
  }
  .steps {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 14px;
  }
  .steps.one {
    grid-template-columns: minmax(0, 360px);
    justify-content: center;
  }
  section {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    background: var(--bg);
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 12px;
  }
  .qr {
    width: 200px;
    height: 200px;
    background: #fff;
    border-radius: 8px;
    padding: 6px;
  }
  .qr :global(svg) {
    width: 100%;
    height: 100%;
    display: block;
  }
  code {
    font-size: 12px;
    color: var(--accent);
    word-break: break-all;
    text-align: center;
  }
  ol {
    margin: 0;
    padding-left: 18px;
    font-size: 13px;
    align-self: stretch;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  @media (max-width: 700px) {
    .steps {
      grid-template-columns: 1fr;
    }
  }
</style>
