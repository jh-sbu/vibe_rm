# test-mod pens25 in Skyrim SE (runs 2026-11-29)

`test-mod pens25` (`crates/tools/src/test_mods/pens25.rs`): a trial of the
5 × 5 test pens before a larger batch uses them. Readings SE gave steadily
in the 3 × 3 pens were repeated in all 25 pens, timed by each actor's own
logger, to compare near pens with far ones (the player in the booth over
pen 12, the corners 4,109 off against the 3 × 3's farthest 2,300). The
same throwaway save as autotest31 and 32. Run 1 had the pens 1,400 apart,
as the 3 × 3; run 2, after run 1's isolation reading, 3,500 apart (see
"Run 2"). All 6 tests reported each time; nothing crashed.

*Settled*, *Partial* and *Fault* as in `research/autotest23.md`. Pens are
row-major from the south-west (row 0 the south row), pen 12 in the
middle.

## Run 1: 1,400 apart

**PensEnter**: in the booth, 1,100 above the middle pen; the pens 1,100
to 4,110 off. With nothing placed, a frame about 0.033 s, the script's
`Wait(0.05)` about 0.097 s.

**Load**: with 50 actors fighting (Swing, Rearm), a frame was still about
0.033 s and the script's `Wait(0.05)` 0.093 to 0.094 s. *Settled*: 25
setups at once don't slow the game or its scripts measurably.

**Placement**: every pen's two actors were placed in their pen (within
200 of its centre, 3D loaded), in all 25. *Settled*: the 25 navmeshes and
markers work.

