//! `test-mod autotest34`: `plans/combat-ai.md` step 0b, autotest33's
//! follow-up (`research/autotest33.md`), in the cube of 26 test pens
//! ([`Pens::Cube`]). Everything is timed by each actor's own logger: its
//! events, and a short poll of its own behaviour graph's variables
//! (`GetAnimationVariableBool`, about every two frames) in its own
//! script. The records and loggers are autotest21's
//! ([`autotest21::build_batch`]), renamed `VrmAt34`; the helpers are
//! autotest22's `base.psc`, autotest28's `helpers.psc` and
//! `pens/helpers_list.psc`. The player watches from the booth in the middle
//! of the cube throughout.
//!
//! What the game's data says (examined with this repo's tools): the vanilla
//! disarm effect (`VoiceDisarmEffect01`) is archetype Disarm (9) with no
//! actor value, no second actor value and nothing stagger-like in its
//! record: hostile, FX persist, the shout's projectile, hit art and impact
//! set, a push image space (`MAGShoutPush01Imod`), and a condition on
//! `HasKeyword ActorTypeGhost`. The stagger effect we copy
//! (`StaggerAttackFFContact`) is archetype Stagger (33). The humanoid graph
//! (`meshes/actors/character`) enters `Stagger_State` on `staggerStart`
//! (`0_master.hkx`) and leaves it on `staggerStop`, which each stagger clip
//! raises at its end (`staggerbehavior.hkx`). The clips blend over
//! `staggerMagnitude` 0, 0.25, 0.5, 0.75 and 1; the one-handed back ones
//! are 1.23, 1.57, 2.03, 2.47 and 3.13 s long. The graphs keep
//! `IsStaggering`, `IsRecoiling`, `IsEquipping` and `bEquipOK` (default
//! true) variables, and `bNoStagger`. No event or variable names a disarm.
//!
//! - **PensEnter**: the player to the booth.
//! - **Hold**, **HoldMore**, **HoldLast**: what holds a disarmed fighter's
//!   dagger back 2.73 s. A swordsman with a dagger carried, fighting one
//!   held by `SetDontMove`, at its first swing: our Disarm (the control);
//!   our stagger (0.5) alone; our stagger, then `RemoveItem` of the sword
//!   once the stagger shows, or once it has ended; our strong stagger (0.9),
//!   then `RemoveItem` once it shows. Five or six pens each.
//! - **Hold2**, **Hold2More**, **Hold2Last**: our strong stagger alone, and
//!   with `RemoveItem` once it has ended; our Disarm between swings (0.5 s
//!   after a `HitFrame`: autotest27 had it take nothing then, so does it
//!   stagger?); our Disarm with no dagger carried (when it swings again,
//!   unarmed); our Disarm with the graph's `bNoStagger` set first.
//! - **Restore**, **RestoreMore**, **RestoreMore2**, **RestoreLast**:
//!   potions, a level 1 healer of the vanilla `csHumanMagic` style, and the
//!   Vigilant (the positive control), side by side at 0.30, 0.25, 0.22,
//!   0.20, 0.18, 0.16 and 0.15 health, 400 health, against a restrained
//!   opponent, 30 s: each cast and bleedout with the health then, and when
//!   casting starts and stops (the Healing spell is a concentration spell).
//!
//! Per hold pen, a timeline in s from the action: `stag+` / `stag-` the
//! graph's `IsStaggering` turning on (with `staggerMagnitude` then) / off,
//! `ok-` / `ok+` `bEquipOK`, `start` / `stop` the `staggerStart` /
//! `staggerStop` events, `recoil...` events, `take` our `RemoveItem` (why:
//! 1 the stagger showed, 2 it ended, 3 none seen in time, 4 at
//! `staggerStop`, 5 at `staggerStart`), `lost` / `armed` the first weapon
//! unequipped / equipped after the action, `swing` / `hitframe` the next
//! swing / `HitFrame` after the loss; then the poll's period.
//!
//! | reading | means |
//! | --- | --- |
//! | Disarm: `stag+` at the loss and `stop`/`stag-` just before `armed` | the disarm's stagger is the hold |
//! | Disarm: no stagger, `ok-` until just before `armed` | a hold of its own, through `bEquipOK` |
//! | Disarm: no stagger, `bEquipOK` steady | a hold kept outside the graph |
//! | Stagger alone: `stag+` then `stop` 2.0 s on (0.5) / 2.9 s on (0.9) | ours staggers, as long as the clip blend |
//! | Stagger alone: no `stag+`, no `stop` | ours doesn't stagger a fighter at a swing (autotest33's 0.064 s says nothing) |
//! | Take at the stagger's start: `armed` waits for `stop` | a stagger holds the equip back |
//! | Take at the stagger's start: `armed` about 0.06 s after `lost` | a stagger doesn't: the disarm holds on its own |
//! | Take at the stagger's end: `armed` about 0.06 s after `lost` | no hold after a stagger |
//! | Disarm between swings: `stag+`, nothing lost | the disarm staggers whether or not it takes |
//! | Disarm, no dagger: `swing` about 2.7 s after `lost` | the hold keeps the fighter from acting at all |
//! | Disarm, no dagger: `swing` soon after `lost` | the hold is on equipping only |
//! | Disarm, `bNoStagger`: no `stag+` and `armed` soon | the stagger was the hold, and the flag blocks it |
//! | Disarm, `bNoStagger`: as the control | the flag isn't read, or the hold isn't the stagger |
//! | Restore: the magic healer casts | a combat style with magic is what lets it cast |
//! | Restore: healer and Vigilant start/stop near the potions' lines | one restore rule for items and spells |
//! | Restore: they start and stop elsewhere | a rule per kind |
//!
//! Run: load a throwaway save (anywhere), wait for the "running"
//! notification and leave the game alone until the "done" box (11 tests,
//! about 3 to 4 minutes). The player is moved to our cell, then to the
//! booth in the middle of the pens, and stays there. Each test is announced
//! and followed by a save. After a crash, load the newest save, open the
//! console at once and `set VrmAt34SkipTest to <n>` to step past test n
//! (see the module doc of `test_mods`). Read with `vrm-tool test-results`.
//!
//! Run in Skyrim SE on 2026-11-29: the readings, and how ours compares, are
//! in `research/autotest34.md`.

use anyhow::Result;
use esp::LoadOrder;

use super::TestMod;
use super::autotest21::{self, Batch, Pens};

const SOURCES: &[(&str, &str)] = &[
    ("base", include_str!("autotest22/base.psc")),
    ("helpers", include_str!("autotest28/helpers.psc")),
    ("pen helpers", include_str!("pens/helpers_list.psc")),
    ("hold", include_str!("autotest34/hold.psc")),
    ("restore", include_str!("autotest34/restore.psc")),
];

const AUTOTEST34: Batch = Batch {
    name: "autotest34",
    prefix: "VrmAt34",
    sources: SOURCES,
    probes_on_skill: true,
    cell_location: None,
    checkpoints: true,
    pens: Pens::Cube,
};

pub fn build(lo: &LoadOrder) -> Result<TestMod> {
    autotest21::build_batch(lo, &AUTOTEST34)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tests_run_and_report() {
        autotest21::check_batch(&AUTOTEST34);
    }
}
