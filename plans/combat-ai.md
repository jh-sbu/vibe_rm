# Plan: restructure combat AI around evaluated options

**Status: revised 2026-11-29; steps 2 and 3a done 2026-12-01, 3b
2026-12-02, 3c, 3d and 4 2026-12-03.** Step 0 done (`research/combat-ai.md`;
autotest31 and 32 run in SE: `research/autotest31.md`,
`research/autotest32.md`). Step 1's harness done
(`src/ai/fight_harness.rs`). Step 0b's batch run (autotest33,
`research/autotest33.md`): no rearm delay, only the disarm's hold; the
chance to chain a swing tracks Offensive Mult; potions start at the
bleedout line. Step 1b under way (2026-11-29:
`src/ai/conformance.rs`, records from `src/ai/fight_setup.rs`): 33 checks
in 14 tests, 10 agreeing today, 23 marked failing with the step meant to
fix each. autotest34 (run) found what the disarm holds with: a
magnitude-1 stagger. The first draft made steps 2 and 3 pure
refactors held to byte-identical harness traces; that was dropped, see
"What counts as a regression".

Today's combat AI chooses what to do through a fixed list of checks, run
every frame, with timers tuned by hand. It has no step where a fighter weighs
its options, so every timing the SE batches measure ends up as a constant of
its own. `REARM_DELAY` (2.8 s, `src/disarm.rs`, autotest30) is the latest
example. This plan replaces that layer with one where fighters score what
they could do and use, re-check on general timers, and act through their
animation graphs. Timings should then come from a few shared parameters and
the animations, not one constant per reading.

The point is the mechanism, not the numbers. A reading such as "armed
again 2.8 s after a disarm" is what SE's decision-making produced in one
situation; it is not a rule to copy. The work here is to find decision
rules that, run in our engine, produce the readings, and to prefer the
rules that explain several readings at once. A number fitted to one
reading is a failure of that, even when it makes the reading agree.

## Where things stand

- **Data, kept as is.** `CombatStats::of` (`src/ai/combat.rs`) reads the
  race's attack data (`ATKR`/`ATKD`), the combat style (`CSTY`: `CSGD`,
  `CSME`, `CSCR`, `CSLR`, `DATA` flags) and `AIDT`. `CombatSettings` reads
  the game settings for armour, blocking, stamina, bashing and sneak attacks.
  Blows are resolved by `resolve_swings` / `land_blow`.
- **Per-fight state.** `Combat` (`combat.rs:806`) is one fight against one
  fixed `target`, with about 40 fields of timers and flags (`cooldown`,
  `swing`, `guard`, `maneuver`, `ward_keep`, `threat_check`, `unseen`, ...).
  There's no explicit state: what the fighter is doing is whichever timers
  are still running. `SavedFight` (`FGHT`, `src/save/fights.rs`) keeps a few
  of them.
- **The decision cascade.** `ActorRuntime::combat_step` (`combat.rs:1402`)
  checks, in order: fleeing, swimming, drawing, mid-swing, guard and
  counter-bash, self-target spell, bow (`archer_step`), offensive spell
  (`caster_step`), out of reach (chase), cooldown (maneuver), facing, bash
  roll, attack pick. Swings last `SWING_TIME` (1.1 s); cooldowns are
  `SWING_TIME + U(0.3, 1.4)` (+`U(0.5, 1.0)` for power attacks).
- **Decisions in separate passes, at different rates** (`update_actors`,
  `src/ai/mod.rs:4041`):
  - `update_combat_spells` (`src/casting.rs:1019`): every frame, heal >
    ward > staff/offensive, each the most expensive affordable.
  - `update_weapon_readiness`, `update_rearming`: before the actor loop.
  - `update_guards` (who blocks), `update_combat_shouts`, `update_threat`
    (flee, every `fCombatThreatRatioUpdateTime`), `detect_enemies` (every
    1 s): after it.
- **How a fighter fights comes from cached flags** on `ActorRuntime` (`bow`,
  `combat_spell`, `hands`, `weapon_reach`), set from the inventory by `wield`,
  `redress` and the torch code. Weapons are chosen once, at spawn
  (`equip_weapons`, `src/world/inventory.rs:1066`). After that, only gifts
  (`take_up_if_better`) and the disarm stopgap call `best_weapon`.
- **Not possible today:** switching between bow and blade, drinking potions,
  using scrolls, picking a weapon up, changing target, sharing what one
  member of a side knows with the others.
- About 57 constants across `combat.rs`, `archery.rs`, `casters.rs` and
  `threat.rs`, several marked "tuned by eye" or "no source".

## The target structure

The structure follows the names and layouts in `refs/CommonLibSSE-NG`
(`CombatController.h`, `CombatInventory.h`, `CombatGroup.h`,
`CombatState.h`, the `CombatInventoryItem*` and `CombatMagicCaster*`
headers). They give the shape only. What each part decides is ours, from
the game's data and SE readings.

