//! Serveur MCP (Model Context Protocol) : façade de la couche d'actions IA (`crate::ai`) pour les
//! assistants (Claude Desktop, ChatGPT, Gemini CLI, Copilot, Cursor, LM Studio…). Voir docs/MCP.md.
//!
//! Deux transports :
//! - **HTTP** : `POST /mcp` sur le serveur web du moteur (JSON-RPC, réponse JSON), réservé aux
//!   connexions locales (adresse de boucle, en-tête `Origin` local s'il est présent) ;
//! - **stdio** : `lumidmx --mcp`, lancé par l'application de bureau de l'assistant. Ce processus
//!   n'est qu'une passerelle : il relaie chaque message vers le `/mcp` du moteur qui tourne (et le
//!   démarre s'il ne tourne pas). Le moteur reste unique, avec son interface et sa sortie DMX.

use crate::ai::{audio, Ai};
use crate::engine::Engine;
use axum::body::Bytes;
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};

/// Versions du protocole acceptées (la plus récente en premier).
const VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "LumiDMX est une console lumière DMX. Répondez à l'utilisateur en français.\n\
- Commencez par get_rig (son matériel : fixtures, rôles, capacités, groupes) et get_show (scènes, timelines). \
Ne supposez jamais un matériel : chaque utilisateur a son propre patch ; parlez de ses groupes et de ses fixtures par leur nom.\n\
- Pour un show calé sur une musique : list_audio, puis analyze_audio. Confirmez avec l'utilisateur le tempo, \
le premier temps et la structure (intro, couplets, refrains…) avant de construire.\n\
- Avant de composer, lisez get_guide style et get_guide effets (et get_guide fixtures avant d'écrire une définition).\n\
- Adaptez le style au genre : rock = tableaux plutôt fixes, mouvements lents (8 à 16 temps), flashs sur les accents ; \
électro = chenillards sur le kick, mouvements sur 2 à 4 temps ; ballade = fondus longs, peu de mouvement.\n\
- Positions pan / tilt : le sens dépend de l'accrochage (une lyre tête en bas inverse le tilt) ; vérifiez avec \
l'utilisateur avant de viser le public.\n\
- Modèle absent de la bibliothèque : avec la notice du fabricant (tableau DMX) fournie par l'utilisateur, \
écrire la définition et la vérifier par save_fixture_def avec dry_run, la corriger, puis l'enregistrer ; get_fixture_def \
montre un modèle proche à imiter. Ne rien inventer qui ne soit pas dans la notice.\n\
- Configurer le matériel : search_fixtures puis patch_fixtures (demander le mode DMX réglé sur les appareils et \
donner ensuite les adresses à régler), save_group, set_zone pour les têtes mobiles, puis save_position pour les \
positions utiles (« public »…), vérifiées avec l'utilisateur par preview.\n\
- Composer : save_scene décrit des looks génériques (cible = groupe, fixture, rôle ou « tout » ; dimmer, couleur, cellules, \
position, gobo, prisme, obturateur, zoom) que LumiDMX traduit pour chaque appareil ; les capacités absentes sont signalées \
dans « warnings ». Ranger les scènes d'un morceau dans un dossier (ex. « TimeLine/Titre »).\n\
- Timeline : save_timeline (musique, tempo repris de l'analyse), puis set_clips avec des dates en mesures et temps \
(« 13.1 » = mesure 13, temps 1). Piste 0 = prioritaire (couleurs, positions) ; un fond sur une piste haute, les accents sur la piste 0.\n\
- Vérifier : dry_run: true sur les outils qui modifient pour voir le résultat sans rien changer ; get_scene, get_timeline, \
preview (ce qui est réellement allumé) ; undo pour revenir en arrière. Ne jamais supprimer sans l'accord de l'utilisateur.\n\
- Mode spectacle (réglé par l'utilisateur dans l'interface) : toute modification est refusée ; ne pas insister.";

/// Couche d'actions, créée au premier appel (une par moteur, donc une par processus).
static AI: OnceLock<Arc<Ai>> = OnceLock::new();

fn ai(engine: &Arc<Engine>) -> Arc<Ai> {
    AI.get_or_init(|| Ai::new(engine.clone())).clone()
}

