// Faisceaux dans la fumée : cône rendu par sa face arrière, dans lequel on intègre (marche de rayon)
// la lumière diffusée, avec le motif (gobo, prisme) de l'atlas et l'occultation par la profondeur
// de la scène (un objet dans le faisceau le coupe). Rendu en demi-résolution puis ajouté à l'image.
//
// Pourquoi la face arrière : chaque pixel du cône donne alors le point de SORTIE du rayon de vue ;
// le point d'entrée est calculé analytiquement (ou c'est la caméra si elle est dans le faisceau).
// Le rendu reste juste quand la caméra est dans le cône, et chaque pixel n'est traité qu'une fois.
// Modèle physique simplifié : diffusion simple, sans absorption ; la lumière reçue en un point du
// faisceau vaut I × motif / d² (d = distance au projecteur), intégrée sur la longueur traversée.
// Les cônes sont en mélange additif : les faisceaux qui se croisent s'additionnent comme en vrai.
import * as THREE from 'three';
import { Pass, FullScreenQuad } from 'three/addons/postprocessing/Pass.js';
import { GRID } from './gobo';

/** Calque Three.js des cônes : ignoré par le rendu principal (calque 0), dessiné seulement par BeamPass. */
export const BEAM_LAYER = 1;

/** Cône unité : sommet à l'origine, ouverture vers +y, rayon 1 à y = 1. */
export const coneGeometry = (() => {
  const g = new THREE.ConeGeometry(1, 1, 40, 1, false);
  g.rotateX(Math.PI);
  g.translate(0, 0.5, 0);
  return g;
})();

const vertex = /* glsl */ `
varying vec3 vPos;
void main() {
  vPos = position;
  gl_Position = projectionMatrix * modelViewMatrix * vec4( position, 1.0 );
}
`;

const fragment = /* glsl */ `
#include <packing>
uniform mat4 uModel;
uniform mat4 uModelInv;
uniform sampler2D uDepth;
uniform sampler2D uGobo;
uniform vec2 uCell;
uniform vec2 uRes;
uniform float uNear;
uniform float uFar;
uniform vec3 uColor;
varying vec3 vPos;

void main() {
  // Repère du cône unité (sommet à l'origine, axe +y, rayon = y) : o = caméra, pe = point de sortie.
  vec3 o = ( uModelInv * vec4( cameraPosition, 1.0 ) ).xyz;
  vec3 pe = vPos;
  vec3 d = pe - o;
  float tIn = 0.0;
  // Caméra hors du cône : entrée = 1re intersection avec la surface x² + z² = y² (2nd degré)
  // ou avec le disque du fond (y = 1).
  bool inside = o.y > 0.0 && o.y < 1.0 && dot( o.xz, o.xz ) < o.y * o.y;
  if ( !inside ) {
    float best = 1.0;
    float a = d.x * d.x + d.z * d.z - d.y * d.y;
    float b = 2.0 * ( o.x * d.x + o.z * d.z - o.y * d.y );
    float c = o.x * o.x + o.z * o.z - o.y * o.y;
    float disc = b * b - 4.0 * a * c;
    if ( disc >= 0.0 && abs( a ) > 1e-7 ) {
      float s = sqrt( disc );
      float t1 = ( -b - s ) / ( 2.0 * a );
      float t2 = ( -b + s ) / ( 2.0 * a );
      vec3 p1 = o + d * t1;
      vec3 p2 = o + d * t2;
      if ( t1 > 0.0 && t1 < best && p1.y >= 0.0 && p1.y <= 1.0 ) best = t1;
      if ( t2 > 0.0 && t2 < best && p2.y >= 0.0 && p2.y <= 1.0 ) best = t2;
    }
    if ( abs( d.y ) > 1e-7 ) {
      float tc = ( 1.0 - o.y ) / d.y;
      vec3 pc = o + d * tc;
      if ( tc > 0.0 && tc < best && dot( pc.xz, pc.xz ) <= 1.0 ) best = tc;
    }
    tIn = best;
  }
  if ( tIn >= 0.999 ) discard;

  vec3 wIn = ( uModel * vec4( o + d * tIn, 1.0 ) ).xyz;
  vec3 wOut = ( uModel * vec4( pe, 1.0 ) ).xyz;
  // Occultation : profondeur de la scène opaque à ce pixel.
  float sceneZ = perspectiveDepthToViewZ( texture2D( uDepth, gl_FragCoord.xy / uRes ).x, uNear, uFar );
  float zIn = ( viewMatrix * vec4( wIn, 1.0 ) ).z;
  float zOut = ( viewMatrix * vec4( wOut, 1.0 ) ).z;
  if ( zIn < sceneZ ) discard;
  // Un objet entre l'entrée et la sortie : on n'intègre que jusqu'à lui (z de vue négatifs).
  float tEnd = zOut < sceneZ ? clamp( ( zIn - sceneZ ) / ( zIn - zOut ), 0.0, 1.0 ) : 1.0;
  float seg = length( wOut - wIn ) * tEnd;

  vec3 apex = ( uModel * vec4( 0.0, 0.0, 0.0, 1.0 ) ).xyz;
  // Décalage pseudo-aléatoire des échantillons par pixel : peu de pas sans bandes visibles (grain fin).
  float jitter = fract( sin( dot( gl_FragCoord.xy, vec2( 12.9898, 78.233 ) ) ) * 43758.5453 );
  vec3 acc = vec3( 0.0 );
  const int N = STEPS;
  for ( int k = 0; k < N; k ++ ) {
    float f = ( float( k ) + jitter ) / float( N ) * tEnd;
    vec3 w = mix( wIn, wOut, f );
    vec3 g = ( uModelInv * vec4( w, 1.0 ) ).xyz;
    if ( g.y <= 0.0005 ) continue;
    // Projection centrale depuis le sommet : q dans le disque unité = coordonnée dans la case du motif.
    vec2 q = g.xz / g.y;
    if ( dot( q, q ) > 1.0 ) continue;
    vec3 tex = texture2D( uGobo, ( uCell + clamp( q * 0.5 + 0.5, 0.004, 0.996 ) ) / ${GRID}.0 ).rgb;
    float dist = max( distance( w, apex ), 0.3 );
    acc += tex / ( dist * dist );
  }
  // Somme × longueur d'un pas = intégrale de la lumière diffusée sur le segment visible.
  gl_FragColor = vec4( uColor * acc * ( seg / float( N ) ), 1.0 );
}
`;

