//! Actions and a selector (`plans/combat-ai.md` step 3): a fighter's
//! options, each with the conditions it applies under and a score, and a
//! selector that runs the best-scoring one that applies, keeping a running
//! one until it stops applying or another outranks it.
//!
//! Step 3b: guard. A swing started at a fighter that can block, facing it,
//! has it raise its guard as readily as its combat style is defensive
//! ([`ActorRuntime::guard_step`]); so, now and then, does waiting in reach
//! between its strikes. Guarding outranks closing in and waiting, and a
//! swing coming at a raised guard may be bashed back (a counter: a bash
//! decided from behind the guard), as the style's bash attack and bash
//! power attack multipliers have it. The rates are those `update_guards`
//! used (`known_ambiguities/melee-decisions.md`).
//!
//! Step 3a: melee. A fighter out of reach approaches; in reach it waits,
//! circling or backing off as its combat style has it (`combat_maneuver`),
//! until a decision point, where it decides whether to strike. Decision
//! points come a re-check ([`RECHECK`] seconds) after a strike's end, and
//! every re-check while it waits. A strike ends when its graph says so
//! (step 4, `ActorRuntime::combat_step`): the attack's chain window opening
//! (`AttackWinStart`), or else the graph leaving the attack state. So a
//! chained swing starts the window's opening plus a re-check after the
//! last: 0.9 + 0.18 s for a level 1 swordsman's iron sword, where SE's
//! were 1.06 to 1.11 s apart, and SE's shortest pauses, 1.20 to 1.26 s
//! (`research/autotest33.md`), are one re-check more. At each it strikes
//! with a chance that follows its
//! combat style's Offensive Mult ([`attack_chance`]). A strike is a bash
//! as readily as the style's bash multiplier has it, else an attack, a
//! power attack at [`super::POWER_ATTACK_CHANCE`].
//!
//! The rule comes from Skyrim SE's swing gaps (`research/autotest33.md`,
//! `research/autotest32.md`): after each swing the next came at once with
//! a chance close to Offensive Mult, else after a pause that grows as it
//! falls. One chance per decision and one re-check interval give both: the
//! chained share is the chance, and the pauses are a whole number of
//! re-checks, geometric in the chance. Fitted against all five Offensive
//! Mults' gap distributions at once; `known_ambiguities/melee-decisions.md`
//! has the fit.

use glam::Vec3;

use super::{
    ATK_BASH, ATK_POWER, BASH_CHANCE, BASH_VS_GUARD, BLOCK_SECONDS, Blackboard, Fights, GUARD_RATE,
    POWER_ATTACK_CHANCE, WAITING_GUARD_SECONDS, pick_weighted,
};
use crate::ai::{ActorRuntime, State, World, uniform};
use crate::world::inventory::LEFT;

mod flee;
mod ranged;
mod shout;
pub(crate) use ranged::Ranged;

/// Seconds between a waiting fighter's decisions whether to strike.
pub(crate) const RECHECK: f32 = 0.18;

/// The chance of striking at a decision point is kept this far from 0 and
/// 1 (SE: 6% chained at Offensive Mult 0, 95% at 1): a fighter of
/// Offensive Mult 0 still fights, and one of 1 now and then pauses.
const ATTACK_CHANCE_MARGIN: f32 = 0.05;

/// How far off facing the target a fighter still strikes (radians).
const STRIKE_FACING: f32 = 0.35;

/// The chance a fighter strikes at a decision point: its Offensive Mult,
/// kept a little off 0 and 1.
pub(crate) fn attack_chance(offensive: f32) -> f32 {
    offensive.clamp(ATTACK_CHANCE_MARGIN, 1.0 - ATTACK_CHANCE_MARGIN)
}

/// A melee action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Melee {
    /// Close in on the target, out of reach.
    Approach,
    /// In reach between strikes: face the target, circle or back off.
    Wait,
    /// Strike: swing at the target, or bash it.
    Attack,
    Bash,
    /// Hold its guard up, facing the target.
    Guard,
}