/// Liste des outils et leurs schémas d'entrée.
fn tools() -> Value {
    let ro = json!({ "readOnlyHint": true, "idempotentHint": true, "openWorldHint": false });
    let none = json!({ "type": "object", "properties": {} });
    json!([
        { "name": "get_status", "title": "État de la console",
          "description": "État de la console : sorties DMX (USB, Art-Net), timeline en cours et position, effets live, grand master, blackout, projet ouvert.",
          "inputSchema": none, "annotations": ro },
        { "name": "get_rig", "title": "Matériel",
          "description": "Matériel de l'utilisateur : fixtures (nom, modèle, adresse, rôle proposé, capacités en clair : couleurs, roue, gobos, prisme, pan/tilt et zone de sécurité, cellules), groupes et rôles qu'ils contiennent. À appeler en premier : chaque patch est différent.",
          "inputSchema": none, "annotations": ro },
        { "name": "get_show", "title": "Contenu du projet",
          "description": "Contenu du projet : dossiers, scènes, chasers, timelines (musique, durée, tempo, premier temps, nombre de mesures et de clips) et enchaînement.",
          "inputSchema": none, "annotations": ro },
        { "name": "list_audio", "title": "Musiques",
          "description": "Fichiers audio du projet (mp3, wav, flac), utilisables par les timelines et par analyze_audio.",
          "inputSchema": none, "annotations": ro },
        { "name": "analyze_audio", "title": "Analyser une musique",
          "description": "Analyse une musique pour caler un show : tempo (et autres tempos plausibles), stabilité du tempo, premier temps de mesure, énergie par mesure (globale, graves, aigus, de 0 à 9), sections proposées et accents (coups de riff, claps, impacts) avec leur position mesure.temps. Mesures numérotées comme la règle de la timeline. Le premier appel décode le fichier (quelques secondes).",
          "inputSchema": {
              "type": "object",
              "properties": {
                  "file": { "type": "string", "description": "Nom du fichier, tel que donné par list_audio." },
                  "bpm_min": { "type": "number", "description": "Tempo minimum recherché (défaut 60). Resserrer la plage si le tempo trouvé est la moitié ou le double du vrai." },
                  "bpm_max": { "type": "number", "description": "Tempo maximum recherché (défaut 200)." },
                  "detail_from": { "type": "number", "description": "Début (s) d'une plage où lister les accents en détail (seuil plus bas)." },
                  "detail_to": { "type": "number", "description": "Fin (s) de cette plage." }
              },
              "required": ["file"]
          },
          "annotations": ro },
        { "name": "get_guide", "title": "Guide",
          "description": "Guides de LumiDMX : « style » (composer un show selon le genre, en rôles), « effets » (formes, réglages, valeurs de départ), « fixtures » (écrire une définition à partir d'une notice). Lire le guide utile avant de composer ou de créer une fixture.",
          "inputSchema": { "type": "object", "properties": { "topic": { "type": "string", "enum": ["style", "effets", "fixtures"] } }, "required": ["topic"] },
          "annotations": ro.clone() },
        { "name": "get_scene", "title": "Contenu d'une scène",
          "description": "Contenu lisible d'une scène : fixtures regroupées par réglages identiques (dimmer, couleur, cellules, position, gobo, prisme, obturateur…) et effets.",
          "inputSchema": { "type": "object", "properties": { "scene": { "type": ["integer", "string"], "description": "Id ou nom de la scène." } }, "required": ["scene"] },
          "annotations": ro },
        { "name": "get_timeline", "title": "Contenu d'une timeline",
          "description": "Propriétés d'une timeline (musique, durée, tempo, premier temps, nombre de mesures) et ses clips : piste, scène, début et fin en secondes et en mesure.temps, fondus, niveau.",
          "inputSchema": { "type": "object", "properties": { "timeline": { "type": ["integer", "string"], "description": "Id ou nom." } }, "required": ["timeline"] },
          "annotations": ro },
        { "name": "save_scene", "title": "Créer ou remplacer une scène",
          "description": "Crée une scène (ou remplace celle de même nom dans le même dossier, ou celle d'id donné) à partir de looks génériques, traduits pour chaque appareil d'après sa définition, et d'effets. Renvoie le contenu obtenu et des avertissements (capacité absente, couleur la plus proche sur une roue…). Toutes les valeurs 0..1. Les fixtures non citées restent hors de la scène.",
          "inputSchema": {
              "type": "object",
              "properties": {
                  "name": { "type": "string" },
                  "folder": { "type": "string", "description": "Dossier « A » ou « A/B », ex. « TimeLine/Mon morceau »." },
                  "id": { "type": ["integer", "string"], "description": "Scène à remplacer (sinon : même nom dans le même dossier, ou nouvelle scène)." },
                  "looks": { "type": "array", "description": "Réglages, appliqués dans l'ordre (un look suivant complète ou écrase).", "items": look_schema() },
                  "effects": { "type": "array", "description": "Effets joués avec la scène (4 au plus par catégorie : mouvement, intensité, couleur).", "items": fx_schema() },
                  "dry_run": dry()
              }
          },
          "annotations": write(false, true) },
        { "name": "save_timeline", "title": "Créer ou modifier une timeline",
          "description": "Crée une timeline (show calé sur une musique) ou modifie celle de même nom / d'id donné. Avec « audio » et sans tempo, le tempo, le premier temps et la durée viennent de analyze_audio.",
          "inputSchema": {
              "type": "object",
              "properties": {
                  "name": { "type": "string" },
                  "id": { "type": ["integer", "string"], "description": "Timeline à modifier (renommée si name est donné)." },
                  "audio": { "type": "string", "description": "Fichier de list_audio." },
                  "bpm": { "type": "number" },
                  "first_beat": { "type": "number", "description": "Date (s) du premier temps de la mesure 1." },
                  "duration": { "type": "number", "description": "Durée (s) ; défaut : jusqu'à la fin du son (silence final du fichier exclu)." },
                  "dry_run": dry()
              }
          },
          "annotations": write(false, true) },
        { "name": "set_clips", "title": "Poser des clips",
          "description": "Pose des clips sur une timeline. Dates : secondes (nombre), « mesure.temps » (« 13.1 », « 13.2.5 » = temps 2 et demi ; 4 temps par mesure, mesure 1 au premier temps) ou {bar, beat}. Durées : secondes, {beats: n} ou {bars: n}. Modes : add (défaut), replace_all, replace_range (retire d'abord les clips qui commencent dans [from, to[). Signale les recouvrements sur une même piste.",
          "inputSchema": {
              "type": "object",
              "properties": {
                  "timeline": { "type": ["integer", "string"] },
                  "mode": { "type": "string", "enum": ["add", "replace_all", "replace_range"] },
                  "from": { "type": ["number", "string", "object"] },
                  "to": { "type": ["number", "string", "object"] },
                  "remove_ids": { "type": "array", "items": { "type": "integer" }, "description": "Clips à retirer (ids de get_timeline)." },
                  "clips": { "type": "array", "items": {
                      "type": "object",
                      "properties": {
                          "lane": { "type": "integer", "description": "Piste 0..15 (0 = prioritaire pour couleurs et positions). Défaut 0." },
                          "start": { "type": ["number", "string", "object"] },
                          "end": { "type": ["number", "string", "object"] },
                          "len": { "type": ["number", "object"] },
                          "scene": { "type": ["integer", "string"] },
                          "chaser": { "type": ["integer", "string"] },
                          "quick": { "type": "string", "enum": ["strobe", "blinder", "magic"], "description": "Bouton rapide actif pendant le clip." },
                          "fade_in": { "type": ["number", "object"] },
                          "fade_out": { "type": ["number", "object"] },
                          "level": { "type": "number", "description": "0..1, défaut 1." }
                      },
                      "required": ["start"]
                  } },
                  "dry_run": dry()
              },
              "required": ["timeline"]
          },
          "annotations": write(true, false) },
        { "name": "save_cuelist", "title": "Liste de cues",
          "description": "Crée ou remplace une liste de cues (conduite pas à pas, pour un spectacle mené au GO plutôt que calé sur une musique) : chaque cue joue une scène avec un fondu depuis la précédente, un délai, et éventuellement un enchaînement automatique. tracking : ce qu'une cue ne règle pas garde la valeur des cues précédentes. Jouée depuis un playback (vue Live) : chaque GO passe à la cue suivante.",
          "inputSchema": { "type": "object", "properties": {
              "name": { "type": "string" }, "folder": { "type": "string" }, "id": { "type": "integer" },
              "tracking": { "type": "boolean" }, "wrap": { "type": "boolean", "description": "Après la dernière cue, repartir de la première." },
              "cues": { "type": "array", "items": { "type": "object", "properties": {
                  "scene": { "type": ["integer", "string"] }, "name": { "type": "string" },
                  "fade": { "type": "number", "description": "Fondu (s) depuis la cue précédente." },
                  "delay": { "type": "number", "description": "Attente (s) avant le fondu, après le GO." },
                  "follow": { "type": "number", "description": "Enchaînement automatique (s après la fin du fondu) ; absent : attend le GO." } },
                  "required": ["scene"] } },
              "dry_run": dry() }, "required": ["name", "cues"] },
          "annotations": write(false, true) },
        { "name": "set_setlist", "title": "Enchaînement",
          "description": "Remplace l'enchaînement des morceaux (timelines jouées à la suite).",
          "inputSchema": {
              "type": "object",
              "properties": {
                  "items": { "type": "array", "items": { "type": ["integer", "string"] }, "description": "Timelines dans l'ordre." },
                  "gap": { "type": "number", "description": "Pause entre deux morceaux (s)." },
                  "auto": { "type": "boolean", "description": "Enchaînement automatique (sinon le suivant attend ▶)." },
                  "dry_run": dry()
              },
              "required": ["items"]
          },
          "annotations": write(true, true) },
        { "name": "delete_items", "title": "Supprimer",
          "description": "Supprime des scènes, chasers, timelines, dossiers (le contenu remonte d'un niveau), groupes, positions nommées ou fixtures (dé-patch). Supprimer une scène retire aussi ses clips. Demander l'accord de l'utilisateur avant.",
          "inputSchema": {
              "type": "object",
              "properties": {
                  "kind": { "type": "string", "enum": ["scene", "chaser", "timeline", "folder", "group", "preset", "position", "fixture"], "description": "fixture : dé-patche (retirée aussi des groupes, scènes et positions)." },
                  "items": { "type": "array", "items": { "type": ["integer", "string"] }, "description": "Ids ou noms (chemins pour les dossiers)." },
                  "dry_run": dry()
              },
              "required": ["kind", "items"]
          },
          "annotations": write(true, true) },
        { "name": "search_fixtures", "title": "Chercher un modèle",
          "description": "Cherche des modèles dans la bibliothèque de fixtures (fabricant, modèle, type ; tous les mots doivent figurer). Renvoie la clé à passer à patch_fixtures et les modes (nombre de canaux).",
          "inputSchema": { "type": "object", "properties": {
              "query": { "type": "string" }, "limit": { "type": "integer", "description": "Défaut 20." } }, "required": ["query"] },
          "annotations": ro.clone() },
        { "name": "get_fixture_def", "title": "Définition d'un modèle",
          "description": "Définition complète d'un modèle de la bibliothèque (canaux, fonctions, plages nommées, modes, cellules), au format de save_fixture_def : pour vérifier un modèle, ou partir d'un modèle proche pour en créer un autre. Renvoie aussi le rôle et les capacités déduits par mode.",
          "inputSchema": { "type": "object", "properties": { "model": { "type": "string", "description": "Clé donnée par search_fixtures." } }, "required": ["model"] },
          "annotations": ro.clone() },
        { "name": "save_fixture_def", "title": "Créer une définition de fixture",
          "description": "Crée (ou remplace, avec overwrite) une définition de fixture dans la bibliothèque de l'utilisateur, typiquement à partir de la notice du fabricant (tableau DMX). Toujours faire d'abord un essai (dry_run) : LumiDMX renvoie le rôle et les capacités qu'il en déduit pour chaque mode, et des avertissements (roue de couleurs sans #rrggbb, obturateur sans plage « Ouvert », pan/tilt sans amplitude…). Ne pas inventer : en cas de doute sur la notice, demander à l'utilisateur. Ensuite : patch_fixtures.",
          "inputSchema": { "type": "object", "properties": {
              "definition": { "type": "object", "description": "La définition.", "properties": {
                  "manufacturer": { "type": "string" }, "model": { "type": "string" },
                  "kind": { "type": "string", "description": "Type QLC+ : Moving Head, Color Changer, LED Bar (Pixels), LED Bar (Beams), Dimmer, Strobe, Scanner, Smoke, Hazer, Laser, Flower, Effect, Other." },
                  "pan_max": { "type": "number", "description": "Amplitude du pan en degrés (ex. 540)." },
                  "tilt_max": { "type": "number", "description": "Amplitude du tilt en degrés (ex. 270)." },
                  "channels": { "type": "array", "description": "Tous les canaux, chacun une fois (noms uniques).", "items": {
                      "type": "object",
                      "properties": {
                          "name": { "type": "string" },
                          "attr": { "type": "string", "description": "Fonction : dimmer, red, green, blue, white, warmWhite, coldWhite, amber, uv, lime, indigo, cyan, magenta, yellow, pan, tilt, panTiltSpeed, colorWheel, gobo, goboRotation, shutter (obturateur et strobe), prism, zoom, focus, iris, frost, speed, effect (macros, programmes), maintenance (reset), nothing, generic." },
                          "fine": { "type": "boolean", "description": "Octet de poids faible d'un canal 16 bits (même fonction que le canal principal : « Pan fin »)." },
                          "default": { "type": "integer", "description": "Valeur au repos 0..255 (ex. obturateur ouvert)." },
                          "caps": { "type": "array", "description": "Plages nommées (sans chevauchement) : couleurs de la roue avec « color » #rrggbb, gobos, « Ouvert » / « Fermé » / « Strobe lent → rapide » pour l'obturateur, sens de rotation (« horaire », « anti-horaire »), prisme…", "items": {
                              "type": "object",
                              "properties": { "min": { "type": "integer" }, "max": { "type": "integer" }, "name": { "type": "string" }, "color": { "type": "string" } },
                              "required": ["min", "max", "name"] } }
                      },
                      "required": ["name", "attr"] } },
                  "modes": { "type": "array", "description": "Modes DMX : canaux par nom, dans l'ordre des adresses. Absent : un mode avec tous les canaux.", "items": {
                      "type": "object",
                      "properties": {
                          "name": { "type": "string", "description": "Ex. « 16 canaux »." },
                          "channels": { "type": "array", "items": { "type": "string" } },
                          "heads": { "type": "array", "description": "Barres à cellules : canaux de chaque cellule (par nom), dans l'ordre.", "items": { "type": "array", "items": { "type": "string" } } }
                      },
                      "required": ["name", "channels"] } }
              }, "required": ["manufacturer", "model", "channels"] },
              "overwrite": { "type": "boolean", "description": "Remplacer une définition existante (avec l'accord de l'utilisateur)." },
              "dry_run": dry() }, "required": ["definition"] },
          "annotations": write(false, true) },
        { "name": "patch_fixtures", "title": "Patcher des fixtures",
          "description": "Ajoute des fixtures au patch, à la première place libre (ou à partir d'une adresse), et les range dans un groupe (créé au besoin). Renvoie les adresses à régler sur les appareils. Demander à l'utilisateur le mode DMX réglé sur ses appareils.",
          "inputSchema": { "type": "object", "properties": {
              "model": { "type": "string", "description": "Clé donnée par search_fixtures." },
              "mode": { "type": "string", "description": "Mode (obligatoire si le modèle en a plusieurs)." },
              "count": { "type": "integer", "description": "Nombre d'appareils (défaut 1), à adresses consécutives." },
              "name": { "type": "string", "description": "Nom de base (numéroté s'il y en a plusieurs)." },
              "universe": { "type": "integer", "description": "Univers, à partir de 1." },
              "address": { "type": "integer", "description": "Adresse DMX de départ (1..512)." },
              "group": { "type": "string", "description": "Groupe où ranger les fixtures (créé s'il n'existe pas)." },
              "dry_run": dry() }, "required": ["model"] },
          "annotations": write(false, false) },
        { "name": "save_group", "title": "Groupe",
          "description": "Crée ou modifie un groupe : remplacer ses fixtures (défaut), en ajouter ou en retirer. L'ordre des fixtures compte : c'est l'ordre de décalage des effets.",
          "inputSchema": { "type": "object", "properties": {
              "name": { "type": "string" }, "id": { "type": ["integer", "string"] },
              "fixtures": { "type": ["string", "integer", "array"], "description": "Fixtures, groupes, rôles ou liste, dans l'ordre voulu." },
              "mode": { "type": "string", "enum": ["replace", "add", "remove"] },
              "dry_run": dry() }, "required": ["fixtures"] },
          "annotations": write(false, true) },
        { "name": "set_zone", "title": "Zone de sécurité",
          "description": "Zone de sécurité pan / tilt de têtes mobiles, en fractions 0..1 de leur course : rien (scène, effet) n'en sort. Les positions des scènes deviennent des fractions de cette zone. null = course complète ; absent = inchangé.",
          "inputSchema": { "type": "object", "properties": {
              "fixtures": { "type": ["string", "integer", "array"] },
              "pan": { "type": ["array", "null"], "items": { "type": "number" } },
              "tilt": { "type": ["array", "null"], "items": { "type": "number" } },
              "dry_run": dry() }, "required": ["fixtures"] },
          "annotations": write(false, true) },
        { "name": "save_position", "title": "Position nommée",
          "description": "Enregistre dans le projet une position nommée (« public », « plafond », « batteur »…) pour des têtes mobiles : pan / tilt en fractions 0..1 de leur zone, ou [début, fin] pour un éventail réparti dans l'ordre des fixtures. Ensuite utilisable par son nom dans save_scene. Vérifier la position avec l'utilisateur (preview) : le sens dépend de l'accrochage.",
          "inputSchema": { "type": "object", "properties": {
              "name": { "type": "string" },
              "fixtures": { "type": ["string", "integer", "array"] },
              "pan": { "type": ["number", "array", "null"] },
              "tilt": { "type": ["number", "array", "null"] },
              "dry_run": dry() }, "required": ["name", "fixtures"] },
          "annotations": write(false, true) },
        { "name": "save_preset", "title": "Preset",
          "description": "Crée ou complète un preset (palette) : couleur, position, faisceau ou intensité, à partir d'un look (mêmes réglages que save_scene : color, cells, position, gobo, prism, zoom, dimmer…), limité à sa famille. Enregistré sur une fixture, il vaut aussi pour les fixtures du même modèle et du même mode. Les scènes qui l'utilisent (\"preset\" dans un look) sont mises à jour quand on le modifie : idéal pour les couleurs d'un morceau et les positions d'une salle.",
          "inputSchema": { "type": "object", "properties": {
              "name": { "type": "string" },
              "kind": { "type": "string", "enum": ["color", "position", "beam", "intensity"] },
              "fixtures": { "type": ["string", "integer", "array"], "description": "Cible (groupe, fixture, rôle, liste)." },
              "dimmer": { "type": "number" }, "color": { "type": ["string", "object"] }, "cells": { "type": "array" },
              "position": { "type": "object" }, "gobo": { "type": ["string", "object"] }, "gobo_rotation": { "type": "number" },
              "prism": { "type": ["boolean", "string"] }, "shutter": { "type": ["string", "number", "object"] },
              "zoom": { "type": "number" }, "focus": { "type": "number" }, "frost": { "type": "number" }, "iris": { "type": "number" },
              "dry_run": dry() }, "required": ["name", "kind", "fixtures"] },
          "annotations": write(false, true) },
        { "name": "undo", "title": "Annuler",
          "description": "Revient à l'état d'avant les dernières modifications faites par l'IA (30 points de retour, depuis le démarrage du moteur). Refusé si le projet a été modifié depuis dans l'interface, sauf force: true (avec l'accord de l'utilisateur).",
          "inputSchema": {
              "type": "object",
              "properties": {
                  "steps": { "type": "integer", "description": "Nombre de modifications à annuler (défaut 1)." },
                  "list": { "type": "boolean", "description": "Lister les points de retour sans rien annuler." },
                  "force": { "type": "boolean" }
              }
          },
          "annotations": write(true, false) },
        { "name": "preview", "title": "Prévisualiser",
          "description": "Montre sur la sortie une scène (chargée dans le programmer) ou une timeline à une date, et renvoie ce qui est réellement allumé, regroupé par réglages. off: true termine l'aperçu (programmer vidé, timeline arrêtée).",
          "inputSchema": {
              "type": "object",
              "properties": {
                  "scene": { "type": ["integer", "string"] },
                  "timeline": { "type": ["integer", "string"] },
                  "at": { "type": ["number", "string", "object"], "description": "Date dans la timeline (secondes ou « mesure.temps »)." },
                  "off": { "type": "boolean" },
                  "force": { "type": "boolean", "description": "Remplacer un programmer en cours d'utilisation (avec l'accord de l'utilisateur)." }
              }
          },
          "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": true } },
        { "name": "transport", "title": "Lecture",
          "description": "Lecture d'une timeline : play, pause, stop ou seek (avec at). La lecture relâche ce qui joue en live (playbacks, programmer).",
          "inputSchema": {
              "type": "object",
              "properties": {
                  "action": { "type": "string", "enum": ["play", "pause", "stop", "seek"] },
                  "timeline": { "type": ["integer", "string"] },
                  "at": { "type": ["number", "string", "object"] }
              },
              "required": ["action"]
          },
          "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": true } }
    ])
}