/**
 * Matériau d'un cône de faisceau (un par cône). `steps` : nombre d'échantillons le long du rayon
 * (finesse du faisceau, coût). Uniforms mis à jour par Stage3D (matrices, case de l'atlas, couleur ×
 * intensité) et par BeamPass (profondeur, résolution, near / far).
 */
export function beamMaterial(atlas: THREE.Texture, steps = 32): THREE.ShaderMaterial {
  return new THREE.ShaderMaterial({
    defines: { STEPS: steps },
    uniforms: {
      uModel: { value: new THREE.Matrix4() },
      uModelInv: { value: new THREE.Matrix4() },
      uDepth: { value: null },
      uGobo: { value: atlas },
      uCell: { value: new THREE.Vector2() },
      uRes: { value: new THREE.Vector2(1, 1) },
      uNear: { value: 0.1 },
      uFar: { value: 200 },
      uColor: { value: new THREE.Vector3() },
    },
    vertexShader: vertex,
    fragmentShader: fragment,
    // Face arrière, sans test de profondeur matériel : l'occultation est faite dans le shader
    // avec la profondeur du rendu principal (le tampon de BeamPass n'en contient pas).
    side: THREE.BackSide,
    transparent: true,
    depthTest: false,
    depthWrite: false,
    blending: THREE.AdditiveBlending,
  });
}

/** Composition : image de la scène + faisceaux (agrandis par filtrage linéaire), en addition. */
const compose = new THREE.ShaderMaterial({
  uniforms: { tBase: { value: null }, tBeam: { value: null } },
  vertexShader: /* glsl */ `varying vec2 vUv; void main() { vUv = uv; gl_Position = vec4( position.xy, 0.0, 1.0 ); }`,
  fragmentShader: /* glsl */ `
    uniform sampler2D tBase; uniform sampler2D tBeam; varying vec2 vUv;
    void main() { vec4 b = texture2D( tBase, vUv ); gl_FragColor = vec4( b.rgb + texture2D( tBeam, vUv ).rgb, b.a ); }`,
  depthTest: false,
  depthWrite: false,
});

/**
 * Passe de post-traitement : faisceaux (calque BEAM_LAYER) en demi-résolution, ajoutés à l'image.
 * Les faisceaux sont flous par nature : les calculer sur 1/4 (ou moins) des pixels divise le coût
 * du raymarching sans perte visible. `scale` dépend de la qualité.
 */
export class BeamPass extends Pass {
  private rt = new THREE.WebGLRenderTarget(1, 1, { type: THREE.HalfFloatType });
  private quad = new FullScreenQuad(compose);
  scale = 0.5;

  constructor(
    private scene: THREE.Scene,
    private camera: THREE.PerspectiveCamera,
    private beams: () => THREE.ShaderMaterial[],
  ) {
    super();
  }

  setSize(w: number, h: number) {
    this.rt.setSize(Math.max(1, Math.round(w * this.scale)), Math.max(1, Math.round(h * this.scale)));
  }

  render(renderer: THREE.WebGLRenderer, writeBuffer: THREE.WebGLRenderTarget, readBuffer: THREE.WebGLRenderTarget) {
    const res = new THREE.Vector2(this.rt.width, this.rt.height);
    // readBuffer = rendu de la scène (couleur + profondeur) produit par RenderPass.
    for (const m of this.beams()) {
      m.uniforms.uDepth.value = readBuffer.depthTexture;
      m.uniforms.uRes.value.copy(res);
      m.uniforms.uNear.value = this.camera.near;
      m.uniforms.uFar.value = this.camera.far;
    }
    const prevAuto = renderer.autoClear;
    const prevBg = this.scene.background;
    // Rendu des seuls cônes sur fond noir transparent (fond de scène retiré le temps de la passe).
    renderer.autoClear = false;
    this.scene.background = null;
    renderer.setRenderTarget(this.rt);
    renderer.setClearColor(0x000000, 0);
    renderer.clear(true, true, false);
    this.camera.layers.set(BEAM_LAYER);
    renderer.render(this.scene, this.camera);
    this.camera.layers.set(0);
    this.scene.background = prevBg;
    renderer.autoClear = prevAuto;

    compose.uniforms.tBase.value = readBuffer.texture;
    compose.uniforms.tBeam.value = this.rt.texture;
    renderer.setRenderTarget(this.renderToScreen ? null : writeBuffer);
    this.quad.render(renderer);
  }

  dispose() {
    this.rt.dispose();
    this.quad.dispose();
  }
}
