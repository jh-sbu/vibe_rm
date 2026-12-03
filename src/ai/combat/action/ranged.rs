//! Shooting and casting (`plans/combat-ai.md` step 3c): an archer's or a
//! caster's options, picked by the same selector as melee's.
//!
//! A fighter out of range of its bow or spell (or without a clear line)
//! approaches; in range it waits facing its target (an archer strafing as
//! its combat style has it) until its last shot's or cast's pause is over,
//! then shoots or casts. A shot runs from the draw to the bow lowered; a
//! cast until it is thrown or its channel ends. A restorative spell on
//! itself outranks a shot, so an archer that wants to heal lowers its bow
//! first. How a shot is drawn and loosed is `crate::ai::archery`'s; how a
//! spell is cast, `crate::ai::casters`'.
//!
//! An archer with its target close in may fall back, somewhere further
//! from it. It decides so at decision points as a melee fighter decides to
//! strike: every [`RECHECK`] seconds between shots and at a shot's end,
//! with chance its combat style's `CSCR` Fallback Mult; falling back, it
//! decides again at each whether to go on, with the same chance. So a
//! fall-back lasts a few re-checks (half a second on average at 0.65),
//! and one that a faster pursuer keeps up with still ends in a shot.
//! Skyrim SE's bow-only archer, of `csHumanMissile` (0.65), with a
//! swordsman 100 off, had backed off to 261 to 273 by the time its bow was
//! out, within 0.6 s of the fight starting (`research/autotest31.md`,
//! BowBlade): it backs off at once, before its first shot, and not for
//! long. The old rule (a chance a second, between shots only, at a rate
//! tuned by eye, then all the way to where it was going) often had it draw
//! first, and held it backing off from a pursuer that kept up.

use glam::Vec3;

use super::{Action, RECHECK, select};
use crate::ai::archery::{BOW_RANGE, Draw, FALLBACK_RANGE, FALLBACK_STEP};
use crate::ai::combat::{Blackboard, arrived_away, place_away};
use crate::ai::{ActorRuntime, State, World, uniform};

/// A shooting or casting action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ranged {
    /// Close in on the target, out of range or without a clear line.
    Approach,
    /// Back off from a target close in, facing it.
    FallBack,
    /// In range between shots or casts: face the target, strafe.
    Wait,
    /// A shot: draw, hold, loose.
    Shoot,
    /// A cast: thrown, or channelled.
    Cast,
}

/// What the ranged actions' conditions read this frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Facts {
    /// In range of what it fights with, with a clear line if it needs one.
    in_range: bool,
    /// Somewhere to back off to.
    falling_back: bool,
    /// A shot under way, or due (its last shot's pause over).
    shooting: bool,
    shot_due: bool,
    /// A thrown spell under way (cast wherever the target has gone), a
    /// channel under way, or a cast due.
    throwing: bool,
    channelling: bool,
    cast_due: bool,
}

impl Action for Ranged {
    type Facts = Facts;
    const ALL: &'static [Ranged] = &[
        Ranged::Cast,
        Ranged::FallBack,
        Ranged::Shoot,
        Ranged::Approach,
        Ranged::Wait,
    ];

    fn applies(self, f: &Facts) -> bool {
        match self {
            Ranged::Approach => !f.in_range,
            Ranged::FallBack => f.falling_back,
            Ranged::Wait => f.in_range,
            Ranged::Shoot => f.in_range && (f.shooting || f.shot_due),
            Ranged::Cast => f.throwing || (f.in_range && (f.channelling || f.cast_due)),
        }
    }

    /// A cast (only a restorative one, for an archer) is made over anything
    /// else; backing off, over shooting; a shot or cast due, over waiting.
    fn score(self) -> f32 {
        match self {
            Ranged::Cast => 5.0,
            Ranged::FallBack => 4.0,
            Ranged::Shoot => 3.0,
            Ranged::Approach => 2.0,
            Ranged::Wait => 1.0,
        }
    }
}

