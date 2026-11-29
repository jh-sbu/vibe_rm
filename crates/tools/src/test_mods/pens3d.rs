//! `test-mod pens3d`: a trial of 26 test pens in a 3 × 3 × 3 cube
//! ([`super::pens`], [`Pens::Cube`]), [`super::pens::WIDE_SPACING`] (3500)
//! apart every way, the player's booth in the middle slot. `test-mod
//! pens25` (`research/pens25.md`) found 3500 apart isolates the pens, but
//! its 5 × 5's corners, 9960 from the player, didn't fight. Here every
//! pen is within about 6060 (the cube's corners), inside the 7903 that
//! fought, and pens sit above and below each other, 3500 apart in height.
//! The tests are pens25's: readings SE gave steadily are repeated in every
//! pen and compared across them. The records and loggers are autotest21's
//! ([`autotest21::build_batch`]), renamed `VrmPn3D`; the helpers are
//! autotest22's `base.psc`, autotest28's `helpers.psc` and
//! `pens/helpers_list.psc`. The player watches from the booth throughout.
//!
//! Timings are each actor's own logger's (its events, as they come), not
//! the test script's polling, which lags with every actor it asks about.
//!
//! - **PensEnter**: the player to the booth; the pens' distances, the
//!   frame time and the script's wait with nothing placed.
//! - **Swing**, **SwingMore**: a keen swordsman (Offensive Mult 1) against
//!   a restrained unarmed NPC in each pen for 20 s: placed in its pen, the
//!   blows taken and the attacker's `HitFrame`s (1.05 to 1.11 s apart, with
//!   an occasional longer gap in pens25). Two pages.
//! - **Rearm**, **RearmMore**: a swordsman with a dagger fighting a held
//!   one, our Disarm cast at its first `weaponSwing` by its logger: the
//!   cast, the loss and the dagger's equip (2.72 to 2.87 s in pens25). Two
//!   pages.
//! - **Isolation**: a 3D checkerboard of Green fighters fighting and idle
//!   Red watchers (Red is Green's enemy), each watcher with fights on four
//!   sides, above or below among them.
//!
//! | reading | means |
//! | --- | --- |
//! | the same gaps and rearm times in every pen, every layer | the cube works: 26 pens |
//! | a layer's pens fail or differ | pens above or below the player behave otherwise |
//! | the corners don't fight | about 6000 is too far too: a closer spacing or fewer pens |
//! | placed false | a pen's navmesh or placement failed (a layer's height, say) |
//! | watchers in combat or searching | fights carry between layers: more height between |
//!
//! Run: load a throwaway save (anywhere), wait for the "running"
//! notification and leave the game alone until the "done" box (6 tests,
//! about 3 minutes). The player is moved to our cell, then to the booth in
//! the middle of the pens, and stays there. Each test is announced and
//! followed by a save. After a crash, load the newest save, open the
//! console at once and `set VrmPn3DSkipTest to <n>` to step past test n
//! (see the module doc of `test_mods`). Read with `vrm-tool test-results`.
//!
//! Run in Skyrim SE on 2026-11-29: every pen worked and none heard another
//! (`research/pens3d.md`).

use anyhow::Result;
use esp::LoadOrder;

use super::TestMod;
use super::autotest21::{self, Batch, Pens};

const SOURCES: &[(&str, &str)] = &[
    ("base", include_str!("autotest22/base.psc")),
    ("helpers", include_str!("autotest28/helpers.psc")),
    ("pen helpers", include_str!("pens/helpers_list.psc")),
    ("trial", include_str!("pens3d/trial.psc")),
];

const PENS3D: Batch = Batch {
    name: "pens3d",
    prefix: "VrmPn3D",
    sources: SOURCES,
    probes_on_skill: true,
    cell_location: None,
    checkpoints: true,
    pens: Pens::Cube,
};

pub fn build(lo: &LoadOrder) -> Result<TestMod> {
    autotest21::build_batch(lo, &PENS3D)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tests_run_and_report() {
        autotest21::check_batch(&PENS3D);
    }
}