/// Annotations d'un outil qui modifie le projet.
fn write(destructive: bool, idempotent: bool) -> Value {
    json!({ "readOnlyHint": false, "destructiveHint": destructive, "idempotentHint": idempotent, "openWorldHint": false })
}

fn dry() -> Value {
    json!({ "type": "boolean", "description": "Essai : renvoie le résultat sans rien modifier." })
}

/// Schéma d'un look de save_scene.
fn look_schema() -> Value {
    let unit = json!({ "type": "number", "minimum": 0, "maximum": 1 });
    let color = json!({ "type": ["string", "object"], "description": "Nom (blanc, rouge, vert, bleu, jaune, orange, ambre, cyan, bleu ciel, turquoise, magenta, rose, violet, uv, lime, blanc chaud, blanc froid, noir), « #rrggbb » ou {r, g, b} 0..255." });
    json!({
        "type": "object",
        "properties": {
            "target": { "type": ["string", "integer", "array"], "description": "Groupe, fixture, rôle (« lyre spot », « PAR / wash fixe »…), id, « tout », ou liste." },
            "preset": { "type": ["string", "array"], "description": "Preset(s) du projet par nom (get_rig), appliqués d'abord ; les autres réglages du look passent par-dessus. La scène suivra les modifications du preset." },
            "dimmer": { "type": "number", "minimum": 0, "maximum": 1, "description": "Intensité (défaut 1 si une couleur est donnée). Fixtures sans dimmer : dose les émetteurs." },
            "color": color,
            "cells": { "type": "array", "description": "Fixtures à cellules : [{cells, color}] ; cells = toutes, paires, impaires, gauche, droite, centre, bords, liste [1, 3…] ou {from, to} (cellules numérotées à partir de 1).",
                       "items": { "type": "object", "properties": { "cells": {}, "color": color } } },
            "position": { "type": ["object", "string"], "description": "{pan, tilt} en fractions 0..1 de la zone de sécurité de chaque fixture (sens selon l'accrochage), ou nom d'une position enregistrée (save_position).", "properties": { "pan": unit, "tilt": unit } },
            "gobo": { "type": ["string", "object"], "description": "Nom de l'emplacement (get_rig), ou {wheel: nom du canal ou numéro, slot}." },
            "gobo_rotation": { "type": "number", "minimum": -1, "maximum": 1, "description": "Vitesse : > 0 sens horaire, < 0 anti-horaire, 0 arrêt." },
            "prism": { "type": ["boolean", "string"] },
            "shutter": { "type": ["string", "number", "object"], "description": "« ouvert », « fermé », ou vitesse de strobe 0..1. Ouvert automatiquement si la fixture est allumée." },
            "zoom": unit, "focus": unit, "frost": unit, "iris": unit,
            "raw": { "type": "array", "description": "Dernier recours : [{channel: position 1.. ou nom du canal, value: 0..255}].", "items": { "type": "object" } }
        },
        "required": ["target"]
    })
}

