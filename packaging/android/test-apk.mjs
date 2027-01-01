// Essai de l'application dans un émulateur déjà démarré (par GitHub Actions, voir android.yml) :
//   node packaging/android/test-apk.mjs <fichier.apk> <dossier des captures>
// Installation, démarrage, interface, musique d'une timeline, Art-Net reçu par la machine hôte, puis la
// même chose écran éteint. Non couverts : vrai Wi-Fi, vrai nœud Art-Net, gestes, vitesse d'une tablette.
import { execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import dgram from 'node:dgram';

const [, , apk, out] = process.argv;
mkdirSync(out, { recursive: true });
const adb = (...a) => execFileSync('adb', a, { encoding: 'utf8', maxBuffer: 1 << 26 });
const shell = (c) => adb('shell', c);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const shot = (n) => writeFileSync(`${out}/${n}.png`, execFileSync('adb', ['exec-out', 'screencap', '-p'], { maxBuffer: 1 << 26 }));
const failures = [];
const check = (ok, text) => { console.log(ok ? '  ok   ' : '  ÉCHEC', text); if (!ok) failures.push(text); };
async function until(what, f, tries = 60) {
  for (let i = 0; i < tries; i++) {
    try { const v = await f(); if (v) return v; } catch { /* pas encore prêt */ }
    await sleep(1000);
  }
  throw new Error(`attente trop longue : ${what}`);
}
function socket(url, onMessage) {
  const ws = new WebSocket(url);
  ws.onmessage = (e) => { if (typeof e.data === 'string') onMessage(JSON.parse(e.data)); };
  return new Promise((ok, ko) => { ws.onopen = () => ok(ws); ws.onerror = () => ko(new Error(`connexion refusée : ${url}`)); });
}
/** Son de 2 minutes (sinus 440 Hz, 16 bits mono). */
function wav() {
  const rate = 22050, n = rate * 120, b = Buffer.alloc(44 + n * 2);
  b.write('RIFF', 0); b.writeUInt32LE(36 + n * 2, 4); b.write('WAVEfmt ', 8); b.writeUInt32LE(16, 16);
  b.writeUInt16LE(1, 20); b.writeUInt16LE(1, 22); b.writeUInt32LE(rate, 24); b.writeUInt32LE(rate * 2, 28);
  b.writeUInt16LE(2, 32); b.writeUInt16LE(16, 34); b.write('data', 36); b.writeUInt32LE(n * 2, 40);
  for (let i = 0; i < n; i++) b.writeInt16LE(Math.sin((i / rate) * 2 * Math.PI * 440) * 8000, 44 + i * 2);
  return b;
}

async function run() {
  console.log('== Installation et démarrage');
  adb('install', '-r', apk);
  shell('pm grant io.github.sebsegard.lumidmx android.permission.POST_NOTIFICATIONS');
  shell('am start -W -n io.github.sebsegard.lumidmx/.MainActivity');
  adb('forward', 'tcp:18765', 'tcp:8765');
  const host = 'localhost:18765';
  const info = await until('le moteur', async () => (await fetch(`http://${host}/api/info`)).json(), 30);
  console.log('  version', info.version);
  // Une route inconnue renvoie la page de l'interface.
  const mcp = await fetch(`http://${host}/mcp`, { method: 'POST', body: '{}' });
  check(/html/.test(mcp.headers.get('content-type')), 'pas de serveur MCP');

  console.log('== Interface');
  const name = await until('la page', () => shell('cat /proc/net/unix').match(/webview_devtools_remote_\d+/)?.[0]);
  adb('forward', 'tcp:19222', `localabstract:${name}`);
  // La page peut changer pendant son chargement, ce qui coupe la connexion : les demandes en cours échouent
  // alors (au lieu d'attendre sans fin) et la suivante se reconnecte.
  const replies = new Map();
  let id = 0, cdp = null;
  const connect = async () => {
    const page = (await (await fetch('http://localhost:19222/json')).json()).find((p) => p.type === 'page');
    if (!page) throw new Error('page absente');
    const ws = await socket(page.webSocketDebuggerUrl.replace(/\/\/[^/]+/, '//localhost:19222'), (m) => replies.get(m.id)?.(m));
    ws.onclose = () => {
      console.log('  connexion à la page coupée');
      if (cdp === ws) cdp = null;
      for (const reply of [...replies.values()]) reply({ error: { message: 'connexion à la page coupée' } });
    };
    cdp = ws;
  };
  const js = async (expression) => {
    if (!cdp) await connect();
    const n = ++id;
    const m = await new Promise((ok) => {
      const late = setTimeout(() => ok({ error: { message: 'page sans réponse après 20 s' } }), 20000);
      replies.set(n, (r) => { clearTimeout(late); ok(r); });
      cdp.send(JSON.stringify({ id: n, method: 'Runtime.evaluate', params: { expression, returnByValue: true, awaitPromise: true } }));
    });
    replies.delete(n);
    const error = m.error?.message ?? (m.result.exceptionDetails && JSON.stringify(m.result.exceptionDetails));
    if (error) throw new Error(error);
    return m.result.result.value;
  };
  await until('les onglets', () => js(`document.querySelectorAll('.tab').length > 5`));
  const ui = await js(`({ tabs: [...document.querySelectorAll('.tab')].map((t) => t.innerText), phone: !!document.querySelector('.phone, .phonebar'),
    status: document.querySelector('.status').innerText, size: innerWidth + ' x ' + innerHeight, agent: navigator.userAgent.match(/Chrome\\/\\d+/)?.[0] })`);
  console.log('  ', JSON.stringify(ui));
  check(!ui.tabs.some((t) => /MIDI/.test(t)) && !ui.phone, 'ni MIDI ni télécommande');
  for (const tab of ['projet', 'live', 'programmer', 'timeline', 'plateau']) {
    await js(`location.hash = '${tab}'`);
    await sleep(tab === 'plateau' ? 6000 : 1500);
    shot(tab);
  }
  check(await js(`!!document.querySelector('canvas')`), 'vue 3D affichée');
  await js(`location.hash = 'live'`);

  console.log('== Musique et Art-Net');
  let transport = {}, artnet = {}, errors = [], timelines = [];
  const ws = await socket(`ws://${host}/ws`, (m) => {
    if (m.t === 'transport') transport = m;
    if (m.t === 'artNet') artnet = m;
    if (m.t === 'timelines') timelines = m.timelines;
    if (m.t === 'error') errors.push(m.msg);
  });
  const cmd = (c) => ws.send(JSON.stringify(c));
  // Trames ArtDmx reçues par la machine hôte (10.0.2.2 vue de l'émulateur).
  let times = [];
  const udp = dgram.createSocket('udp4');
  udp.on('message', (m) => { if (m.subarray(0, 7).toString() === 'Art-Net' && m.readUInt16LE(8) === 0x5000) times.push(performance.now()); });
  await new Promise((ok) => udp.bind(6454, ok));
  cmd({ t: 'artNetSet', config: { enabled: true, target: '10.0.2.2', universe: 0, usb_universe: 0 } });
  const up = await fetch(`http://${host}/api/audio/upload?name=essai.wav`, { method: 'POST', body: wav() });
  check(up.ok, 'musique ajoutée');
  cmd({ t: 'timelineCreate', name: 'Essai' });
  await until('la timeline', () => timelines.length, 10);
  cmd({ t: 'timelineUpdate', id: timelines[0].id, patch: { audio: 'essai.wav', duration: 120 } });
  await sleep(2000);
  cmd({ t: 'tlPlay' });
  await sleep(2000);

  const measure = async (label, seconds) => {
    times = [];
    const from = transport.pos;
    await sleep(seconds * 1000);
    const gaps = times.slice(1).map((t, i) => t - times[i]);
    const rate = times.length / seconds, worst = Math.max(0, ...gaps), advance = transport.pos - from;
    const text = `${label} : Art-Net ${rate.toFixed(1)} trames/s (plus long trou ${worst.toFixed(0)} ms), musique +${advance.toFixed(1)} s en ${seconds} s`;
    check(rate > 20 && Math.abs(advance - seconds) < 2, text);
    return text;
  };
  const notes = [await measure('écran allumé', 8)];
  check(!transport.error, `sortie audio ${transport.error ?? 'ouverte'}`);
  shell('input keyevent KEYCODE_HOME');
  await sleep(1000);
  shell('input keyevent KEYCODE_SLEEP');
  await sleep(3000);
  notes.push(await measure('écran éteint', 20));
  shell('input keyevent KEYCODE_WAKEUP');
  check(errors.length === 0, `erreurs du moteur : ${errors.join(' ; ') || 'aucune'}`);
  console.log('  état Art-Net :', JSON.stringify(artnet.status));
  console.log(`::notice::Android ${info.version}, ${ui.agent}, écran ${ui.size} ; ${notes.join(' ; ')}`);
}

try {
  await run();
} catch (e) {
  failures.push(e.message);
}
try { shot('fin'); } catch { /* émulateur perdu */ }
console.log('== Journal');
const log = adb('logcat', '-d', '-s', 'LumiDMX', 'AndroidRuntime:E', 'DEBUG', 'libc:F').split('\n');
console.log(log.slice(0, 80).join('\n'));
if (log.length > 80) console.log('…\n' + log.slice(-40).join('\n'));
// Plantage : la cause, sans les lignes de pile, reprise dans l'annotation.
const crash = log.filter((l) => / [EF] (AndroidRuntime|DEBUG|libc|LumiDMX) *:/.test(l) && !/\tat /.test(l)).map((l) => l.replace(/^.*?(AndroidRuntime|DEBUG|libc|LumiDMX) *: /, '').trim());
if (crash.length) failures.push(`journal : ${crash.slice(0, 8).join(' / ')}`);
if (failures.length) console.log(`::error::Android : ${failures.join(' ; ').replace(/\n/g, ' ').slice(0, 900)}`);
process.exit(failures.length ? 1 : 0);
