# autotest32 in Skyrim SE (run 2026-11-28)

`test-mod autotest32` (`crates/tools/src/test_mods/autotest32.rs`):
autotest31's SwingTiming again, for `plans/combat-ai.md` step 4, timed
from the blows the target took (`OnHit` on its logger) and the attacker's
own attack events (registered by its logger) rather than from
`IsAttacking`. The same throwaway save and plugins as autotest31. Both
tests reported; nothing crashed.

*Settled*, *Partial* and *Fault* as in `research/autotest23.md`. A level
1 swordsman (iron sword) attacked an unarmed level 1 NPC held by
`SetRestrained`, 150 off at the start, for 30 s; times are seconds from
`StartCombat`.

## Readings

**Blows** (start to start; the "pause" is the gap less 1.08 s, the
keen pens' steady gap):

| pen | style | blows | first at | gap mean | least to most | power |
| --- | --- | ---: | ---: | ---: | --- | ---: |
| 0 | Offensive 0.25 | 20 | 3.12 | 1.41 | 1.07 to 2.64 | 0 |
| 1 | Offensive 0.25 | 14 | 4.42 | 1.99 | 1.08 to 4.06 | 0 |
| 2 | Offensive 0.25 | 19 | 3.24 | 1.53 | 1.08 to 3.37 | 2 |
| 3 | Offensive 1 | 27 | 2.31 | 1.08 | 1.06 to 1.11 | 0 |
| 4 | Offensive 1 | 27 | 2.15 | 1.08 | 1.06 to 1.11 | 0 |
| 5 | Offensive 1 | 27 | 2.20 | 1.08 | 1.05 to 1.11 | 0 |
| 6 | no style of its own | 21 | 2.28 | 1.33 | 1.06 to 2.88 | 0 |
| 7 | no style of its own | 18 | 2.61 | 1.61 | 1.06 to 3.46 | 2 |
| 8 | no style of its own | 16 | 3.69 | 1.72 | 1.07 to 3.84 | 0 |

*Settled*: one swing of this attacker, start to start, takes 1.06 to
1.11 s. At Offensive Mult 1 the swings follow one another with no pause
at all (81 blows, every gap within 1.05 to 1.11). At 0.25, and with no
style of its own, many gaps are still that short (1.07 to 1.25), and the
others pause up to about 3 s more. Mean pause: 0.33, 0.91, 0.45 at 0.25;
0.25, 0.53, 0.64 with no style. Power attacks were 4 of 135 blows at 0.25
and with no style, and 0 of 81 at 1. *Partial*: what the pause depends on
beyond Offensive Mult (0.25 and no style can't be told apart here), and
whether it is a chance of chaining or a drawn delay.

**Attack events** (the attacker's, beside the blows):

- `HitFrame`: one per blow in every pen but pen 8 (17 against 16 blows:
  one swing that didn't land), 0.06 to 0.10 s after `weaponSwing`.
- `preHitFrame` comes about 0.09 s before `weaponSwing`. `weaponSwing` and
  `preHitFrame` sometimes come once or twice more than the blows, with a
  gap as short as 0.43 to 0.65 s: a swing begun and not landed.
- `attackStop`: once in each keen pen, at 1.56 to 1.72 s, before the
  first blow, and never during the 27 chained swings. In the other pens
  12 to 21 times, often in pairs 0.17 to 0.19 s apart, and fewer than the
  blows.
- `IsAttacking`: at Offensive 1 it rose once and held for the whole 30 s.
  Elsewhere 4 to 8 stretches of 2.4 to 6.5 s each, several blows each:
  autotest31's reading of it as one swing per rise was the fault.

*Settled*: `attackStop` doesn't end each swing. It comes when the
attacker leaves the attack state, so after a chain of swings, or one
swing with a pause after it. `HitFrame` marks each blow. *Inference*: a
chained swing starts from the attack state before the graph returns to
ready, about 1.08 s after the last one started (this attack's length).
The `attackStop` before the first blow is the draw's end or the like,
not an attack.

## Compared with ours (2026-11-28)

By reading `src/ai/combat.rs`, not by running the batch:

- **Agree**: a swing lasting 1.1 s (`SWING_TIME`), against 1.06 to 1.11
  s here.
- **Differ**:
  - Ours pauses `U(0.3, 1.4)` after every swing (mean 0.85; 1.4 to 2.5 s
    start to start), whatever the style. SE doesn't pause at all at
    Offensive 1, and at 0.25 or no style pauses 0.25 to 0.9 s on average,
    often not at all.
  - Ours power attacks with chance `offensive × 0.6` (at most 0.6): 60%
    at Offensive 1, 15% at 0.25 and with no style (our default 0.25).
    SE: 0% at 1, about 3% at 0.25 and with no style (4 of 135).
  - Ours ends a swing on a timer. SE's graph sends `attackStop` only when
    the attacker leaves the attack state, so step 4's "a swing ends on
    the graph's attack end" has to use `HitFrame` and the attack's length
    for chained swings, and `attackStop` only for the end of a chain.

Where it goes: `plans/combat-ai.md` step 4 (durations from the graph, the
pause fitted again) and step 3a's power attack.
