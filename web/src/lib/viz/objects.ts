// Éléments de décor du plateau : modèles simples construits par code.
// Convention : origine au centre de la base, size = [largeur (x), hauteur (y), profondeur (z)] en mètres.
// Pas de fichiers de modèles : des primitives Three.js assemblées, avec les matériaux partagés de
// materials.ts (ils reçoivent donc motifs et ombres des projecteurs). Pour la performance : géométries
// fusionnées (truss), géométrie de silhouette unique et InstancedMesh pour le public (jusqu'à 1500
// personnes en un seul appel de dessin).
import * as THREE from 'three';
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js';
import { mat } from './materials';
import { fillModel } from './models';
import { userShape, type UserShape } from './shapes';
import type { Vec3 } from '../dmx.svelte';

/** Élément proposé dans l'éditeur de plateau : type, libellé, groupe, taille et couleur par défaut. */
export interface CatalogItem {
  kind: string;
  label: string;
  group: string;
  size: Vec3;
  color: string;
  hint?: string;
}

export const CATALOG: CatalogItem[] = [
  { kind: 'deck', label: 'Praticable / scène', group: 'Scène', size: [2, 0.6, 1], color: '#2c2c33' },
  { kind: 'stairs', label: 'Escalier', group: 'Scène', size: [1.2, 1, 1.2], color: '#2c2c33' },
  { kind: 'truss', label: 'Pont de truss', group: 'Structures', size: [6, 0.3, 0.3], color: '#b8bcc4', hint: 'Hauteur = dessous du pont' },
  { kind: 'tower', label: 'Tour de truss', group: 'Structures', size: [0.3, 4, 0.3], color: '#b8bcc4' },
  { kind: 'tbar', label: 'Pied en T', group: 'Structures', size: [1.6, 3, 0.1], color: '#1b1b1f', hint: 'Largeur = barre, hauteur = barre' },
  { kind: 'tripod', label: 'Pied trépied', group: 'Structures', size: [0.9, 2.2, 0.9], color: '#1b1b1f' },
  { kind: 'person', label: 'Personne', group: 'Public et musiciens', size: [0.5, 1.75, 0.3], color: '#6b5d52' },
  { kind: 'crowd', label: 'Public (zone)', group: 'Public et musiciens', size: [8, 1.75, 6], color: '#4d4a55', hint: 'Environ 1,5 personne / m²' },
  { kind: 'choir', label: 'Chorale debout (zone)', group: 'Public et musiciens', size: [2, 1.7, 1], color: '#6f5f57', hint: '3 personnes pour 2 m de large, un rang tous les 50 cm' },
  { kind: 'violin', label: 'Violoniste assis', group: 'Public et musiciens', size: [0.7, 1.3, 0.9], color: '#4a4f63' },
  { kind: 'cello', label: 'Violoncelliste assis', group: 'Public et musiciens', size: [0.7, 1.3, 0.9], color: '#4a4f63' },
  { kind: 'flute', label: 'Flûtiste assis', group: 'Public et musiciens', size: [0.7, 1.3, 0.9], color: '#4a4f63' },
  { kind: 'clarinet', label: 'Clarinettiste assis', group: 'Public et musiciens', size: [0.7, 1.3, 0.9], color: '#4a4f63' },
  { kind: 'trumpet', label: 'Trompettiste assis', group: 'Public et musiciens', size: [0.7, 1.3, 0.9], color: '#4a4f63' },
  { kind: 'drums', label: 'Batterie', group: 'Instruments', size: [2, 1.2, 1.6], color: '#8a1c1c' },
  { kind: 'mallets', label: 'Marimba / xylophone', group: 'Instruments', size: [1.9, 0.9, 0.7], color: '#7a4a2a' },
  { kind: 'bassdrum', label: 'Grosse caisse', group: 'Instruments', size: [1, 1.2, 0.6], color: '#d9d2c4' },
  { kind: 'timpani', label: 'Timbales', group: 'Instruments', size: [1.5, 0.85, 0.8], color: '#b06a35' },
  { kind: 'amp', label: 'Ampli guitare', group: 'Instruments', size: [0.7, 0.6, 0.3], color: '#1d1d1d' },
  { kind: 'bassamp', label: 'Ampli basse', group: 'Instruments', size: [0.6, 1.3, 0.45], color: '#1d1d1d' },
  { kind: 'keyboard', label: 'Clavier', group: 'Instruments', size: [1.3, 0.95, 0.4], color: '#202024' },
  { kind: 'mic', label: 'Pied de micro', group: 'Instruments', size: [0.3, 1.6, 0.3], color: '#111114' },
  { kind: 'guitar', label: 'Guitare sur stand', group: 'Instruments', size: [0.4, 1.05, 0.35], color: '#a0522d' },
  { kind: 'dj', label: 'Régie DJ', group: 'Instruments', size: [1.8, 1.1, 0.7], color: '#18181c' },
  { kind: 'speaker', label: 'Enceinte', group: 'Son', size: [0.5, 0.8, 0.45], color: '#141416' },
  { kind: 'sub', label: 'Caisson de basse', group: 'Son', size: [0.6, 0.6, 0.7], color: '#141416' },
  { kind: 'monitor', label: 'Retour de scène', group: 'Son', size: [0.6, 0.35, 0.45], color: '#141416' },
  { kind: 'screen', label: 'Écran / toile', group: 'Décor', size: [4, 2.5, 0.05], color: '#d8d8d8' },
  { kind: 'curtain', label: 'Pendrillon', group: 'Décor', size: [2, 5, 0.15], color: '#17171b', hint: 'Rideau : hauteur jusqu\'au pont' },
  { kind: 'wall', label: 'Mur / panneau', group: 'Décor', size: [4, 3, 0.2], color: '#3a3a42' },
  { kind: 'box', label: 'Boîte', group: 'Décor', size: [1, 1, 1], color: '#55555f' },
  { kind: 'column', label: 'Colonne', group: 'Décor', size: [0.5, 3, 0.5], color: '#55555f' },
];

