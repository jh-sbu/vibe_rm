//! Whether to shout (`plans/combat-ai.md` step 3d): a fighter whose
//! blackboard has a shout ready (its voice recovered, a hostile word in
//! range of the target with nothing in the way; `Engine::combat_shout_picks`)
//! uses it, unless fleeing. The engine starts and runs the shout
//! (`update_combat_shouts`).
//!
//! A shout runs alongside the other actions, as it did before this step:
//! no SE reading says whether an NPC moves, swings or casts while it
//! shouts, nor how its shouts are paced beyond the voice's recovery
//! (`plans/combat-ai.md`).

use super::Blackboard;
use crate::ai::ActorRuntime;

impl ActorRuntime {
    /// Shout, if a shout is ready and it isn't fleeing.
    pub(in crate::ai) fn shout_decision(&mut self, board: &Blackboard) {
        let fleeing = self.exec.combat.as_ref().is_none_or(|c| c.fleeing);
        self.shout_wanted = board.shout.clone().filter(|_| !fleeing);
        if let Some(pick) = &self.shout_wanted {
            log::debug!("{} shouts {}", self.ref_id, pick.shout);
        }
    }
}
