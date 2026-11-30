# autotest35 in Skyrim SE (run 2026-11-30)

`test-mod autotest35` (`crates/tools/src/test_mods/autotest35.rs`), in the
cube of 26 pens (`research/pens3d.md`: isolated). It asks whether a side
shares what it knows of an enemy (`plans/combat-ai.md` step 9), after
autotest31's SharedKnowledge (`research/autotest31.md`) left it open.
Round 1 of that test was the 3 × 3 pens' leak (`research/pens25.md`).
Round 2 had a Red Y with an ally fighting a Green E go straight to combat,
while a Y alone with E searched first. But that Y stood about 460 from E
in the first case and 850 in the second, and could see and hear E in
both. A throwaway save; all 3 tests reported; nothing crashed.

*Settled*, *Partial* and *Fault* as in `research/autotest23.md`.

Setup: Red Y (`RedFighterLoggedBase`: level 10, a sword, aggression 1,
confidence 3, assistance 0, so it never comes to an ally's aid), Green E
(Red takes Green as an enemy; Green has no regard for Red), Red X, and D, a
level 1 fighter of no faction. Y is placed 1.5 s after the others, at
(-300, -300) from its pen's centre. The fights start 1.375 s after Y's
placing. Y's own script logs each `OnCombatStateChanged` (state, whom,
seconds from its placing) for 25 s. Invisible means the vanilla
`Invisibility` cast by script on E, before Y's placing and again about
12.4 s after it, with E held by `SetRestrained`. The player watched from
the booth, 3500 to 6062 from the pens.

## Readings

| case | pens | Y's first combat state, s from its placing | later | at the end |
| --- | --- | --- | --- | --- |
| alone, E 460 off | 0, 6, 12, 18, 24 | 1 at E: 0.88, 1.47, 1.30, 1.53, 1.56 | 1 at E again 1.5 s on in 3 of 5 | fighting E |
| alone, E 850 off | 1, 7, 13, 19, 25 | 1 at E: 1.09, 1.29, 1.40, 1.27, 1.27 | 1 at E again 3.5 to 3.7 s on in 5 of 5 | fighting E |
| X fights E, Y 850 off | 2, 8, 14, 20 | 1 at E: 0.98, 0.98, 1.39, 0.90 | 1 at E again 2.0 s on in 1 of 4 | fighting E; X fighting E |
| X fights an invisible, restrained E, 850 off | 3, 9, 15, 21 | none in 3; 1 at E at 13.49 in pen 21 | | Y not in combat; X not in combat (4 of 4) |
| X fights D; an invisible, restrained E 600 off | 4, 10, 16, 22 | none in 2; 1 at E at 13.41 (pen 16) and 10.14 (pen 22) | pen 16: 2 and 1 at E by turns to the end | X fighting D (4 of 4) |
| alone, an invisible, restrained E 460 off | 5, 11, 17, 23 | none | | not in combat (4 of 4) |

Pen 0 also logged a state 0 event at 0.07 s, at its placing. Pen 21's
events after 27 s came from the clean-up's `StopCombat`.

*Settled*: neither distance nor an ally's fight changes how Y takes on an
enemy it can see. In all 14 pens Y went straight to fighting E, with no
search first, 0.88 to 1.56 s after its placing. It did so at 460 and at
850, alone or with X fighting E, and in three of four pens before X's
fight began. autotest31's "alone, it searched first" didn't come again
(0 of 10). *Inference*: that round's searching came from the 3 × 3 pens'
leak, as round 1's did: pens 0 to 2 were fighting at the time.

*Settled*: the vanilla `Invisibility` hides a restrained E from a Red 460
off. No Y alone with an invisible E entered combat in 25 s (4 of 4).

*Settled*: `OnCombatStateChanged` can fire again with the same state and
target (1 at E). It did so in 9 of 14 pens where Y could see E: 1.5 s
after the first event at 460, and 3.5 to 3.7 s after at 850. What sends it
isn't known. *Inference*: the gap grows with distance, so it may mark Y
reaching E.

*Partial*: sharing stays unsettled. X didn't keep up its fight with the
invisible E: it was out of combat at the end in 4 pens of 4, so in case 3
no ally knew E for long. Y found an invisible E in 1 pen of 4 in case 3,
and in 2 of 4 in case 4, where the fight nearby wasn't about E and E was
nearer. Those finds came 10.1 to 13.5 s in, and two of the three came 1.0
to 1.1 s after the second cast. *Inference*: the noise of a fight nearby,
or the cast itself, let Y find E. Nothing points to shared knowledge,
which would have made case 3 beat case 4.

*Fault*: an invisible enemy makes the ally lose it, so case 3 doesn't
test what it was meant to. A probe of sharing needs an ally that keeps
fighting an enemy Y can't see, for example with a partition between Y and
the fight in one pen. The second cast may also have shown E.

## Ours

The conformance suite (`src/ai/conformance.rs`, `shared_knowledge`)
mirrors the seen cases and the invisible control over two seeds. Ours
goes straight to fighting E every time, with no search, and never finds
the invisible E. Our first state comes 0.27 s (850 off, and with the
ally) to 2.13 s (alone at 460) after Y's placing, against SE's 0.88 to
1.56 s. So ours is both quicker and slower than SE's. Our detection runs
on its own timer (`DETECT_INTERVAL`).

In the harness, the player stood 800 to 2000 from the fighters. Our
aggressive fighters of a faction outside the law went for the player, as
`hostile_to` has them do. In SE the player was in a closed booth 3500 off
or more. The check makes the player a friend of both factions.

We don't send `OnCombatStateChanged` again for an unchanged state.