/// What the melee actions' conditions read this frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Facts {
    in_reach: bool,
    /// Its guard is up (or raised this frame, the graph yet to take it).
    guarding: bool,
    /// What it decided at a decision point this frame, if one came.
    decided: Option<Melee>,
}

/// An action a selector picks from: the conditions it applies under (the
/// facts its kind reads this frame) and how it ranks.
pub(crate) trait Action: Copy + PartialEq + 'static {
    type Facts;
    /// Every action of the kind.
    const ALL: &'static [Self];
    fn applies(self, f: &Self::Facts) -> bool;
    /// Higher outranks lower.
    fn score(self) -> f32;
}

/// The action to run: the running one while it applies and nothing that
/// applies outranks it, else the best-scoring one that applies.
pub(crate) fn select<A: Action>(running: Option<A>, f: &A::Facts) -> Option<A> {
    let best = A::ALL
        .iter()
        .copied()
        .filter(|a| a.applies(f))
        .max_by(|a, b| a.score().total_cmp(&b.score()));
    match running.filter(|r| r.applies(f)) {
        Some(r) if best.is_none_or(|b| b.score() <= r.score()) => Some(r),
        _ => best,
    }
}

impl Action for Melee {
    type Facts = Facts;
    const ALL: &'static [Melee] = &[
        Melee::Attack,
        Melee::Bash,
        Melee::Guard,
        Melee::Approach,
        Melee::Wait,
    ];

    fn applies(self, f: &Facts) -> bool {
        match self {
            Melee::Approach => !f.in_reach,
            Melee::Wait => f.in_reach,
            Melee::Attack | Melee::Bash => f.in_reach && f.decided == Some(self),
            Melee::Guard => f.guarding,
        }
    }

    /// A strike decided on is made at once (from behind a guard, a
    /// counter); a guard is held over closing in; out of reach, closing in
    /// comes before waiting.
    fn score(self) -> f32 {
        match self {
            Melee::Attack | Melee::Bash => 3.0,
            Melee::Guard => 2.5,
            Melee::Approach => 2.0,
            Melee::Wait => 1.0,
        }
    }
}

impl ActorRuntime {
    /// The melee actions' turn: approach, wait or strike, as the selector
    /// has it. Returns the graph event of a strike started this frame.
    pub(in crate::ai) fn melee_step(
        &mut self,
        dt: f32,
        w: &mut World,
        target: Vec3,
        dist: f32,
        board: &Blackboard,
    ) -> Option<String> {
        let reach = self.reach();
        let to = target - self.exec.pos;
        let in_reach = dist <= reach * 0.85;
        let due = self.exec.combat.as_ref()?.cooldown <= 0.0;
        // A decision point: once facing the target, strike or not.
        let mut decided = None;
        if in_reach && due {
            self.speed = 0.0;
            self.state = State::Idle(1.0);
            let off = self.turn_towards(to.normalize_or_zero(), dt).abs();
            if off <= STRIKE_FACING && !self.melee_attacks().is_empty() {
                decided = Some(self.decide(w, dist, board));
            }
        }
        let f = Facts {
            in_reach,
            guarding: false,
            decided,
        };
        let c = self.exec.combat.as_mut()?;
        let action = select(c.melee, &f);
        c.melee = action;
        c.ranged = None;
        if decided == Some(Melee::Wait) {
            c.cooldown = RECHECK;
        }
        match action? {
            Melee::Approach => {
                let run = self.run_speed();
                self.chase(dt, w, target, run);
                None
            }
            Melee::Wait => {
                self.speed = 0.0;
                self.state = State::Idle(1.0);
                if !due && !self.combat_maneuver(dt, w, target, false) {
                    self.turn_towards(to.normalize_or_zero(), dt);
                }
                None
            }
            Melee::Bash => {
                let bash = board.bash.filter(|b| dist <= b.reach * self.scale)?;
                let want_power = uniform(w.rand, 0.0, 1.0) < POWER_ATTACK_CHANCE;
                // Short of stamina for a bash: an attack instead.
                match self.start_bash(bash, want_power, w) {
                    Some(ev) => Some(ev),
                    None => self.start_attack(w, board),
                }
            }
            Melee::Attack => self.start_attack(w, board),
            // Not while its guard is down.
            Melee::Guard => None,
        }
    }

