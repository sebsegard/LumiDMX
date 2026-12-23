// Atlas des motifs projetés : une case de 256 px par projecteur (gobos superposés, rotation,
// prisme, flou). Le même atlas sert à la lumière projetée sur les surfaces et aux faisceaux dans la fumée.
//
// Pourquoi un atlas dessiné en canvas 2D : une seule texture pour tous les projecteurs (les unités de
// texture d'un shader sont limitées), et le canvas sait déjà composer images, rotations, flou et
// mélanges (multiply pour superposer deux roues de gobos, lighter pour additionner les facettes d'un
// prisme ou les disques d'une barre). Une case n'est redessinée que si sa clé (motif + angles
// arrondis) change, et la texture n'est renvoyée au GPU qu'une fois par image (flush).
// Convention : case noire = pas de lumière, disque blanc = faisceau ouvert ; la couleur et l'intensité
// sont appliquées ensuite par la lumière (sauf barres : couleurs des cellules dans la case).
import * as THREE from 'three';

export const TILE = 256;
export const GRID = 4; // 4 × 4 = 16 projecteurs
export const ATLAS = TILE * GRID;

/** Motif d'une case : sous-ensemble de VisualState (fixtureState.ts). */
export interface Pattern {
  gobos: string[];
  goboAngle: number;
  prism: number;
  prismAngle: number;
  blur: number;
}

const images = new Map<string, HTMLImageElement>();
let onLoaded: (() => void) | null = null;

/** Image de gobo (servie sous /gobos/), chargée à la demande ; null tant qu'elle n'est pas arrivée. */
function image(path: string): HTMLImageElement | null {
  let img = images.get(path);
  if (!img) {
    img = new Image(TILE, TILE);
    img.onload = () => onLoaded?.();
    img.src = `/gobos/${path}`;
    images.set(path, img);
  }
  return img.complete && img.naturalWidth > 0 ? img : null;
}

/** Atlas GRID × GRID cases ; la case i correspond au i-ème projecteur dans l'ordre de rendu de Stage3D. */
export class GoboAtlas {
  readonly canvas = document.createElement('canvas');
  readonly texture: THREE.CanvasTexture;
  private ctx: CanvasRenderingContext2D;
  private tmp = document.createElement('canvas');
  private tctx: CanvasRenderingContext2D;
  /** Clé du motif actuellement dessiné dans chaque case (évite de redessiner à chaque image). */
  private keys: string[] = [];
  private dirty = false;

  constructor() {
    this.canvas.width = this.canvas.height = ATLAS;
    this.tmp.width = this.tmp.height = TILE;
    this.ctx = this.canvas.getContext('2d')!;
    this.tctx = this.tmp.getContext('2d')!;
    this.ctx.fillStyle = '#000';
    this.ctx.fillRect(0, 0, ATLAS, ATLAS);
    this.texture = new THREE.CanvasTexture(this.canvas);
    // Valeurs utilisées telles quelles comme facteur de lumière (pas de conversion sRGB) ; pas de
    // mipmaps : elles mélangeraient les cases voisines.
    this.texture.colorSpace = THREE.NoColorSpace;
    this.texture.flipY = false;
    this.texture.generateMipmaps = false;
    this.texture.minFilter = THREE.LinearFilter;
    onLoaded = () => (this.keys = []); // image arrivée : tout redessiner
  }

  /** Décalage (u, v) de la case dans l'atlas (coin, en fraction). */
  static offset(i: number): [number, number] {
    return [(i % GRID) / GRID, Math.floor(i / GRID) / GRID];
  }

  /** Dessine le motif d'un projecteur dans la case i (dessin dans un canvas de travail, puis copie). */
  set(i: number, p: Pattern) {
    if (i >= GRID * GRID) return;
    const key = `${p.gobos.join('|')}#${p.goboAngle.toFixed(1)}#${p.prism}#${p.prismAngle.toFixed(1)}#${p.blur.toFixed(2)}`;
    if (this.keys[i] === key) return;
    this.keys[i] = key;
    this.draw(p);
    const [u, v] = GoboAtlas.offset(i);
    this.ctx.clearRect(u * ATLAS, v * ATLAS, TILE, TILE);
    this.ctx.drawImage(this.tmp, u * ATLAS, v * ATLAS);
    this.dirty = true;
  }

