# test-mod pens3d in Skyrim SE (run 2026-11-29)

`test-mod pens3d` (`crates/tools/src/test_mods/pens3d.rs`): pens25's
trial (`research/pens25.md`) in 26 pens in a 3 × 3 × 3 cube, 3,500 apart
every way, the player's booth in the middle slot. pens25 had found 3,500
apart isolates the pens, but its 5 × 5's corners, 9,960 from the player,
didn't fight. Here every pen is 3,500 (the six beside the booth), 4,949
(the twelve edges' middles) or 6,062 (the eight corners) from the player.
The same throwaway save as before. All 6 tests reported; nothing crashed.

*Settled*, *Partial* and *Fault* as in `research/autotest23.md`. Pens are
numbered layer by layer from the bottom, row-major from the south-west,
the booth's slot skipped.

## Readings

**Load and placement**: a frame about 0.033 s, the script's `Wait(0.05)`
0.093 to 0.097 s, idle or with 52 actors fighting. Every pen's actors
were placed in their pen and 3D loaded, in all three layers.

**Swing** (a keen swordsman, Offensive Mult 1, against a restrained
unarmed NPC, 20 s): every pen fought, 17 to 22 blows, the rhythm 1.04 to
1.12 s, `HitFrame`s matching blows (two pens one apart). 15 of 26 had a
longer gap: 1.29 to 1.32 s in seven, 1.84 to 2.17 s in eight. That's in
every layer and at every distance: three of the eight corners, against
12 of the 18 nearer pens.

**Rearm** (a swordsman with a dagger, fighting a held one, our Disarm cast
at its first `weaponSwing`; one cast each, all 26 disarmed): the dagger
2.717 to 2.839 s after the sword's unequip.

| off | pens | the dagger after the loss |
| ---: | ---: | --- |
| 3,500 | 6 | 2.725 to 2.815 |
| 4,949 | 12 | 2.724 to 2.839 |
| 6,062 | 8 | 2.717 to 2.789 |

**Isolation** (a 3D checkerboard: 14 pens of Green fighters fighting, 12
of idle Red watchers, each watcher with fights on four sides, above or
below among them): no watcher left combat state 0 in 30 s.

*Settled*:
- The cube works: all 26 pens are as good as the 3 × 3's, above,
  below and level with the player alike.
- Pens 3,500 apart isolate in height as across.
- Everything out to 6,062 fights, which narrows pens25's cutoff to
  between 7,903 (fought) and 9,960 (didn't).
- The rearm reading is the same in all 26 (2.72 to 2.84 s) as in every
  earlier batch.

*Partial*: the occasional longer swing gaps came again, in 15 of 26 pens,
at any distance and in any layer. That's the same share as pens25's two
runs (13 of 25, 13 of 21). They come neither from distance nor from noise
between pens. Whether it's this batch's setup (many fights at once) or
SE's own behaviour, missing by chance from autotest32's three keen pens, is
for step 0b's controls to tell.

## What this means for batches

- **Use the cube** (`Pens::Cube`, 26 pens): every pen works, all within
  about 6,060 of the player, and isolated.
- Time things with each actor's own logger events, as here, not a
  central script poll.
- Swing probes need known keen setups as controls in the same run.
