//! Lecture des playbacks : niveaux, fondus du bouton GO, flash, pas des chasers.
//!
//! Fusion d'un playback de niveau `l` sur la sortie (par ordre d'activation, le dernier gagne) :
//! - canaux « master » (dimmer, ou couleurs d'une fixture sans dimmer) : HTP, valeur × l ;
//! - autres canaux (couleurs d'une fixture à dimmer, position, gobo…) : LTP, la valeur de la scène
//!   s'applique dès que le niveau dépasse 0. Le fader dose donc l'intensité sans fausser la couleur.
//!
//! Séparation des rôles : `show::Playback` (sauvegardé) dit QUOI joue chaque emplacement ;
//! [`Playbacks`] (non sauvegardé) garde l'état vivant de chaque emplacement ([`Runtime`] :
//! niveau, fondu en cours, flash, pas de chaser, ordre d'activation). À chaque image, le moteur
//! appelle [`Playbacks::tick`] (fait avancer fondus et chasers) puis [`Playbacks::apply`]
//! (fusionne les apports dans le tableau de sortie, valeurs 0..255 en flottant).
//!
//! Un « apport » est une liste `(adresse absolue, valeur, master)` ; [`merge`] et [`crossfade`]
//! sont réutilisés par la timeline, qui produit ses propres apports.

use crate::engine::CHANNELS;
use crate::show::{Chaser, ChaserMode, CueList, Playback, Resolved, Scene, Show, Target};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

/// Fondu linéaire de niveau (bouton GO), de `from` à `to` en `dur` secondes.
#[derive(Clone, Debug)]
struct Fade {
    from: f32,
    to: f32,
    start: Instant,
    dur: f32,
}

/// État vivant d'un emplacement de playback.
#[derive(Clone, Debug)]
pub struct Runtime {
    /// Niveau courant 0..1 (fader, ou valeur en cours de fondu).
    pub level: f32,
    fade: Option<Fade>,
    /// Flash appuyé : niveau à retrouver au relâchement.
    flash_restore: Option<f32>,
    /// Ordre d'activation (priorité LTP).
    order: u64,
    /// Chaser : pas courant (index dans `steps`).
    pub step: usize,
    /// Chaser : pas précédent, d'où part le fondu enchaîné.
    prev: Option<usize>,
    /// Chaser : début du pas courant (fondu puis maintien à partir de là).
    pub step_start: Instant,
    /// Chaser calé sur le tempo : (temps par pas, dernière case de la grille déjà jouée). La grille
    /// est celle des effets (`beat / temps par pas`) : effets et chasers changent ensemble.
    cell: Option<(f32, i64)>,
    /// Chaser PingPong : sens de parcours (+1 / −1).
    dir: i32,
}

impl Runtime {
    fn new(now: Instant) -> Self {
        Self { level: 0.0, fade: None, flash_restore: None, order: 0, step: 0, prev: None, step_start: now, cell: None, dir: 1 }
    }

    /// Niveau visé (fin du fondu en cours, sinon niveau actuel).
    fn target_level(&self) -> f32 {
        self.fade.as_ref().map(|f| f.to).unwrap_or(self.level)
    }
}

/// État envoyé aux interfaces (~10 fois par seconde).
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct PbState {
    pub slot: usize,
    pub level: f32,
    /// Pas courant (chasers).
    pub step: usize,
    pub flash: bool,
    /// Allumé ou en train de s'allumer (bouton GO).
    pub on: bool,
}

/// États de tous les emplacements de playback (créés à la première action sur un emplacement).
pub struct Playbacks {
    /// État par numéro d'emplacement.
    rt: BTreeMap<usize, Runtime>,
    /// Compteur d'activations : donne `Runtime::order` (le plus grand = le plus récent).
    counter: u64,
    /// Générateur xorshift des chasers Random (graine : l'heure au démarrage).
    rng: u64,
}

impl Default for Playbacks {
    fn default() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9);
        Self { rt: BTreeMap::new(), counter: 0, rng: seed | 1 }
    }
}

/// Passage de 0 à un niveau non nul : le playback devient le plus récent (il gagne en LTP)
/// et un chaser repart de son premier pas.
fn activate(rt: &mut Runtime, counter: &mut u64, now: Instant) {
    *counter += 1;
    rt.order = *counter;
    rt.step = 0;
    rt.prev = None;
    rt.step_start = now;
    rt.cell = None;
    rt.dir = 1;
}