impl ActorRuntime {
    /// The ranged actions' turn: an archer's (with a bow, and no
    /// restorative spell wanted) or a caster's. Returns the graph event of
    /// a shot or cast started, given up or loosed this frame.
    pub(in crate::ai) fn ranged_step(
        &mut self,
        dt: f32,
        w: &mut World,
        target: Vec3,
        dist: f32,
        board: &Blackboard,
    ) -> Option<String> {
        // An archer casts only a restorative spell on itself.
        let spell = self.combat_spell.filter(|s| s.self_target || !self.bow);
        let archer = self.bow && spell.is_none();
        let pos = self.exec.pos;
        let close = dist < FALLBACK_RANGE * self.scale;
        let fallback = self.stats.fallback;
        let c = self.exec.combat.as_mut()?;
        c.melee = None;
        if c.away_to.is_some_and(|t| arrived_away(pos, t, target)) {
            c.away_to = None;
        }
        // A decision point, between shots: fall back from a target close
        // in, or keep falling back?
        c.decide_in -= dt;
        if archer && c.draw == Draw::Idle && (close || c.away_to.is_some()) && c.decide_in <= 0.0 {
            c.decide_in = RECHECK;
            if !close || uniform(w.rand, 0.0, 1.0) >= fallback {
                c.away_to = None;
            } else if c.away_to.is_none() {
                c.away_to = place_away(w, pos, target, FALLBACK_STEP);
                c.repath = 0.0;
                if c.away_to.is_some() {
                    log::debug!("{} backs off from its target", self.ref_id);
                }
            }
        }
        let in_range = match spell {
            Some(s) => s.self_target || (dist < s.range * 0.85 && board.clear_shot),
            None => dist < BOW_RANGE * 0.9 && board.clear_shot,
        };
        let f = Facts {
            in_range,
            falling_back: archer && c.away_to.is_some(),
            shooting: archer && c.draw != Draw::Idle,
            shot_due: archer && c.cooldown <= 0.0,
            throwing: spell.is_some() && c.hand_cast.is_some_and(|h| !h.cast.spell.concentration),
            channelling: spell.is_some() && c.channel > 0.0,
            cast_due: spell.is_some() && c.cooldown <= 0.0,
        };
        let action = select(c.ranged, &f);
        c.ranged = action;
        // Leaving a shot: lower the bow first, a frame to itself. Leaving a
        // channel: stop it.
        if action != Some(Ranged::Shoot)
            && let Some(stop) = self.lower_bow()
        {
            return Some(stop);
        }
        if action != Some(Ranged::Cast) {
            self.stop_channel();
        }
        let run = self.run_speed();
        let to = (target - self.exec.pos).normalize_or_zero();
        match action? {
            Ranged::Approach => {
                self.chase(dt, w, target, run);
                None
            }
            Ranged::FallBack => {
                let away = self.exec.combat.as_ref()?.away_to?;
                self.chase_facing(dt, w, away, run, Some(target));
                None
            }
            Ranged::Wait => {
                // A ward faces the enemy, as it covers the front only; a
                // restorative spell needn't.
                let face = spell.is_none_or(|s| !s.self_target || s.ward);
                if !(archer && self.combat_maneuver(dt, w, target, true)) {
                    self.speed = 0.0;
                    self.state = State::Idle(1.0);
                    if face {
                        self.turn_towards(to, dt);
                    }
                }
                None
            }
            Ranged::Shoot => {
                self.speed = 0.0;
                self.state = State::Idle(1.0);
                let off = self.turn_towards(to, dt).abs();
                if !f.shooting {
                    return (off < 0.5).then(|| self.start_shot(w)).flatten();
                }
                let ev = self.shot_step(dt, w, off);
                // A shot's end: decide again at once.
                if let Some(c) = self.exec.combat.as_mut()
                    && c.draw == Draw::Idle
                {
                    c.decide_in = 0.0;
                }
                ev
            }
            Ranged::Cast => self.cast_step(dt, w, target, spell?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            in_range: true,
            falling_back: false,
            shooting: false,
            shot_due: false,
            throwing: false,
            channelling: false,
            cast_due: false,
        }
    }

    #[test]
    fn a_shot_runs_until_outranked_or_out_of_range() {
        let due = Facts {
            shot_due: true,
            ..facts()
        };
        assert_eq!(select(Some(Ranged::Wait), &due), Some(Ranged::Shoot));
        let drawing = Facts {
            shooting: true,
            ..facts()
        };
        assert_eq!(select(Some(Ranged::Shoot), &drawing), Some(Ranged::Shoot));
        let away = Facts {
            in_range: false,
            ..drawing
        };
        assert_eq!(select(Some(Ranged::Shoot), &away), Some(Ranged::Approach));
        // A heal is cast over a shot under way.
        let heal = Facts {
            cast_due: true,
            ..drawing
        };
        assert_eq!(select(Some(Ranged::Shoot), &heal), Some(Ranged::Cast));
    }

    #[test]
    fn falling_back_comes_before_shooting_and_closing_in() {
        let back = Facts {
            falling_back: true,
            shot_due: true,
            ..facts()
        };
        assert_eq!(select(Some(Ranged::Wait), &back), Some(Ranged::FallBack));
        let far = Facts {
            in_range: false,
            ..back
        };
        assert_eq!(select(None, &far), Some(Ranged::FallBack));
        // A throw goes on out of range.
        let throw = Facts {
            in_range: false,
            throwing: true,
            ..facts()
        };
        assert_eq!(select(Some(Ranged::Cast), &throw), Some(Ranged::Cast));
    }
}
