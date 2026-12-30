// Modèles .glb des formes de l'utilisateur : lecture, mise à la taille, partage entre éléments.
// Le modèle est aplati (une liste de maillages) et ses matériaux sont remplacés par ceux du
// décor (materials.ts), pour recevoir la lumière, les ombres et les gobos des projecteurs.
import * as THREE from 'three';
import { patched } from './materials';
import { shapesChanged, type UserShape } from './shapes';
import type { Vec3 } from '../dmx.svelte';

/** Modèle prêt à poser : base centrée sur l'origine, dans une boîte de 1 × 1 × 1. */
interface Template {
  root: THREE.Group;
}
export interface ModelInfo {
  size: Vec3;
  triangles: number;
}

/** Aplatit une scène glTF : maillages visibles, position finale figée dans leur matrice. */
function flatten(scene: THREE.Object3D) {
  scene.updateMatrixWorld(true);
  const mats = new Map<THREE.Material, THREE.Material>();
  const convert = (src: THREE.Material) => {
    let m = mats.get(src);
    if (!m) {
      const s = src as THREE.MeshStandardMaterial;
      const std = new THREE.MeshStandardMaterial();
      if (s.isMeshStandardMaterial) std.copy(s);
      else Object.assign(std, { color: s.color?.clone() ?? new THREE.Color('#888'), map: s.map ?? null, side: s.side, transparent: s.transparent, opacity: s.opacity, alphaTest: s.alphaTest, vertexColors: s.vertexColors, roughness: 0.8 });
      m = patched(std);
      mats.set(src, m);
    }
    return m;
  };
  const root = new THREE.Group();
  const box = new THREE.Box3();
  let triangles = 0;
  scene.traverseVisible((o) => {
    const src = o as THREE.Mesh;
    if (!src.isMesh) return;
    const mesh = new THREE.Mesh(src.geometry, Array.isArray(src.material) ? src.material.map(convert) : convert(src.material));
    mesh.matrixAutoUpdate = false;
    mesh.matrix.copy(src.matrixWorld);
    mesh.castShadow = mesh.receiveShadow = true;
    mesh.userData.shared = true; // géométrie commune à tous les éléments : jamais libérée avec l'un d'eux
    root.add(mesh);
    if (!src.geometry.boundingBox) src.geometry.computeBoundingBox();
    box.union(src.geometry.boundingBox!.clone().applyMatrix4(src.matrixWorld));
    triangles += (src.geometry.index?.count ?? src.geometry.attributes.position.count) / 3;
  });
  if (box.isEmpty()) throw new Error('ce modèle ne contient aucune surface à afficher');
  return { root, box, triangles: Math.round(triangles) };
}

async function parse(data: ArrayBuffer) {
  const { GLTFLoader } = await import('three/addons/loaders/GLTFLoader.js'); // chargé seulement si besoin
  const gltf = await new GLTFLoader().parseAsync(data, '');
  return flatten(gltf.scene);
}

/** Lit un fichier avant son import : dimensions (m) et nombre de triangles. */
export async function inspectModel(file: File): Promise<ModelInfo> {
  const { root, box, triangles } = await parse(await file.arrayBuffer());
  root.traverse((o) => (o as THREE.Mesh).geometry?.dispose());
  return { size: box.getSize(new THREE.Vector3()).toArray() as Vec3, triangles };
}

const templates = new Map<string, { rev: number; load: Promise<Template> }>();

function template(shape: UserShape): Promise<Template> {
  const known = templates.get(shape.kind);
  if (known?.rev === shape.rev) return known.load;
  const load = (async () => {
    const r = await fetch(`/shapes/${shape.kind}?v=${shape.rev}`);
    if (!r.ok) throw new Error(`modèle indisponible (${r.status})`);
    const { root, box } = await parse(await r.arrayBuffer());
    const size = box.getSize(new THREE.Vector3());
    const mid = box.getCenter(new THREE.Vector3());
    // Une dimension nulle (modèle plat) ne doit pas donner une échelle infinie.
    const s = size.toArray().map((x) => 1 / Math.max(x, 1e-4));
    const fit = new THREE.Matrix4().makeScale(s[0], s[1], s[2]).multiply(new THREE.Matrix4().makeTranslation(-mid.x, -box.min.y, -mid.z));
    for (const m of root.children) m.matrix.premultiply(fit);
    return { root };
  })();
  templates.set(shape.kind, { rev: shape.rev, load });
  // Échec (réseau) : oublié, pour réessayer au prochain affichage.
  load.then(() => setTimeout(shapesChanged), () => templates.get(shape.kind)?.load === load && templates.delete(shape.kind));
  return load;
}

/** Remplit `g` avec le modèle dès qu'il est chargé ; `waiting` (boîte d'attente) est alors retirée. */
export function fillModel(g: THREE.Group, shape: UserShape, size: Vec3, waiting: THREE.Mesh) {
  template(shape).then(
    (t) => {
      if (g.userData.disposed) return;
      g.remove(waiting);
      waiting.geometry.dispose();
      const c = t.root.clone();
      c.scale.set(...size);
      g.add(c);
    },
    (e) => console.warn(`forme « ${shape.label} » : ${(e as Error).message}`),
  );
}