/// Lance un fondu vers `to` depuis le niveau actuel (durée nulle : saut immédiat).
fn start_fade(rt: &mut Runtime, to: f32, ms: u32, now: Instant) {
    if ms == 0 {
        rt.level = to;
        rt.fade = None;
    } else {
        rt.fade = Some(Fade { from: rt.level, to, start: now, dur: ms as f32 / 1000.0 });
    }
}

/// Pas suivant d'un chaser selon son mode : (nouveau pas, nouveau sens).
/// En live le hasard est vrai (xorshift) ; la timeline utilise `timeline::chaser_at`, déterministe.
fn next_step(mode: ChaserMode, step: usize, dir: i32, n: usize, rng: &mut u64) -> (usize, i32) {
    match mode {
        ChaserMode::Loop => ((step + 1) % n, 1),
        ChaserMode::Once => ((step + 1).min(n - 1), 1),
        ChaserMode::PingPong => {
            if n < 2 {
                return (0, 1);
            }
            let mut d = dir;
            let mut nx = step as i32 + d;
            if nx < 0 || nx >= n as i32 {
                d = -d;
                nx = step as i32 + d;
            }
            (nx as usize, d)
        }
        ChaserMode::Random => {
            if n < 2 {
                return (0, 1);
            }
            *rng ^= *rng << 13;
            *rng ^= *rng >> 7;
            *rng ^= *rng << 17;
            // Tirage parmi les n − 1 autres pas (on saute le pas courant) : jamais deux fois le même.
            let mut r = (*rng % (n as u64 - 1)) as usize;
            if r >= step {
                r += 1;
            }
            (r, 1)
        }
    }
}

/// Passe au pas suivant (le pas quitté devient la source du fondu enchaîné).
fn advance(rt: &mut Runtime, ch: &Chaser, rng: &mut u64, now: Instant) {
    let n = ch.steps.len();
    if n == 0 {
        return;
    }
    let cur = rt.step.min(n - 1);
    let (s, d) = next_step(ch.mode, cur, rt.dir, n, rng);
    rt.prev = Some(cur);
    rt.step = s;
    rt.dir = d;
    rt.step_start = now;
}

/// Chaser calé sur le tempo : faut-il passer au pas suivant au temps `beat` ?
/// Allumé entre deux temps, il joue son premier pas jusqu'à la case la plus proche : ce pas dure de
/// 0,5 à 1,5 fois les autres, jamais un éclair. Un petit recul de l'horloge (correction du tempo
/// sur la musique) n'avance rien ; un saut (timeline déplacée) recale sans rattraper.
fn grid_step(rt: &mut Runtime, beats: f32, beat: f64) -> bool {
    let pos = beat / beats as f64;
    let here = pos.floor() as i64;
    let last = match rt.cell {
        Some((b, last)) if b == beats => last,
        // Durée changée en cours de route : la case en cours est déjà jouée.
        Some(_) => here,
        None => pos.round() as i64,
    };
    let next = here > last;
    rt.cell = Some((beats, if next || here < last - 1 { here } else { last }));
    next
}

/// Chaser joué par un emplacement (None si l'emplacement joue une scène ou est vide).
fn chaser_of<'a>(show: &'a Show, slot: usize) -> Option<&'a Chaser> {
    match show.playbacks.iter().find(|p| p.slot == slot)?.target {
        Target::Chaser(id) => show.chasers.iter().find(|c| c.id == id),
        _ => None,
    }
}

/// Liste de cues jouée par un emplacement.
pub fn cuelist_of<'a>(show: &'a Show, slot: usize) -> Option<&'a CueList> {
    match show.playbacks.iter().find(|p| p.slot == slot)?.target {
        Target::CueList(id) => show.cuelists.iter().find(|c| c.id == id),
        _ => None,
    }
}

/// Cue suivante d'une liste après `cur` (None : fin de liste sans rebouclage).
fn next_cue(l: &CueList, cur: usize) -> Option<usize> {
    if cur + 1 < l.cues.len() {
        Some(cur + 1)
    } else if l.wrap && !l.cues.is_empty() {
        Some(0)
    } else {
        None
    }
}

/// Passe à la cue `to` (la cue quittée devient la source du fondu).
fn goto_cue(rt: &mut Runtime, to: usize, now: Instant) {
    rt.prev = Some(rt.step);
    rt.step = to;
    rt.step_start = now;
}