1. **`CombatGroup`**: one per side. For each enemy: how well it's detected,
   last known location and time, search location, attacker count. For each
   member: a threat value refreshed on a group timer.
2. **`CombatController`**: one per fighter, replacing `Combat`. Owns the
   target selector, inventory, blackboard, behaviour layer and aim.
3. **Target selection**: candidates scored on a timer.
4. **`CombatInventory`**: everything the fighter could use (carried weapons,
   weapons lying nearby, spells, staves, scrolls, potions, shouts), each with
   a score and min/optimal/max range, re-checked on its own timer and on
   events. Its output is the loadout it wants; actions put it in hand.
5. **Magic casters**, one per kind of effect (Offensive, Restore, Ward,
   Summon, Cloak, Paralyze, Disarm, Stagger, Invisibility, Reanimate,
   BoundItem, Light, Script, TargetEffect), each deciding when its spell is
   worth casting.
6. **Behaviour layer**: actions with conditions and scores (approach, melee,
   power attack, bash, block, counter-bash, shoot, cast, the combat style's
   maneuvers, flee, search, pick up, equip, use item, shout). A selector runs
   one at a time and keeps it until it ends or something more urgent comes
   up. A running action talks to the graph, and ends on the graph's events.
7. **Blackboard**: the facts all actions read, gathered once a frame.
8. **Aim and combat areas**: aiming ahead of moving targets; where a fighter
   may go.

What the data already gives the inventory and behaviour layer (xEdit's
`wbDefinitionsTES5.pas`, `CSTY`): `CSGD` "Equipment Score Mult" for Melee,
Magic, Ranged, Shout, Unarmed and Staff; "Group Offensive Mult"; "Avoid
Threat Chance"; the `CSME` melee multipliers including "Special Attack
Mult"; `CSCR` close range (circle, fallback, flank distance, stalk time);
`CSLR` long range (strafe); `CSFL` flight; flags Dueling, Flanking, Allow
Dual Wielding. Settings in `Skyrim.esm` that name the same ideas:
`fCombatAbsoluteMaxRangeMult`, `fCombatCurrentWeaponAbsoluteMaxRangeMult`,
`fCombatItemRestoreTimer`, `fCombatThreatRatioUpdateTime`. No public source
found says how they are used; step 0 records their values and step 5 tests
them as candidates.

## Ground rules

- Public sources only, as `AGENTS.md` says. CommonLibSSE-NG gives names and
  layouts, never rules, timings or scoring: the plan must not claim that it
  does. SE's combat behaviour tree is engine code, not data, so its shape is
  our design, fitted to readings.
- **The readings must keep agreeing.** Every `known_ambiguities/` note that
  says ours agrees with SE stays true at each step, in particular
  `combat-movement.md`, `combat-fleeing.md`, `combat-assistance.md`,
  `combat-state.md`, `combat-conditions.md`, `npc-healing.md`, `wards.md`,
  `power-bash.md`, `disarm.md`, `staffs.md`, `archery-ammunition.md`,
  `shouts.md`, `followers.md`, `critical-hits.md`. A step that changes one
  on purpose says so and updates the note.
- **Fewer, shared parameters.** A new timer or weight must explain more than
  one reading, or be read from the data. A constant that fits only one
  reading is a sign the structure is wrong: record it in
  `known_ambiguities/` as a stopgap, as `REARM_DELAY` is now.
