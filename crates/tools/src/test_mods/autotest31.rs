//! `test-mod autotest31`: `plans/combat-ai.md` step 0, the SE readings the
//! combat AI restructure fits its shared timers and scores to, each run in
//! the nine test pens at once ([`super::pens`]). The records and loggers are
//! autotest21's ([`autotest21::build_batch`]), renamed `VrmAt31`; the
//! helpers are autotest22's `base.psc`, autotest28's `helpers.psc` and the
//! pens' `pens/helpers.psc`. The player watches from the booth throughout.
//! Sources and settings behind each probe: `research/combat-ai.md`.
//!
//! - **PensEnter**: the player to the booth.
//! - **RearmAgain** (`known_ambiguities/disarm.md`): disarmed mid-swing,
//!   carrying a dagger; 5 s out of combat, then fighting again against a
//!   free or a held opponent; or fighting on against an opponent held
//!   throughout (autotest23's setup).
//! - **BowBlade**: an archer (`csHumanMissile`) carrying a sword, against a
//!   swordsman closing from about 850 (the pens' diagonal, not the plan's
//!   2000) or starting in reach and then moved far; an archer with no sword
//!   in reach. What it holds, when, at what distance.
//! - **FloorWeapons**: a fighter without its sword, a sword and a dagger
//!   lying 100 and 500 off (either way round), or a dagger in hand and a
//!   sword 300 off.
//! - **Potions**: a fighter with three healing potions hurt to 0.70 down to
//!   0.15, fighting, out of combat, or against a restrained opponent; each
//!   potion with its time and the health before it.
//! - **Retarget**: A fights B nearby; C, held farther off, hits A every 3 s
//!   or never; or B is taken away.
//! - **SharedKnowledge**: Red X fights Green E; does Red Y, walled off in
//!   another pen or idle 500 off, come, and how soon against Y alone with E.
//! - **SwingTiming**: swings, their length and the gaps between them at
//!   Offensive Mult 0.25 and 1 (our styles) and with no style.
//!
//! | reading | means |
//! | --- | --- |
//! | RearmAgain 0-5: armed about 2.8 s after the fight again | one re-equip timer, from combat start |
//! | RearmAgain 6-8: not armed in 30 s | a held opponent keeps it from re-equipping |
//! | BowBlade 0-2: sword at distance d | the bow's minimum range, or the swordsman's reach |
//! | BowBlade 3-5: bow again after "moved" | switching both ways |
//! | FloorWeapons 0-5: nearer or better first | distance against score |
//! | Potions: drinks at or below 0.60 only | `iAICombatRestoreHealthPercentage` is the line |
//! | Potions: a second drink 3 s after the first | `fCombatItemRestoreTimer` paces them |
//! | Retarget 0-2: C after a hit | being hit draws the target |
//! | SharedKnowledge round 1: Y in state 2 or 1 | the side shares what it knows through walls |
//! | SharedKnowledge round 2: 0-2 sooner than 6-8 | an ally's fight speeds detection |
//! | SwingTiming: gaps shorter at Offensive 1 | Offensive Mult paces attacks |
//!
//! Run: load a throwaway save (anywhere), wait for the "running"
//! notification and leave the game alone until the "done" box (8 tests,
//! about 10 to 15 minutes). The player is moved to our cell, then to the
//! booth above the pens, and stays there. Each test is announced and
//! followed by a save. After a crash, load the newest save, open the
//! console at once and `set VrmAt31SkipTest to <n>` to step past test n
//! (see the module doc of `test_mods`). Read with `vrm-tool test-results`.
//!
//! Run in Skyrim SE on 2026-11-28: the readings, and how ours compares, are
//! in `research/autotest31.md`. SwingTiming was a test fault: `IsAttacking`
//! holds across chained swings, so its rises aren't swings.

use anyhow::Result;
use esp::LoadOrder;

use super::TestMod;
use super::autotest21::{self, Batch, Pens};

const SOURCES: &[(&str, &str)] = &[
    ("base", include_str!("autotest22/base.psc")),
    ("helpers", include_str!("autotest28/helpers.psc")),
    ("pen helpers", include_str!("pens/helpers.psc")),
    ("equip", include_str!("autotest31/equip.psc")),
    ("items", include_str!("autotest31/items.psc")),
    ("targets", include_str!("autotest31/targets.psc")),
    ("swing", include_str!("autotest31/swing.psc")),
];

const AUTOTEST31: Batch = Batch {
    name: "autotest31",
    prefix: "VrmAt31",
    sources: SOURCES,
    probes_on_skill: true,
    cell_location: None,
    checkpoints: true,
    pens: Pens::Three,
};

pub fn build(lo: &LoadOrder) -> Result<TestMod> {
    autotest21::build_batch(lo, &AUTOTEST31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tests_run_and_report() {
        autotest21::check_batch(&AUTOTEST31);
    }
}