/** Type intégré, sinon forme ajoutée par l'utilisateur. */
export const catalogItem = (kind: string): CatalogItem | undefined => {
  const own = CATALOG.find((c) => c.kind === kind) ?? userShape(kind);
  return own && { ...own, color: own.color ?? '#8a8f99' };
};

/** Générateur pseudo-aléatoire reproductible (même public à chaque chargement). */
function rng(seed: number) {
  let s = (seed * 2654435761) >>> 0 || 1;
  return () => {
    s ^= s << 13;
    s ^= s >>> 17;
    s ^= s << 5;
    return ((s >>> 0) % 100000) / 100000;
  };
}

// Primitives posées sur leur base (y = bas de la forme), comme les éléments du décor.
function box(w: number, h: number, d: number, m: THREE.Material, x = 0, y = 0, z = 0) {
  const mesh = new THREE.Mesh(new THREE.BoxGeometry(w, h, d), m);
  mesh.position.set(x, y + h / 2, z);
  return mesh;
}
function cyl(r: number, h: number, m: THREE.Material, x = 0, y = 0, z = 0, seg = 16, r2 = r) {
  const mesh = new THREE.Mesh(new THREE.CylinderGeometry(r, r2, h, seg), m);
  mesh.position.set(x, y + h / 2, z);
  return mesh;
}
/** Tube entre deux points. */
function tube(a: THREE.Vector3, b: THREE.Vector3, r: number, m: THREE.Material) {
  const len = a.distanceTo(b);
  const mesh = new THREE.Mesh(new THREE.CylinderGeometry(r, r, len, 6), m);
  mesh.position.copy(a).add(b).multiplyScalar(0.5);
  mesh.quaternion.setFromUnitVectors(new THREE.Vector3(0, 1, 0), b.clone().sub(a).normalize());
  return mesh;
}

