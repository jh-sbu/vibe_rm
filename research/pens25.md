# test-mod pens25 in Skyrim SE (run 2026-11-29)

`test-mod pens25` (`crates/tools/src/test_mods/pens25.rs`): a trial of the
5 × 5 test pens before a larger batch uses them. Readings SE gave steadily
in the 3 × 3 pens were repeated in all 25 pens, timed by each actor's own
logger, to compare near pens with far ones (the player in the booth over
pen 12, the corners 4,109 off against the 3 × 3's farthest 2,300). The
same throwaway save as autotest31 and 32. All 6 tests reported; nothing
crashed.

*Settled*, *Partial* and *Fault* as in `research/autotest23.md`. Pens are
row-major from the south-west (row 0 the south row), pen 12 in the
middle.

## Readings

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

## What this means for batches

- **The 5 × 5 pens can be used.** Placement, load and the rearm reading
  are as good as in the 3 × 3, in every pen.
- **Probes sensitive to an occasional dropped swing** (step 0b's swing
  pauses, at Offensive Mult 1 especially) should have controls of their
  own. A known setup (keen, restrained target) in a corner, an edge and
  the middle pen, in the same run, shows how much of a reading's tail
  comes from the batch rather than the style. Corners are best left to
  setups that don't depend on that.
- **Setups with enemies in neighbouring pens** should be shorter than
  about 15 s, or not have the actors be each other's factions' enemies,
  or leave a pen empty between them. That goes for the 3 × 3 as well.
