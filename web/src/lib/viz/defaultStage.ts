// Plateau de départ : salle, scène, ponts de face et de contre, public, instruments,
// et projecteurs du patch accrochés aux ponts (lyres réparties, PAR orientés vers la scène).
// Sert de point de départ quand aucun plateau n'existe encore : l'utilisateur l'ajuste ensuite dans
// l'éditeur. Repère : x vers la droite (vu du public), y vers le haut, z vers le public ; le fond de
// salle est en z = −D/2. Les projecteurs accrochés tête en bas ont rot = [180, 0, 0].
import type { FixtureView, Stage, StageObject, FixturePlace, Vec3 } from '../dmx.svelte';
import { fixtureInfo } from './fixtureState';
import { Stage3D } from './Stage3D';
import { catalogItem } from './objects';

export interface StageSize {
  room: Vec3;
  stage: [number, number, number]; // largeur, profondeur, hauteur du plateau
}

/** Construit un plateau complet (salle, décor, emplacements des projecteurs) pour le patch donné. */
export function defaultStage(patch: FixtureView[], size: StageSize = { room: [10, 20, 6], stage: [6, 4, 1] }): Stage {
  const [W, D, H] = size.room;
  const [sw, sd, sh] = size.stage;
  const back = -D / 2;
  const front = back + sd; // nez de scène
  let id = 0;
  const objects: StageObject[] = [];
  const add = (kind: string, name: string, pos: Vec3, sizeOverride?: Vec3, rot: Vec3 = [0, 0, 0]) => {
    const c = catalogItem(kind)!;
    objects.push({ id: ++id, kind, name, pos, rot, size: sizeOverride ?? [...c.size] as Vec3, color: undefined });
  };
  const trussH = Math.min(H - 0.8, sh + 3.6);
  add('deck', 'Scène', [0, 0, back + sd / 2], [sw, sh, sd]);
  add('stairs', 'Escalier', [sw / 2 + 0.6, 0, front - 0.6], [1, sh, 1.2], [0, 90, 0]);
  add('truss', 'Pont de contre', [0, trussH, back + 0.7], [sw + 1, 0.3, 0.3]);
  add('truss', 'Pont de face', [0, trussH, front + 0.6], [sw + 2, 0.3, 0.3]);
  for (const s of [-1, 1]) {
    add('tower', 'Tour', [s * (sw / 2 + 0.65), 0, back + 0.7], [0.3, trussH, 0.3]);
    add('tower', 'Tour', [s * (sw / 2 + 1.15), 0, front + 0.6], [0.3, trussH, 0.3]);
    add('sub', 'Caisson', [s * (sw / 2 + 0.9), 0, front + 1.6]);
    add('speaker', 'Façade', [s * (sw / 2 + 0.9), 0.6, front + 1.6]);
    add('monitor', 'Retour', [s * 1.4, sh, front - 0.45], undefined, [0, 180, 0]);
  }
  add('deck', 'Estrade batterie', [0, sh, back + 1.1], [2.4, 0.4, 2]);
  add('drums', 'Batterie', [0, sh + 0.4, back + 1.1], undefined, [0, 0, 0]);
  add('amp', 'Ampli guitare', [-2.2, sh, back + 0.5]);
  add('bassamp', 'Ampli basse', [2.2, sh, back + 0.5]);
  add('keyboard', 'Clavier', [-1.9, sh, front - 1.6], undefined, [0, 25, 0]);
  for (const x of [-1.4, 0, 1.4]) {
    add('mic', 'Micro', [x, sh, front - 0.8], undefined, [0, 180, 0]); // perche vers le chanteur
    add('person', 'Musicien', [x, sh, front - 1.25], undefined, [0, 0, 0]);
  }
  add('crowd', 'Public', [0, 0, front + 2.2 + 3.5], [Math.min(W - 1.5, 8.5), 1.75, Math.min(7, D / 2 - front - 2.5)]);

  // Projecteurs : lyres réparties sur les deux ponts, les autres sur le pont de face.
  const infos = patch.map(fixtureInfo);
  const moving = infos.filter((f) => f.moving);
  const others = infos.filter((f) => !f.moving && f.type !== 'smoke');
  const fixtures: FixturePlace[] = [];
  const spread = (n: number, width: number) => Array.from({ length: n }, (_, i) => (n === 1 ? 0 : -width / 2 + (width * i) / (n - 1)));
  // Les spots (gobos) au contre, les wash à la face.
  const spots = moving.filter((f) => f.type === 'spot');
  const washes = moving.filter((f) => f.type !== 'spot');
  const backRow = spots.length ? spots : moving.slice(0, Math.ceil(moving.length / 2));
  const frontRow = spots.length ? washes : moving.slice(Math.ceil(moving.length / 2));
  const hang = trussH - 0.02;
  spread(backRow.length, sw).forEach((x, i) => fixtures.push({ fixture: backRow[i].id, pos: [x, hang, back + 0.7], rot: [180, 0, 0] }));
  spread(frontRow.length, sw + 0.6).forEach((x, i) => fixtures.push({ fixture: frontRow[i].id, pos: [x, hang, front + 0.6], rot: [180, 0, 0] }));
  spread(others.length, sw + 1).forEach((x, i) => {
    const pos: Vec3 = [x, hang, front + 0.6];
    // Lumière de face : vers les musiciens, à hauteur de visage.
    fixtures.push({ fixture: others[i].id, pos, rot: Stage3D.aim(pos, [x * 0.45, sh + 1.5, front - 1.3]) });
  });
  // Machines à fumée : au sol, au fond à cour.
  infos.filter((f) => f.type === 'smoke').forEach((f, i) => fixtures.push({ fixture: f.id, pos: [sw / 2 - 0.4 - i * 0.5, sh, back + 0.4], rot: [0, 0, 0] }));
  return { room: [W, D, H], haze: 0.35, objects, fixtures, nextId: id };
}
