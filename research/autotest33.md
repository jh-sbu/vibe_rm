# autotest33 in Skyrim SE (run 2026-11-29)

`test-mod autotest33` (`crates/tools/src/test_mods/autotest33.rs`):
`plans/combat-ai.md` step 0b, probes built to tell candidate mechanisms
apart, in the cube of 26 pens (`research/pens3d.md`), timed by each actor's
own logger. The same throwaway save as before. All 7 tests reported;
nothing crashed.

*Settled*, *Partial* and *Fault* as in `research/autotest23.md`. Form ids:
80254 the iron dagger, 77495 the iron sword, 256733 `RestoreHealth01`.

## Readings

**Rearm** (a level 1 swordsman carrying a dagger, fighting one held by
`SetDontMove`; at its first swing, its logger's `weaponSwing`, the sword
was taken one of five ways; times from its logger's events):

| way | pens | the action to the sword's unequip | the unequip to the next weapon's equip | the weapon |
| --- | ---: | --- | --- | --- |
| our Disarm | 6 | 0.22 to 0.23 s | 2.727 to 2.747 s | the dagger |
| `RemoveItem` | 5 | 0.07 to 0.12 | 0.064 to 0.068 | the dagger |
| our stagger (0.5), then `RemoveItem` 0.1 s on | 5 | 0.23 to 0.25 | 0.064 to 0.066 | the dagger |
| `RemoveItem` 0.5 s after a `HitFrame` | 5 | 0.08 | 0.064 to 0.065 | the dagger |
| `UnequipItem` | 5 | 0.08 to 0.09 | 0.21 to 0.97 | the sword again |

*Settled*:
- There's no rearm delay of its own. A fighter that loses its weapon
  mid-fight has its best carried weapon out within about two frames
  (0.064 s), whether at a swing or between swings.
- A weapon unequipped but still carried is taken up again, in 0.2 to
  1.0 s: it is still the best one.
- The 2.73 s comes with the Disarm effect alone, as steady as ever
  (autotest30, 31, pens25, pens3d: 2.72 to 2.87 s).

*Partial*: our stagger at 0.5, cast 0.1 s before the removal, didn't hold
the dagger back. Whether it staggered at all wasn't read, so "the disarm's
stagger is the 2.7 s" is neither confirmed nor ruled out.
*Inference*: whatever the disarm does beyond taking the weapon (its own
stagger, stronger or longer than ours, or a hold on equipping) lasts about
2.7 s.

**Swing** (a level 1 swordsman of our styles against an unarmed level 1
NPC held by `SetRestrained`, 40 s; gaps between blows taken, by the
target's logger, pooled by Offensive Mult; one swing is about 1.08 s, so
the 1.0 to 1.15 s band is a swing chained straight into the next):

| Offensive | pens | blows a pen | <1.0 | 1.0-1.15 | 1.15-1.5 | 1.5-2 | 2-3 | 3-5 | 5+ s | power |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 5 | 7.4 | 0 | 6% | 9% | 16% | 9% | 16% | 44% | 0 of 37 |
| 0.25 | 5 | 25.8 | 2% | 23% | 37% | 19% | 15% | 3% | 1% | 5 of 129 |
| 0.5 | 5 | 33.4 | 1% | 57% | 30% | 9% | 2% | 0 | 0 | 3 of 167 |
| 0.75 | 5 | 35.6 | 0 | 78% | 20% | 1% | 1% | 0 | 0 | 6 of 178 |
| 1 | 6 | 35.8 | 0 | 95% | 4% | 0 | 1% | 0 | 0 | 5 of 215 |

Many of the 1.15 to 1.5 s gaps are 1.20 to 1.26 s (in the first gaps
listed: at 0.25, 0.5 and 0.75 alike). At Offensive 0, the first blow came
at 2.5 to 10.1 s, and gaps reached 14 s.

*Settled*:
- After each swing a fighter either swings again at once or pauses. The
  share that swing again at once tracks Offensive Mult almost one to one:
  about 6%, 23%, 57%, 78% and 95% at 0, 0.25, 0.5, 0.75 and 1.
- The pauses lengthen as Offensive Mult falls: mostly under 0.4 s at
  0.75, up to about 1 s at 0.5, about 2 s at 0.25, and many over 5 s at 0.
- It isn't one delay drawn the same way each time.
- Power attacks are rare and don't rise with Offensive Mult: 2 to 4% of
  blows from 0.25 to 1 (19 of 689), none of 37 at 0. That agrees with
  autotest32 (0 of 81 at 1, 4 of 135 at 0.25).

*Inference*: the keen pens' occasional long gaps (pens25, pens3d) are SE's
own: at 1 a twentieth of the gaps aren't chained, on the same trend as
the other styles. autotest32's 81 gaps without one was chance. The 1.20 to
1.26 s gaps may be the shortest pause there is (back to ready and straight
into a swing), apart from chaining.

**Restore** (a level 1 swordsman, 400 health, `HealRate` 0, against one
held by `SetRestrained`, so no blows; three `RestoreHealth01`, or the
Healing spell and 300 magicka instead; 30 s; two pens of each):

| from | potions | Healing |
| ---: | --- | --- |
| 0.30, 0.25, 0.22, 0.20, 0.18 | none, in 30 s | none |
| 0.15 | bleedout at once; a potion at 0.2 s (to 0.212), another at 3.1 s (to 0.308), then none | bleedout at once; no cast; health rose to 0.219 |

Skyrim.esm sets `fBleedoutDefault` 0.15, `fBleedoutRecover` 0.05,
`fBleedoutRate` 15, `fBleedoutMin` 5.

*Settled*:
- A fighter brought to 0.15 goes into bleedout at once: `fBleedoutDefault`
  is the line.
- Potions aren't drunk above it, down to 0.18, in 30 s.
- At the bleedout, a potion went down at once, and another 2.9 s on while
  health was 0.212, then none at 0.308. With autotest31 (first drinks at
  0.156 and 0.167, two with a bleedout logged; second ones at 0.197 to
  0.244, none above 0.31), the potion rule is: drink on reaching bleedout,
  then again every `fCombatItemRestoreTimer` (3 s) while health is below a
  line between 0.244 and 0.308.
- `iAICombatRestoreHealthPercentage` (60) has no part in it.

*Fault*: the healer never cast anything, at any health, so potions and
spells weren't compared. A level 1 Citizen with no combat style of its own
may not cast its spells. The Vigilant, who heals at about 0.16 to 0.18 and
stops near 0.25, uses a magic combat style. *Partial*: the healer at 0.15
recovered from 0.15 to 0.219 in bleedout without a cast, which the potion
fighter didn't. That's bleedout's own recovery, perhaps (the
`fBleedout*` settings).

