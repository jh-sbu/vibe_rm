//! `test-mod autotest32`: autotest31's SwingTiming again, for
//! `plans/combat-ai.md` step 4, in the nine test pens at once
//! ([`super::pens`]). autotest31 took the rises of `IsAttacking` for
//! swings, but the flag holds across swings chained one after another
//! (`research/autotest31.md`). Here a swing is a blow the target takes
//! (`OnHit` on its logger) or one of the attacker's attack events
//! (`weaponSwing`, `preHitFrame`, `HitFrame`, `attackStop`, registered by
//! its logger); `IsAttacking`'s stretches are read beside them. The
//! records and loggers are autotest21's ([`autotest21::build_batch`]),
//! renamed `VrmAt32`; the helpers are autotest22's `base.psc`, autotest28's
//! `helpers.psc` and the pens' `pens/helpers.psc`.
//!
//! - **PensEnter**: the player to the booth.
//! - **SwingTiming**: a level 1 swordsman of our timid style (Offensive
//!   Mult 0.25; pens 0-2), our keen style (1; pens 3-5) or no style of its
//!   own (pens 6-8) attacks an unarmed level 1 NPC held by `SetRestrained`
//!   for 30 s.
//!
//! | reading | means |
//! | --- | --- |
//! | blows' gaps about 1.4 to 2.5 s | ours (`SWING_TIME` 1.1 + U(0.3, 1.4)) fits |
//! | gaps shorter at Offensive 1 than at 0.25 | Offensive Mult paces attacks |
//! | several blows to one `IsAttacking` stretch | chained swings: one decision, several blows |
//! | `attackStop` about as often as blows | each swing ends in the graph |
//! | `attackStop` rarer than blows | chained swings end once |
//! | an event at 0 | the graph doesn't send it, or Papyrus can't register it |
//!
//! Run: load a throwaway save (anywhere), wait for the "running"
//! notification and leave the game alone until the "done" box (2 tests,
//! about 2 minutes). The player is moved to our cell, then to the booth
//! above the pens, and stays there. Each test is announced and followed by
//! a save. After a crash, load the newest save, open the console at once
//! and `set VrmAt32SkipTest to <n>` to step past test n (see the module doc
//! of `test_mods`). Read with `vrm-tool test-results`.
//!
//! Run in Skyrim SE on 2026-11-28: the readings, and how ours compares, are
//! in `research/autotest32.md`.

use anyhow::Result;
use esp::LoadOrder;

use super::TestMod;
use super::autotest21::{self, Batch, Pens};

const SOURCES: &[(&str, &str)] = &[
    ("base", include_str!("autotest22/base.psc")),
    ("helpers", include_str!("autotest28/helpers.psc")),
    ("pen helpers", include_str!("pens/helpers.psc")),
    ("swing", include_str!("autotest32/swing.psc")),
];

const AUTOTEST32: Batch = Batch {
    name: "autotest32",
    prefix: "VrmAt32",
    sources: SOURCES,
    probes_on_skill: true,
    cell_location: None,
    checkpoints: true,
    pens: Pens::Three,
};

pub fn build(lo: &LoadOrder) -> Result<TestMod> {
    autotest21::build_batch(lo, &AUTOTEST32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tests_run_and_report() {
        autotest21::check_batch(&AUTOTEST32);
    }
}