/// Contribution d'une scène : (adresse, valeur, canal HTP « master »).
/// Traduit les valeurs par position de canal en adresses absolues grâce aux fixtures résolues
/// (`id_map` : id de fixture → index dans `resolved`). Canaux non touchés : absents.
pub fn contrib(scene: &Scene, resolved: &[Resolved], id_map: &HashMap<u32, usize>) -> Vec<(usize, f32, bool)> {
    let mut out = Vec::new();
    for (fid, vals) in &scene.values {
        let Some(r) = id_map.get(fid).map(|&i| &resolved[i]) else { continue };
        for (pos, v) in vals.iter().enumerate() {
            if let (Some(v), Some(c)) = (v, r.channels.get(pos)) {
                out.push((c.addr, *v as f32, c.master));
            }
        }
    }
    out
}

impl Playbacks {
    /// Oublie tous les états (changement de projet).
    pub fn clear(&mut self) {
        self.rt.clear();
    }

    /// Oublie l'état des emplacements qui ne sont plus affectés.
    pub fn retain(&mut self, show: &Show) {
        self.rt.retain(|slot, _| show.playbacks.iter().any(|p| p.slot == *slot));
    }

    /// État d'un emplacement (créé au besoin) et compteur d'activations, empruntés ensemble.
    fn rt(&mut self, slot: usize, now: Instant) -> (&mut Runtime, &mut u64) {
        (self.rt.entry(slot).or_insert_with(|| Runtime::new(now)), &mut self.counter)
    }

    /// Fader : niveau direct (annule un fondu en cours).
    pub fn set_level(&mut self, slot: usize, v: f32, now: Instant) {
        let v = v.clamp(0.0, 1.0);
        let (rt, counter) = self.rt(slot, now);
        if rt.level <= 0.0 && rt.fade.is_none() && v > 0.0 {
            activate(rt, counter, now);
        }
        rt.fade = None;
        rt.level = v;
    }

    /// Emplacement allumé ou en train de s'allumer (niveau visé non nul).
    pub fn is_on(&self, slot: usize) -> bool {
        self.rt.get(&slot).is_some_and(|r| r.target_level() > 0.0)
    }

    /// Pas ou cue en cours d'un emplacement.
    pub fn step(&self, slot: usize) -> usize {
        self.rt.get(&slot).map_or(0, |r| r.step)
    }

    /// Bouton GO : allume (fondu d'entrée) ou éteint (fondu de sortie).
    /// On regarde le niveau visé, pas le niveau courant : un appui pendant un fondu d'entrée
    /// repart en fondu de sortie depuis le niveau atteint (et inversement).
    pub fn toggle(&mut self, pb: &Playback, now: Instant) {
        let (rt, counter) = self.rt(pb.slot, now);
        if rt.target_level() > 0.0 {
            start_fade(rt, 0.0, pb.fade_out_ms, now);
        } else {
            if rt.level <= 0.0 {
                activate(rt, counter, now);
            }
            start_fade(rt, 1.0, pb.fade_in_ms, now);
        }
    }

    /// Flash : 100 % tant que le bouton est appuyé, puis retour au niveau précédent.
    pub fn flash(&mut self, slot: usize, on: bool, now: Instant) {
        let (rt, counter) = self.rt(slot, now);
        if on {
            if rt.flash_restore.is_none() {
                rt.flash_restore = Some(rt.target_level());
                if rt.level <= 0.0 {
                    activate(rt, counter, now);
                }
                rt.fade = None;
                rt.level = 1.0;
            }
        } else if let Some(r) = rt.flash_restore.take() {
            rt.level = r;
        }
    }

    /// GO d'une liste de cues : allume la liste sur sa première cue (ou sur `cue`), sinon passe
    /// à la cue suivante (ou à `cue`). Le niveau du playback passe à 100 % ; la transition est le
    /// fondu de la cue d'arrivée.
    pub fn cue_go(&mut self, show: &Show, slot: usize, cue: Option<usize>, now: Instant) {
        let Some(l) = cuelist_of(show, slot) else { return };
        if l.cues.is_empty() {
            return;
        }
        let (rt, counter) = self.rt(slot, now);
        if rt.target_level() <= 0.0 {
            activate(rt, counter, now);
            rt.step = cue.unwrap_or(0).min(l.cues.len() - 1);
            rt.fade = None;
            rt.level = 1.0;
            return;
        }
        let to = match cue {
            Some(c) => c.min(l.cues.len() - 1),
            None => match next_cue(l, rt.step) {
                Some(n) => n,
                None => return, // dernière cue, sans rebouclage : on y reste
            },
        };
        goto_cue(rt, to, now);
    }

