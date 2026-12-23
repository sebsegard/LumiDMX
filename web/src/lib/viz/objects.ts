// Éléments de décor du plateau : modèles simples construits par code.
// Convention : origine au centre de la base, size = [largeur (x), hauteur (y), profondeur (z)] en mètres.
// Pas de fichiers de modèles : des primitives Three.js assemblées, avec les matériaux partagés de
// materials.ts (ils reçoivent donc motifs et ombres des projecteurs). Pour la performance : géométries
// fusionnées (truss), géométrie de silhouette unique et InstancedMesh pour le public (jusqu'à 1500
// personnes en un seul appel de dessin).
import * as THREE from 'three';
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js';
import { mat } from './materials';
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
  { kind: 'drums', label: 'Batterie', group: 'Instruments', size: [2, 1.2, 1.6], color: '#8a1c1c' },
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
  { kind: 'wall', label: 'Mur / panneau', group: 'Décor', size: [4, 3, 0.2], color: '#3a3a42' },
  { kind: 'box', label: 'Boîte', group: 'Décor', size: [1, 1, 1], color: '#55555f' },
  { kind: 'column', label: 'Colonne', group: 'Décor', size: [0.5, 3, 0.5], color: '#55555f' },
];

export const catalogItem = (kind: string) => CATALOG.find((c) => c.kind === kind);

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
    case 'drums': {
      const shell = mat(color, 0.4, 0.2);
      g.add(cyl(0.28, 0.45, shell, 0, 0, -0.1).rotateX(Math.PI / 2).translateY(0)); // grosse caisse
      g.children[0].position.set(0, 0.28, 0.1);
      g.add(cyl(0.18, 0.15, shell, -0.35, 0.55, 0.25));
      g.add(cyl(0.15, 0.18, shell, 0.15, 0.62, -0.05));
      g.add(cyl(0.15, 0.18, shell, 0.45, 0.62, -0.05));
      g.add(cyl(0.22, 0.4, shell, 0.65, 0.2, 0.35));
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
      g.add(box(w * 0.85, 0.02, d * 0.35, mat('#e8e8e8', 0.4), 0, h, d * 0.25));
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
    default:
      g.add(box(w, h, d, m));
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
  o.traverse((c) => {
    const m = c as THREE.Mesh;
    if (m.isMesh && m.geometry !== personGeo) m.geometry.dispose();
  });
}