    /// Guard (before any other action but a strike under way, as a fighter
    /// with a spell or a bow guards too): raise its guard against a swing
    /// started at it, or now and then while waiting in reach; with it up,
    /// hold it facing the target or bash the swing back. Some(event) if it
    /// guarded this frame (the event of a counter-bash started), None if
    /// its guard is down.
    pub(in crate::ai) fn guard_step(
        &mut self,
        dt: f32,
        w: &mut World,
        target: Vec3,
        dist: f32,
        board: &Blackboard,
    ) -> Option<Option<String>> {
        let to = target - self.exec.pos;
        let counter = self.guarding() && self.decide_counter(w, board);
        self.decide_guard(dt, w, to, board);
        let c = self.exec.combat.as_ref()?;
        let f = Facts {
            in_reach: dist <= self.reach() * 0.85,
            guarding: c.guard > 0.0,
            decided: counter.then_some(Melee::Bash),
        };
        let action = select(c.melee, &f).filter(|a| matches!(a, Melee::Guard | Melee::Bash))?;
        if action == Melee::Bash {
            // Bash the swing back, in reach and with the stamina; short of
            // it, keep the guard up.
            if let Some(b) = board.bash.filter(|b| dist <= b.reach * self.scale) {
                let shown = c.guard_shown;
                // Straight from the guard into the bash: no `blockStop`.
                if let Some(c) = self.exec.combat.as_mut() {
                    c.guard = 0.0;
                    c.guard_shown = false;
                }
                if let Some(g) = self.graph.as_mut() {
                    g.set_variable("IsBlocking", 0.0);
                }
                let want_power = uniform(w.rand, 0.0, 1.0) < POWER_ATTACK_CHANCE;
                if let Some(ev) = self.start_bash(b, want_power, w) {
                    log::debug!("{} bashes back from its guard", self.ref_id);
                    if let Some(c) = self.exec.combat.as_mut() {
                        c.melee = Some(Melee::Bash);
                    }
                    return Some(Some(ev));
                }
                if let Some(c) = self.exec.combat.as_mut() {
                    c.guard = 0.5;
                    c.guard_shown = shown;
                }
                if shown && let Some(g) = self.graph.as_mut() {
                    g.set_variable("IsBlocking", 1.0);
                }
            }
        }
        let c = self.exec.combat.as_mut()?;
        c.melee = Some(Melee::Guard);
        // Guard up: stand facing the target (the engine lowers it). Ask the
        // graph until it takes it.
        if !c.guard_shown {
            let shown = self.graph_event("blockStart", &mut w.clips);
            if let Some(c) = self.exec.combat.as_mut() {
                c.guard_shown = shown;
            }
            if shown && let Some(g) = self.graph.as_mut() {
                g.set_variable("IsBlocking", 1.0);
            }
        }
        self.speed = 0.0;
        self.state = State::Idle(1.0);
        self.turn_towards(to.normalize_or_zero(), dt);
        Some(None)
    }

    /// Whether to bash back a swing coming at its raised guard: a swing,
    /// not a bash, as readily as its combat style's bash attack (or bash
    /// power attack) multiplier has it, if it can bash.
    fn decide_counter(&mut self, w: &mut World, board: &Blackboard) -> bool {
        if board.bash.is_none() {
            return false;
        }
        let mut counter = false;
        for flags in board.incoming.iter().filter_map(|i| i.flags) {
            if flags & ATK_BASH != 0 {
                continue;
            }
            let chance = if flags & ATK_POWER != 0 {
                self.stats.bash_vs_power
            } else {
                self.stats.bash_vs_attack
            };
            counter |= uniform(w.rand, 0.0, 1.0) < chance;
        }
        counter
    }