- **What counts as a regression** (replaces the first draft's "steps 1
  to 3 are refactors with identical traces"): the reference is Skyrim
  SE's readings, not our current behaviour, which they show is wrong in
  several places. A step must not make a conformance check (step 1b)
  that passed fail, and should make the checks it targets pass. It is
  free to change the order of decisions, random draws and frame-exact
  timing. The fight harness's trace snapshots are a diagnostic: a diff
  shows what moved, and is re-blessed with the step's commit, saying why.
  They never gate a step.
- **Mechanisms before fits.** When a reading could come from more than one
  rule (a delay of its own, an animation's length, a re-check on an event,
  a chance per decision), an SE probe that tells them apart comes before
  the implementation (step 0b and its successors).
- New saved state goes in optional `FGHT` fields (or a new optional section)
  with a legacy default, a continuity test and a legacy-load test.
- SE probes are built as checkpointed `autotest21::Batch` batches in the
  pens, with report pages of about 20 lines. A probe that only adds
  another case doesn't hold a step back: the step ships with its choice
  recorded and the probe queued. One that decides between candidate
  mechanisms the step depends on comes first.
- `cargo fmt` before each commit; a ROADMAP update when a step lands.

## Steps

Each numbered step is one commit unless it lists sub-steps, in which case
each sub-step is one commit.

### 0. Research note and SE batch

- `research/combat-ai.md`: the CommonLibSSE-NG layouts this plan uses (as
  names and layouts), the `CSTY` fields and the combat settings above with
  their `Skyrim.esm` values (and the defaults of those it doesn't set), and
  what UESP says about NPCs switching weapons, using potions and picking up
  weapons. Keep source claims apart from inference.
- `test-mod` batch (next free autotest number), in the pens:
  - **Rearming again**: disarmed out of combat, then fighting again: when
    it draws a carried weapon, if ever.
  - **Bow and blade**: an archer carrying a sword, its opponent closing from
    2000 units, and one already in melee reach: when and at what distance it
    switches, both ways.
  - **Potions**: a fighter carrying a healing potion, hurt to 50%, 30%, 15%:
    when it drinks, how soon a second time (`fCombatItemRestoreTimer`).
  - **Weapons on the floor**: a sword and a dagger lying at 100 and 500
    units from a disarmed fighter with nothing carried: which, when; and
    with a worse weapon carried, whether it still goes for the better one.
  - **Retargeting**: two opponents, one closer, the other the one that hit
    it last; does it switch, and when.
  - **Shared knowledge**: two allies, one with a line of sight to the
    player and one without: does the second come, and how fast.
  - **Swing timing**: a fighter's attack event to its next, at offensive
    0.25 and 1, to compare with `SWING_TIME` and the cooldown ranges.

### 0b. Probes that tell mechanisms apart

A batch in the cube of 26 pens (`Pens::Cube`, `research/pens3d.md`:
every pen works and is isolated; keen controls in the same run for swing
probes), each probe built to separate candidate rules rather than to time
one more case:

- **Rearming**: the 2.8 s after a disarm may be the disarm's stagger
  (CommonLibSSE-NG declares the effect a `StaggerEffect`) and its recovery
  followed by an equip as soon as the fighter is free, given the 0.5 s
  seen when a fight starts with nothing in hand. Compare, each fighting on
  with a dagger carried: disarmed; the sword taken by script
  (`UnequipItem`, `RemoveItem`) with no stagger; staggered by a script
  spell first, then the sword taken; disarmed while restrained. An equip
  within about 0.5 s of the script removal says no rearm delay exists.
- **Swing pauses**: whether the pause is a chance to chain one swing into
  the next (gaps at one swing's length, about 1.08 s, plus a long tail),
  or a drawn delay (gaps spread out). Offensive Mult 0, 0.25, 0.5, 0.75
  and 1, more pens and longer runs, the gaps' distribution reported.
- **Restore**: potions and healing spells side by side at the same health
  fractions (0.30, 0.22, 0.18, 0.15), to see whether one rule starts and
  stops both.

### 1. A fight harness (tests)

- A headless test helper that sets up two or more actors from synthetic
  records (or vanilla ones where a fixture test needs them), runs N seconds
  of `update_actors`, and returns a trace: attacks, blocks, bashes, casts,
  equips, target, fleeing, deaths, with times.
- Pin today's behaviour with it: melee duel, archer against a closing
  fighter, caster out of magicka, the Vigilant healing at 20%, a fighter
  fleeing below its confidence, a disarmed fighter with and without a
  dagger.
- Done: vanilla actors (their races' attack data, combat styles and
  graphs) in the empty `WarehouseFurniture`, the player in their factions
  and out of the way, the whole frame (`Engine::update`) at 30 frames a
  second from a fixed seed. The trace is the script events the frame
  queues (`OnHit` and its flags, `OnSpellCast`, equips, combat state,
  bleedout, death) and, polled each frame, swings, guards, casting,
  drawing, fleeing, target and the weapon in hand: nothing of
  `ai::combat`'s internals. Each scenario's trace is a snapshot in
  `src/ai/fight_traces/` (`VRM_BLESS=1` rewrites them); a run repeats
  exactly. Run: `cargo test --bin vibe_rm fight_harness --
  --include-ignored`.

### 1b. The conformance suite (tests)

- Scenarios that mirror the SE probes' setups (the same kinds of fighter,
  distances, holds and styles as the autotests; test records of ours
  where the probes used ours), each run over many seeds, its readings
  compared with SE's as distributions or ranges: rearm times, swing gaps
  and pauses by Offensive Mult, power attack rates, the Vigilant's heal
  line and its stop, potions, switching between bow and blade, floor
  pickups, retargeting, fleeing. Each check cites the research note and
  reading it comes from, and its tolerance and why.
- Checks today's engine fails are kept, marked as known failures with the
  step meant to fix them, so the suite shows progress and a check that
  starts passing is noticed.
- The snapshot comparison becomes a report, not a failure: `check` prints
  the first differing line and passes, unless asked to fail
  (`VRM_STRICT=1`, for a change meant to change nothing).
- Done (first checks): `src/ai/conformance.rs`, run with `cargo test --bin
  vibe_rm conformance -- --include-ignored --nocapture` (about 75 s). The
  probes' own records (level 1 swordsmen of each Offensive Mult, the
  unarmed target, the potion fighter, the archers) are written by
  `src/ai/fight_setup.rs` into a temp plugin loaded after the masters.
  Agreeing today (23): rearm 2.83 s after a disarm; nothing drawn out of
  combat; no potion above the bleedout line; no pickup with a weapon in
  hand; the Vigilant heals from 0.18 and stops by 0.27; a 0.9 stagger's
  length and `bEquipOK`; a coward fleeing a brute at once; Disarm's level
  cap; NPCs' arrows landing and not used up; helpers joining as their
  relation and assistance say (autotest4's four at 500); a Red going
  straight to fighting a Green it sees, ally or not, and never finding an
  invisible one (autotest35); a torch and a shield out in a fight
  (`combat-conditions.md`); a fight going on after the sides are made
  allies; a follower-faction member taking on the player's attacker
  and a teammate doing so (`followers.md`); a warlock given a staff fighting with it, its charge
  use not cut by `DestructionMod` (`staffs.md`); a bow-only archer backed
  off before its bow is out (step 3c); an Average NPC not fleeing a
  level 20 fighter, whole, at 40% or at 18% (the check fixed 2026-12-03). Failing, by step:
  - 5 (10): removal, unequip and a fight starting again not rearming; an
    archer not taking its sword; the disarm not staggering, not waiting
    on `bEquipOK`, working under `bNoStagger`; a sword taken during or
    after a stagger not replaced; a staff taken in the right hand (SE:
    the left).
  - 3a (5): no chaining (keen gaps 2.17 s against 1.08), power attacks
    9%, 19 blows in 40 s at Offensive 0 against 7; a fighter whose target
    was moved 1200 off standing still for 15 s in one seed of two (SE
    closed in, never sprinting; ours never sprints either). Done
    2026-12-01: the four swing checks agree. The fighter standing still
    wasn't the decisions': the check had placed it with a wall between
    it and its target, and the collision slide held it against the wall
    (both fixed 2026-12-02, `plans/ROADMAP.md`); the check agrees.
  - 3c (1): the bow-only archer's back-off not reliable. Done
    2026-12-03: the check now reads the distance when the bow is out, as
    autotest31 did (it had read it at 1.5 s, when a pursuer faster than
    a back-run had closed again), past 250 in three seeds; it agrees, and
    the old rule fails it.
  - 3d (2): an Average fleeing a level 20 fighter, unharmed or at 18%.
    Fixed 2026-12-03, by the check: it toughened the fighter (5000
    health) and left the unharmed Average at its own 50, where the probes
    left the fighter as it was (50 health: no autocalc) and set the
    Average to 300 (autotest22, whole and at 40%) or 3000 at 18%
    (autotest23). Mirroring them, ours agrees in three seeds each, before
    step 3d's changes too (`combat-fleeing.md`).
  - 6a (1): a held Vigilant warding a held warlock's spells.
  - 7 (2): no potions at bleedout, no floor pickup.
  - 8 (4): switching to whoever hits it, no new target when the old is
    gone, turning on a friend of its own faction at the first hit; an
    aggressive NPC of no relation to the player attacking it (one seed of
    two; `factions.md` keeps the rule for bandits).
  - Outside this plan (2): a staff's charge per cast (ours about 32 a
    firebolt, SE 11.6) and its casts sending no `OnSpellCast`
    (`staffs.md`).

  The shared-knowledge check mirrors autotest35 (`research/autotest35.md`),
  which superseded autotest31's SharedKnowledge: a Red alone with a Green
  didn't search first (autotest31's searching was its pens' leak). Whether
  a side shares what it knows is still open, for step 9's probe.

  The ground rules' notes are all covered where they hold SE readings of
  a fight. `power-bash.md` is the player's power bash, with no SE
  reading (its unit tests stay). `critical-hits.md` has no SE reading;
  its suggested probe (`plans/autotest-survey.md`) would be the first.
  `shouts.md` reads NPCs' shouts only as `HasShout` after `AddShout`, not
  in a fight. The teammate check found our teammates attacking the
  player by the aggression rule (fixed 2026-12-01). The harness's player stands 800 to 2000 from the fighters
  (in SE, in a booth 3500 off or more), so checks whose fighters would go
  for it by the rule above make it a friend of their factions
  (`Watchers`).

### 2. Blackboard

- `ai::combat::Blackboard`, built once a frame for each fighter: distance and
  direction to the target, whether it's guarding or mid-swing, a clear shot,
  incoming spells, health/stamina/magicka fractions, bash options in reach,
  held or restrained, staggered or recovering.
- Removes the fields the engine writes onto `Combat` each frame
  (`target_guarding`, `bash`, `clear_shot`, `counter`). This step alone is
  a real refactor: it moves facts, decides nothing differently, and is
  checked with `VRM_STRICT=1`.
- Done (2026-12-01): `src/ai/combat/blackboard.rs`. The engine gathers
  every fighter's board in one pass (`gather_blackboards`) after the
  frame's guards are decided and before held guards are lowered
  (`update_guards` returns who means to counter-bash; `lower_guards` is
  split out of it), into `Engine::combat_boards`; the next frame's
  `combat_step`, `archer_step` and `caster_step` read it. It holds the
  four facts above, now off `Combat`, and the target they are about (a
  fight with a new target reads the defaults, as a new `Combat` did); a
  knocked fighter keeps its bash, as before. The clear-shot raycasts
  (`update_clear_shots`) moved into the gather, before `resolve_swings`
  rather than after. A counter now lasts the one frame its board does
  rather than until a guard takes it. The other facts listed above
  (distances, fractions, held, staggered, incoming spells, the target
  mid-swing) are still read where they are used: each moves onto the
  board with the step whose actions read it, since gathering them before
  the actor loop would read positions from before the loop moves anyone.
  Strict harness traces identical, conformance suite unchanged.

### 3. Actions and a selector

- `ai::combat::action`: an `Action` trait (or enum) with `applies`,
  `score`, `start`, `step` (returns graph events) and `done`, and a selector
  that runs the best-scoring action that applies, keeping a running one
  until it ends or a more urgent one outranks it. It doesn't reproduce
  `combat_step`'s order: where the cascade's order was a guess, the scores
  are designed from the readings and step 0b's mechanisms.
- Sub-steps, each replacing that part of the cascade and gated by the
  conformance suite:
  - 3a. Melee: approach, maneuver, attack, power attack, bash. The swing
    pause and power attack rate come from step 0b's swing probe
    (autotest33): after each swing, the next comes at once with a chance
    close to Offensive Mult (6%, 23%, 57%, 78%, 95% at 0 to 1), else
    after a pause that grows as Offensive Mult falls (under 0.4 s at
    0.75, about 2 s at 0.25, often over 5 s at 0). Power attacks 2 to
    4% of blows, not rising with Offensive Mult.
    Done 2026-12-01 (`src/ai/combat/action.rs`,
    `known_ambiguities/melee-decisions.md`): the `Melee` actions Approach,
    Wait, Attack and Bash, with conditions, scores and a selector; a
    strike's end and a re-check every 0.18 s are decision points, where it
    strikes with chance Offensive Mult (kept within 0.05 to 0.95). That
    one interval fits SE's gap bins at all five Offensive Mults. A strike
    is a bash at bash multiplier × 0.02 against an open target (bounded by
    SE's short gaps; was 0.08) or × 0.6 against a guard; power attacks 3%
    of attacks, not from Offensive Mult. `_MC_` attacks only with a spell
    in the other hand (the graph refused them, turning power attacks into
    basic ones). A swing's end decides in the same frame, so a chained
    swing follows `SWING_TIME` on; a bash decides again at its end too.
    Waiting fighters raise their guard by the Wait action rather than a
    cooldown over 0.4 s. Maneuvers keep their rule. Swing checks: chained
    0.24, 0.46, 0.69, 0.82 (SE 0.23, 0.57, 0.78, 0.95), keen median 1.100
    s, power 3.0%, 9 and 11 blows in 40 s at Offensive 0.
  - 3b. Guard and counter-bash, moving the decision out of `update_guards`.
    Done 2026-12-02: `update_guards` is gone. Its decisions (raise the
    guard against a swing or cast started at the fighter, now and then
    while waiting, and bash a swing back from behind it) run in the
    fighter's step (`ActorRuntime::guard_step`), from the swings started
    at it and its block chance, now on the blackboard; `Melee::Guard`
    outranks approaching and waiting, a counter-bash outranks it. Their
    rates are unchanged and unread in SE
    (`known_ambiguities/melee-decisions.md`; probe queued in ROADMAP).
    Differences: a fighter whose step doesn't run (restrained, bleeding
    out, AI off) no longer raises a guard; its draws come from the
    actor loop's stream, not the engine's. A guard is still raised the
    frame after the swing at it starts, and shown to attackers the frame
    after that.
  - 3c. Shoot and cast, moving `archer_step` and `caster_step`.
    Done 2026-12-03 (`src/ai/combat/action/ranged.rs`): the `Ranged`
    actions Approach, FallBack, Wait, Shoot and Cast, picked by the
    selector, now shared with melee through an `Action` trait. How a shot
    is drawn and loosed stays in `archery.rs` (`start_shot`, `shot_step`,
    `lower_bow`), how a spell is cast in `casters.rs` (`cast_step`,
    `stop_channel`). Leaving a shot lowers the bow, a frame to itself, so
    a heal wanted mid-draw still goes through `attackStop` first; leaving
    a channel stops it. Casting is unchanged (the casters' traces didn't
    move). Falling back is decided at the melee decision points with
    chance `CSCR` Fallback Mult, and re-decided at each while under way,
    in place of a chance a second tuned by eye (`FALLBACK_RATE` gone;
    `known_ambiguities/combat-movement.md`). The archer's trace: its
    first hit at 9.4 s rather than 15.4 s, one arrow landed rather than
    two, 0.63 health left rather than 0.78 (it backs off in short
    bursts and shoots between them, rather than running a long way off
    now and then, and a back-run doesn't outpace a run).
  - 3d. Flee and shouts, moving the decisions out of `update_threat` and
    `update_combat_shouts` (the threat ratio stays in `threat.rs`).
    Done 2026-12-03. Flee: a check due (its timer, `recheck`, a coward
    not yet fleeing) has the engine gather the fighter's side's threat
    ratio onto its blackboard (`Engine::threat_checks`, `ThreatCheck`);
    the fighter's step decides (`action/flee.rs`), the rule unchanged.
    `update_threat` keeps the strengths, the end of a flee once safe and
    the flee dialogue. Shouts: the shout ready to use (voice recovered, a
    hostile word in range, a clear line) is gathered onto the blackboard
    (`Engine::combat_shout_picks`, `ShoutPick`); the step decides to
    shout, unless fleeing (`action/shout.rs`); `update_combat_shouts`
    starts and runs it. Neither is scored against the selector's actions:
    fleeing replaces them, as before, and a shout still runs alongside
    them, as before, with no SE reading of what an NPC does while it
    shouts. Differences: a decision comes a frame later (a coward fled
    at 0.1 s rather than 0.033); a check waits for the fighter's first
    strength sample in a fight; no check while its step doesn't run
    (knocked, restrained, AI off). The conformance suite unchanged; one
    harness trace moved, re-blessed in a follow-up commit (3d's run had
    missed it: the harness reports a moved trace only on stderr, which
    `cargo test` shows with `--nocapture`). The coward's flee came 0.07 s
    later and its fight went another way: caught at 10.6 s, 0.08 health
    left rather than unhurt. Over eight seeds it is caught in most fights
    before and after 3d alike (mean health left 0.55 before, 0.40 after),
    so seed noise. The two 3d checks were the check's setup, fixed
    first in a commit of their own (above).

### 4. Durations from the graph

- Actions end on the graph's events, not timers: a swing ends when the
  attack is over in the graph, a draw on `weaponDraw`, an equip on
  `MRh_Equipped_Event` / `MLh_Equipped_Event` (all already raised to
  `ActorRuntime`). Which event marks the end of an attack needs checking in
  the vanilla behaviour graphs (game assets): candidates are the attack
  state's exit and the events around `HitFrame`. Record the choice in
  `known_ambiguities/combat-movement.md`.
- Remove `SWING_TIME`. What's left of the cooldown is step 3a's pause,
  checked against the swing readings, and update the notes. autotest31's
  swing timing was a fault (`IsAttacking` holds across chained swings);
  autotest32 (`research/autotest32.md`) reran it. The readings to check against:
  - A swing is 1.06 to 1.11 s start to start (an iron sword, a level 1
    swordsman); `HitFrame` comes once a swing, `attackStop` only when the
    attacker leaves the attack state (after a chain, or a swing with a
    pause after it). So a chained swing ends at the attack's length, not
    on `attackStop`.
  - Pauses: none at Offensive Mult 1 (81 blows back to back); a mean of
    0.25 to 0.9 s at 0.25 and with no style, many gaps with none. Ours
    pauses `U(0.3, 1.4)` after every swing.
  - Power attacks: 0 of 81 blows at 1, 4 of 135 at 0.25 and with no style;
    ours chooses one with chance `offensive × 0.6` (60% at 1). Refit
    `POWER_ATTACK_CHANCE` too (it moves in step 3a).
- Done 2026-12-03 (`ActorRuntime::combat_step`,
  `known_ambiguities/combat-movement.md`). The vanilla humanoid graph
  (`vrm-tool hkb-run`): a one-handed basic attack opens its chain window
  (`AttackWinStart`) 0.9 s in and leaves the attack state (`attackStop`)
  at 1.3 s; an attack sent in the window chains at once. A strike now
  ends at the window, or else when the graph leaves its attack state (a
  bash, a creature's attack), with a 3 s fallback; the next decision
  point is a re-check (`RECHECK`, 0.18 s, step 3a's) after the end. So a
  chained swing is 0.9 + 0.18 = 1.08 s (SE 1.06 to 1.11) and the first
  pause 1.26 s (SE: many at 1.20 to 1.26), with no constant of its own:
  `SWING_TIME` is gone. The re-check clock starts at the window, as SE's
  spread of 0.06 s needs. The pause and power attack rules were step
  3a's. Draws already waited for `weaponDraw`; equips are step 5's.
  Traces re-blessed: strikes end at 0.67 to 1.87 s by clip and bashes at
  their exit (1.45 s; they were 0.88 s), so fights moved (the duel's B
  outlives the 20 s at 0.11, the Vigilant's opponent dies at 18.6 s
  rather than 10.9). Found by it, for ROADMAP: chained swings sent in
  the window's last 0.15 s are thrown away by the outgoing clip's
  `attackStop` during the combo blend, where SE landed them (fixed
  2026-12-05 in the behaviour runtime: a deaf state being left raises
  events to the engine only; the other
  short strikes are bashes, which are short, and real interruptions);
  and the wolf's attacks raise no `HitFrame`, so wolves land no blows.

### 5. `CombatInventory`

- `ai::combat::inventory`: items with kind, score and min/optimal/max range.
  Weapons score by damage and the combat style's `CSGD` Equipment Score
  Mult for their kind, unarmed too; staves and spells as step 6 gives them.
- What the fighter wants is re-checked on an inventory timer and on events
  (equipment lost or added, magicka or ammunition running out, the target's
  distance leaving the current item's range). An `Equip` action puts it in
  hand through the graph (unequip, equip, draw), so the time to switch is
  the timer plus the animations.
- Remove `update_rearming` and `REARM_DELAY`; the cached `bow`,
  `weapon_reach` and `hands` follow from what the inventory has put in hand.
  `equip_weapons` stays for the loadout at spawn only.
- What the readings must come out of (not a timer to fit): autotest30's
  rearm (2.75 to 2.79 s) and step 0's rearming-again and bow-and-blade
  readings. Step 0b (autotest33) found no rearm delay: a weapon lost any
  other way is replaced within about two frames (0.064 s), and one
  unequipped but carried taken up again in under 1 s. So the inventory
  is re-checked on the loss, and the equip follows at once. Only the
  Disarm effect holds it back about 2.7 s: what it holds with (its
  stagger, or a hold of its own) needs a probe that reads the stagger.
  autotest34 (`research/autotest34.md`) answered: the disarm is a
  magnitude-1 stagger that drops the weapon, and does nothing where
  `bNoStagger` is set. A stagger clears the graph's `bEquipOK` until it
  ends, and the equip waits for it. So this step drops `REARM_DELAY`
  entirely: Disarm staggers (step 6c's Disarm caster), the inventory is
  re-checked on the loss, and the equip waits on `bEquipOK`. Also from
  it: a weapon taken in a stagger's first moments cuts the stagger short
  (0.3 to 0.4 s), and after a stagger a lost weapon is replaced in 0.19
  to 0.40 s. autotest31:
  2.73 to 2.87 s after a disarm mid-fight, with the opponent held or not;
  within 0.5 s (the draw included) when a fight starts with nothing in
  hand; an archer takes its sword when the opponent is within about 130
  to 165, and its bow again 1 to 2 s after the opponent is far. The six
  mid-fight readings fall within 0.14 s of one another, which points to
  a check triggered by the loss rather than a periodic one. If one timer can't fit
  them all, record that in `known_ambiguities/disarm.md` and stop to revise
  this step rather than adding a constant per case.
- Saves: the inventory's timer (optional `FGHT` field).

### 6. Magic casters

- One module per kind of effect, as listed above. Each reports whether its
  spell is worth casting now and how much, for the inventory to compare with
  weapons:
  - 6a. Offensive, Restore and Ward: move `update_combat_spells`'s pick
    here. Its heal-below-20%, stop-near-25% rule (`npc-healing.md`) stays
    as Restore's rule. autotest34: Restore is not the potions' rule. A
    level 1 healer of `csHumanMagic` started at 0.22 and below, the
    Vigilant at 0.16 and below, 2.4 to 21.7 s in with no blows coming,
    stopping anywhere from 0.20 to 0.51. A caster casts only with a
    combat style with magic (autotest33's had none and never cast). What
    sets the start and stop needs more readings.
  - 6b. Summon, Reanimate, BoundItem, Cloak, Light: cast before or during
    the fight when not already in effect.
  - 6c. Paralyze, Stagger, Disarm, Invisibility, TargetEffect, Script.
- Staves become inventory items using the same casters.
- Check against the open Vigilant readings (a heal in bleedout once in three; the
  first heal not at once below the line) as far as they go.

### 7. Items: potions, scrolls, weapons on the floor

- Potions and scrolls as inventory items; a `UseItem` action (drink, read)
  through the graph; the restore timer from step 0. autotest33: a potion
  on reaching bleedout (`fBleedoutDefault` 0.15), none above it down to
  0.18 in 30 s; again every `fCombatItemRestoreTimer` while health is
  below a line between 0.244 and 0.308. Whether healing spells share it
  is open (autotest33's healer never cast).
- Weapons lying nearby as inventory candidates, scored lower by their
  distance; a `PickUp` action that walks there over the navmesh and takes
  it (reusing the acquire code in `src/ai/acquire_flee.rs` where it fits).
- Check against autotest30's pickup (11 to 27 s with no weapon carried) and step
  0's floor-weapon readings. autotest31: the nearer of a sword and a
  dagger (100 against 500 off), whichever it was, 4.6 to 6.8 s into the
  fight; no pickup with a dagger in hand and a sword 300 off. Potions:
  none at 0.30 and above in 40 s, the first at about 0.15 to 0.17, a
  second 2.7 to 3.2 s after (`fCombatItemRestoreTimer` 3) while below
  about 0.25; none out of combat. `iAICombatRestoreHealthPercentage` (60)
  isn't the line. The Vigilant's potion with no magicka
  (`npc-healing.md`) should follow.

### 8. Target selection

- A target selector scoring the enemies the fighter (or, after step 9, its
  group) knows of: distance, detection, who hit it, attackers already on
  each, threat. Re-checked on a timer and when the current target dies,
  flees or is lost.
- Fury's "the player who cast it if it finds them, else the nearest it
  finds" (`known_ambiguities/magic.md`) should come out of the scoring;
  commanded actors and followers keep their own rules
  (`combat-assistance.md`, `followers.md`).
- Check against step 0's retargeting readings. autotest31: ten hits from
  another enemy 500 off didn't make a fighter switch in 30 s; with its
  target gone, it took the other enemy, one only by being in combat with
  it, within about 1 s.

### 9. `CombatGroup`

- Groups for each side; what members know of each enemy (detection, last
  seen, search location) shared through the group; threat values refreshed
  on the group's timer, used by `threat.rs` for the side's strength.
- Moves `fight_to_join` and the search out of the single fighter.
- Saves: groups as a new optional section, rebuilt from the members' fights
  if missing.
- Check against the shared-knowledge readings (autotest31: in the open no
  sooner; with an ally fighting, straight to combat rather than searching
  first; its walled-off searcher was the pens' leak, not sharing) and
  autotest35's (no search first, alone or not; an invisible enemy never
  found; no sign of sharing, but its ally lost the invisible enemy), and
  keep `combat-fleeing.md` and
  `combat-assistance.md` agreeing.

### 10. Aim and combat areas

- Aiming ahead of moving targets for archers and casters (now: at where the
  target is).
- Combat areas: where a fighter may go (its package's area where one
  limits it, held or restrained in place, the navmesh it is on). The open
  item about a frenzied NPC finding an actor in another pen may belong here
  or in detection; check which first.

### 11. Clean-up

- Remove the passes and constants the steps above made unused; list what
  constants are left, each with its source or its ambiguity note.
- Update `known_ambiguities/` notes that described the old structure, and
  ROADMAP.

## Order and dependencies

0 can run in parallel with 1 to 3. 1b comes before 2 and 3; 0b before 3a
and 5. 4 needs 3. 5 needs 3 and 4. 6 and 7 need 5. 8 needs 3; 9 needs 8. 10 needs 3. 11 last.
Steps 0 to 5 settle the disarm question; 6 and 7 the Vigilant's.

## Risks

- Regressions against about 30 batches of readings. The conformance
  suite (step 1b) and the existing tests are the safeguard. The suite only
  covers what it mirrors, so a reading without a check can drift: each
  step adds checks for the readings it touches.
- The fitted timers may not generalise. That is the test of the design:
  if a single inventory timer can't explain both rearming and switching,
  the structure needs revising, not another constant.
- Graph events may not mark the end of an attack cleanly for every race
  (creatures' graphs differ from humanoids'). Step 4 keeps a fallback
  timeout per graph, recorded as an ambiguity.
- Performance: scoring every fighter's options each frame is wasted work;
  the timers and events are also what keeps it cheap. Measure with the
  existing `ai.loaded.*` timing spans.
- Saves change shape at steps 5, 8 and 9.

## Open questions

- How SE's inventory scores items, and how often it re-checks (step 0, 5).
- What `fCombatItemRestoreTimer`, `fCombatAbsoluteMaxRangeMult` and
  `fCombatCurrentWeaponAbsoluteMaxRangeMult` do (step 0, 5, 7).
- Whether "Group Offensive Mult" and "Avoid Threat Chance" belong to the
  group or to each fighter (step 9; the latter is already an open ROADMAP
  item).
- Why autotest23's disarmed NPC hadn't drawn its dagger after 4 s when
  autotest30's drew one at 2.8 s. It isn't the held opponent: autotest31's
  held ones drew at 2.73 to 2.87 s.
- Settled: NPCs don't use up arrows (autotest3, in
  `known_ambiguities/combat-state.md`: the archer's 40 arrows all there
  after its arrows landed; autotest31: none used in 40 s). The suite's
  `arrows` check keeps it.
- Whether a side shares what it knows of an enemy (step 9). autotest35's
  ally lost its invisible enemy, so it couldn't tell. A probe needs an
  ally that keeps fighting an enemy Y can't see: a partition in one pen,
  for example.
- How the first potion's line relates to the Vigilant's heals (below about
  0.18, stopping near 0.25): one rule for Restore, spell or potion?