/** Treillis carré de longueur `len` le long de l'axe x (section s), géométrie fusionnée. */
function trussGeometry(len: number, s: number, vertical: boolean): THREE.BufferGeometry {
  const parts: THREE.BufferGeometry[] = [];
  const r = Math.max(0.012, s * 0.08);
  const add = (a: THREE.Vector3, b: THREE.Vector3, rr: number) => {
    const t = tube(a, b, rr, mat(0));
    t.updateMatrix();
    parts.push(t.geometry.clone().applyMatrix4(t.matrix));
  };
  const h = s / 2 - r;
  const corners = [
    [-h, -h],
    [h, -h],
    [h, h],
    [-h, h],
  ];
  for (const [y, z] of corners) add(new THREE.Vector3(-len / 2, y, z), new THREE.Vector3(len / 2, y, z), r);
  const n = Math.max(1, Math.round(len / s));
  const step = len / n;
  for (let i = 0; i < n; i++) {
    const x0 = -len / 2 + i * step;
    for (let f = 0; f < 4; f++) {
      const [y1, z1] = corners[f];
      const [y2, z2] = corners[(f + 1) % 4];
      const flip = (i + f) % 2 === 0;
      add(new THREE.Vector3(x0, flip ? y1 : y2, flip ? z1 : z2), new THREE.Vector3(x0 + step, flip ? y2 : y1, flip ? z2 : z1), r * 0.6);
    }
  }
  // Des dizaines de tubes fusionnés en une géométrie : un seul appel de dessin (et d'ombre) par pont.
  const g = mergeGeometries(parts)!;
  parts.forEach((p) => p.dispose());
  g.translate(0, s / 2, 0);
  if (vertical) {
    g.translate(0, -s / 2, 0);
    g.rotateZ(Math.PI / 2);
    g.translate(0, len / 2, 0);
  }
  return g;
}

let personGeo: THREE.BufferGeometry | null = null;
/** Silhouette de 1 m de haut (mise à l'échelle). */
function person(): THREE.BufferGeometry {
  if (!personGeo) {
    const body = new THREE.CapsuleGeometry(0.15, 0.5, 4, 10);
    body.scale(1, 1, 0.65);
    body.translate(0, 0.45, 0);
    const head = new THREE.SphereGeometry(0.075, 12, 8);
    head.translate(0, 0.9, 0);
    const shoulders = new THREE.CapsuleGeometry(0.06, 0.26, 3, 8);
    shoulders.rotateZ(Math.PI / 2);
    shoulders.translate(0, 0.72, 0);
    personGeo = mergeGeometries([body, head, shoulders])!;
  }
  return personGeo;
}

/** Fusionne des pièces de même matériau : un seul appel de dessin (et d'ombre) pour toutes. */
function merged(parts: THREE.Mesh[], m: THREE.Material) {
  const geos = parts.map((p) => {
    p.updateMatrix();
    return p.geometry.applyMatrix4(p.matrix);
  });
  const mesh = new THREE.Mesh(mergeGeometries(geos)!, m);
  geos.forEach((x) => x.dispose());
  return mesh;
}
const v = (x: number, y: number, z: number) => new THREE.Vector3(x, y, z);
function ball(r: number, m: THREE.Material, x: number, y: number, z: number) {
  const mesh = new THREE.Mesh(new THREE.SphereGeometry(r, 12, 8), m);
  mesh.position.set(x, y, z);
  return mesh;
}