    /// Raise its guard, if it's down and it isn't striking: against a swing
    /// or cast started at it from ahead, with its block chance; else, now
    /// and then while waiting in reach facing the target.
    fn decide_guard(&mut self, dt: f32, w: &mut World, to: Vec3, board: &Blackboard) {
        let Some(chance) = board.block_chance else {
            return;
        };
        let reach = self.reach();
        let Some(c) = self
            .exec
            .combat
            .as_ref()
            .filter(|c| c.guard <= 0.0 && !c.swinging())
        else {
            return;
        };
        let waiting = c.waiting();
        let pos = self.exec.pos;
        let facing = glam::Vec2::new(self.exec.heading.sin(), self.exec.heading.cos());
        let ahead = |at: Vec3, within: f32| {
            facing
                .angle_to((at - pos).truncate().normalize_or_zero())
                .abs()
                <= within
        };
        let mut secs = None;
        for i in board.incoming.iter().filter(|i| ahead(i.from, 1.0)) {
            if uniform(w.rand, 0.0, 1.0) < chance {
                secs = Some(BLOCK_SECONDS.0 + uniform(w.rand, 0.0, BLOCK_SECONDS.1));
            }
        }
        if secs.is_none()
            && waiting
            && to.truncate().length() < reach * 1.5
            && ahead(pos + to, 0.6)
            && uniform(w.rand, 0.0, 1.0) < chance * GUARD_RATE * dt
        {
            secs = Some(WAITING_GUARD_SECONDS.0 + uniform(w.rand, 0.0, WAITING_GUARD_SECONDS.1));
        }
        if let Some(secs) = secs {
            log::debug!("{} raises its guard for {secs:.1}s", self.ref_id);
            self.set_guard(secs);
        }
    }

    /// Its basic and power attacks its hands can make, by their chances
    /// (with none, as it did before it had hands: the right hand's weapon
    /// attacks). The magic-and-combat ones (`_MC_`) only with a spell in the
    /// other hand: a weapon or an empty hand's graph doesn't take them.
    fn melee_attacks(&self) -> Vec<(usize, f32)> {
        let spell_hand = self.hands[LEFT] == Fights::Not && self.combat_spell.is_some();
        self.stats
            .attacks
            .iter()
            .enumerate()
            .filter(|(_, a)| {
                let event = a.event.to_ascii_lowercase();
                a.flags & ATK_BASH == 0
                    && !event.contains("sprint")
                    && (spell_hand || !event.contains("_mc"))
                    && a.fits(self.hands, self.stats.bare_handed)
            })
            .map(|(i, a)| (i, a.chance.max(0.05)))
            .collect()
    }

    /// At a decision point: strike (as its Offensive Mult has it) or wait.
    /// A strike is a bash as readily as its combat style bashes (mostly to
    /// break a raised guard), else an attack.
    fn decide(&mut self, w: &mut World, dist: f32, board: &Blackboard) -> Melee {
        if uniform(w.rand, 0.0, 1.0) >= attack_chance(self.stats.offensive) {
            return Melee::Wait;
        }
        if board.bash.is_some_and(|b| dist <= b.reach * self.scale) {
            let chance = self.stats.bash
                * if board.target_guarding {
                    BASH_VS_GUARD
                } else {
                    BASH_CHANCE
                };
            if uniform(w.rand, 0.0, 1.0) < chance {
                return Melee::Bash;
            }
        }
        Melee::Attack
    }

