# Disarm

Implemented in `src/disarm.rs` (effect archetype 9, `VoiceDisarmEffect01` to
`03` of the Disarm shout, the draugr's too). Sources:
[UESP's Skyrim:Disarm](https://en.uesp.net/w/index.php?oldid=3246655)
(revision 3246655), [Skyrim:Statistics](https://en.uesp.net/w/index.php?oldid=3569833)
(revision 3569833: "Weapons Disarmed", "the number of NPCs you have
successfully disarmed"), CommonLibSSE's `EffectArchetypes` (kDisarm = 9), and
xEdit's `WEAP` `DNAM` definition (flags2 0x2000 "Bound Weapon", checked on
`BoundSword`'s weapon).

## What the sources say, and is implemented

- The weapon is pulled out of the target's hand; bows, crossbows and staves
  too; bound weapons are not affected; the left-hand weapon of a dual-wielder
  is "placed in the inventory instead of being dropped"; a target that
  sheathed in time (the effect finds no weapon in hand) keeps its weapons.
- The magnitude (12 / 20 / 30 in the three words' spells) is the highest
  level it reaches: "Disarms enemies up to level 12", and "Draugr stop using
  this shout after you reach level 31, as you are immune to it". It uses the
  same level cap as calm, fear and frenzy.
- The player is disarmed the same way (the drawn weapon is dropped); the
  player's count goes up for each actor they disarm.

## Skyrim SE readings (autotest23, autotest24)

`research/autotest23.md` and `research/autotest24.md`, Disarm. Our
target-actor copy of the effect, cast by script from the player at NPCs
fighting a held target:

- A disarm sends `OnHit` with the unequip, and the weapon lands about 160
  units off at hand height (dz 67.5 above the feet). Each cast that left the
  weapon sent only `OnMagicEffectApply`. Ours sends `OnHit` with each
  disarm and none otherwise (`Engine::disarm`).
- Every disarm was within the cap (levels 1 and 10 at magnitude 12, 10 at
  30), but some casts within it left the weapon (levels 1 and 10).
  autotest27 (`research/autotest27.md`) found why: at level 1 and magnitude
  12, NPCs caught mid-swing (`IsAttacking`) were disarmed 4 times of 4;
  NPCs in combat between swings, and NPCs alerted with the weapon drawn out
  of combat, 0 of 8. Ours takes the weapon only from a target that is
  attacking (`Engine::is_attacking`, as the `IsAttacking` condition reads).
  CommonLibSSE-NG declaring `DisarmEffect` a `StaggerEffect` fits. The cap
  stays as UESP has it: autotest28 (`research/autotest28.md`, DisarmCap)
  cast it at level 15 fighters mid-swing, which kept their swords at
  magnitude 12 (0 of 3) and lost them at 30 (3 of 3). Ours agrees.
- A disarmed level 1 NPC carrying a dagger fought on with nothing in hand
  for at least 4 s (autotest23). autotest30 (`research/autotest30.md`,
  DisarmDagger) timed it: fighting on, it drew a carried dagger 2.75 to
  2.79 s after the disarm; with none, it picked its sword up from the
  floor 11 to 27 s after; its opponent taken away (out of combat), it did
  neither in 60 s. Ours wields the best weapon it still carries
  `REARM_DELAY` (2.8 s) after, only while still fighting
  (`Engine::update_rearming`); picking a weapon up from the floor isn't
  done. `REARM_DELAY` is a stopgap: a constant fitted to this one reading,
  because our combat AI has no step where a fighter reconsiders its
  equipment. `plans/combat-ai.md` replaces it with a general re-equip
  check (step 5) and adds floor pickups (step 7). autotest31
  (`research/autotest31.md`, RearmAgain and FloorWeapons) found more:
  - Against an opponent held throughout, as in autotest23, the dagger was
    drawn 2.73 to 2.87 s after the disarm, so the hold makes no difference.
    Why autotest23's NPC hadn't drawn after 4 s is still open.
  - Disarmed, out of combat for 5 s, then fighting again: the dagger was
    in hand 0.42 to 0.56 s after the fight started. Ours drops the pending
    rearm when the fight ends and doesn't wield anything when it starts
    again: it differs (`plans/combat-ai.md` step 5).
  - With nothing carried and weapons on the floor from the start, the
    nearer one was taken 4.6 to 6.8 s into the fight; with a dagger in
    hand, a sword 300 off was left alone.
  - autotest33 (`research/autotest33.md`, Rearm): there's no rearm delay
    of its own. The sword taken by script at a swing, between swings, or
    after our stagger, the dagger was out 0.064 to 0.068 s after the
    loss. Unequipped but still carried, the sword itself was taken up
    again in 0.21 to 0.97 s. Only the Disarm effect gives the 2.73 s
    (2.727 to 2.747 again). `REARM_DELAY` stands for whatever the disarm
    holds back (its stagger or something else, unread). Ours replaces
    neither a script removal nor an unequip.
  - autotest34 (`research/autotest34.md`, Hold) found what it holds back
    with: the disarm is a stagger at magnitude 1.00 that drops the weapon.
    Every disarm that took the sword staggered the fighter about 0.16 s
    after the loss. With the graph's `bNoStagger` set, the disarm did
    nothing at all. The stagger clears the graph's `bEquipOK` until it
    ends, and the dagger came 0.13 to 0.15 s after `bEquipOK` returned.
    So the 2.8 s is the magnitude-1 stagger's length. Ours doesn't stagger
    on a disarm and waits on `REARM_DELAY` instead; `plans/combat-ai.md`
    step 5 replaces it with the mechanism.
- The shout's own spell (`VoiceDisarm1`) cast by script from 150 units did
  nothing at all.

## Unconfirmed choices

- **Where the weapon lands.** `Engine::drop_item`: in front of the owner, falling
  from chest height. The game probably throws it away from the caster; the
  force isn't documented.
- **Weapons that can't be dropped** (the `DNAM` "Can't Drop" flag) are taken out
  of the hand and stay in the inventory; UESP doesn't say.
- **Two-handed weapons and bows** are dropped as the right hand's weapon.
- **"Drawn" and attacking as the test.** UESP's note about sheathing just as
  the draugr stand up says the shout then does nothing; we test the
  weapon-drawn and attacking state when the effect lands, ignoring the
  half-second windup.
- **The player** is held to the same rule (disarmed only mid-swing, by our
  `player_swing`). Only NPCs were read in SE.
- **The player with no body graph** (console-only runs) never counts as having
  a weapon drawn, so is not disarmed.
- **What follows.** A disarmed NPC still fighting wields the best weapon it
  still carries after `REARM_DELAY` (2.8 s), else fights with its fists. The
  delay is a stopgap fitted to autotest30 alone, until `plans/combat-ai.md`
  step 5 makes it follow from a general re-equip check.
- No hit reaction (the target is not staggered) and no sound or art.