/** Musicien assis (visage vers +z) avec sa chaise, son pupitre et son instrument. */
function musician(kind: string, m: THREE.Material): THREE.Mesh[] {
  const dark = mat('#1b1b20', 0.7);
  const skin = mat('#b08d78', 0.8);
  const wood = mat('#7c3f1d', 0.4);
  const brass = mat('#c9a43a', 0.3, 0.8);
  const silver = mat('#c9ced6', 0.3, 0.8);
  const body = [
    tube(v(0, 0.5, 0), v(0, 1.0, -0.02), 0.15, m),
    tube(v(-0.2, 1.0, 0), v(0.2, 1.0, 0), 0.06, m),
    tube(v(-0.1, 0.5, 0), v(-0.13, 0.5, 0.4), 0.07, m),
    tube(v(0.1, 0.5, 0), v(0.13, 0.5, 0.4), 0.07, m),
    tube(v(-0.13, 0, 0.4), v(-0.13, 0.5, 0.4), 0.055, m),
    tube(v(0.13, 0, 0.4), v(0.13, 0.5, 0.4), 0.055, m),
  ];
  // Mains : elles tiennent l'instrument ; les bras vont des épaules aux mains.
  const hands: Record<string, [THREE.Vector3, THREE.Vector3]> = {
    violin: [v(0.36, 1.02, 0.36), v(-0.22, 0.98, 0.3)],
    cello: [v(0.12, 1.0, 0.24), v(-0.2, 0.62, 0.4)],
    flute: [v(-0.18, 1.1, 0.2), v(-0.42, 1.08, 0.16)],
    clarinet: [v(0.03, 0.9, 0.26), v(-0.03, 0.78, 0.33)],
    trumpet: [v(0.05, 1.06, 0.26), v(-0.05, 1.06, 0.32)],
  };
  const [a, b] = hands[kind];
  body.push(tube(v(0.22, 1.0, 0), a, 0.04, m), tube(v(-0.22, 1.0, 0), b, 0.04, m));
  const stand = [
    box(0.42, 0.04, 0.4, dark, 0, 0.41, -0.05),
    box(0.4, 0.4, 0.03, dark, 0, 0.5, -0.24),
    ...[-0.18, 0.18].flatMap((x) => [-0.22, 0.12].map((z) => cyl(0.012, 0.42, dark, x, 0, z, 6))),
    cyl(0.012, 0.85, dark, 0, 0, 0.75, 6),
    tube(v(-0.2, 0.01, 0.75), v(0.2, 0.01, 0.75), 0.012, dark),
    box(0.44, 0.02, 0.28, dark, 0, 0.85, 0.75).rotateX(1.0),
  ];
  const out = [merged(body, m), merged([ball(0.1, skin, 0, 1.2, 0.02), ball(0.045, skin, a.x, a.y, a.z), ball(0.045, skin, b.x, b.y, b.z)], skin), merged(stand, dark)];
  switch (kind) {
    case 'violin':
      out.push(merged([tube(v(0.08, 1.06, 0.12), v(0.24, 1.04, 0.26), 0.075, wood), tube(v(0.24, 1.04, 0.26), v(0.42, 1.03, 0.42), 0.015, wood), tube(v(-0.25, 0.98, 0.3), v(0.3, 1.13, 0.2), 0.006, wood)], wood));
      break;
    case 'cello':
      out.push(merged([tube(v(0, 0.2, 0.46), v(0.02, 0.8, 0.28), 0.17, wood), tube(v(0.02, 0.8, 0.28), v(0.08, 1.25, 0.14), 0.02, wood), tube(v(0, 0, 0.52), v(0, 0.2, 0.46), 0.008, wood), tube(v(-0.35, 0.6, 0.44), v(0.25, 0.62, 0.5), 0.006, wood)], wood));
      break;
    case 'flute':
      out.push(tube(v(0.08, 1.16, 0.14), v(-0.55, 1.1, 0.18), 0.012, silver));
      break;
    case 'clarinet':
      out.push(merged([tube(v(0, 1.14, 0.12), v(0, 0.66, 0.4), 0.016, dark), tube(v(0, 0.69, 0.385), v(0, 0.63, 0.42), 0.03, dark)], dark));
      break;
    case 'trumpet':
      out.push(merged([tube(v(0, 1.14, 0.12), v(0, 1.1, 0.5), 0.012, brass), tube(v(0, 1.05, 0.2), v(0, 1.02, 0.42), 0.02, brass), cyl(0.06, 0.1, brass, 0, 1.05, 0.54, 16, 0.015).rotateX(Math.PI / 2)], brass));
      break;
  }
  return out;
}

/** Personne assise sur sa chaise, sans bras (pièce « seated » d'une recette) ; base au sol. */
function seated(m: THREE.Material): THREE.Mesh[] {
  const dark = mat('#1b1b20', 0.7);
  const skin = mat('#b08d78', 0.8);
  return [
    merged(
      [
        tube(v(0, 0.5, 0), v(0, 1.0, -0.02), 0.15, m),
        tube(v(-0.2, 1.0, 0), v(0.2, 1.0, 0), 0.06, m),
        ...[-1, 1].flatMap((s) => [tube(v(s * 0.1, 0.5, 0), v(s * 0.13, 0.5, 0.4), 0.07, m), tube(v(s * 0.13, 0, 0.4), v(s * 0.13, 0.5, 0.4), 0.055, m)]),
      ],
      m,
    ),
    ball(0.1, skin, 0, 1.2, 0.02),
    merged([box(0.42, 0.04, 0.4, dark, 0, 0.41, -0.05), box(0.4, 0.4, 0.03, dark, 0, 0.5, -0.24), ...[-0.18, 0.18].flatMap((x) => [-0.22, 0.12].map((z) => cyl(0.012, 0.42, dark, x, 0, z, 6)))], dark),
  ];
}