    /// Start an attack: now and then a power attack (more or less often
    /// against a raised guard, as its combat style has it) if it has the
    /// stamina for one, else a basic one; then which, by their chances. It
    /// decides again a re-check after the swing is over.
    fn start_attack(&mut self, w: &mut World, board: &Blackboard) -> Option<String> {
        let attacks = self.melee_attacks();
        let is_power = |i: usize| self.stats.attacks[i].flags & ATK_POWER != 0;
        let cost = |i: usize| self.power_cost * self.stats.attacks[i].stamina_mult;
        let power_chance = (POWER_ATTACK_CHANCE
            * if board.target_guarding {
                self.stats.power_vs_guard
            } else {
                1.0
            })
        .clamp(0.0, 1.0);
        let want_power = uniform(w.rand, 0.0, 1.0) < power_chance;
        let kind: Vec<(usize, f32)> = attacks
            .iter()
            .copied()
            .filter(|&(i, _)| {
                is_power(i) == want_power && (!want_power || cost(i) <= self.exec.stamina)
            })
            .collect();
        let attacks: Vec<(usize, f32)> = attacks
            .iter()
            .copied()
            .filter(|&(i, _)| !is_power(i) || cost(i) <= self.exec.stamina)
            .collect();
        let pool = if kind.is_empty() { &attacks } else { &kind };
        let Some(pick) = pick_weighted(pool, w) else {
            // Nothing it can make now: think again shortly.
            if let Some(c) = self.exec.combat.as_mut() {
                c.cooldown = RECHECK;
                c.melee = Some(Melee::Wait);
            }
            return None;
        };
        let power = is_power(pick);
        let cost = if power { cost(pick) } else { 0.0 };
        let c = self.exec.combat.as_mut()?;
        c.attack = Some(pick);
        c.cost = cost;
        c.struck = false;
        c.strikes = 0;
        c.strike_age = [f32::INFINITY; 2];
        c.start_strike();
        Some(self.stats.attacks[pick].event.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chance_to_strike_follows_offensive_mult() {
        assert!((attack_chance(0.0) - 0.05).abs() < 1e-6);
        assert!((attack_chance(0.25) - 0.25).abs() < 1e-6);
        assert!((attack_chance(1.0) - 0.95).abs() < 1e-6);
        assert_eq!(attack_chance(2.0), attack_chance(1.0));
    }

    #[test]
    fn the_selector_keeps_what_runs_unless_outranked() {
        let waiting = Facts {
            in_reach: true,
            guarding: false,
            decided: None,
        };
        assert_eq!(select(None, &waiting), Some(Melee::Wait));
        assert_eq!(select(Some(Melee::Approach), &waiting), Some(Melee::Wait));
        let strike = Facts {
            in_reach: true,
            guarding: false,
            decided: Some(Melee::Attack),
        };
        assert_eq!(select(Some(Melee::Wait), &strike), Some(Melee::Attack));
        let away = Facts {
            in_reach: false,
            guarding: false,
            decided: None,
        };
        assert_eq!(select(Some(Melee::Wait), &away), Some(Melee::Approach));
        // A guard is held over closing in; a counter outranks it.
        let guard = Facts {
            in_reach: false,
            guarding: true,
            decided: None,
        };
        assert_eq!(select(Some(Melee::Approach), &guard), Some(Melee::Guard));
        let counter = Facts {
            in_reach: true,
            guarding: true,
            decided: Some(Melee::Bash),
        };
        assert_eq!(select(Some(Melee::Guard), &counter), Some(Melee::Bash));
    }

    #[test]
    fn pauses_are_whole_rechecks_geometric_in_the_chance() {
        // The share of gaps chained, and of pauses of one or two re-checks
        // (SE's 1.15 to 1.5 s band), at Offensive 0.25 (SE: 23%, 37%).
        let p = attack_chance(0.25);
        let first_two = (1.0 - p) * p + (1.0 - p).powi(2) * p;
        assert!((p - 0.23).abs() < 0.06, "{p}");
        assert!((first_two - 0.37).abs() < 0.06, "{first_two}");
    }
}
