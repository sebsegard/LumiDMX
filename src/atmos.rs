//! Machines à fumée et à brouillard : une couche à part, hors de l'éclairage.
//!
//! Une machine est une fixture du patch dont un canal (le débit) et éventuellement un second (la
//! ventilation) sont **réservés** : les scènes, le programmer, les effets, les boutons rapides, les
//! masters, le blackout et le Reset ne les touchent plus. Elle ne se commande que d'ici : en marche
//! (en continu ou par cycle « un jet de X s toutes les Y s »), ou par un jet manuel de durée fixe.
//! Ses autres canaux (LED d'une machine à jet vertical…) restent des canaux d'éclairage ordinaires.
//!
//! Les réglages ([`Atmos`]) font partie du projet. L'état de marche ([`AtmosRun`]), lui, n'est pas
//! enregistré : au démarrage du moteur ou à l'ouverture d'un projet, toute machine est à l'arrêt.

use crate::fixture::Attr;
use crate::show::{Resolved, Show};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Réglages d'une machine.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Atmos {
    pub fixture: u32,
    /// Canal de débit (position dans la fixture).
    pub output: usize,
    /// Canal de ventilation, si la machine en a un.
    #[serde(default)]
    pub fan: Option<usize>,
    /// Valeurs DMX envoyées en marche.
    pub level: u8,
    pub fan_level: u8,
    /// Par cycle (sinon en continu) : un jet de `on_s` secondes toutes les `every_s` secondes.
    pub cycle: bool,
    pub on_s: f32,
    pub every_s: f32,
    /// Durée du jet manuel (s).
    pub jet_s: f32,
}

impl Atmos {
    fn sanitize(&mut self) {
        let fix = |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        self.every_s = fix(self.every_s, 2.0, 3600.0, 60.0);
        self.on_s = fix(self.on_s, 0.5, self.every_s, 3.0);
        self.jet_s = fix(self.jet_s, 0.5, 30.0, 3.0);
        if self.fan == Some(self.output) {
            self.fan = None;
        }
    }
}

/// État de marche d'une machine.
#[derive(Clone, Debug)]
pub struct AtmosRun {
    pub on: bool,
    /// Mise en marche : origine du cycle (qui commence par un jet).
    since: Instant,
    jet_until: Option<Instant>,
}

/// Machine telle que la montre l'interface.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AtmosView {
    #[serde(flatten)]
    pub config: Atmos,
    /// Reconnue à son type (Smoke, Hazer) : ne peut pas être retirée de la liste.
    pub auto: bool,
    pub on: bool,
    /// Jet manuel en cours.
    pub jet: bool,
    /// La machine souffle en ce moment.
    pub blowing: bool,
    /// Secondes avant le prochain jet du cycle.
    pub next_in: Option<u32>,
}

/// Fixture déclarée machine à fumée ou à brouillard dans la bibliothèque.
fn is_machine(r: &Resolved) -> bool {
    r.def.as_ref().is_some_and(|d| {
        let k = d.kind.to_lowercase();
        k.contains("smoke") || k.contains("hazer") || k.contains("fumée")
    })
}

/// Réglages de départ d'une machine : canaux reconnus à leur nom. Brouillard (Hazer) : en continu,
/// débit modéré ; fumée : par cycle.
fn guess(r: &Resolved) -> Atmos {
    let name = |p: usize| r.def.as_ref().and_then(|d| Some(d.channels[*d.modes.get(r.mode_idx)?.channels.get(p)?].name.to_lowercase())).unwrap_or_default();
    let named = |words: &[&str]| (0..r.channels.len()).find(|&p| words.iter().any(|w| name(p).contains(w)));
    let fan = named(&["fan", "ventil", "blower", "souffl"]);
    let free = |p: &usize| Some(*p) != fan;
    let output = named(&["fog", "smoke", "haze", "fumée", "fumee", "brouillard", "débit", "output", "volume", "pump"])
        .filter(free)
        .or_else(|| (0..r.channels.len()).filter(free).find(|&p| r.channels[p].attr == Attr::Dimmer))
        .or_else(|| (0..r.channels.len()).find(free))
        .unwrap_or(0);
    let haze = r.def.as_ref().is_some_and(|d| d.kind.to_lowercase().contains("hazer"));
    Atmos { fixture: r.id, output, fan, level: if haze { 128 } else { 255 }, fan_level: 128, cycle: !haze, on_s: 3.0, every_s: 60.0, jet_s: 3.0 }
}

/// Après un changement du patch : ajoute les machines nouvellement patchées, oublie celles qui
/// n'y sont plus, et réserve leurs canaux (sans fonction d'éclairage, hors master).
pub fn claim(show: &mut Show, resolved: &mut [Resolved], run: &mut HashMap<u32, AtmosRun>) {
    show.atmos.retain(|a| resolved.iter().any(|r| r.id == a.fixture));
    for r in resolved.iter_mut() {
        let known = show.atmos.iter().position(|a| a.fixture == r.id);
        let n = r.channels.len();
        if n == 0 || (known.is_none() && !is_machine(r)) {
            continue;
        }
        let i = known.unwrap_or_else(|| {
            show.atmos.push(guess(r));
            show.atmos.len() - 1
        });
        // Mode changé : canaux à reconnaître de nouveau.
        if show.atmos[i].output >= n || show.atmos[i].fan.is_some_and(|f| f >= n) {
            let g = guess(r);
            (show.atmos[i].output, show.atmos[i].fan) = (g.output, g.fan);
        }
        let a = &mut show.atmos[i];
        a.sanitize();
        r.claimed = std::iter::once(a.output).chain(a.fan).collect();
        for &p in &r.claimed {
            let c = &mut r.channels[p];
            (c.attr, c.default, c.master) = (Attr::Nothing, 0, false);
        }
        // Le débit était le seul « dimmer » : les couleurs restantes (LED) passent sous le master.
        if !r.channels.iter().any(|c| c.attr == Attr::Dimmer) {
            for c in &mut r.channels {
                c.master = c.attr.is_intensity();
            }
        }
    }
    run.retain(|id, _| show.atmos.iter().any(|a| a.fixture == *id));
}