/// Schéma d'un effet de save_scene.
fn fx_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "shape": { "type": "string", "description": "Mouvement : circle, eight, panSweep, tiltSweep, wave, square. Intensité : pulse, chase (attaque sur le temps), ramp, onOff, randomFlash, strobe, alternate (« 1/2 » : appareils 1, 3… puis 2, 4…). Couleur : rainbow, twoColors, palette, paletteFade, randomColor." },
            "target": { "type": ["string", "integer", "array"] },
            "beats": { "type": "number", "description": "Durée d'un cycle en temps (0,125 à 64)." },
            "size": { "type": "number", "description": "Mouvement : amplitude (1 = course complète) ; intensité : profondeur." },
            "spread": { "type": "number", "description": "Décalage entre fixtures (0 = ensemble, 1 = réparties sur le cycle)." },
            "order": { "type": "string", "enum": ["liste", "numero", "groupe"] },
            "reverse": { "type": "boolean" },
            "colors": { "type": "array", "items": { "type": ["string", "object"] } },
            "level": { "type": "number" }
        },
        "required": ["shape", "target"]
    })
}

/// Ressources : guides (Markdown, fixes) et état du projet (JSON, lu à la demande).
fn resources() -> Value {
    let mut list: Vec<Value> = crate::ai::GUIDES
        .iter()
        .map(|(k, title, _)| json!({ "uri": format!("lumidmx://guide/{k}"), "name": format!("guide-{k}"), "title": title, "mimeType": "text/markdown" }))
        .collect();
    list.push(json!({ "uri": "lumidmx://rig", "name": "rig", "title": "Matériel (comme get_rig)", "mimeType": "application/json" }));
    list.push(json!({ "uri": "lumidmx://show", "name": "show", "title": "Contenu du projet (comme get_show)", "mimeType": "application/json" }));
    json!(list)
}