/** Forme décrite par une recette, étirée aux dimensions de l'élément. */
function recipe(s: UserShape, size: Vec3, color: string): THREE.Group {
  const g = new THREE.Group();
  const flat = new Map<THREE.Material, THREE.Mesh[]>();
  for (const p of s.parts) {
    const m = mat(p.color ?? color, p.metal ? 0.35 : 0.75, p.metal ? 0.8 : 0);
    const [w, h, d] = p.size;
    const turn = new THREE.Euler(...(p.rot.map((a) => (a * Math.PI) / 180) as Vec3), 'YXZ');
    if (p.form === 'seated') {
      const who = new THREE.Group();
      const inner = new THREE.Group();
      inner.add(...seated(m));
      inner.position.y = -0.65; // la pièce est placée par son centre
      who.add(inner);
      who.scale.set(w / 0.7, h / 1.3, d / 0.9);
      who.position.set(...p.pos);
      who.rotation.copy(turn);
      g.add(who);
      continue;
    }
    let geo: THREE.BufferGeometry;
    if (p.form === 'cylinder') geo = new THREE.CylinderGeometry(0.5 * (p.taper ?? 1), 0.5, 1, 24);
    else if (p.form === 'cone') geo = new THREE.ConeGeometry(0.5, 1, 24);
    else if (p.form === 'sphere') geo = new THREE.SphereGeometry(0.5, 20, 14);
    else if (p.form === 'person') geo = person().clone().translate(0, -0.5, 0).scale(1 / 0.5, 1, 1 / 0.3);
    else if (p.form === 'torus') {
      // Boudin d'épaisseur h dans un cercle hors tout de w × d.
      const r = Math.min(h / Math.max(w, d), 0.98) / 2;
      geo = new THREE.TorusGeometry(0.5 - r, r, 10, 32).rotateX(Math.PI / 2).scale(1, 1 / (2 * r), 1);
    } else geo = new THREE.BoxGeometry(1, 1, 1);
    const mesh = new THREE.Mesh(geo, m);
    mesh.scale.set(w, h, d);
    mesh.position.set(...p.pos);
    mesh.rotation.copy(turn);
    flat.set(m, [...(flat.get(m) ?? []), mesh]);
  }
  for (const [m, parts] of flat) g.add(merged(parts, m)); // un appel de dessin par couleur
  g.scale.set(size[0] / s.size[0], size[1] / s.size[1], size[2] / s.size[2]);
  return g;
}

/**
 * Construit l'élément (groupe à l'origine du centre de la base). `seed` (id de l'objet) rend la
 * disposition aléatoire du public reproductible.
 */
