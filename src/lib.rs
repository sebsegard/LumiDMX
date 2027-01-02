//! LumiDMX : console lumière DMX. Tout le programme, commun aux PC et à Android.
//!
//! Principe : un unique moteur partagé (`engine::Engine`, derrière un `Arc`) détient tout l'état
//! de la console (projet, playbacks, effets, timelines…). Autour de lui :
//! - le thread `dmx-output` calcule les trames à cadence fixe et les envoie (USB et/ou Art-Net) ;
//! - le thread `midi` connecte les contrôleurs et renvoie leur retour d'état ;
//! - les serveurs HTTP (et HTTPS) servent l'interface web et la WebSocket temps réel.
//! L'interface (navigateur, téléphone) ne calcule rien : elle envoie des commandes au moteur
//! et affiche les événements qu'il diffuse.
//!
//! Deux points d'entrée : `desktop` (PC, exécutable `lumidmx`) et `android` (application, bibliothèque
//! chargée par packaging/android). Android n'a ni sortie USB, ni MIDI, ni HTTPS : Art-Net seulement.

// Sur Android, une partie du code commun (USB, assistants IA…) n'est pas appelée.
#![cfg_attr(target_os = "android", allow(dead_code))]
// La liste des outils MCP (`mcp::tools`, un seul `json!`) dépasse la profondeur par défaut.
#![recursion_limit = "512"]

mod ai;
#[cfg(target_os = "android")]
mod android;
mod atmos;
mod audio;
mod connect;
#[cfg(not(target_os = "android"))]
mod desktop;
mod dmx;
mod engine;
mod fixture;
mod fx;
mod mcp;
#[cfg(not(target_os = "android"))]
mod midi;
mod midimap;
mod net;
mod package;
mod playback;
mod project;
mod server;
mod shapes;
mod show;
mod sound;
mod stage;
mod timeline;
#[cfg(not(target_os = "android"))]
mod tls;

#[cfg(not(target_os = "android"))]
pub use desktop::main;