fn read_resource(ai: &Ai, uri: &str) -> Result<Value, String> {
    let (mime, text) = match uri {
        "lumidmx://rig" => ("application/json", serde_json::to_string(&ai.rig()).map_err(|e| e.to_string())?),
        "lumidmx://show" => ("application/json", ai.show().to_string()),
        u => match u.strip_prefix("lumidmx://guide/") {
            Some(k) => ("text/markdown", crate::ai::guide(k)?.to_string()),
            None => return Err(format!("ressource inconnue : {u}")),
        },
    };
    Ok(json!({ "contents": [{ "uri": uri, "mimeType": mime, "text": text }] }))
}

/// Prompts : demandes toutes prêtes, proposées par le client (menu « / » de certains assistants).
fn prompts() -> Value {
    json!([
        { "name": "creer_show_musique", "title": "Créer un show sur une musique",
          "description": "Analyse un morceau, valide la structure avec vous, puis crée les scènes et la timeline.",
          "arguments": [ { "name": "audio", "description": "Fichier audio du projet (voir list_audio)", "required": true },
                         { "name": "style", "description": "Genre ou ambiance (rock, électro, ballade…)", "required": false } ] },
        { "name": "configurer_materiel", "title": "Configurer mon matériel",
          "description": "Patche vos appareils, crée les groupes, règle les zones et les positions utiles.", "arguments": [] },
        { "name": "retoucher_scene", "title": "Retoucher une scène",
          "description": "Modifie une scène existante selon votre demande.",
          "arguments": [ { "name": "scene", "description": "Nom de la scène", "required": true },
                         { "name": "demande", "description": "Ce qu'il faut changer", "required": true } ] },
        { "name": "creer_fixture", "title": "Ajouter un modèle de fixture",
          "description": "Écrit la définition d'un appareil absent de la bibliothèque, à partir de sa notice.",
          "arguments": [ { "name": "modele", "description": "Fabricant et modèle", "required": true } ] }
    ])
}

