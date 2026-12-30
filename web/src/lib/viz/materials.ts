// Matériaux qui reçoivent la lumière des projecteurs avec leur motif (gobo, prisme) :
// MeshStandardMaterial dont le calcul des lumières « spot » est complété par l'atlas des motifs.
// La case i de l'atlas correspond au i-ème spot qui projette des ombres (ordre du rendu).
//
// Astuce : Three.js calcule déjà, pour chaque spot à ombre, la position du fragment dans le repère
// projeté de la lumière (vSpotLightCoord, utilisé pour la carte d'ombre). On réutilise ces
// coordonnées pour lire le motif dans l'atlas et multiplier la lumière directe du spot : c'est une
// projection de texture « gratuite », avec l'ombre et l'atténuation 1/d² calculées par Three.js.
// Le même patch accumule aussi l'éclairement reçu (vue lux).
import * as THREE from 'three';
import { GRID } from './gobo';

/** Atlas des motifs, partagé par référence par tous les matériaux patchés (Stage3D y place sa texture). */
export const goboUniform = { value: null as THREE.Texture | null };
/** Vue lux : uLux = 1 pour afficher l'éclairement ; uLuxScale convertit l'intensité rendue en lux. */
export const luxUniforms = { uLux: { value: 0 }, uLuxScale: { value: 1 } };

/** Échelle de la vue lux : paliers (lux) et couleurs (sRGB), partagés avec la légende. */
export const LUX_STOPS: [number, string][] = [
  [0, '#0b0b24'],
  [5, '#1e2f8a'],
  [25, '#1677c4'],
  [75, '#10a8a0'],
  [200, '#2fb344'],
  [500, '#e3cc1a'],
  [1000, '#f08a1c'],
  [2000, '#dc2626'],
  [5000, '#ffffff'],
];

/**
 * Génère la fonction GLSL luxColor() : interpolation des paliers LUX_STOPS sur une échelle
 * log10(1 + lux) (l'œil et les besoins d'éclairage vont de quelques lux à plusieurs milliers).
 */
function luxGlsl(): string {
  const lin = (hex: string) => {
    const c = new THREE.Color(hex); // converti en linéaire par three
    return `vec3(${c.r.toFixed(4)}, ${c.g.toFixed(4)}, ${c.b.toFixed(4)})`;
  };
  const pos = (lux: number) => Math.log10(1 + lux).toFixed(5);
  let s = `vec3 luxColor( float lux ) {\n  float x = log( 1.0 + max( lux, 0.0 ) ) / log( 10.0 );\n`;
  s += `  vec3 c = ${lin(LUX_STOPS[0][1])};\n`;
  for (let i = 1; i < LUX_STOPS.length; i++) {
    const [a, ca] = LUX_STOPS[i - 1];
    const [b, cb] = LUX_STOPS[i];
    s += `  c = mix( c, mix( ${lin(ca)}, ${lin(cb)}, clamp( ( x - ${pos(a)} ) / ( ${pos(b)} - ${pos(a)} ), 0.0, 1.0 ) ), step( ${pos(a)}, x ) );\n`;
  }
  return s + '  return c;\n}\n';
}

/** Remplace #include <common> : uniforms ajoutés, luxColor() et lecture d'une case de l'atlas. */
const HEADER = /* glsl */ `
#include <common>
uniform float uLux;
uniform float uLuxScale;
${luxGlsl()}
uniform sampler2D uGobo;
vec3 goboAt( const in int idx, vec2 uv ) {
  vec2 cell = vec2( float( idx % ${GRID} ), float( idx / ${GRID} ) );
  uv = clamp( uv, 0.004, 0.996 );
  return texture2D( uGobo, ( cell + uv ) / ${GRID}.0 ).rgb;
}
`;

/**
 * Injecté dans la boucle (déroulée) des spots de lights_fragment_begin : pour les spots qui ont des
 * coordonnées projetées, la lumière directe est multipliée par le motif ; hors du cadre de
 * projection, elle est nulle.
 */
