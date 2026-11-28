# autotest31 in Skyrim SE (run 2026-11-28)

`test-mod autotest31` (`crates/tools/src/test_mods/autotest31.rs`):
`plans/combat-ai.md` step 0, the readings the combat AI restructure fits
its timers and scores to, each in the nine test pens at once. A throwaway
save (a level 6 character); Survival Mode's and the Curios plugin were
loaded, Survival Mode off. All 8 tests reported; nothing crashed.

*Settled*, *Partial* and *Fault* as in `research/autotest23.md`. Form id
256733 is the potion `RestoreHealth01`. Times are polled (every 0.05 to
0.25 s), so each is late by up to one poll.

## Readings

**RearmAgain** (a level 1 fighter with a sword and a dagger, disarmed
mid-swing by our Disarm; one cast each, all disarmed):

| pens | setup | holds the dagger |
| --- | --- | --- |
| 0-2 | both stopped fighting at once, 5 s out of combat, then fighting a free opponent | 0.42 to 0.43 s after the fight again |
| 3-5 | the same, the opponent held (`SetDontMove`) when they fight again | 0.47 to 0.56 s after |
| 6-8 | fighting on, the opponent held throughout (autotest23's setup) | 2.73, 2.73, 2.87 s after the disarm |

Out of combat, five of six drew nothing in 5 s; pen 5 drew the dagger
2.81 s after the disarm, the time it takes when fighting on (its
`StopCombat` may not have taken at once).

*Settled*: a held opponent makes no difference: 2.73 to 2.87 s fighting
on, as autotest30's 2.75 to 2.79 s against a free one. autotest23's "not
drawn after 4 s" isn't the hold. A fight that starts with nothing in hand
and a weapon carried has it drawn within about 0.5 s (the draw included),
not after 2.8 s. *Inference*: the weapon in hand is chosen again when a
fight starts and about 2.8 s after it is lost mid-fight, not on a timer
running all the time. The six readings mid-fight fall within 0.14 s of one
another, too close for a periodic check every 2.8 s or more.

**BowBlade** (an archer of `csHumanMissile` with a hunting bow and 60 iron
arrows, against a level 1 swordsman; what it held, with the distance at
each change):

| pens | setup | in hand |
| --- | --- | --- |
| 0-2 | a sword too, from about 850 | the bow 0.03 to 0.63 s into the fight; the sword at 5.7 to 6.7 s, the swordsman 132 to 164 away |
| 3-5 | a sword too, from 100; at 20.4 s the swordsman moved to the far corner and held | the sword throughout; the bow 1.0, 2.0 and 1.0 s after the move |
| 6-8 | a bow only, from 100 | the bow; it backed off to 261 to 273 within 0.6 s |

Out of combat, the archers carrying a sword held the sword (their spawn
loadout). Their arrow counts never changed (0 of 60 used in all nine),
though the bow was in hand for up to 40 s.

*Settled*: an archer with a melee weapon switches both ways: to the sword
once the opponent is within about 130 to 165 (`fCombatDistance` and
`fCombatBashReach` are 141), back to the bow about 1 to 2 s after the
opponent is far. An archer with nothing else backs away from an opponent
in reach (to about 270 within 0.6 s). *Partial*: whether they shot at all
is unread. The arrow counts never dropped, so either NPCs' arrows aren't
used up (nothing in `known_ambiguities/archery-ammunition.md` says so
either way) or they didn't shoot.

**FloorWeapons** (a level 1 fighter whose sword was removed by script,
fighting a swordsman, weapons lying in the pen):

| pens | setup | in hand |
| --- | --- | --- |
| 0-2 | a sword 100 off, a dagger 500 off | the sword at 4.6, 5.2, 4.9 s |
| 3-5 | a dagger 100 off, a sword 500 off | the dagger at 5.8, 6.8, 5.8 s |
| 6-8 | a dagger in hand, a sword 300 off | the dagger throughout: no pickup in 60 s |

The end-of-test "lying" reads were true for weapons already picked up, so
they're unreliable and not used.

*Settled*: the nearer weapon is taken, whichever is better, at 4.6 to
6.8 s into the fight, so faster than autotest30's 11 to 27 s (there the
weapon was knocked away mid-fight, about 160 off). A fighter with a weapon
in hand doesn't go for a better one on the floor. *Partial*: whether the
choice is by distance alone, or by score lowered by distance as the plan
proposes, can't be told from these two setups, because the nearer weapon
won both times.

**Potions** (a level 1 fighter, 400 health, `HealRate` 0, three
`RestoreHealth01`; drinks read from the potion count, with the health
fraction just before):

| pen | setup | drinks |
| --- | --- | --- |
| 0 | fighting, from 0.70 | none (0.428 at the end) |
| 1 | fighting, from 0.55 | none (0.370) |
| 2 | fighting, from 0.50 | none (0.235) |
| 3 | fighting, from 0.40 | 35.0 s at 0.156; 37.7 s at 0.197 |
| 4 | fighting, from 0.30 | 18.2 s at 0.167; 21.4 s at 0.211; 36.4 s at 0.152 |
| 5 | fighting, from 0.15 | at once at 0.150; 2.75 s at 0.244; 21.0 s at 0.164 |
| 6 | out of combat, 0.30 | none |
| 7 | the opponent restrained, 0.30 | none |
| 8 | the opponent restrained, 0.15 | at once at 0.150; 2.75 s at 0.241 |