fn get_prompt(name: &str, args: &Value) -> Result<Value, String> {
    let arg = |k: &str| args.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let need = |k: &str| arg(k).ok_or(format!("argument « {k} » manquant"));
    let (desc, text) = match name {
        "creer_show_musique" => {
            let audio = need("audio")?;
            let style = arg("style").map(|s| format!(" dans un style {s}")).unwrap_or_default();
            ("Créer un show sur une musique", format!(
                "Crée un show lumière LumiDMX sur « {audio} »{style}.\n\
                 1. get_rig et get_show pour connaître mon matériel et mon projet ; get_guide style et get_guide effets.\n\
                 2. analyze_audio, puis présente-moi le tempo, le premier temps et la structure proposée (sections avec leurs mesures) \
                 et attends ma validation avant de construire.\n\
                 3. Propose une palette et une idée par section, en parlant de mes groupes par leur nom.\n\
                 4. save_timeline, puis les scènes (save_scene, dossier « TimeLine/<titre> ») et les clips (set_clips en mesures), \
                 en essayant d'abord avec dry_run.\n\
                 5. Vérifie avec get_timeline et preview à quelques moments clés, puis résume ce qui a été créé."
            ))
        }
        "configurer_materiel" => ("Configurer mon matériel", "Aide-moi à configurer mon matériel dans LumiDMX.\n\
             1. get_rig pour voir ce qui est déjà patché.\n\
             2. Demande-moi la liste de mes appareils (marque, modèle, nombre, mode DMX réglé dessus) ; search_fixtures pour chacun. \
             Pour un modèle absent, get_guide fixtures et aide-moi à écrire sa définition à partir de la notice.\n\
             3. patch_fixtures (dry_run d'abord), puis donne-moi les adresses à régler sur chaque appareil.\n\
             4. save_group par type d'appareil et par emplacement, avec mon accord sur les noms.\n\
             5. Pour les têtes mobiles : demande comment elles sont accrochées, set_zone pour limiter la course, puis save_position \
             pour les positions utiles (public, scène, plafond…), vérifiées une par une avec preview."
            .to_string()),
        "retoucher_scene" => {
            let scene = need("scene")?;
            let demande = need("demande")?;
            ("Retoucher une scène", format!(
                "Retouche la scène « {scene} » : {demande}.\n\
                 get_scene pour voir son contenu, get_rig si besoin, puis save_scene avec le même nom et le même dossier \
                 (dry_run d'abord pour me montrer le résultat), et preview pour vérifier."
            ))
        }
        "creer_fixture" => {
            let modele = need("modele")?;
            ("Ajouter un modèle de fixture", format!(
                "Ajoute le modèle « {modele} » à la bibliothèque de LumiDMX.\n\
                 1. search_fixtures pour vérifier qu'il n'existe pas déjà (ou un modèle proche, à lire avec get_fixture_def).\n\
                 2. get_guide fixtures, puis demande-moi la notice (tableau des canaux DMX) et le mode réglé sur l'appareil.\n\
                 3. Écris la définition sans rien inventer, essaie-la avec save_fixture_def et dry_run, corrige les avertissements, \
                 puis enregistre-la et propose de la patcher."
            ))
        }
        n => return Err(format!("prompt inconnu : {n}")),
    };
    Ok(json!({ "description": desc, "messages": [{ "role": "user", "content": { "type": "text", "text": text } }] }))
}