const SPOT = /* glsl */ `
		#undef SPOT_LIGHT_MAP_INDEX
		#if ( UNROLLED_LOOP_INDEX < NUM_SPOT_LIGHT_COORDS )
		{
			vec3 gc = vSpotLightCoord[ i ].xyz / vSpotLightCoord[ i ].w;
			bool inG = all( lessThan( abs( gc * 2. - 1. ), vec3( 1.0 ) ) );
			directLight.color *= inG ? goboAt( UNROLLED_LOOP_INDEX, gc.xy ) : vec3( 0.0 );
		}
		#endif
`;

/** Éclairement reçu (lux) : somme des spots (motif et ombre compris) × cos(incidence). */
const LUX_ACC = /* glsl */ `$1
		luxAcc += dot( directLight.color, vec3( 0.2126, 0.7152, 0.0722 ) ) * saturate( dot( geometryNormal, directLight.direction ) );`;

/**
 * Fin du shader en vue lux : fausse couleur (légèrement ombrée pour garder le relief) ; la valeur
 * brute en lux est écrite dans l'alpha, lue par Stage3D.luxAtPixel pour les relevés.
 */
const LUX_OUT = /* glsl */ `
#include <dithering_fragment>
if ( uLux > 0.5 ) {
  float lux = luxAcc * uLuxScale;
  vec3 n = inverseTransformDirection( geometryNormal, viewMatrix );
  float shade = 0.62 + 0.38 * max( 0.0, dot( n, normalize( vec3( 0.35, 1.0, 0.55 ) ) ) );
  gl_FragColor = vec4( luxColor( lux ) * shade, lux );
}
`;

/**
 * Modifie le shader standard au moment de sa compilation (onBeforeCompile) par remplacement de texte
 * dans les chunks Three.js. Les uniforms sont partagés par référence : un changement de valeur suffit,
 * sans recompiler. Clé de cache commune : les matériaux patchés aux paramètres compatibles partagent le même programme.
 */
function patch(m: THREE.MeshStandardMaterial) {
  m.onBeforeCompile = (shader) => {
    shader.uniforms.uGobo = goboUniform;
    shader.uniforms.uLux = luxUniforms.uLux;
    shader.uniforms.uLuxScale = luxUniforms.uLuxScale;
    const lights = THREE.ShaderChunk.lights_fragment_begin
      .replace('#undef SPOT_LIGHT_MAP_INDEX', SPOT)
      .replace(/(vSpotLightCoord\[ i \] \) : 1\.0;\s*#endif)/, LUX_ACC); // après le #endif : tous les spots
    shader.fragmentShader = shader.fragmentShader
      .replace('#include <common>', HEADER)
      .replace('#include <lights_fragment_begin>', 'float luxAcc = 0.0;\n' + lights)
      .replace('#include <dithering_fragment>', LUX_OUT);
  };
  m.customProgramCacheKey = () => 'lumidmx-gobo';
  return m;
}

/** Matériau d'un modèle importé, rendu sensible aux gobos et à la vue lux comme le reste du décor. */
export const patched = patch;

const cache = new Map<string, THREE.MeshStandardMaterial>();

/** Matériau partagé (couleur, rugosité, métal) : un seul exemplaire par combinaison, réutilisé par tout le décor. */
export function mat(color: string | number, roughness = 0.8, metalness = 0, side: THREE.Side = THREE.FrontSide): THREE.MeshStandardMaterial {
  const key = `${color}|${roughness}|${metalness}|${side}`;
  let m = cache.get(key);
  if (!m) {
    m = patch(new THREE.MeshStandardMaterial({ color, roughness, metalness, side }));
    cache.set(key, m);
  }
  return m;
}

export function disposeMaterials() {
  for (const m of cache.values()) m.dispose();
  cache.clear();
}