/// Ajoute une machine choisie à la main (gradateur, fixture générique…) ou change ses réglages.
pub fn set(show: &mut Show, resolved: &[Resolved], mut a: Atmos) -> Result<(), String> {
    let n = resolved.iter().find(|r| r.id == a.fixture).ok_or("fixture introuvable")?.channels.len();
    if a.output >= n || a.fan.is_some_and(|f| f >= n) {
        return Err("canal absent de cette fixture".into());
    }
    a.sanitize();
    match show.atmos.iter_mut().find(|x| x.fixture == a.fixture) {
        Some(x) => *x = a,
        None => show.atmos.push(a),
    }
    Ok(())
}

/// Traite cette fixture comme une machine, canaux devinés.
pub fn add(show: &mut Show, resolved: &[Resolved], fixture: u32) -> Result<(), String> {
    let r = resolved.iter().find(|r| r.id == fixture && !r.channels.is_empty()).ok_or("fixture introuvable")?;
    if !show.atmos.iter().any(|a| a.fixture == fixture) {
        show.atmos.push(guess(r));
    }
    Ok(())
}

/// Met en marche ou arrête (None : bascule) une machine, ou toutes. L'arrêt coupe aussi le jet.
pub fn switch(show: &Show, run: &mut HashMap<u32, AtmosRun>, fixture: Option<u32>, on: Option<bool>, now: Instant) {
    let ids: Vec<u32> = show.atmos.iter().map(|a| a.fixture).filter(|id| fixture.is_none_or(|f| f == *id)).collect();
    let on = on.unwrap_or(!ids.iter().any(|id| run.get(id).is_some_and(|r| r.on)));
    for id in ids {
        if on {
            let r = run.entry(id).or_insert(AtmosRun { on: false, since: now, jet_until: None });
            if !r.on {
                (r.on, r.since) = (true, now);
            }
        } else {
            run.remove(&id);
        }
    }
}

/// Jet manuel d'une machine, ou de toutes. Un nouvel appui pendant le jet le coupe.
pub fn jet(show: &Show, run: &mut HashMap<u32, AtmosRun>, fixture: Option<u32>, now: Instant) {
    let list: Vec<&Atmos> = show.atmos.iter().filter(|a| fixture.is_none_or(|f| f == a.fixture)).collect();
    let active = |r: &AtmosRun| r.jet_until.is_some_and(|t| now < t);
    let stop = list.iter().any(|a| run.get(&a.fixture).is_some_and(active));
    for a in list {
        let r = run.entry(a.fixture).or_insert(AtmosRun { on: false, since: now, jet_until: None });
        r.jet_until = (!stop).then(|| now + Duration::from_secs_f32(a.jet_s));
    }
}

/// (jet manuel en cours, souffle en ce moment, secondes avant le prochain jet du cycle).
fn status(a: &Atmos, run: Option<&AtmosRun>, now: Instant) -> (bool, bool, Option<u32>) {
    let Some(r) = run else { return (false, false, None) };
    let jet = r.jet_until.is_some_and(|t| now < t);
    if !r.on || !a.cycle {
        return (jet, jet || r.on, None);
    }
    let t = now.saturating_duration_since(r.since).as_secs_f64() % a.every_s as f64;
    let blow = t < a.on_s as f64;
    (jet, jet || blow, (!blow).then(|| (a.every_s as f64 - t).ceil() as u32))
}

/// Valeurs des canaux réservés : (adresse absolue, valeur). La ventilation tourne tant que la
/// machine est en marche, même entre deux jets.
pub fn values(show: &Show, resolved: &[Resolved], run: &HashMap<u32, AtmosRun>, now: Instant) -> Vec<(usize, u8)> {
    let mut out = Vec::new();
    for a in &show.atmos {
        let Some(r) = resolved.iter().find(|r| r.id == a.fixture) else { continue };
        let st = run.get(&a.fixture);
        let (_, blowing, _) = status(a, st, now);
        if let Some(c) = r.channels.get(a.output) {
            out.push((c.addr, if blowing { a.level } else { 0 }));
        }
        if let Some(c) = a.fan.and_then(|f| r.channels.get(f)) {
            out.push((c.addr, if blowing || st.is_some_and(|s| s.on) { a.fan_level } else { 0 }));
        }
    }
    out
}

pub fn views(show: &Show, resolved: &[Resolved], run: &HashMap<u32, AtmosRun>, now: Instant) -> Vec<AtmosView> {
    show.atmos
        .iter()
        .map(|a| {
            let st = run.get(&a.fixture);
            let (jet, blowing, next_in) = status(a, st, now);
            let auto = resolved.iter().any(|r| r.id == a.fixture && is_machine(r));
            AtmosView { config: a.clone(), auto, on: st.is_some_and(|s| s.on), jet, blowing, next_in }
        })
        .collect()
}
