//! Actions and a selector (`plans/combat-ai.md` step 3): a fighter's
//! options, each with the conditions it applies under and a score, and a
//! selector that runs the best-scoring one that applies, keeping a running
//! one until it stops applying or another outranks it.
//!
//! Step 3a: melee. A fighter out of reach approaches; in reach it waits,
//! circling or backing off as its combat style has it (`combat_maneuver`),
//! until a decision point, where it decides whether to strike. Decision
//! points are a strike's end and, while it waits, a re-check every
//! [`RECHECK`] seconds. At each it strikes with a chance that follows its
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
    ATK_BASH, ATK_POWER, BASH_CHANCE, BASH_VS_GUARD, Blackboard, Fights, POWER_ATTACK_CHANCE,
    SWING_TIME, pick_weighted,
};
use crate::ai::{ActorRuntime, State, World, uniform};
use crate::world::inventory::LEFT;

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
}

/// What the melee actions' conditions read this frame.
#[derive(Debug, Clone, Copy)]
struct Facts {
    in_reach: bool,
    /// What it decided at a decision point this frame, if one came.
    decided: Option<Melee>,
}

impl Melee {
    fn applies(self, f: &Facts) -> bool {
        match self {
            Melee::Approach => !f.in_reach,
            Melee::Wait => f.in_reach,
            Melee::Attack | Melee::Bash => f.in_reach && f.decided == Some(self),
        }
    }

    /// Higher outranks lower: a strike decided on is made at once; out of
    /// reach, closing in comes before waiting.
    fn score(self) -> f32 {
        match self {
            Melee::Attack | Melee::Bash => 3.0,
            Melee::Approach => 2.0,
            Melee::Wait => 1.0,
        }
    }
}

/// The action to run: the running one while it applies and nothing that
/// applies outranks it, else the best-scoring one that applies.
fn select(running: Option<Melee>, f: &Facts) -> Option<Melee> {
    let best = [Melee::Attack, Melee::Bash, Melee::Approach, Melee::Wait]
        .into_iter()
        .filter(|a| a.applies(f))
        .max_by(|a, b| a.score().total_cmp(&b.score()));
    match running.filter(|r| r.applies(f)) {
        Some(r) if best.is_none_or(|b| b.score() <= r.score()) => Some(r),
        _ => best,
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
        let f = Facts { in_reach, decided };
        let c = self.exec.combat.as_mut()?;
        let action = select(c.melee, &f);
        c.melee = action;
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
    /// decides again when the swing is over.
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
        c.swing = SWING_TIME;
        c.cooldown = SWING_TIME;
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
            decided: None,
        };
        assert_eq!(select(None, &waiting), Some(Melee::Wait));
        assert_eq!(select(Some(Melee::Approach), &waiting), Some(Melee::Wait));
        let strike = Facts {
            in_reach: true,
            decided: Some(Melee::Attack),
        };
        assert_eq!(select(Some(Melee::Wait), &strike), Some(Melee::Attack));
        let away = Facts {
            in_reach: false,
            decided: None,
        };
        assert_eq!(select(Some(Melee::Wait), &away), Some(Melee::Approach));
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
