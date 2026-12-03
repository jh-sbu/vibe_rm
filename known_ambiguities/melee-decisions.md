# Melee decisions: when to strike, guard, bash and power attack

Implemented in `src/ai/combat/action.rs` (`plans/combat-ai.md` steps 3a
and 3b).

## Sources

No public source gives Skyrim SE's rule for when an NPC in reach swings,
or how often it bashes or power attacks. The combat style's `CSGD`
Offensive Mult and `CSME` bash multiplier are named (xEdit's
`wbDefinitionsTES5.pas`; UESP's CSTY page) without a use. The race's
attack data (`ATKD`) gives each attack a chance: a Nord's `attackStart`
1.0, its directional power attacks 0.1 to 0.5 (`attackPowerStartInPlace`
0.2), the magic-and-combat ones (`_MC_`) 1.0, bashes 0.5 and 0.33. Picking
from those alone would make about one blow in six a power attack.

Readings, Skyrim SE, a level 1 swordsman of our styles (`CSME` bash
multiplier 1) against an unarmed NPC held by `SetRestrained`
(`research/autotest33.md`, `research/autotest32.md`):

- Gaps between blows by the attacker's Offensive Mult (0, 0.25, 0.5,
  0.75, 1): chained straight into the next swing (1.0 to 1.15 s, one
  swing's length) 6%, 23%, 57%, 78%, 95%. The rest pause longer as
  Offensive Mult falls: mostly under 0.4 s at 0.75, about 2 s at 0.25,
  44% over 5 s at 0. 7.4 blows in 40 s at 0, about 36 at 0.75 and 1.
- Gaps shorter than a swing (under 1.0 s): 0, 2%, 1%, 0, 0.
- Power attacks: 19 of 689 blows (2.8%) at 0.25 to 1, not rising with
  Offensive Mult; 0 of 37 at 0; 0 of 81 at 1 in autotest32.

## Chosen

- A fighter decides whether to strike at decision points: 0.18 s
  (`RECHECK`) after a strike's end, and every 0.18 s while it waits in
  reach. A strike ends when its graph opens the attack's chain window
  (step 4; `combat-movement.md` has the rule): 0.9 s into a one-handed
  basic attack at speed 1, so a chained swing comes 1.08 s after the last
  (SE: 1.06 to 1.11), and the first pause 1.26 s (SE: many of its 1.15 to
  1.5 s gaps were 1.20 to 1.26 s, autotest33). At each it strikes
  with chance Offensive Mult, kept within 0.05 to 0.95 (an Offensive Mult
  of 0 still fights; SE's keen fighters paused a twentieth of the time).
- So the chained share is the chance, and a pause is a whole number of
  re-checks, geometric in it. Binned as SE's (chained; 1.15 to 1.5 s; 1.5
  to 2; 2 to 3; 3 to 5; over 5), against a 1.1 s swing (before step 4;
  now 1.08 s, the window's 0.9 s plus a re-check), with SE's in
  brackets:
  - 0: 5 (6), 9 (9), 8 (16), 20 (9), 25 (16), 32 (44).
  - 0.25: 25 (23), 33 (37), 18 (19), 20 (15), 4 (3), 0 (1).
  - 0.5: 50 (57), 38 (30), 9 (9), 3 (2).
  - 0.75: 75 (78), 23 (20), 1 (1), 0 (1).
  - 1: 95 (95), 5 (4).
  One interval and the data's Offensive Mult fit all five; the interval
  wasn't fitted to any one of them. At 30 frames a second the re-check
  falls on the sixth frame (0.2 s).
- A strike is a bash with chance bash multiplier × 0.6 against a raised
  guard (tuned by eye, unread in SE) and × 0.02 otherwise, else an attack.
  0.02 is the most SE's gaps shorter than a swing allow at bash
  multiplier 1, taking each as a bash; it may be less.
- Power attacks: 3% of attacks (`POWER_ATTACK_CHANCE`), times the style's
  `CSME` power attack blocking multiplier against a raised guard; which
  one by the race's attack chances. Not from Offensive Mult.
- The `_MC_` attacks are kept for a fighter with a spell in its other
  hand: with a weapon or an empty hand there, the graph doesn't take them,
  and a power attack picked from them fell back to a basic one.
- Guards (step 3b; the rules `update_guards` had, moved into the
  fighter's step unchanged, with no SE reading of NPC blocking at all):
  - A fighter that can block (humanoid, not bleeding out, no bow, not a
    weapon in each hand; a shield, or a melee weapon out) has a block
    chance of `CSGD` Defensive Mult × 2, at most 0.9, times
    `fCombatBlockChanceWeaponMult` (Skyrim.esm) without a shield.
  - Against each swing or cast started at it from within 1 radian of
    ahead, guard down and not striking: it raises its guard with that
    chance, for 0.99 to 1.49 s.
  - Waiting in reach (within 1.5 × its reach, facing within 0.6 rad): it
    raises it at block chance × 0.6 a second, for 0.8 to 1.6 s.
  - A swing (not a bash) started at its raised guard, if it can bash: it
    bashes back with chance its `CSME` bash attack multiplier (bash power
    attack multiplier against a power attack).
  - Guarding outranks closing in and waiting; a counter-bash outranks
    the guard.

## Uncertain

- Whether SE's decision is a chance per re-check, or a delay drawn alike.
  At Offensive Mult 0 the fit has too few 1.5 to 2 s gaps and too many
  2 to 3 s ones.
- What the 3% comes from (the race's chances scaled by something, the
  `CSME` special attack multiplier, the target's state: the power attack
  staggered multiplier suggests a staggered target draws more). Only
  blows at an unarmed, held target were read.
- The bash rates, and whether SE's short gaps were bashes at all.
- Every guard rule above: how often SE's NPCs block, for how long, how
  that follows Defensive Mult and a shield, and how often they bash back
  (a probe is queued in `plans/ROADMAP.md`).
- Whether SE's re-check clock starts at the chain window's opening, as
  ours does. A clock running all along would spread chained gaps over
  0.9 to 1.08 s; SE's spread over 0.06 s.