    /// Début du pas / de la cue courante d'un emplacement (tests).
    #[cfg(test)]
    pub fn rt_start(&self, slot: usize) -> Instant {
        self.rt.get(&slot).map(|r| r.step_start).unwrap_or_else(Instant::now)
    }

    /// Cue précédente d'une liste allumée.
    pub fn cue_back(&mut self, show: &Show, slot: usize, now: Instant) {
        if cuelist_of(show, slot).is_none() {
            return;
        }
        if let Some(rt) = self.rt.get_mut(&slot).filter(|r| r.level > 0.0 && r.step > 0) {
            let to = rt.step - 1;
            goto_cue(rt, to, now);
        }
    }

    /// Pas suivant (chaser), sans attendre la fin du temps de maintien ; cue suivante (liste).
    pub fn next(&mut self, show: &Show, slot: usize, now: Instant) {
        if cuelist_of(show, slot).is_some() {
            if self.rt.get(&slot).is_some_and(|r| r.level > 0.0) {
                self.cue_go(show, slot, None, now);
            }
            return;
        }
        let Some(ch) = chaser_of(show, slot) else { return };
        let rng = &mut self.rng;
        if let Some(rt) = self.rt.get_mut(&slot) {
            advance(rt, ch, rng, now);
        }
    }

    /// Coupe tous les playbacks d'un coup (niveaux à 0, sans fondu) ; utilisé notamment avant
    /// le lancement d'une timeline.
    pub fn release_all(&mut self) {
        for rt in self.rt.values_mut() {
            rt.level = 0.0;
            rt.fade = None;
            rt.flash_restore = None;
        }
    }

    /// Lance ces emplacements ensemble (fondu d'entrée de chacun) et éteint tous les autres (fondu de
    /// sortie de chacun). Un emplacement déjà allumé le reste, sans repartir de zéro.
    pub fn switch_to(&mut self, show: &Show, slots: &[usize], now: Instant) {
        for pb in show.playbacks.iter().filter(|p| !slots.contains(&p.slot)) {
            let Some(rt) = self.rt.get_mut(&pb.slot) else { continue };
            if rt.flash_restore.is_some() {
                rt.flash_restore = Some(0.0); // flash tenu : éteint au relâchement
            } else if rt.target_level() > 0.0 {
                start_fade(rt, 0.0, pb.fade_out_ms, now);
            }
        }
        for slot in slots {
            let Some(pb) = show.playbacks.iter().find(|p| p.slot == *slot) else { continue };
            let (rt, counter) = self.rt(*slot, now);
            if rt.level <= 0.0 {
                activate(rt, counter, now);
            } else {
                // Déjà allumé (ou en train de s'éteindre) : seulement au premier plan.
                *counter += 1;
                rt.order = *counter;
            }
            if rt.flash_restore.is_some() {
                rt.flash_restore = Some(1.0);
            } else if rt.target_level() < 1.0 {
                // Une liste de cues entre avec le fondu de sa cue, comme par GO.
                let ms = if matches!(pb.target, Target::CueList(_)) { 0 } else { pb.fade_in_ms };
                start_fade(rt, 1.0, ms, now);
            }
        }
    }

    /// Fait avancer les fondus et les chasers (`beat` : compteur de temps des effets).
    pub fn tick(&mut self, show: &Show, now: Instant, beat: f64) {
        let rng = &mut self.rng;
        for (slot, rt) in self.rt.iter_mut() {
            if let Some(f) = &rt.fade {
                let t = now.duration_since(f.start).as_secs_f32() / f.dur;
                if t >= 1.0 {
                    rt.level = f.to;
                    rt.fade = None;
                } else {
                    rt.level = f.from + (f.to - f.from) * t;
                }
            }
            if rt.level <= 0.0 {
                continue;
            }
            // Liste de cues : enchaînement automatique après délai + fondu + attente de la cue.
            if let Some(l) = cuelist_of(show, *slot) {
                if let Some(c) = l.cues.get(rt.step) {
                    if let Some(f) = c.follow_ms {
                        let wait = Duration::from_millis(c.delay_ms as u64 + c.fade_ms as u64 + f as u64);
                        if now.duration_since(rt.step_start) >= wait {
                            if let Some(n) = next_cue(l, rt.step) {
                                goto_cue(rt, n, now);
                            }
                        }
                    }
                }
                continue;
            }
            let Some(ch) = chaser_of(show, *slot) else { continue };
            if ch.steps.is_empty() {
                continue;
            }
            // Période d'un pas = fondu + maintien (50 ms minimum pour ne pas emballer le moteur).
            let dur = Duration::from_millis((ch.fade_ms + ch.hold_ms).max(50) as u64);
            let due = match ch.beats {
                Some(b) => grid_step(rt, b, beat),
                None => now.duration_since(rt.step_start) >= dur,
            };
            if due {
                if ch.mode == ChaserMode::Once && rt.step + 1 >= ch.steps.len() {
                    continue;
                }
                advance(rt, ch, rng, now);
            }
        }
    }