  /**
   * Barre à faisceaux : disques des cellules (centre et rayon en fraction du rayon de la case,
   * couleur déjà multipliée par l'intensité, 0..1). Les disques qui se recouvrent s'additionnent.
   */
  setDots(i: number, dots: { x: number; y: number; r: number; c: [number, number, number] }[]) {
    if (i >= GRID * GRID) return;
    // Clé quantifiée : de petites variations (mouvement, fondu) ne redessinent pas à chaque image.
    const q = (v: number) => Math.round(v * 200);
    const key = 'dots:' + dots.map((d) => `${q(d.x)},${q(d.y)},${q(d.r)},${q(d.c[0])},${q(d.c[1])},${q(d.c[2])}`).join(';');
    if (this.keys[i] === key) return;
    this.keys[i] = key;
    const c = this.tctx;
    c.save();
    c.filter = 'none';
    c.globalCompositeOperation = 'source-over';
    c.fillStyle = '#000';
    c.fillRect(0, 0, TILE, TILE);
    c.globalCompositeOperation = 'lighter';
    const R = TILE / 2 - 4;
    for (const d of dots) {
      if (d.c[0] + d.c[1] + d.c[2] < 0.002) continue;
      const cx = TILE / 2 + d.x * R;
      const cy = TILE / 2 + d.y * R;
      const r = Math.max(1.5, d.r * R);
      const col = (a: number) => `rgba(${Math.round(Math.min(1, d.c[0]) * 255)},${Math.round(Math.min(1, d.c[1]) * 255)},${Math.round(Math.min(1, d.c[2]) * 255)},${a})`;
      // Bord net (lentille de « beam ») : les contours des disques superposés restent visibles.
      const g = c.createRadialGradient(cx, cy, Math.max(0, r - 2.5), cx, cy, r);
      g.addColorStop(0, col(1));
      g.addColorStop(1, col(0));
      c.fillStyle = g;
      c.beginPath();
      c.arc(cx, cy, r, 0, Math.PI * 2);
      c.fill();
    }
    c.restore();
    const [u, v] = GoboAtlas.offset(i);
    this.ctx.clearRect(u * ATLAS, v * ATLAS, TILE, TILE);
    this.ctx.drawImage(this.tmp, u * ATLAS, v * ATLAS);
    this.dirty = true;
  }

  /** À appeler une fois par image : envoie l'atlas à la carte graphique s'il a changé. */
  flush() {
    if (this.dirty) {
      this.texture.needsUpdate = true;
      this.dirty = false;
    }
  }

  private pattern(ctx: CanvasRenderingContext2D, size: number, p: Pattern) {
    // Disque blanc (lumière) puis gobos multipliés (noir = métal du gobo qui arrête la lumière).
    ctx.save();
    ctx.translate(size / 2, size / 2);
    ctx.rotate((p.goboAngle * Math.PI) / 180);
    ctx.fillStyle = '#fff';
    ctx.beginPath();
    ctx.arc(0, 0, size / 2, 0, Math.PI * 2);
    ctx.fill();
    ctx.globalCompositeOperation = 'multiply';
    for (const g of p.gobos) {
      const img = image(g);
      if (img) ctx.drawImage(img, -size / 2, -size / 2, size, size);
    }
    ctx.restore();
  }

  /** Compose le motif complet (flou, prisme, bord adouci) dans le canvas de travail. */
  private draw(p: Pattern) {
    const c = this.tctx;
    c.save();
    c.globalCompositeOperation = 'source-over';
    c.filter = 'none';
    c.fillStyle = '#000';
    c.fillRect(0, 0, TILE, TILE);
    // Focus / frost : flou du canvas (jusqu'à 7 px sur 256).
    const blur = p.blur * 7;
    c.filter = blur > 0.3 ? `blur(${blur.toFixed(1)}px)` : 'none';
    const R = TILE / 2 - 4;
    if (p.prism > 1) {
      // Prisme : copies réduites du motif réparties en cercle (lumière partagée entre facettes).
      const s = R * 1.05;
      const off = R * 0.5;
      const sub = document.createElement('canvas');
      sub.width = sub.height = Math.ceil(s);
      const sc = sub.getContext('2d')!;
      this.pattern(sc, s, p);
      c.globalCompositeOperation = 'lighter';
      c.globalAlpha = Math.min(1, 2.2 / p.prism + 0.25);
      for (let k = 0; k < p.prism; k++) {
        const a = (p.prismAngle * Math.PI) / 180 + (k / p.prism) * Math.PI * 2;
        c.drawImage(sub, TILE / 2 + Math.cos(a) * off - s / 2, TILE / 2 + Math.sin(a) * off - s / 2);
      }
    } else {
      c.translate(TILE / 2 - R, TILE / 2 - R);
      this.pattern(c, R * 2, p);
    }
    c.restore();
    // Bord du faisceau adouci.
    c.save();
    c.globalCompositeOperation = 'destination-in';
    const g = c.createRadialGradient(TILE / 2, TILE / 2, R * (0.88 - p.blur * 0.3), TILE / 2, TILE / 2, R);
    g.addColorStop(0, '#fff');
    g.addColorStop(1, 'rgba(255,255,255,0)');
    c.fillStyle = g;
    c.fillRect(0, 0, TILE, TILE);
    c.restore();
  }

  dispose() {
    this.texture.dispose();
    onLoaded = null;
  }
}
