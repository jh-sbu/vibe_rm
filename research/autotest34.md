# autotest34 in Skyrim SE (run 2026-11-29)

`test-mod autotest34` (`crates/tools/src/test_mods/autotest34.rs`, built by
a subagent): autotest33's follow-up (`research/autotest33.md`), in the
cube of 26 pens. It asks what holds a disarmed fighter's dagger back
2.73 s, and compares healing spells with potions using casters that cast.
Each actor's logger timed its own events and polled its own graph's
variables (`IsStaggering`, `bEquipOK`, `IsCastingLeft`/`Right`) about every
0.10 s. The same throwaway save as before. All 11 tests reported; nothing
crashed.

*Settled*, *Partial* and *Fault* as in `research/autotest23.md`. Times are
from the action; poll readings are late by up to 0.1 s. Form ids: 80254
the iron dagger, 77495 the iron sword, 256733 `RestoreHealth01`, 77772
`Healing`, 216120 `HealingLeftHand`, 467733 `OakfleshLeftHand`.

What the game's data says (the subagent, with the repo's tools):
- The vanilla disarm effect (`VoiceDisarmEffect01`) is archetype Disarm
  (9), with nothing stagger-like in its record.
- The humanoid graph enters `Stagger_State` on `staggerStart`. It leaves
  on the `staggerStop` each stagger clip raises at its end.
- The clips blend over `staggerMagnitude` 0, 0.25, 0.5, 0.75 and 1. The
  one-handed back ones last 1.23, 1.57, 2.03, 2.47 and 3.13 s.
- The graph keeps `IsStaggering`, `bEquipOK` (default true) and
  `bNoStagger` variables.

## Readings

**Hold** (a level 1 swordsman carrying a dagger, fighting one held by
`SetDontMove`; at its first swing one of ten actions; five or six pens
each):

| action | stagger (`IsStaggering` on, magnitude; `staggerStop`; off) | `bEquipOK` off / on | the sword lost | the next weapon |
| --- | --- | --- | --- | --- |
| our Disarm | 0.42 (1.00); 2.72 to 2.74; 2.99 to 3.00 | 0.44 / 3.01 to 3.02 | 0.26 | the dagger at 3.14 to 3.16 (2.805 to 2.818 after the loss) |
| our stagger, 0.5 | 0.29 to 0.30 (0.50); 2.21 to 2.22 | 0.30 to 0.31 / | kept | |
| our stagger, 0.9 | 0.29 to 0.30 (0.90); 2.98 to 2.99; 3.25 to 3.27 | 0.30 to 0.31 / 3.26 to 3.27 | kept | |
| stagger 0.5 or 0.9, the sword removed at its start (0.31) | on; off at 0.62 to 0.73 | 0.34 / 0.62 to 0.74 | 0.31 | the dagger at 0.76 to 0.83 (0.20 to 0.31 after) |
| stagger 0.5, removed once it ended | 0.30; 2.21 to 2.22 | 0.31 / 2.54 to 2.60 | 2.49 to 2.50 | the dagger 0.19 to 0.34 after |
| stagger 0.9, removed at `staggerStop` | 0.30; 2.99 to 3.00; 3.34 to 3.43 | 0.31 / 3.36 | 3.26 to 3.29 | the dagger 0.25 to 0.40 after |
| our Disarm 0.5 s after a `HitFrame` | 3 pens: none; 2: 0.16 and 0.32 (1.00) | as Disarm | 2 pens, 0.21 and 0.53 | the dagger 2.68 and 2.96 after |
| our Disarm, no dagger carried | 0.15 to 0.42 (1.00); 2.68 to 2.73 | / 2.93 to 3.03 | 0.19 to 0.40 | its sword from the floor, 10.5 to 19.2 s after; two struck unarmed first, 3.8 and 5.1 s after |
| our Disarm, `bNoStagger` set (read back true) | none | | kept | |

*Settled*:
- **A disarm is a full stagger that drops the weapon.** Every disarm that
  took the sword put the fighter in a stagger of magnitude 1.00, starting
  about 0.16 s after the loss. With `bNoStagger` set, the disarm did
  nothing at all, in all five pens: no stagger and no loss. That fits
  CommonLibSSE-NG naming the disarm effect a `StaggerEffect`.
- **A stagger holds equipping back.** `bEquipOK` turns false as a stagger
  starts and true as it ends (about 0.27 s after `staggerStop`). The
  disarmed fighter's dagger came 0.13 to 0.15 s after `bEquipOK` returned.
  The 2.8 s after a disarm is the magnitude-1 stagger's length, about 2.6
  s on `IsStaggering`, with its start and the equip.