    /// Emplacements allumés : contenu, pas ou cue en cours, niveau visé (en fin de fondu).
    pub fn on_targets(&self, show: &Show) -> Vec<(Target, usize, f32)> {
        show.playbacks
            .iter()
            .filter_map(|p| self.rt.get(&p.slot).map(|r| (p.target, r.step, r.target_level())))
            .filter(|(_, _, level)| *level > 0.0)
            .collect()
    }

    /// Scènes actuellement jouées (scène directe, ou pas courant d'un chaser) et leur niveau,
    /// par ordre d'activation.
    pub fn active_scenes(&self, show: &Show) -> Vec<(u32, f32)> {
        let mut active: Vec<(&Playback, &Runtime)> = show
            .playbacks
            .iter()
            .filter_map(|p| self.rt.get(&p.slot).filter(|r| r.level > 0.0).map(|r| (p, r)))
            .collect();
        active.sort_by_key(|(_, r)| r.order);
        active
            .into_iter()
            .filter_map(|(p, rt)| match p.target {
                Target::Scene(id) => Some((id, rt.level)),
                Target::Chaser(id) => {
                    let ch = show.chasers.iter().find(|c| c.id == id)?;
                    ch.steps.get(rt.step).map(|s| (*s, rt.level))
                }
                Target::CueList(id) => {
                    let l = show.cuelists.iter().find(|c| c.id == id)?;
                    l.cues.get(rt.step).map(|c| (c.scene, rt.level))
                }
            })
            .collect()
    }

    /// États pour l'interface (niveau arrondi au centième : moins de messages inutiles).
    pub fn states(&self) -> Vec<PbState> {
        self.rt
            .iter()
            .map(|(slot, rt)| PbState {
                slot: *slot,
                level: (rt.level * 100.0).round() / 100.0,
                step: rt.step,
                flash: rt.flash_restore.is_some(),
                on: rt.target_level() > 0.0,
            })
            .collect()
    }

    /// Applique les playbacks actifs sur `out` (valeurs 0..255 en flottant).
    /// Ordre croissant d'activation : le plus récent est fusionné en dernier et l'emporte en LTP.
    pub fn apply(
        &self,
        show: &Show,
        resolved: &[Resolved],
        id_map: &HashMap<u32, usize>,
        out: &mut [f32; CHANNELS],
        now: Instant,
        beat: f64,
    ) {
        let mut active: Vec<(&Playback, &Runtime)> = show
            .playbacks
            .iter()
            .filter_map(|p| self.rt.get(&p.slot).filter(|r| r.level > 0.0).map(|r| (p, r)))
            .collect();
        active.sort_by_key(|(_, r)| r.order);
        for (p, rt) in active {
            let vals = match p.target {
                Target::Scene(id) => match show.scenes.iter().find(|s| s.id == id) {
                    Some(s) => contrib(s, resolved, id_map),
                    None => continue,
                },
                Target::Chaser(id) => match show.chasers.iter().find(|c| c.id == id) {
                    Some(c) => chaser_values(c, rt, show, resolved, id_map, now, beat),
                    None => continue,
                },
                Target::CueList(id) => match show.cuelists.iter().find(|c| c.id == id) {
                    Some(l) => cue_values(l, rt, show, resolved, id_map, now),
                    None => continue,
                },
            };
            merge(out, vals, rt.level);
        }
    }
}

/// Fusionne un apport de niveau `l` : HTP × niveau pour les canaux « master », LTP sinon.
/// HTP (Highest Takes Precedence) : on garde le maximum des apports. LTP (Latest Takes
/// Precedence) : le dernier apport fusionné écrase les précédents, d'où l'importance de l'ordre.
pub fn merge(out: &mut [f32; CHANNELS], vals: Vec<(usize, f32, bool)>, l: f32) {
    for (a, v, htp) in vals {
        if htp {
            out[a] = out[a].max(v * l);
        } else {
            out[a] = v;
        }
    }
}

