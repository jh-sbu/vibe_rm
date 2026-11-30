//! `test-mod autotest35`: `plans/combat-ai.md` step 9, whether a side shares
//! what it knows of an enemy, in the cube of 26 test pens ([`Pens::Cube`]:
//! isolated, unlike the 3 × 3 pens whose leak made autotest31's
//! walled-off searcher). autotest31's SharedKnowledge round 2
//! (`research/autotest31.md`) had a Red Y with an ally fighting a Green E go
//! straight to combat, and alone with E search first; but its two cases put
//! Y about 460 and 850 from E, and Y could see and hear E in both. The
//! conformance suite's `shared_knowledge` mirrors that round. The records
//! and loggers are autotest21's ([`autotest21::build_batch`]), renamed
//! `VrmAt35`; Y is `RedFighterLoggedBase`, its combat state changes logged
//! by its own script with whom they are against. The helpers are
//! autotest22's `base.psc`, autotest28's `helpers.psc` and
//! `pens/helpers_list.psc`.
//!
//! - **PensEnter**: the player to the booth.
//! - **SharedKnowledge**, **SharedKnowledgeMore**: Red Y (assistance 0)
//!   placed in each pen, 25 s, six cases in four or five pens each: alone
//!   with E 460 off; alone with E 850 off; Red X fighting E, Y 850 off; X
//!   fighting E made invisible (the vanilla `Invisibility`, cast again at
//!   12 s) and restrained, 850 off; X fighting a neutral D while an
//!   invisible, restrained E stands 600 from Y; an invisible, restrained E
//!   alone with Y, 460 off. Each Y's states with whom and when (from its
//!   placing; the fights start 1 s after, as in autotest31), and at the
//!   end its state, target and distance to E, and X's state and target.
//!
//! | reading | means |
//! | --- | --- |
//! | 0 straight to fighting, 1 searching first | distance made autotest31's difference |
//! | 2 straight to fighting, 1 searching first | an ally's fight did |
//! | 5: never in combat | invisibility hides E from Y: cases 3 and 4 are about knowledge |
//! | 5: Y finds E | invisibility doesn't hide it well enough: 3 and 4 say nothing |
//! | 3: Y comes for E, 4: it doesn't | the side shares what X knows of E (4 has a fight's noise too, E nearer) |
//! | 3 and 4: Y comes for E | the fight's noise leads Y to E, not sharing |
//! | 3 and 4: Y never comes | nothing shared, and the noise isn't enough |
//! | 3: Y fights or searches for X | a sign Y took X's fight as its own (assistance 0 shouldn't) |
//!
//! Run: load a throwaway save (anywhere), wait for the "running"
//! notification and leave the game alone until the "done" box (3 tests,
//! about 1 to 2 minutes). The player is moved to our cell, then to the
//! booth in the middle of the pens, and stays there. Each test is announced
//! and followed by a save. After a crash, load the newest save, open the
//! console at once and `set VrmAt35SkipTest to <n>` to step past test n
//! (see the module doc of `test_mods`). Read with `vrm-tool test-results`.
//!
//! Run in Skyrim SE on 2026-11-30: the readings, and how ours compares, are
//! in `research/autotest35.md`. Case 3 was a fault: X lost its invisible
//! E, so no ally knew E for long.

use anyhow::Result;
use esp::LoadOrder;

use super::TestMod;
use super::autotest21::{self, Batch, Pens};

const SOURCES: &[(&str, &str)] = &[
    ("base", include_str!("autotest22/base.psc")),
    ("helpers", include_str!("autotest28/helpers.psc")),
    ("pen helpers", include_str!("pens/helpers_list.psc")),
    ("shared", include_str!("autotest35/shared.psc")),
];

const AUTOTEST35: Batch = Batch {
    name: "autotest35",
    prefix: "VrmAt35",
    sources: SOURCES,
    probes_on_skill: true,
    cell_location: None,
    checkpoints: true,
    pens: Pens::Cube,
};

pub fn build(lo: &LoadOrder) -> Result<TestMod> {
    autotest21::build_batch(lo, &AUTOTEST35)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tests_run_and_report() {
        autotest21::check_batch(&AUTOTEST35);
    }
}