export function buildObject(kind: string, size: Vec3, color: string, seed: number): THREE.Group {
  const [w, h, d] = size;
  const g = new THREE.Group();
  const m = mat(color, 0.75);
  const black = mat('#111114', 0.6);
  const metal = mat('#9aa0a8', 0.35, 0.8);
  switch (kind) {
    case 'deck': {
      g.add(box(w, h, d, m));
      // (Jupe noire en retrait : non modélisée.)
      break;
    }
    case 'stairs': {
      const n = Math.max(2, Math.round(h / 0.18));
      for (let i = 0; i < n; i++) g.add(box(w, (h * (i + 1)) / n, d / n, m, 0, 0, d / 2 - (d / n) * (i + 0.5)));
      break;
    }
    case 'truss':
      g.add(new THREE.Mesh(trussGeometry(w, Math.max(0.15, Math.min(h, d)), false), mat(color, 0.35, 0.85)));
      break;
    case 'tower':
      g.add(new THREE.Mesh(trussGeometry(h, Math.max(0.15, Math.min(w, d)), true), mat(color, 0.35, 0.85)));
      g.add(box(Math.max(w, d) * 2.2, 0.02, Math.max(w, d) * 2.2, metal));
      break;
    case 'tbar':
      g.add(cyl(0.025, h, m));
      g.add(tube(new THREE.Vector3(-w / 2, h, 0), new THREE.Vector3(w / 2, h, 0), 0.025, m));
      for (let k = 0; k < 3; k++) {
        const a = (k / 3) * Math.PI * 2;
        g.add(tube(new THREE.Vector3(0, 0.6, 0), new THREE.Vector3(Math.cos(a) * 0.6, 0, Math.sin(a) * 0.6), 0.015, m));
      }
      break;
    case 'tripod':
      g.add(cyl(0.022, h, m));
      for (let k = 0; k < 3; k++) {
        const a = (k / 3) * Math.PI * 2;
        g.add(tube(new THREE.Vector3(0, h * 0.3, 0), new THREE.Vector3((Math.cos(a) * w) / 2, 0, (Math.sin(a) * d) / 2), 0.014, m));
      }
      break;
    case 'person': {
      const p = new THREE.Mesh(person(), m);
      p.scale.set(w / 0.5, h, d / 0.3);
      g.add(p);
      break;
    }
    case 'crowd': {
      const r = rng(seed);
      // ≈ 1,5 personne / m², tailles, orientations (face à la scène) et teintes variées.
      const count = Math.min(1500, Math.round(w * d * 1.5));
      const inst = new THREE.InstancedMesh(person(), m, count);
      const tmp = new THREE.Object3D();
      const tints = ['#4d4a55', '#5a4a3f', '#3b4557', '#55504a', '#2f2f36', '#6a5a50'].map((c) => new THREE.Color(c));
      for (let i = 0; i < count; i++) {
        const hh = (h / 1.75) * (1.55 + r() * 0.35);
        tmp.position.set((r() - 0.5) * w, 0, (r() - 0.5) * d);
        tmp.rotation.set(0, Math.PI + (r() - 0.5) * 0.8, 0);
        tmp.scale.set(hh * (0.9 + r() * 0.25), hh, hh);
        tmp.updateMatrix();
        inst.setMatrixAt(i, tmp.matrix);
        inst.setColorAt(i, tints[Math.floor(r() * tints.length)]);
      }
      g.add(inst);
      break;
    }
    case 'choir': {
      // Rangs réguliers, debout, face au public (tailles légèrement variées).
      const r = rng(seed);
      const cols = Math.max(1, Math.round(w / 0.66));
      const rows = Math.max(1, Math.round(d / 0.5));
      const inst = new THREE.InstancedMesh(person(), m, cols * rows);
      const tmp = new THREE.Object3D();
      for (let i = 0; i < cols * rows; i++) {
        const row = Math.floor(i / cols);
        const hh = h * (0.95 + r() * 0.08);
        // Un rang sur deux est décalé : les visages de derrière passent entre ceux de devant.
        tmp.position.set((((i % cols) + 0.5) / cols - 0.5) * w + (row % 2 ? 0.12 : -0.12), 0, ((row + 0.5) / rows - 0.5) * d);
        tmp.scale.set(hh, hh, hh);
        tmp.updateMatrix();
        inst.setMatrixAt(i, tmp.matrix);
      }
      g.add(inst);
      break;
    }
    case 'violin':
    case 'cello':
    case 'flute':
    case 'clarinet':
    case 'trumpet':
      g.add(...musician(kind, m));
      g.scale.set(w / 0.7, h / 1.3, d / 0.9);
      break;
    case 'mallets': {
      // Lames (deux rangées) et tubes résonateurs sur un piètement.
      const n = Math.max(8, Math.round(w / 0.08));
      const bars: THREE.Mesh[] = [];
      const tubes: THREE.Mesh[] = [];
      for (let i = 0; i < n; i++) {
        const x = ((i + 0.5) / n - 0.5) * w;
        const k = 1 - (i / n) * 0.45; // lames plus courtes dans l'aigu
        bars.push(box((w / n) * 0.8, 0.025, d * 0.5 * k, m, x, h - 0.05, d * 0.2));
        if (i % 7 !== 2 && i % 7 !== 6) bars.push(box((w / n) * 0.8, 0.025, d * 0.4 * k, m, x, h - 0.025, -d * 0.25));
        tubes.push(cyl((w / n) * 0.32, h * 0.55 * k, metal, x, h * 0.92 - h * 0.55 * k, d * 0.2, 8));
      }
      const legs = [-1, 1].flatMap((s) => [box(0.05, h * 0.92, 0.05, black, s * w * 0.48, 0, -d * 0.4), box(0.05, h * 0.92, 0.05, black, s * w * 0.48, 0, d * 0.4)]);
      g.add(merged(bars, m), merged(tubes, metal), merged([...legs, box(w, 0.04, 0.04, black, 0, h * 0.3, 0)], black));
      break;
    }
    case 'bassdrum': {
      const R = Math.min(w, h) * 0.42;
      const drum = cyl(R, d * 0.8, mat('#6b2b1c', 0.45), 0, 0, 0, 32);
      drum.rotation.x = Math.PI / 2;
      drum.position.set(0, h - R, 0);
      g.add(drum);
      for (const s of [-1, 1]) {
        const skin = new THREE.Mesh(new THREE.CircleGeometry(R * 0.97, 32), m);
        skin.position.set(0, h - R, s * d * 0.405);
        if (s < 0) skin.rotation.y = Math.PI;
        g.add(skin);
      }
      g.add(merged([-1, 1].flatMap((s) => [tube(v(s * w * 0.45, 0, -d / 2), v(s * w * 0.4, h - R, 0), 0.02, black), tube(v(s * w * 0.45, 0, d / 2), v(s * w * 0.4, h - R, 0), 0.02, black)]), black));
      break;
    }
    case 'timpani':
      for (const s of [-1, 1]) {
        const R = Math.min(w / 4, d / 2) * (s < 0 ? 1 : 0.9);
        const bowl = new THREE.Mesh(new THREE.SphereGeometry(R, 24, 12, 0, Math.PI * 2, Math.PI / 2, Math.PI / 2), mat(color, 0.3, 0.8));
        bowl.position.set((s * w) / 4, h, 0);
        g.add(bowl, cyl(R, 0.03, mat('#e8e2d4', 0.8), (s * w) / 4, h - 0.01, 0, 24));
        g.add(cyl(0.05, h - R * 0.9, black, (s * w) / 4, 0, 0), cyl(R * 0.7, 0.05, black, (s * w) / 4, 0, 0));
      }
      break;
    case 'curtain': {
      // Tissu plissé : bande ondulée sur la largeur, un pli tous les 30 cm environ.
      const n = Math.max(8, Math.round(w / 0.04));
      const shape = new THREE.PlaneGeometry(w, h, n, 1);
      const p = shape.attributes.position;
      for (let i = 0; i < p.count; i++) p.setZ(i, (Math.sin((p.getX(i) + w / 2) * 21) * d) / 2);
      shape.translate(0, h / 2, 0);
      shape.computeVertexNormals();
      const back = shape.clone().rotateY(Math.PI); // deux faces : visible de la scène et des coulisses
      back.translate(0, 0, -0.01);
      const cloth = mat(color, 0.95);
      g.add(new THREE.Mesh(mergeGeometries([shape, back])!, cloth));
      shape.dispose();
      back.dispose();
      break;
    }
    case 'drums': {
      const shell = mat(color, 0.4, 0.2);
      g.add(cyl(0.28, 0.45, shell, 0, 0, -0.1).rotateX(Math.PI / 2).translateY(0)); // grosse caisse
      g.children[0].position.set(0, 0.28, 0.1);
      // Le batteur est derrière (−z), face au public : caisse claire et tom basse de son côté.
      g.add(cyl(0.18, 0.15, shell, -0.35, 0.55, -0.3));
      g.add(cyl(0.15, 0.18, shell, 0.15, 0.62, -0.05));
      g.add(cyl(0.15, 0.18, shell, 0.45, 0.62, -0.05));
      g.add(cyl(0.22, 0.4, shell, 0.6, 0.2, -0.4));
      for (const [x, z, y] of [[-0.75, 0.15, 0.95], [0.8, -0.3, 1.1], [-0.4, -0.45, 1.15]]) {
        g.add(cyl(0.012, y, metal, x, 0, z));
        g.add(cyl(0.22, 0.005, mat('#c9a43a', 0.3, 0.9), x, y, z, 24));
      }
      g.add(cyl(0.17, 0.5, black, 0, 0, -0.6)); // tabouret
      g.scale.set(w / 2, h / 1.2, d / 1.6);
      break;
    }
    case 'amp':
    case 'bassamp':
    case 'speaker':
    case 'sub': {
      g.add(box(w, h, d, m));
      const grille = mat('#26262a', 0.95);
      const front = box(w * 0.88, h * 0.8, 0.005, grille, 0, h * 0.06, d / 2);
      g.add(front);
      break;
    }
    case 'monitor': {
      const shape = new THREE.Shape();
      shape.moveTo(-d / 2, 0);
      shape.lineTo(d / 2, 0);
      shape.lineTo(d / 2, h * 0.35);
      shape.lineTo(-d / 2, h);
      shape.closePath();
      const geo = new THREE.ExtrudeGeometry(shape, { depth: w, bevelEnabled: false });
      geo.translate(0, 0, -w / 2);
      geo.rotateY(-Math.PI / 2);
      g.add(new THREE.Mesh(geo, m));
      break;
    }
    case 'keyboard':
      g.add(box(w, 0.12, d, m, 0, h - 0.12, 0));
      g.add(box(w * 0.85, 0.02, d * 0.35, mat('#e8e8e8', 0.4), 0, h, -d * 0.25)); // touches côté musicien (−z)
      g.add(tube(new THREE.Vector3(-w * 0.3, 0, -d / 2), new THREE.Vector3(w * 0.3, h - 0.12, d / 2), 0.02, black));
      g.add(tube(new THREE.Vector3(w * 0.3, 0, -d / 2), new THREE.Vector3(-w * 0.3, h - 0.12, d / 2), 0.02, black));
      break;
    case 'mic':
      g.add(cyl(0.012, h, m));
      g.add(cyl(w / 2, 0.03, m, 0, 0, 0, 20));
      g.add(tube(new THREE.Vector3(0, h, 0), new THREE.Vector3(0, h + 0.05, 0.25), 0.01, m));
      g.add(cyl(0.022, 0.12, black, 0, h, 0.28).rotateX(Math.PI / 3));
      break;
    case 'guitar': {
      const body = new THREE.Mesh(new THREE.CylinderGeometry(0.17, 0.2, 0.08, 20), m);
      body.rotation.x = Math.PI / 2 - 0.25;
      body.position.set(0, h * 0.32, 0);
      g.add(body);
      const neck = box(0.05, h * 0.55, 0.03, mat('#3b2412', 0.6), 0, h * 0.42, -0.02);
      neck.rotation.x = -0.25;
      g.add(neck);
      for (let k = 0; k < 3; k++) {
        const a = (k / 3) * Math.PI * 2;
        g.add(tube(new THREE.Vector3(0, 0.3, -0.05), new THREE.Vector3(Math.cos(a) * 0.17, 0, Math.sin(a) * 0.17 - 0.05), 0.008, black));
      }
      break;
    }
    case 'dj':
      g.add(box(w, h, d, m));
      g.add(box(w * 0.9, 0.06, d * 0.7, mat('#2a2a30', 0.5), 0, h, 0));
      g.add(box(w * 0.98, h * 0.7, 0.01, mat('#f2f2f2', 0.9), 0, h * 0.15, d / 2)); // façade claire (lycra)
      break;
    case 'screen':
      g.add(box(w, h, d, mat(color, 0.95)));
      g.add(box(w + 0.06, 0.04, d + 0.02, black, 0, h, 0));
      break;
    case 'column':
      g.add(cyl(w / 2, h, m, 0, 0, 0, 24, d / 2));
      break;
    default: {
      const own = userShape(kind);
      if (own?.parts.length) g.add(recipe(own, size, color));
      else {
        const b = box(w, h, d, m);
        g.add(b);
        if (own?.model) fillModel(g, own, size, b);
      }
    }
  }
  g.traverse((o) => {
    if ((o as THREE.Mesh).isMesh) {
      o.castShadow = true;
      o.receiveShadow = true;
    }
  });
  return g;
}

/** Libère les géométries d'un élément (pas la silhouette partagée ni les matériaux, mis en cache). */
export function disposeObject(o: THREE.Object3D) {
  o.userData.disposed = true;
  o.traverse((c) => {
    const m = c as THREE.Mesh;
    if (m.isMesh && m.geometry !== personGeo && !m.userData.shared) m.geometry.dispose();
  });
}