**Rearm** (a level 1 swordsman with a dagger, fighting one held by
`SetDontMove`, disarmed by our Disarm cast at its first `weaponSwing`; one
cast each, all 25 disarmed; times from its logger's events):

| | all 25 pens |
| --- | --- |
| cast to the sword's unequip | 0.16 to 0.25 s |
| the unequip to the dagger's equip | 2.676 to 2.828 s |
| the four corners (4,109 off) | 2.684, 2.747, 2.731, 2.729 |
| the middle pen (1,100 off) | 2.764 |

*Settled*: the same everywhere, near or far, and the same as the 3 × 3
(autotest31's held pens, timed by polling: 2.73 to 2.87 s from the
disarm). Timed from the events, the spread is 0.15 s across 25 pens.

**Swing** (a level 1 swordsman of our keen style, Offensive Mult 1,
against an unarmed level 1 NPC held by `SetRestrained`, 20 s; blows taken,
by the target's logger, and `HitFrame`s, by the attacker's, agreed in
every pen but two, where one `HitFrame` didn't land):

| off | pens | blows | mean gap | longest gap in each |
| ---: | --- | --- | ---: | --- |
| 1,100 | 12 | 20 | 1.11 | 1.32 |
| 1,780 | 7, 11, 13, 17 | 19 to 20 | 1.10 | 1.11, 2.08, 1.10, 1.10 |
| 2,265 | 6, 8, 16, 18 | 18 to 20 | 1.10 | 1.30, 1.10, 1.86, 1.10 |
| 3,008 | 2, 10, 14, 22 | 18 to 21 | 1.09 | 1.09, 1.11, 1.10, 1.30 |
| 3,318 | 1, 3, 5, 9, 15, 19, 21, 23 | 17 to 21 | 1.11 | 1.88, 1.11, 1.31, 1.11, 1.11, 1.31, 1.09, 2.08 |
| 4,109 | 0, 4, 20, 24 | 16 to 20 | 1.17 | 2.08, 2.07, 1.32, 2.08 |

Most gaps were 1.05 to 1.11 s, as autotest32's keen pens (81 blows, none
longer). 13 pens of 25 had at least one longer gap. Some were about 1.3 s
and some about 1.9 to 2.1 s, which looks like one swing dropped. All four
corners had one; three of them about 2.08 s, against four such gaps in
the other 21 pens.

*Partial*: swings in every pen keep the 1.08 s rhythm, but longer gaps
turn up in this batch that autotest32's 3 × 3 didn't show. That's in near
pens as well as far, so it isn't distance alone. The corners may be
somewhat worse (4 of 4 with a long gap, against 9 of 21), but four pens
are too few to say. Whether the long gaps come from 25 fights at once, or
were simply absent by chance from autotest32's 3 pens × 27 blows, is
open.

**Isolation** (a checkerboard: the 13 pens of even number hold a Green
fighter fighting a level 1 swordsman; the 12 of odd number an idle Red
fighter, Red being Green's enemy; each watcher's combat state read every
second for 30 s):

| watcher's pen | off | first state above 0 |
| --- | ---: | --- |
| 1 | 3,318 | 2 (searching) at 27.0 s, a Green 1,116 off |
| 7 | 1,780 | 2 at 23.5 s, 1,256 off |
| 11 | 1,780 | 2 at 21.0 s, 1,330 off |
| 15 | 3,318 | 2 at 16.1 s, 894 off |
| the other 8 | | none in 30 s |

*Settled*: the walls don't fully isolate the pens. A third of the
watchers, near and far alike, began to search for a fight in a
neighbouring pen 16 to 27 s in; none came into combat (state 1). This
agrees with autotest31's SharedKnowledge round 1, where one Red of two,
walled off from a Green's fight, searched after 20.6 s. *Inference*: the
fight is heard through the walls (each searcher had moved towards the
wall, 894 to 1,330 from a Green). It applies to the 3 × 3 pens as much
as to the 5 × 5.

## Run 2: 3,500 apart

The 5 × 5 pens respaced to 3,500 (`pens::WIDE_SPACING`): `fSneakMaxDistance`
(2,500 in Skyrim.esm, where an interior's detection fades to nothing) plus
both pens' navmesh half-widths (440 each) and a margin. The same tests.
The pens are then 1,100 to 9,960 from the player: 3,668 (the four next to
the middle), 5,070, 7,085, 7,903, and 9,960 for the four corners.

**Load and placement**: a frame about 0.033 s, the script's `Wait(0.05)`
0.092 to 0.097 s, idle or with 50 actors fighting; every pen's actors
placed and 3D loaded, the corners too.

**Isolation**: no watcher left combat state 0 in 30 s, in any of the 12
pens. *Settled*: 3,500 apart, the pens isolate: run 1's searching came
from the pens being within `fSneakMaxDistance` of each other.

**The corners**: in all four corner pens (9,960 off) nothing fought. In
Swing, no blow and no `HitFrame` in 20 s; in Rearm, no `weaponSwing` in
40 s, so no disarm was cast, and the sword was still in hand at the end.
They were placed and 3D loaded, like the others. Every other pen fought
normally, out to 7,903 off. *Settled*: in this interior, actors about
10,000 from the player don't attack; within about 7,900 they do as near
ones. Whether they were in combat at all, and what else stops (moving,
packages, events), wasn't read. *Inference*: a processing distance (the
process levels in `known_ambiguities/actor-execution.md`) somewhere
between 7,903 and 9,960.

**Rearm** (the 21 pens that fought; one cast each, all disarmed): the
dagger 2.718 to 2.874 s after the sword's unequip (cast to unequip 0.10 to
0.25 s). The pens 7,903 off: 2.735 to 2.874; the middle pen: 2.768.
*Settled*: as run 1 and the 3 × 3, at any distance that fights.

**Swing** (the 21 pens that fought): 17 to 21 blows each, the rhythm 1.05
to 1.11 s. 13 of the 21 had a longer gap (1.31 to 2.19 s), at every
distance (the middle pen: 2.05), the same share as run 1 (13 of 25).
*Settled*: the longer gaps don't come from distance or from a
neighbouring pen's noise (none was heard this time). *Partial*: they come
with this batch's setup, or are SE's own and missing from autotest32's
three keen pens (78 gaps, none longer) by chance. Step 0b's swing probe
should tell: with keen controls in the same run, a tail shared by all
styles is the batch's.

## What this means for batches

- **Use the 5 × 5 battery 3,500 apart, without its corners**: 21 pens.
  Placement, load, the rearm reading and isolation are as good as or
  better than the 3 × 3's. The corners don't run fights at all.
- **Probes sensitive to an occasional long gap** (step 0b's swing
  pauses, at Offensive Mult 1 especially) should have known keen setups
  as controls in the same run.
- **The 3 × 3 battery (1,400 apart) doesn't isolate**: setups with
  enemies in neighbouring pens there should be shorter than about 15 s, or
  have a pen empty between them.
