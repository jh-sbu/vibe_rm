# Combat fleeing (confidence and threat ratio)

Implemented in `src/ai/threat.rs`, with the flee movement in `src/ai/combat.rs`
(`flee_step`). This page records what the implementation is based on and what
public sources leave open. Everything here comes from public documentation, the
CommonLibSSE headers and the game's data files. The executable has not been
disassembled (the project keeps a clean-room stance).

## What is known

**The model (GECK, Fallout 3 / New Vegas; the same engine family).** Confidence is
not a health threshold. It is compared with a *threat ratio*:

- Combat strength = estimated DPS × current health / (1 − min(armor share, 0.99))
  (GECK *GetThreatRatio*: `EstimatedDPS × Health / (1 − min(fArmorScalingFactor ×
  DamageResist / 100, 0.99))`).
- Threat ratio = my side's strength / the enemies' strength (the *group threat ratio*).
  Above 1, "I will live longer than you".
- A fighter flees when the group threat ratio is below its confidence value.
- Flee checks run every `fCombatThreatRatioUpdateTime` seconds (5 in Skyrim.esm).
- "Actors never decide to flee until they have taken some damage."
- A random confidence modifier between `fCombatConfidenceModifierMin` and `Max` is
  rolled once per fight, not for Foolhardy actors.
- Fallout's flee behaviour: run for a door, cover or open ground. At the flee
  position the actor waits; taking damage, or the target coming within
  `fCombatFleeBoostConfidenceTargetRadius` (512), "boosts confidence" and makes it
  re-evaluate. Otherwise it waits `fCombatFleeWaitTime` (60 s).

**Skyrim-specific evidence that the same model is used.**

- Skyrim.esm sets `fConfidenceCautious` 0.375, `fConfidenceAverage` 0.15,
  `fConfidenceBrave` 0.0375, `fCombatConfidenceModifierMin` −0.25 and `Max` 1.0,
  and `fCombatThreatRatioUpdateTime` 5. These are ratio-sized values, not health
  shares.
- The CK wiki's AI Data Tab describes the confidence levels as "flee unless stronger
  than the threat", "flee if outmatched" and "only if severely outmatched": a strength
  comparison. Cowardly actors "NEVER engage in combat".
- CommonLibSSE `CombatState` has `isFleeing`, `confidenceModifier`, `threatValue`,
  `strengthUpdateTimer`, `threatRatioUpdateTimer` and `fleeDialogueTimer`.
  `CombatGroup::CombatMember` has `threatValue` and `groupStrengthUpdateTimer`, and
  `CombatGroup` counts `fleeCount` / `fightCount`. So Skyrim keeps a per-fight
  confidence modifier, per-actor and per-group-member strengths on their own timers,
  and a threat ratio timer.
- Condition functions `GetThreatRatio` (477) and `IsFleeing` (329) exist in Skyrim.
- Community reports (UESP *Skyrim:Combat* and its talk page): hurt NPCs cry "I yield!"
  or "I submit!" and flee, and rejoin the fight once they have recovered. Fleeing
  enemies are not "active" combatants (killmoves trigger on them as the last enemy).

## What the implementation does

- Strength per actor = (weapon or unarmed base damage / attack interval) × health /
  (1 − armor reduction), refreshed every `fCombatStrengthUpdateTime`. The player's
  uses their weapon (or race unarmed damage), health and armor.
- Contributions to other fighters' group sums are sampled separately every
  `fCombatGroupCombatStrengthUpdateTime`, directly from the same strength estimate
  rather than from the personal cache. The player uses this group timer too.
  Each actor still counts its own personal strength when deciding whether to
  flee. The timer policy and remaining uncertainties are recorded in gap 13.
- Sides: everyone fighting my enemies, or fought by them, is on my side, and the
  other way round. The player is a member while anyone fights them.