/// Résultat d'outil : texte JSON compact, ou erreur lisible par l'IA (isError).
fn tool_result(r: Result<Value, String>) -> Value {
    match r {
        Ok(v) => json!({ "content": [{ "type": "text", "text": v.to_string() }] }),
        Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
    }
}

async fn call_tool(ai: Arc<Ai>, name: &str, args: Value) -> Result<Value, String> {
    let num = |k: &str| args.get(k).and_then(Value::as_f64);
    match name {
        "get_status" => Ok(ai.status()),
        "get_rig" => serde_json::to_value(ai.rig()).map_err(|e| e.to_string()),
        "get_show" => Ok(ai.show()),
        "list_audio" => Ok(ai.list_audio()),
        "analyze_audio" => {
            let file = args.get("file").and_then(Value::as_str).ok_or("paramètre « file » manquant")?.to_string();
            let d = audio::Options::default();
            let opt = audio::Options {
                bpm_min: num("bpm_min").unwrap_or(d.bpm_min),
                bpm_max: num("bpm_max").unwrap_or(d.bpm_max),
                detail: match (num("detail_from"), num("detail_to")) {
                    (Some(a), Some(b)) if b > a => Some((a, b)),
                    (Some(a), None) => Some((a, f64::MAX)),
                    _ => None,
                },
            };
            let r = tokio::task::spawn_blocking(move || ai.analyze_audio(&file, opt)).await.map_err(|e| e.to_string())??;
            serde_json::to_value(r).map_err(|e| e.to_string())
        }
        "get_guide" => crate::ai::guide(args.get("topic").and_then(Value::as_str).unwrap_or("")).map(|t| json!({ "guide": t })),
        "get_scene" => ai.get_scene(&args),
        "get_timeline" => ai.get_timeline(&args),
        // Outils qui modifient ou attendent la sortie : hors du runtime async (verrou, analyse, attente).
        "search_fixtures" => ai.search_fixtures(&args),
        "get_fixture_def" => ai.get_fixture_def(&args),
        "save_scene" | "save_timeline" | "set_clips" | "set_setlist" | "delete_items" | "undo" | "preview" | "transport" | "patch_fixtures" | "save_group" | "set_zone"
        | "save_position" | "save_preset" | "save_fixture_def" | "save_cuelist" => {
            let name = name.to_string();
            tokio::task::spawn_blocking(move || match name.as_str() {
                "save_fixture_def" => ai.save_fixture_def(&args),
                "patch_fixtures" => ai.patch_fixtures(&args),
                "save_group" => ai.save_group(&args),
                "set_zone" => ai.set_zone(&args),
                "save_position" => ai.save_position(&args),
                "save_preset" => ai.save_preset(&args),
                "save_cuelist" => ai.save_cuelist(&args),
                "save_scene" => ai.save_scene(&args),
                "save_timeline" => ai.save_timeline(&args),
                "set_clips" => ai.set_clips(&args),
                "set_setlist" => ai.set_setlist(&args),
                "delete_items" => ai.delete_items(&args),
                "undo" => ai.undo(&args),
                "preview" => ai.preview(&args),
                _ => ai.transport(&args),
            })
            .await
            .map_err(|e| e.to_string())?
        }
        _ => Err(format!("outil inconnu : {name}")),
    }
}

fn rpc_error(id: Value, code: i64, msg: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": msg } })
}