Three of the first drinks came with a bleedout in the logger (pens 3 and
4, within 0.6 s; pen 5's third). Each drink showed as an `OnSpellCast` of
the potion.

*Settled*: NPCs drink healing potions in a fight, not at 0.30 and above
(pens 0-2 and 7 never did, in 40 s), but at once at 0.15. A second follows
2.7 to 3.2 s after the first if health is still below about 0.25:
`fCombatItemRestoreTimer` (3) fits the spacing. `iAICombatRestoreHealthPercentage`
(60) is not the line. Out of combat, no drinks. *Partial*: the first drink
of pens 3 and 4 came at 0.156 and 0.167, not as health crossed 0.20; the
line may be below 0.20, or there may be a delay, as with the Vigilant's
first heal (`known_ambiguities/npc-healing.md`: heals below about 0.18,
stops near 0.25).

**Retarget** (A fights B, 150 off; C, 500 off and held, in combat with
A; A's target read every 0.25 s for 30 s):

| pens | setup | A's target |
| --- | --- | --- |
| 0-2 | C's fire spell (by script) hits A every 3 s | B throughout |
| 3-5 | C never hits | B throughout |
| 6-8 | C never hits; B taken away at 10.2 s | C at 10.2, 11.2, 11.2 s |

*Settled*: being hit by another enemy doesn't make a fighter switch
target, at least not in 30 s with ten hits from 500 off. A fighter whose
target is gone takes the other enemy within about 1 s, an enemy only by
being in combat with it (C has no faction hostility to A).

**SharedKnowledge** (Red fighters X and Y, Green fighter E: Red is
Green's enemy; Ys' assistance 0):

| round, pen | setup | Y |
| --- | --- | --- |
| 1, 3 | walled off in another pen, X fights E in pen 4 | state 0 for 25 s |
| 1, 5 | the same, on the other side | state 2 (searching), targeting E, at 20.6 s |
| 2, 0-2 | X fights E, Y idle 500 off | state 1, targeting E, at the first read |
| 2, 6-8 | Y and E alone, nobody fighting | state 2 at the first read, then 1 |

*Partial*: in the open, Y found E at once either way, so an ally's fight
didn't make it any sooner. With an ally fighting, Y went straight to
combat (state 1); alone, it searched first (state 2). Through a wall, one
Y of two searched for E after 20.6 s and one never did. That doesn't
settle whether the side shares what it knows.

**SwingTiming** (a level 1 swordsman against an unarmed level 1 NPC held
by `SetRestrained`; `IsAttacking` read every 0.05 s for 30 s):

| pens | style | rises of `IsAttacking` | held up for (mean) | start to start (mean) |
| --- | --- | ---: | ---: | ---: |
| 0-3 | Offensive 0.25 | 5, 10, 8, 6 | 2.2 to 4.6 s | 2.9 to 5.6 s |
| 4-7 | Offensive 1 | 1, 2, 3, 2 | 3.8 s to most of the 30 s | 4.6 to 27.6 s |
| 8 | no style of its own | 9 | 2.8 s | 3.5 s |

*Fault*: `IsAttacking` stays up for 2 to 5 s at a time, and for nearly the
whole 30 s at Offensive 1, far longer than one swing. It looks like it
holds across swings chained one after another. A rise isn't a swing, so
these numbers can't be set against `SWING_TIME` (1.1 s) and the cooldowns.
*Inference*: the keen style attacks more continuously (the flag barely
drops), which is the expected direction. A rerun should count the blows
the target takes (`OnHit` on its logger) and the attacker's attack
animation events: autotest32 did (`research/autotest32.md`).

## Compared with ours (2026-11-28)

By reading the code (`src/disarm.rs`, `src/ai/combat.rs`,
`src/factions.rs`), not by running the batch:

- **Agree**: rearming 2.8 s after a disarm while fighting on
  (`REARM_DELAY`), with a held opponent too; no rearming out of combat; no
  potions out of combat; not switching target when hit by another enemy.
- **Differ**:
  - A fight that starts with nothing in hand: ours drops the rearm when
    combat ends (`rearm_in` cleared) and never wields the dagger when the
    fight starts again (SE: within 0.5 s).
  - An archer carrying a melee weapon never switches (SE: to the sword
    within about 140, back to the bow 1 to 2 s after the opponent is far).
    (Ours backs an archer off from anyone within `FALLBACK_RANGE`, 450, as
    the bow-only archers did.)
  - Weapons on the floor: ours never picks one up (SE: the nearer, 4.6 to
    6.8 s into the fight).
  - Potions: ours drinks none (SE: at about 0.15 to 0.17, a second about
    3 s after while below about 0.25).
  - A lost target: ours ends the fight and looks for enemies by faction
    only (`detect_enemies`), so C, fighting A but not its faction enemy,
    isn't taken (SE: C within about 1 s).
- **Unread**: whether NPCs use up arrows; shared knowledge (ours: `fight_to_join`) and swing timing,
  until a rerun.

Where each goes in `plans/combat-ai.md`: rearming at combat start and
switching are step 5 (the inventory, re-chosen when the fight starts and
on events), floor weapons and potions step 7, the lost target step 8.
