//! `test-mod pens25`: a trial of the 5 × 5 test pens ([`super::pens`],
//! [`Pens::Five`]) before a larger batch uses them. Run 1 had them 1400
//! apart, as the 3 × 3; idle watchers then searched for the next pen's
//! fight (`research/pens25.md`). Run 2 has them [`super::pens::WIDE_SPACING`]
//! (3500) apart, beyond `fSneakMaxDistance` (2500) from pen to pen, which
//! puts the far pens about 9960 from the player in the booth (run 1:
//! 4100; the 3 × 3's, 2300). 25 setups load the game and its scripts
//! more, so readings SE gave steadily in the 3 × 3 are repeated in every
//! pen and compared across them. The
//! records and loggers are autotest21's ([`autotest21::build_batch`]),
//! renamed `VrmPn25`; the helpers are autotest22's `base.psc`, autotest28's
//! `helpers.psc` and `pens/helpers_list.psc`. The player watches from the
//! booth throughout.
//!
//! Timings are each actor's own logger's (its events, as they come), not
//! the test script's polling: a script's call on an actor can take a
//! frame, so polling 25 actors would lag by most of a second. How long the
//! script's waits take, and the frame time, are read beside them.
//!
//! - **PensEnter**: the player to the booth; the pens' distances, the
//!   frame time and the script's wait with nothing placed.
//! - **Swing**, **SwingMore**: a keen swordsman (Offensive Mult 1) against
//!   a restrained unarmed NPC in each pen for 20 s: placed in its pen, the
//!   blows taken and the attacker's `HitFrame`s (autotest32: 1.06 to 1.11 s
//!   apart). Two pages.
//! - **Rearm**, **RearmMore**: a swordsman with a dagger fighting a held
//!   one, our Disarm cast at its first swing (by its logger, at
//!   `weaponSwing`): the cast, the loss and the dagger's equip (autotest31:
//!   2.73 to 2.87 s). Two pages.
//! - **Isolation**: a checkerboard of Green fighters fighting and idle Red
//!   watchers (Red is Green's enemy): whether a watcher notices the next
//!   pen's fight through the walls.
//!
//! | reading | means |
//! | --- | --- |
//! | the same gaps and rearm times in every pen | the far pens are as good: use 5 × 5 |
//! | far pens' gaps longer, or blows fewer | actors far off are processed less: keep far pens out, or 3 × 3 |
//! | every pen slower, the frame time up | 25 setups load the game: fewer at once |
//! | placed false | a pen's navmesh or placement failed |
//! | watchers in combat or searching | pens don't isolate: setups need empty pens between |
//! | the corners' gaps or rearm times off | ~10,000 from the player is too far: use fewer pens |
//!
//! Run: load a throwaway save (anywhere), wait for the "running"
//! notification and leave the game alone until the "done" box (6 tests,
//! about 3 minutes). The player is moved to our cell, then to the booth
//! above the pens, and stays there. Each test is announced and followed by
//! a save. After a crash, load the newest save, open the console at once
//! and `set VrmPn25SkipTest to <n>` to step past test n (see the module doc
//! of `test_mods`). Read with `vrm-tool test-results`.
//!
//! Run 1 in Skyrim SE on 2026-11-29, 1400 apart: the readings, and what
//! they mean for batches in the pens, are in `research/pens25.md`. Run 2,
//! 3500 apart, on the same day: isolated; the corners didn't fight.

use anyhow::Result;
use esp::LoadOrder;

use super::TestMod;
use super::autotest21::{self, Batch, Pens};

const SOURCES: &[(&str, &str)] = &[
    ("base", include_str!("autotest22/base.psc")),
    ("helpers", include_str!("autotest28/helpers.psc")),
    ("pen helpers", include_str!("pens/helpers_list.psc")),
    ("trial", include_str!("pens25/trial.psc")),
];

const PENS25: Batch = Batch {
    name: "pens25",
    prefix: "VrmPn25",
    sources: SOURCES,
    probes_on_skill: true,
    cell_location: None,
    checkpoints: true,
    pens: Pens::Five,
};

pub fn build(lo: &LoadOrder) -> Result<TestMod> {
    autotest21::build_batch(lo, &PENS25)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tests_run_and_report() {
        autotest21::check_batch(&PENS25);
    }
}