/// Traite un message JSON-RPC ; None pour une notification (pas de réponse).
pub async fn handle(engine: &Arc<Engine>, msg: Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let Some(id) = id else {
        return None; // notification (notifications/initialized, annulations…)
    };
    let result = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
            let version = VERSIONS.iter().find(|v| **v == asked).copied().unwrap_or(VERSIONS[0]);
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false }, "resources": { "listChanged": false }, "prompts": { "listChanged": false } },
                "serverInfo": { "name": "lumidmx", "title": "LumiDMX", "version": env!("CARGO_PKG_VERSION") },
                "instructions": INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            tool_result(call_tool(ai(engine), &name, args).await)
        }
        "resources/list" => json!({ "resources": resources() }),
        "resources/templates/list" => json!({ "resourceTemplates": [] }),
        "resources/read" => {
            let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
            match read_resource(&ai(engine), uri) {
                Ok(v) => v,
                Err(e) => return Some(rpc_error(id, -32002, &e)),
            }
        }
        "prompts/list" => json!({ "prompts": prompts() }),
        "prompts/get" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            match get_prompt(name, params.get("arguments").unwrap_or(&json!({}))) {
                Ok(v) => v,
                Err(e) => return Some(rpc_error(id, -32602, &e)),
            }
        }
        _ => return Some(rpc_error(id, -32601, &format!("méthode inconnue : {method}"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// Origine locale (ou absente) : protège contre une page web qui viserait le serveur local
/// (« DNS rebinding »).
fn local_origin(headers: &HeaderMap) -> bool {
    let Some(o) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else { return true };
    let host = o.split("://").nth(1).unwrap_or(o);
    let host = host.split('/').next().unwrap_or("");
    let host = if host.starts_with('[') { host.split(']').next().map(|h| &h[1..]).unwrap_or("") } else { host.split(':').next().unwrap_or("") };
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

/// `POST /mcp` : un message JSON-RPC (ou un lot) par requête, réponse JSON.
pub async fn http(State(engine): State<Arc<Engine>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Bytes) -> Response {
    if !peer.ip().is_loopback() || !local_origin(&headers) {
        return (StatusCode::FORBIDDEN, "MCP : connexions locales uniquement").into_response();
    }
    let msg: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => return axum::Json(rpc_error(Value::Null, -32700, &format!("JSON invalide : {e}"))).into_response(),
    };
    let reply = match msg {
        Value::Array(list) => {
            let mut out = vec![];
            for m in list {
                if let Some(r) = handle(&engine, m).await {
                    out.push(r);
                }
            }
            (!out.is_empty()).then(|| Value::Array(out))
        }
        m => handle(&engine, m).await,
    };
    match reply {
        Some(v) => axum::Json(v).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

// ——— Passerelle stdio ———

/// Envoie un message au `/mcp` du moteur local ; renvoie le corps de la réponse (vide pour 202).
fn post(port: u16, body: &str) -> std::io::Result<String> {
    use std::io::{Read, Write};
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port))?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(300)))?;
    write!(
        s,
        "POST /mcp HTTP/1.1\r\nHost: localhost:{port}\r\nContent-Type: application/json\r\nAccept: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    let mut raw = Vec::new();
    s.read_to_end(&mut raw)?;
    let text = String::from_utf8_lossy(&raw);
    let (head, rest) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head.split_whitespace().nth(1).unwrap_or("");
    if status == "403" {
        return Err(std::io::Error::other(rest.to_string()));
    }
    if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
        // Corps découpé : taille hexadécimale, données, et ainsi de suite jusqu'à 0.
        let mut out = String::new();
        let mut r = rest;
        while let Some((len, tail)) = r.split_once("\r\n") {
            let n = usize::from_str_radix(len.trim(), 16).unwrap_or(0);
            if n == 0 || tail.len() < n {
                break;
            }
            out.push_str(&tail[..n]);
            r = tail[n..].trim_start_matches("\r\n");
        }
        return Ok(out);
    }
    Ok(rest.to_string())
}

/// Démarre le moteur (même exécutable, sans `--mcp`) dans sa propre fenêtre, et attend son port.
fn start_engine(port: u16, data: Option<&std::path::Path>) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--port").arg(port.to_string());
    if let Some(d) = data {
        cmd.arg("--data").arg(d);
    }
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        cmd.creation_flags(CREATE_NEW_CONSOLE);
    }
    if cmd.spawn().is_err() {
        return false;
    }
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(500));
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return true;
        }
    }
    false
}

/// `lumidmx --mcp` : relaie stdin → moteur → stdout, un message JSON par ligne.
/// Rien d'autre ne doit être écrit sur la sortie standard (le journal va sur stderr).
pub fn stdio_bridge(port: u16, data: Option<std::path::PathBuf>) {
    use std::io::{BufRead, Write};
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    let mut started = false;
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut res = post(port, line);
        if res.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::ConnectionRefused) && !started {
            started = true;
            eprintln!("LumiDMX ne tourne pas : démarrage du moteur…");
            if start_engine(port, data.as_deref()) {
                res = post(port, line);
            }
        }
        let reply = match res {
            Ok(body) => body,
            Err(e) => {
                let id = serde_json::from_str::<Value>(line).ok().and_then(|v| v.get("id").cloned());
                match id {
                    Some(id) => rpc_error(id, -32000, &format!("moteur LumiDMX injoignable sur le port {port} : {e}")).to_string(),
                    None => String::new(),
                }
            }
        };
        let reply = reply.trim();
        if !reply.is_empty() {
            let _ = writeln!(stdout, "{reply}");
            let _ = stdout.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins() {
        let mut h = HeaderMap::new();
        assert!(local_origin(&h));
        h.insert(header::ORIGIN, "http://localhost:8080".parse().unwrap());
        assert!(local_origin(&h));
        h.insert(header::ORIGIN, "http://[::1]:8080".parse().unwrap());
        assert!(local_origin(&h));
        h.insert(header::ORIGIN, "https://evil.example".parse().unwrap());
        assert!(!local_origin(&h));
    }

    #[test]
    fn guides_resources_prompts() {
        // Chaque guide est servi en ressource et par get_guide.
        let r = resources();
        let uris: Vec<&str> = r.as_array().unwrap().iter().map(|x| x["uri"].as_str().unwrap()).collect();
        assert!(uris.contains(&"lumidmx://guide/style") && uris.contains(&"lumidmx://rig"));
        for (k, _, text) in crate::ai::GUIDES {
            assert!(text.starts_with("# ") && text.len() > 1000, "guide {k}");
            assert_eq!(crate::ai::guide(k).unwrap(), *text);
        }
        assert!(crate::ai::guide("effects").is_ok());
        assert!(crate::ai::guide("danse").unwrap_err().contains("style"));
        // Prompts : arguments obligatoires, texte qui cite les bons outils.
        for p in prompts().as_array().unwrap() {
            let name = p["name"].as_str().unwrap();
            let args = json!({ "audio": "x.mp3", "scene": "Refrain", "demande": "plus rouge", "modele": "Acme Spot" });
            let msg = get_prompt(name, &args).unwrap();
            assert_eq!(msg["messages"][0]["role"], "user");
        }
        let show = get_prompt("creer_show_musique", &json!({ "audio": "Tiger.mp3", "style": "rock" })).unwrap();
        let text = show["messages"][0]["content"]["text"].as_str().unwrap();
        assert!(text.contains("Tiger.mp3") && text.contains("rock") && text.contains("analyze_audio"));
        assert!(get_prompt("creer_show_musique", &json!({})).unwrap_err().contains("audio"));
        assert!(get_prompt("inconnu", &json!({})).is_err());
    }

    #[test]
    fn tool_schemas() {
        let t = tools();
        let names: Vec<&str> = t.as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap()).collect();
        assert_eq!(names.len(), 25);
        assert!(names.contains(&"save_scene") && names.contains(&"undo"));
        let mut uniq = names.clone();
        uniq.sort_unstable();
        uniq.dedup();
        assert_eq!(uniq.len(), names.len());
        assert!(t.as_array().unwrap().iter().all(|x| x["inputSchema"]["type"] == "object"));
    }
}