/// Fondu enchaîné entre deux apports (avancement `t` de 0 à 1).
/// Canal présent des deux côtés : interpolation linéaire. Canal présent d'un seul côté : un canal
/// master monte (ou descend) depuis 0 ; un canal LTP garde sa valeur (pas de fondu de couleur ou de
/// position vers « rien »).
pub fn crossfade(prev: Vec<(usize, f32, bool)>, cur: Vec<(usize, f32, bool)>, t: f32) -> Vec<(usize, f32, bool)> {
    if t >= 1.0 {
        return cur;
    }
    let mut map: HashMap<usize, (Option<f32>, Option<f32>, bool)> = HashMap::new();
    for (a, v, h) in prev {
        map.insert(a, (Some(v), None, h));
    }
    for (a, v, h) in cur {
        let e = map.entry(a).or_insert((None, None, h));
        e.1 = Some(v);
        e.2 = h;
    }
    map.into_iter()
        .filter_map(|(a, (p, c, h))| {
            let v = match (p, c) {
                (Some(p), Some(c)) => p + (c - p) * t,
                (None, Some(c)) => {
                    if h { c * t } else { c }
                }
                (Some(p), None) => {
                    if h { p * (1.0 - t) } else { p }
                }
                (None, None) => return None,
            };
            Some((a, v, h))
        })
        .collect()
}

/// Contenu d'une cue : sa scène, ou (suivi) les scènes des cues 0 à `i` superposées, les plus
/// récentes l'emportant canal par canal.
fn cue_state(l: &CueList, i: usize, show: &Show, resolved: &[Resolved], id_map: &HashMap<u32, usize>) -> Vec<(usize, f32, bool)> {
    let scene = |k: usize| l.cues.get(k).and_then(|c| show.scenes.iter().find(|s| s.id == c.scene));
    if !l.tracking {
        return scene(i).map(|s| contrib(s, resolved, id_map)).unwrap_or_default();
    }
    let mut map: BTreeMap<usize, (f32, bool)> = BTreeMap::new();
    for k in 0..=i.min(l.cues.len().saturating_sub(1)) {
        if let Some(s) = scene(k) {
            for (a, v, h) in contrib(s, resolved, id_map) {
                map.insert(a, (v, h));
            }
        }
    }
    map.into_iter().map(|(a, (v, h))| (a, v, h)).collect()
}

/// Valeurs d'une liste de cues à l'instant `now` : fondu de la cue précédente vers la courante,
/// après le délai de la cue courante.
fn cue_values(l: &CueList, rt: &Runtime, show: &Show, resolved: &[Resolved], id_map: &HashMap<u32, usize>, now: Instant) -> Vec<(usize, f32, bool)> {
    let Some(c) = l.cues.get(rt.step) else { return vec![] };
    let cur = cue_state(l, rt.step, show, resolved, id_map);
    let elapsed = now.duration_since(rt.step_start).as_secs_f32() * 1000.0 - c.delay_ms as f32;
    let t = if elapsed < 0.0 {
        0.0
    } else if c.fade_ms == 0 {
        1.0
    } else {
        (elapsed / c.fade_ms as f32).min(1.0)
    };
    let prev = rt.prev.map(|p| cue_state(l, p, show, resolved, id_map)).unwrap_or_default();
    crossfade(prev, cur, t)
}

/// Valeurs d'un chaser à l'instant `now`, avec fondu enchaîné entre le pas précédent et le courant.
fn chaser_values(
    ch: &Chaser,
    rt: &Runtime,
    show: &Show,
    resolved: &[Resolved],
    id_map: &HashMap<u32, usize>,
    now: Instant,
    beat: f64,
) -> Vec<(usize, f32, bool)> {
    let scene = |i: usize| ch.steps.get(i).and_then(|id| show.scenes.iter().find(|s| s.id == *id));
    let Some(cur) = scene(rt.step) else { return vec![] };
    let cur = contrib(cur, resolved, id_map);
    let prev = rt.prev.and_then(scene).map(|s| contrib(s, resolved, id_map));
    let Some(prev) = prev else { return cur };
    let t = if let (Some(b), Some((_, cell))) = (ch.beats, rt.cell) {
        let pos = (beat / b as f64 - cell as f64) as f32;
        if ch.beat_fade <= 0.0 { 1.0 } else { (pos / ch.beat_fade).clamp(0.0, 1.0) }
    } else if ch.fade_ms == 0 {
        1.0
    } else {
        (now.duration_since(rt.step_start).as_secs_f32() * 1000.0 / ch.fade_ms as f32).min(1.0)
    };
    crossfade(prev, cur, t)
}