- **A stagger's length follows its magnitude.** On `IsStaggering`,
  magnitude 0.5 lasts about 1.9 s and 0.9 about 2.96 s, near the graph's
  2.03 s and 2.47 to 3.13 s clips. Magnitude 1.0 (the disarm's) lasts
  about 2.57 s.
- **A weapon taken during a stagger's first moments cuts it short.** The
  stagger ended 0.3 to 0.4 s after the removal, at 0.5 and 0.9 alike, and
  the dagger followed. The disarm's own stagger starts after its loss, so
  it isn't cut.
- **After a stagger, a lost weapon is replaced in 0.19 to 0.40 s.** That's
  slower than autotest33's 0.064 s, which was taken mid-swing with no
  stagger.
- **Disarm between swings mostly does nothing** (3 of 5; autotest27: 0 of
  8 off a swing). The two it worked on were disarmed and staggered as at a
  swing.
- **Disarmed with nothing else carried**, the fighter staggered as the
  others did, then picked its sword up from the floor 10.5 to 19.2 s after
  (autotest30: 11 to 27 s). Two struck with their fists first.

*Partial*:
- Our 0.5 stagger's end on `IsStaggering` wasn't seen in the five
  stagger-only pens, after `staggerStop` at 2.21. Each attacked again at
  once, perhaps.
- In one pen, the removal at a stagger's start logged the dagger before
  the loss. Event order, perhaps; it's left out of the ranges.

**Restore** (400 health, `HealRate` 0, against one held by
`SetRestrained`, no blows; 30 s):

| from | potions | the level 1 healer, `csHumanMagic`, `Healing` | the Vigilant |
| ---: | --- | --- | --- |
| 0.30 | none | none | Oakflesh at 1.5 |
| 0.25 | none | none | Oakflesh at 4.6 |
| 0.22 | none | heals 21.7 to 23.6 s, to 0.250 | Oakflesh, four times |
| 0.20 | none | heals 2.9 s (a moment), 5.3 to 18.1 s, to 0.506 | Oakflesh at 5.9 |
| 0.18 | none | heals 6.9 to 11.2 s, to 0.279 | Oakflesh at 6.6 |
| 0.16 | bleedout at once; one potion at 0.2 (to 0.222) | bleedout at once; heals 19.9 to 25.8 s, to 0.359 | heals 6.0 to 9.5 s, to 0.237; Oakflesh |
| 0.15 | bleedout at once; potions at 0.3 and 3.2 (to 0.212, 0.308) | bleedout at once; heals 14.3 to 18.8 s, to 0.320 | heals 2.4 to 5.4 s, to 0.200; Oakflesh |

The Vigilant never went into bleedout, not even at 0.15. The level 1
fighters did at 0.16 and at 0.15.

*Settled*:
- Potions follow autotest33's rule. One goes down on the bleedout, and a
  second about 3 s on while health is still low. At 0.16 the first took
  it to 0.222 and the health rose to 0.250 with no second potion, so the
  continue line is between about 0.21 and 0.25.
- Healing spells start higher and stop elsewhere. The healer started at
  0.22 and below; the Vigilant (no bleedout) at 0.16 and below, as in
  autotest28 and 30 (about 0.16 to 0.18).
- The spells' stops vary widely: 0.20 to 0.51, against the potions'
  steady 0.25 to 0.31.
- The starts weren't at once: 2.4 to 21.7 s in, with no blows coming.
- So potions and spells don't share one rule.
- With `csHumanMagic` the level 1 healer casts. autotest33's, with no
  style, didn't: a combat style with magic is what lets an NPC cast.

*Partial*: what sets a spell's start line (0.22 for one caster, 0.16 for
another) and its stop is open. Their spells, levels and magicka differ,
and so do their bleedouts. The Vigilant also cast Oakflesh at every
fraction, which is the Cloak/armor caster, not Restore.

## Compared with ours (2026-11-29)

By reading the code:
- Our disarm doesn't stagger (`src/disarm.rs` sends no `staggerStart`). It
  works whatever `bNoStagger` says, and its rearm waits on `REARM_DELAY`
  (2.8 s), a constant, rather than on the stagger.
- Ours doesn't read `bEquipOK`: a stagger doesn't hold equipping back. Nor
  does a weapon taken during a stagger cut the stagger short.
- Potions, healing spells: as in `research/autotest33.md` (no potions;
  ours heals by its own line, `known_ambiguities/npc-healing.md`).

## What this means for `plans/combat-ai.md`

- Step 5: `REARM_DELAY` goes, with nothing in its place but the
  mechanism. Our Disarm becomes a magnitude-1 stagger that also drops the
  weapon, and does nothing where a stagger can't land (`bNoStagger`).
  Losing a weapon re-checks the inventory at once; the equip waits for
  `bEquipOK`, which the graph clears during a stagger. The 2.8 s then
  comes from the stagger clip's length.
- Step 6a: Restore's own rule, apart from potions'. Its start and stop
  need more readings (by spell, level and magicka).
- Step 7: potions on reaching bleedout, then every 3 s while below a line
  between about 0.21 and 0.25.