## Compared with ours (2026-11-29)

By reading `src/disarm.rs` and `src/ai/combat.rs`, not by running the
batch:

- **Rearm**: ours wields a carried weapon only after a disarm, 2.8 s on
  (`REARM_DELAY`). A weapon removed or unequipped by script mid-fight is
  never replaced (SE: within 0.07 s, or the same one again in under 1 s).
- **Swing**: ours pauses `U(0.3, 1.4)` s after every swing at any
  Offensive Mult (SE: none in 95% at 1, 6% at 0, and longer pauses as it
  falls). Ours power attacks with chance `offensive × 0.6` (SE: 2 to 4%,
  not with Offensive Mult).
- **Restore**: ours drinks no potions (SE: at the bleedout line, then
  every 3 s while below about 0.25 to 0.3).

## What this means for `plans/combat-ai.md`

- Step 5: no inventory timer to fit. Losing the weapon is the event that
  re-checks the inventory, and the equip follows at once. Only the
  disarm's hold (about 2.7 s) needs explaining: probe whether our stagger
  landed, and how long a disarm's and a stagger's recovery last
  (`IsStaggering` timed by the logger, or the graph's stagger events).
- Step 3a: after a swing, chain into the next with a probability close
  to Offensive Mult, else pause for a time that grows as Offensive Mult
  falls; power attacks at a low rate that doesn't come from Offensive
  Mult (the race's attack data chances, perhaps).
- Step 7: potions on reaching bleedout (`fBleedoutDefault`), then every
  `fCombatItemRestoreTimer` while below a line near 0.25 to 0.3. Whether
  healing spells share the rule needs a caster that casts (the Vigilant,
  or our healer with a magic style).
