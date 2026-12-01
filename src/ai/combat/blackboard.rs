//! The blackboard (`plans/combat-ai.md` step 2): what a fighter's decisions
//! read about its fight, gathered by the engine once a frame for every
//! fighter, in place of the facts the engine used to write onto `Combat`.
//!
//! It is gathered after the frame's guards are decided (`update_guards`),
//! and read by the fighters' steps in the next frame's actor loop, as those
//! facts were. A fighter whose fight has since changed target (or that has
//! no entry) reads the defaults: nothing known yet of its new target.

use std::collections::HashMap;

use esp::FormId;
use glam::Vec3;

use super::Bash;
use crate::ai::archery::CAPSULE_CENTRE;
use crate::engine::{Engine, PLAYER_REF};

/// What one fighter knows of its fight this frame.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Blackboard {
    /// The target these facts are about.
    pub target: FormId,
    /// The target has its guard up.
    pub target_guarding: bool,
    /// Whether it can bash (with a shield or a melee weapon out), and what
    /// with; reach is checked against the distance when it bashes.
    pub bash: Option<Bash>,
    /// A swing is coming at its raised guard that it means to bash back.
    pub counter: bool,
    /// Archers and casters: a clear line to the target's body.
    pub clear_shot: bool,
}

/// Every fighter's blackboard, by actor.
pub(crate) type Blackboards = HashMap<FormId, Blackboard>;

impl Blackboard {
    /// The facts for a fight against `target`: this board if it is about that
    /// target, else the defaults.
    pub(crate) fn about(board: Option<&Blackboard>, target: FormId) -> Blackboard {
        board
            .filter(|b| b.target == target)
            .copied()
            .unwrap_or(Blackboard {
                target,
                ..Default::default()
            })
    }
}

impl Engine {
    /// Gather every fighter's blackboard. `counters`: fighters that mean to
    /// bash back the swing coming at their guard (`update_guards`).
    pub(crate) fn gather_blackboards(&mut self, counters: &[FormId]) {
        let set = self.combat_settings();
        // Who has a guard up, for attackers choosing their blows.
        let guarding: Vec<FormId> = self
            .cells
            .values()
            .flat_map(|rt| &rt.actors)
            .filter(|a| a.guarding())
            .map(|a| a.ref_id)
            .chain(self.player_blocking.then_some(PLAYER_REF))
            .collect();
        let mut boards = Blackboards::new();
        for a in self.cells.values().flat_map(|rt| &rt.actors) {
            let Some(c) = a.exec.combat.as_ref() else {
                continue;
            };
            // A knocked fighter keeps what it knew of its bash.
            let bash = if a.knock.is_none() {
                self.can_bash(a).then_some(Bash {
                    cost: [set.bash_stamina, set.power_bash_stamina],
                    reach: set.bash_reach,
                })
            } else {
                self.combat_boards
                    .get(&a.ref_id)
                    .filter(|b| b.target == c.target)
                    .and_then(|b| b.bash)
            };
            let clear_shot = (a.bow || a.combat_spell.is_some())
                && !a.dead
                && self.clear_shot(a.ref_id, c.target, a.exec.pos + Vec3::Z * 110.0 * a.scale);
            boards.insert(
                a.ref_id,
                Blackboard {
                    target: c.target,
                    target_guarding: guarding.contains(&c.target),
                    bash,
                    counter: counters.contains(&a.ref_id),
                    clear_shot,
                },
            );
        }
        self.combat_boards = boards;
    }

    /// Whether an archer (or caster) whose eye is at `eye` has a clear shot
    /// at its target's body: nothing but the target along the line to it, nor
    /// along the edges of the spread cone (a shot within the spread could clip
    /// what the line just passes).
    fn clear_shot(&self, archer: FormId, target: FormId, eye: Vec3) -> bool {
        let spread = super::gmst_f32(&self.lo, "fBowNPCSpreadAngle", 4.0).to_radians();
        let edge = (spread * 0.5).tan();
        let aim = if target == PLAYER_REF {
            Some(self.player.position + Vec3::Z * 20.0)
        } else {
            self.actor_ref(target)
                .map(|t| t.exec.pos + Vec3::Z * CAPSULE_CENTRE * t.scale)
        };
        aim.is_some_and(|aim| {
            let to = aim - eye;
            let (dir, dist) = (to.normalize_or_zero(), to.length());
            let right = dir.cross(Vec3::Z).normalize_or(Vec3::X);
            let up = right.cross(dir);
            // The edge rays stop a little short: they pass beside the target,
            // into the ground around it.
            [
                (0.0, 0.0, 1.0),
                (edge, 0.0, 0.95),
                (-edge, 0.0, 0.95),
                (0.0, edge, 0.95),
                (0.0, -edge, 0.95),
            ]
            .iter()
            .all(|&(r, u, reach)| {
                let d = (dir + right * r + up * u).normalize();
                match self.physics.raycast_excluding(eye, d, dist * reach, archer) {
                    Some((_, owner)) => owner == Some(target),
                    None => true,
                }
            })
        })
    }
}