- Check timer: first check at a random point within `fCombatThreatRatioUpdateTime`,
  then every interval. Also immediately when a fleeing actor is hurt, or when its
  threat comes within 512 units, when a spell changes its confidence, and every
  frame for a coward not yet fleeing (so the frightened run at once). A check
  falls due in the fighter's own step, which counts its timer down; the engine
  then gathers its side's ratio onto its blackboard, from the strengths last
  sampled, and the step decides in the next frame (`src/ai/combat/action/flee.rs`).
  So no check comes before its strength's first sample in a fight, and none
  while its step doesn't run (knocked down, held by `SetRestrained`, its AI off,
  bleeding out).
- Flee when hurt (cowards: always), and group ratio < `fConfidence<Level>` + modifier.
  The modifier is added, rolled uniformly per fight, and not rolled for Foolhardy
  actors.
- Fleeing: runs to the navmesh place near by furthest from the threat, until
  `fCombatFleeDistanceInterior` / `Exterior` away, then waits facing it. After
  `fFleeIsSafeTimer` seconds there, it leaves the fight. Cornered with the threat
  in reach, it fights. When a check finds the ratio back at or above its threshold,
  it stops fleeing and fights again.
- A `FLEE` dialogue attempt when it starts to flee, then again after intervals
  between `fCombatDialogueFleeMinElapsedTime` and `MaxElapsedTime`. Cowards don't
  draw. Busy dialogue defers an attempt until its channel becomes available.
