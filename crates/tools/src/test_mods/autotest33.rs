//! `test-mod autotest33`: `plans/combat-ai.md` step 0b, probes that tell
//! candidate mechanisms apart rather than time one more case, in the cube
//! of 26 test pens ([`Pens::Cube`], `research/pens3d.md`). Everything is
//! timed by each actor's own logger. The records and loggers are
//! autotest21's ([`autotest21::build_batch`]), renamed `VrmAt33`; the
//! helpers are autotest22's `base.psc`, autotest28's `helpers.psc` and
//! `pens/helpers_list.psc`. The player watches from the booth in the
//! middle of the cube throughout.
//!
//! - **PensEnter**: the player to the booth.
//! - **Rearm**, **RearmMore**: is the 2.8 s before a disarmed fighter draws
//!   its dagger a delay of its own, or the disarm's stagger and an equip as
//!   soon as it is free? At its first swing the sword is taken five ways:
//!   our Disarm (the control), `UnequipItem`, `RemoveItem`, our stagger then
//!   `RemoveItem`, and `RemoveItem` between swings. Five or six pens each.
//! - **Swing**, **SwingMore**: swing pauses at Offensive Mult 0, 0.25,
//!   0.5, 0.75 and 1, 40 s, the gaps between blows binned by size. A chance
//!   to chain shows as gaps at one swing's length (about 1.08 s) plus a
//!   tail; a delay drawn each time, as gaps spread over a range. The six
//!   keen pens, spread over the cube, are the controls for the occasional
//!   long gap pens25 and pens3d saw.
//! - **Restore**, **RestoreMore**: potions and the Healing spell side by
//!   side, the same fighter otherwise, at 0.30, 0.25, 0.22, 0.20, 0.18 and
//!   0.15 health against a restrained opponent: whether one rule starts and
//!   stops both.
//!
//! | reading | means |
//! | --- | --- |
//! | Rearm: remove and unequip arm about 0.5 s after the loss | no delay of its own: the 2.8 s is the disarm's |
//! | Rearm: stagger+remove about as disarm | the stagger's recovery is the 2.8 s |
//! | Rearm: remove and unequip arm about 2.8 s after | a re-check delay after the loss, whatever took it |
//! | Rearm: between swings sooner than at a swing | the swing's end holds the equip back |
//! | Rearm: unequip re-equips the sword | it chooses from what it carries, the sword still best |
//! | Swing: gaps in 1.0-1.15 and a tail, the tail's share falling with Offensive | a chance to chain, set by Offensive Mult |
//! | Swing: gaps spread over 1.15-3, their mean falling with Offensive | a drawn pause, scaled by Offensive Mult |
//! | Swing: keen pens' long gaps as common as others' tails | the batch's, not the style's |
//! | Restore: potions and spells start and stop at the same health | one restore rule |
//! | Restore: they differ | a rule per kind of item |
//!
//! Run: load a throwaway save (anywhere), wait for the "running"
//! notification and leave the game alone until the "done" box (7 tests,
//! about 3 to 4 minutes). The player is moved to our cell, then to the
//! booth in the middle of the pens, and stays there. Each test is announced
//! and followed by a save. After a crash, load the newest save, open the
//! console at once and `set VrmAt33SkipTest to <n>` to step past test n
//! (see the module doc of `test_mods`). Read with `vrm-tool test-results`.
//!
//! Run in Skyrim SE on 2026-11-29: the readings, and how ours compares, are
//! in `research/autotest33.md`. The healer never cast, so Restore compared
//! nothing (a fault).

use anyhow::Result;
use esp::LoadOrder;

use super::TestMod;
use super::autotest21::{self, Batch, Pens};

const SOURCES: &[(&str, &str)] = &[
    ("base", include_str!("autotest22/base.psc")),
    ("helpers", include_str!("autotest28/helpers.psc")),
    ("pen helpers", include_str!("pens/helpers_list.psc")),
    ("rearm", include_str!("autotest33/rearm.psc")),
    ("swing", include_str!("autotest33/swing.psc")),
    ("restore", include_str!("autotest33/restore.psc")),
];

const AUTOTEST33: Batch = Batch {
    name: "autotest33",
    prefix: "VrmAt33",
    sources: SOURCES,
    probes_on_skill: true,
    cell_location: None,
    checkpoints: true,
    pens: Pens::Cube,
};

pub fn build(lo: &LoadOrder) -> Result<TestMod> {
    autotest21::build_batch(lo, &AUTOTEST33)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tests_run_and_report() {
        autotest21::check_batch(&AUTOTEST33);
    }
}