- `GetThreatRatio` (subject strength / parameter's strength) and `IsFleeing`.

## Observed in Skyrim SE (autotest22)

`research/autotest22.md`, Flee: an Average NPC at 300 health unharmed, and
another at 40% of it, set on a level 20 fighter, didn't flee in 12 s, their
health falling to 72% and 18%, staying within 60 to 240 units in combat.

autotest23 (`research/autotest23.md`, Flee): an Average NPC with 3000 health
set to 18% against a level 20 fighter fought on for 20 s, `IsFleeing` 0. A
Coward the same way read `IsFleeing` 1 while its combat state stayed 1 (a
fleeing actor is still in combat, as ours). The game's settings read there
match ours (`fFleeIsSafeTimer` 30, `fCombatFleeDistanceInterior` 2048 /
`Exterior` 4096, `fCombatConfidenceModifierMin` -0.25 / `Max` 1,
`fCombatStrengthUpdateTime` 1, `fCombatThreatRatioUpdateTime` 5,
`fCombatGroupCombatStrengthUpdateTime` 2,
`fCombatLowFleeingTargetHitPercent` 0.25,
`fCombatDetectionFleeingLostRemoveTime` 30).

Ours agrees with all three (`src/ai/conformance.rs`, `fleeing`, three seeds
each, 2026-12-03): none flees. The level 20 fighter is the probes' record,
without "Auto calc stats", so its health is its race's starting health
plus its offset (0), 50 whatever its level, as ours reads it (a user's
research page, UESP User:Alfwyn/Sandbox2,
[revision 2306352](https://en.uesp.net/w/index.php?oldid=2306352): without
autocalc a stat is the race's starting value plus the offset; with it,
health also gains (level − 1) × (5 + the class's weight)). Against an
Average NPC of 300 health, or 540, its strength is the smaller, and the
ratio stays near or above the highest line the modifier allows (1.15). The
earlier "differs" (an Average fleeing after 5.3 and 10.2 s, and at 18% at
once) was the check's setup, not the rule: it gave the fighter 5000 health
and left the Average at its own 50. A probe that tells the rule apart
would need an Average NPC truly outmatched, unharmed and hurt, against a
fighter with health of its own.

## Unconfirmed

1. **DPS estimate.** How Skyrim estimates DPS is undocumented: which weapon, skill
   and perk scaling, attack speed, power attacks, magic and shouts. We use base
   damage / a fixed 2 s interval (2.6 s for bows). The player is treated the same
   way.
2. **Armor term.** The GECK formula uses `fArmorScalingFactor × DamageResist`. We use
   our own armor reduction share (Skyrim's armor rating formula), which may differ
   from what Skyrim feeds into the strength.
3. **Confidence modifier: added to what, and how.** The GECK calls it a "+/-
   adjustment to their Confidence rating". We add it to the confidence *value*.
   With Skyrim.esm's range (−0.25 to 1.0) an Average actor's threshold can rise from
   0.15 to 1.15, so it may flee merely even fights. Other readings fit the asymmetric
   range just as well: a multiplier (`value × (1 + mod)`), or an offset to the
   confidence *level*. Whether the roll is uniform is also unknown.
4. **Group membership.** Which actors count towards a side is unknown: a radius, line
   of sight, detection, or only the formal `CombatGroup` (shared targets / allied
   factions). We count every loaded fighter linked through targets. We count
   fleeing fighters as zero strength for others but their own full strength for
   themselves; the game's handling is unknown.
5. **Per-actor (personal) check.** Fallout has a "Flee Based On Personal Survival"
   flag (personal health vs. average enemy DPS, both checks must pass). Skyrim's
   combat style has no such flag in `CSTY` `DATA` (dueling, flanking, dual wield).
   Whether Skyrim always, never or sometimes uses a personal check is unknown.
6. **The damage requirement.** "Some damage" is taken as health below maximum. The
   real test may be a recent hit, a minimum amount, or the "last highest damage
   received" a community summary mentions. Cowards are exempted on the CK wiki's
   "never engage" description.
7. **Check timing.** Sources disagree on whether checks come every
   `fCombatThreatRatioUpdateTime` or at random intervals within it. We randomise only
   the first.
8. **Confidence boost.** Fallout boosts confidence when a fleeing actor is hurt or
   approached; the amount is undocumented and Skyrim has no
   `fCombatFleeBoostConfidence*` settings. We only re-check.
9. **Where to flee.** Skyrim's settings suggest the same priorities as Fallout plus
   allies: doors (`fCombatFleeUseDoorChance`, `fCombatFleeDoorDistanceMax`,
   `fCombatFleeInitialDoorRestrictChance`, restrict times), cover
   (`fCombatFleeCoverMinDistance`, `fCombatFleeCoverSearchRadius`), allies
   (`fCombatFleeAllyDistanceMin` / `Max`, `fCombatFleeAllyRadius`), keeping clear of
   the target (`fCombatFleeTargetAvoidRadius`, `fCombatFleeTargetGatherRadius`).
   Their rules aren't documented, so we run to open ground away from the threat.
10. **Ending a flee.** `fFleeIsSafeTimer` is used as "seconds at the flee distance
    before leaving the fight"; the real meaning is undocumented. Which distance
    settings apply to combat fleeing is a guess: `fCombatFleeDistance*`, rather than
    `fFleeDistance*` / `fFleeDoneDistance*`, which Skyrim.esm sets (5000 / 3000) and
    which may belong to the Flee package procedure and Fear effects
    (`Actor::InitiateFlee(fleeFromDist, fleeToDist)`).
    In the game (`test-mod autotest4`) a coward set on by a level 50 brute fled
    at once, unharmed or harmed by 1 (cowards are exempted here too), and
    read combat state 0 eight seconds on, 2400 units away.
11. **Health regeneration in combat.** `fCombatHealthRegenRateMult` is 0, yet players
    report fled NPCs coming back "once they have recovered enough health". The
    mechanism is unclear: regeneration after leaving combat, potions, or the ratio
    shifting as the player is hurt. In the game (`test-mod autotest5`) NPCs
    read `HealRate` 0 and didn't heal at all, in a fight or out of one; here
    NPCs heal only at a `HealRate` given them (by script or an effect), out
    of combat.
12. **Flee dialogue scheduling.** The public
    [CommonLibSSE-NG `CombatState` header](https://github.com/CharmedBaryon/CommonLibSSE-NG/blob/main/include/RE/C/CombatState.h)
    identifies a per-actor `fleeDialogueTimer`, separate from the threat-ratio
    timer. The
    [GECK settings list](https://geckwiki.com/index.php?title=Complete_List_of_GameSettings)
    and a public
    [Skyrim-era settings list](https://pastebin.com/pKz1u9Fg)
    report `fCombatDialogueFleeMinElapsedTime` / `MaxElapsedTime` as 3 / 5 seconds.
    Reading the installed base plugins with `vrm-tool gmst <Data>
    fCombatDialogueFlee` (2026-10-16) found no matching overrides. Skyrim SE
    read 3 / 5 and `fCombatDialogueFleeDistanceMult` 1 (autotest23,
    `research/autotest23.md`, GameSettings), so the defaults hold.

    Those sources establish the timer and settings, but leave its scheduling
    unresolved: when it first expires, the distribution between minimum and
    maximum, whether waits start at line start or completion, whether a failed
    selection consumes a wait, and how interrupted or resumed flees affect it.
    Our explicit policy preserves the immediate entry attempt and rolls a
    uniform interval after each selection attempt, including no eligible INFO.
    The countdown uses simulation `dt`, independently of threat-ratio checks;
    zero `dt` does not advance it. Leaving flee cancels the wait and the next
    entry is immediately eligible; a new combat has a fresh timer. Dead actors
    and actors in bleedout do not attempt flee dialogue.

    An occupied bark, active conversation, scene line, the existing two-second
    bark quiet period, or disabled AI keeps a due attempt pending without
    rolling another interval. Actors participating in a scene also defer their
    attempts. This reuses the incidental-dialogue gate; it is our arbitration
    policy rather than a claim about Skyrim's priority or retry rules. A large
    frame does not queue multiple catch-up lines. The meaning of
    `fCombatDialogueFleeDistanceMult` (distance from whom, and multiplied by what)
    is still unconfirmed; it is not used to invent a range limit.
13. **Group strength timer.** The public
    [CommonLibSSE-NG `CombatGroup` header](https://github.com/CharmedBaryon/CommonLibSSE-NG/blob/main/include/RE/C/CombatGroup.h)
    gives each `CombatMember` a `groupStrengthUpdateTimer` and `threatValue`.
    Its separate
    [`CombatState` header](https://github.com/CharmedBaryon/CommonLibSSE-NG/blob/main/include/RE/C/CombatState.h)
    has `strengthUpdateTimer`, `threatValue` and `threatRatioUpdateTimer`.
    These support separate personal and group-member sampling clocks. They do
    not establish what each sample contains, the timers' initial phases, or
    their ordering with threat-ratio checks. The public
    [Skyrim-era settings list](https://pastebin.com/pKz1u9Fg) reports the 2 s
    group default, also matching the project's earlier observation below. No
    new runtime measurement was made for this change.

    Our policy samples each member immediately on joining, then every configured
    interval of simulation time, even between threat-ratio checks. Both clocks
    independently evaluate the same current strength formula; neither samples
    the other's cache. Group sampling includes a living player while a loaded
    fighter targets them. Loaded actors leave the group cache on death, bleedout,
    combat exit or unloading; a new or switched fight invalidates that actor's
    sample and resets its personal timer. Player departure and other membership
    changes are reconciled on the next threat update. Starting another fight
    after departure samples fresh values. These caches are not persisted.

    Fleeing actors keep their group sampling clock, but their contribution to
    others is masked to zero in the fighter snapshot, as before; they count
    their own personal strength in their own check. Checks within one update
    use the same snapshot even if an earlier check changes an actor's flee state.
    Membership, bleedout exclusion, that zero-strength rule, and the player's
    handling remain implementation choices, not confirmed Skyrim behavior.

    Paused or negative `dt` does not advance an existing group timer. A large
    frame performs one refresh and starts a full interval; there are no catch-up
    samples. A changed setting applies when the current wait ends. Nonpositive
    intervals refresh once per advancing update; nonfinite intervals use the 2 s
    default. Exact engine behavior for these timing cases is unknown.
14. **Forgetting fleeing combatants remains blocked by evidence.** The
    [Ordinator author's Skyrim SE documentation](https://www.nexusmods.com/skyrimspecialedition/mods/1137?tab=docs)
    lists `fCombatDetectionFleeingLostRemoveTime` changing from 30 to 45, and the
    public [Skyrim-era settings list](https://pastebin.com/pKz1u9Fg) lists it as
    30 and `fCombatLowFleeingTargetHitPercent` as 0.25. The
    [Skyrim:Sneak talk archive](https://en.uesp.net/w/index.php?oldid=2224198)
    tabulates the removal timer at 30 beside its siblings
    (`fCombatDetectionLostRemoveTime` 30, `...LostRemoveDistance` 4096,
    `...LostRemoveDistanceTime` 60, `...LostTimeLimit` 10,
    `fCombatDetectionLowPriorityDistance` 2048), without explanation; neither
    setting is in the base plugins. Skyrim SE read
    `fCombatDetectionFleeingLostRemoveTime` and `fCombatDetectionLostRemoveTime`
    30 and `fCombatLowFleeingTargetHitPercent` 0.25 (autotest23,
    `research/autotest23.md`, GameSettings), so Ordinator's 45 is its own
    change. Those establish names and defaults, not a removal algorithm. They do not resolve whether
    "fleeing" in the removal timer refers to the observer, the target, or a
    combat group's state; when the timer starts or resets; how renewed detection
    or hits affect it; or how it combines with the other lost-target timers.

    The hit-percent setting's role is also unconfirmed: its name does not
    establish a damage threshold, hit probability, target-priority multiplier,
    or relationship to forgetting. No behavior was implemented for either
    setting solely from its name. Our current detection/search completion rules
    remain as described in `known_ambiguities/detection.md`. Resolving this needs
    public behavioral documentation or permitted asset evidence; the engine's
    binary data was not examined.

## Values taken from the game's own settings table

These settings are not in Skyrim.esm. The game's values, read in Skyrim SE through
`Game.GetGameSettingFloat` (`test-mod autotest2`, 2026-10-13), match the defaults
used here:

| Setting | Value |
| --- | --- |
| `fConfidenceCowardly` | 1000 (also the GECK's value) |
| `fConfidenceFoolhardy` | 0 (also the GECK's value) |
| `fCombatStrengthUpdateTime` | 1.0 |
| `fCombatGroupCombatStrengthUpdateTime` | 2.0 |
| `fCombatFleeDistanceExterior` / `Interior` | 4096 / 2048 |
| `fFleeIsSafeTimer` | 30 |

The same run read those for choosing where to flee (not used yet, see 9):
`fCombatFleeUseDoorChance` 0.33, `fCombatFleeDoorDistanceMax` 1024,
`fCombatFleeInitialDoorRestrictChance` 0.75, `fCombatFleeCoverMinDistance` 1024,
`fCombatFleeCoverSearchRadius` 3072, `fCombatFleeAllyDistanceMin` 1536,
`fCombatFleeAllyRadius` 64, `fCombatFleeTargetAvoidRadius` 256,
`fCombatFleeTargetGatherRadius` 3072. `fCombatFleeBoostConfidence` and its
`TargetRadius`, `fCombatFleeDistance`, `fCombatFleeWaitTime`, `fFleeDistance` and
`fFleeDoneDistance` read 0, as a setting that doesn't exist does.

## Sources

- GECK: *Confidence*, *GetThreatRatio*, *Combat Flee*, *fCombatThreatRatioUpdateTime*
  (geckwiki.com; summaries via search, as the site blocks direct fetches)
- Fallout Wiki: *Confidence* (fallout.wiki/wiki/Confidence)
- CK wiki: *AI Data Tab*, *FCombatThreatRatioUpdateTime*, *GetThreatRatio* (ck.uesp.net)
- UESP: *Skyrim:Combat*, *Skyrim talk:Combat/Archive 1*, *Skyrim:NPCs*,
  *Skyrim:Fear (effect)*
- CommonLibSSE-NG: `RE/C/CombatState.h`, `RE/C/CombatGroup.h`, `RE/C/CombatController.h`,
  `RE/A/Actor.h` (`InitiateFlee`)
- Skyrim.esm game settings (`vrm-tool gmst`)
