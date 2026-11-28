# Combat AI: sources for the restructure

Research for `plans/combat-ai.md` step 0: the names and layouts the plan
takes from CommonLibSSE-NG, the combat style's fields, the game settings
that name the same ideas, and what UESP says about NPCs changing weapons,
drinking potions and picking weapons up. Each claim is marked as the
source's, our inference, or a reading in Skyrim SE. The SE batch that
follows it up is `test-mod autotest31`
(`crates/tools/src/test_mods/autotest31.rs`).

## CommonLibSSE-NG: names and layouts only

`refs/CommonLibSSE-NG` (MIT licence, compatible with ours) declares the
engine's combat classes as reverse-engineered headers. They give class
names, field names, offsets and virtual function names. They say nothing
about what the fields mean, how they are scored or when the timers run,
and the plan takes nothing of that kind from them. Used only as names
and shape:

- `CombatController` (one per fighter): `combatGroup`, `state`,
  `inventory`, `blackboard`, `behaviorController`, `attackerHandle`,
  `targetHandle`, `previousTargetHandle`, `combatStyle`, flags
  `startedCombat`, `stoppedCombat`, `ignoringCombat`, `inactive`; lists of
  aim controllers, combat areas (`CombatAreaStandard`) and target
  selectors (`CombatTargetSelectorStandard`), each with a current one.
- `CombatState`: `isFleeing`, `isDetected`, `combatThreats`,
  `confidenceModifier`, `threatValue`, `unreachableLocations`, and timers
  `strengthUpdateTimer`, `threatRatioUpdateTimer`, `threatUpdateTimer` and
  the attack, taunt, bleedout and flee dialogue timers.
- `CombatGroup` (one per side): `targets` (each: handle, `detectLevel`,
  `stealthPoints`, `lastKnownLoc`, `searchLoc`, `lastKnownTimeStamp`,
  `attackedMember`, `attackerCount`), `members` (each: handle,
  `groupStrengthUpdateTimer`, `threatValue`), a detection listener,
  `allyKilledTimer`, `avoidThreathTimer`, `updateTimer`, search state,
  search locations and doors, `searchRadius`, `fleeCount`, `fightCount`,
  music state.
- `CombatInventory`: `equippedItems` (item and `equipTime`), an
  `equippedTimer`, the actor's extents, `minimumEffectiveDistance`,
  `maximumEffectiveDistance`, `maximumRange`, `optimalRange`,
  `minimumRange`, `dirty`. `CombatEquipment` groups items with a
  `maxRange`, `optimalRange`, `minRange` and `score`.
- `CombatInventoryItem`: `item`, `itemScore`, `itemSlot`; `TYPE` names
  Melee, Ranged, Shield, OneHandedBlock, Magic, Shout, Staff, Potion,
  Scroll, Torch. Subclasses per kind (`...Magic`, `...Potion`,
  `...Scroll`, `...Shout`, `...Staff`).
- `CombatMagicCaster` and one subclass per kind of effect (BoundItem,
  Cloak, Disarm, Invisibility, Light, Offensive, Paralyze, Reanimate,
  Restore, Script, Stagger, Summon, TargetEffect, Ward), with virtuals
  named `CheckStartCast`, `CheckStopCast`, `CalcCastMagicChance`,
  `CalcMagicHoldTime`, `GetMagicTarget`.

*Inference*: these names are what the plan's structure follows. That an
inventory item carries a score and three ranges, and that the inventory
and group run on timers, is all the headers show; the scoring and the
timer lengths have to come from data and SE readings.

## The combat style (`CSTY`)

Layout from xEdit's `wbDefinitionsTES5.pas` (MPL 2.0; read for the
layout only) and UESP's *Mod File Format/CSTY*
(https://en.uesp.net/w/index.php?oldid=3089071), which also gives the
defaults the Creation Kit shows for fields a record leaves out:

| subrecord | fields (default) |
| --- | --- |
| `CSGD` general | Offensive Mult, Defensive Mult, Group Offensive Mult (1), Equipment Score Mult for Melee, Magic, Ranged, Shout, Unarmed, Staff (1 each), Avoid Threat Chance (0.2) |
| `CSME` melee | Attack Staggered, Power Attack Staggered, Power Attack Blocking, Bash, Bash Recoil, Bash Attack, Bash Power Attack Mult (1 each), Special Attack Mult (0.1) |
| `CSCR` close range | Circle Mult, Fallback Mult, Flank Distance, Stalk Time (0.2 each) |
| `CSLR` long range | Strafe Mult (0.2) |
| `CSFL` flight | Hover, Dive Bomb, Ground Attack Chance, Hover Time, Ground Attack Time, Perch Attack Chance, Perch Attack Time, Flying Attack Chance |
| `DATA` | flags: Dueling 0x1, Flanking 0x2, Allow Dual Wielding 0x4 (UESP: exactly one of Dueling and Flanking is set) |

`CSGD` in three of Skyrim.esm's styles (read from the game data):

| style | Off. | Def. | Group | Melee | Magic | Ranged | Shout | Unarmed | Staff | Avoid |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `csHumanMissile` | 0.34 | 0.24 | 0.61 | 0.83 | 1.0 | 3.2 | 1.0 | 1.0 | 1.0 | 0.2 |
| `csHumanMagic` | 0.65 | 0.5 | 0.64 | 0.76 | 4.05 | 1.0 | 1.0 | 1.0 | 1.0 | 0.2 |
| `csHumanBoss1H` | 0.5 | 0.65 | 0.72 | 1.0 | 1.0 | 1.0 | 1.0 | 1.0 | 1.0 | 0.2 |

*Inference*: the archer's style weighting Ranged 3.2 against Melee 0.83,
and the mage's Magic 4.05, fit the field names: a multiplier on each
kind's score when the fighter compares what it could use. Nothing public
says how the base score is made.

## Game settings

Values as loaded with Skyrim.esm and the official masters (`vrm-tool gmst
<Data>`). UESP's *Mod File Format/GMST/Defaults*
(https://en.uesp.net/w/index.php?oldid=3098585) lists hardcoded settings
missing from Skyrim.esm, but its page holds string settings only, so the
engine defaults of combat settings Skyrim.esm doesn't set are unknown.
Every setting this plan names is in Skyrim.esm:

| setting | value | what the name suggests (inference) |
| --- | ---: | --- |
| `fCombatItemRestoreTimer` | 3 | a pause between restoring items (potions) |
| `iAICombatRestoreHealthPercentage` | 60 | health below which restoring is considered |
| `fCombatAbsoluteMaxRangeMult` | 4 | a cap on ranges, times an item's own |
| `fCombatCurrentWeaponAbsoluteMaxRangeMult` | 1.25 | the same for the weapon in hand: a margin before switching away |
| `fCombatThreatRatioUpdateTime` | 5 | the threat ratio's refresh (used by ours for fleeing already) |
| `fCombatMagickaRegenRateMult` | 0.33 | magicka regeneration in combat (ours uses it) |
| `fCombatBlockChanceWeaponMult` | 0.25 | (used by ours for blocking already) |
| `fAIShoutMinAimSeconds` | 2 | |
| `fCombatDistance`, `fCombatBashReach` | 141 | (ours uses both) |
| `fCombatAdvanceInnerRadiusMax` / `OuterRadiusMin` / `Mid` / `Max` | 256 / 128 / 256 / 512 | |

No setting names a re-equip timer, a target-selection timer or a
weapon-pickup rule. *Inference*: those are engine constants or come from
something else (the inventory's timer, the group's `updateTimer`); the
batch reads them directly.

## UESP on combat items

- *Skyrim:Followers* (https://en.uesp.net/w/index.php?oldid=3646982):
  - Followers given standard healing potions "will consume the standard
    potion, heal, and quickly rejoin the battle"; not potions made by
    alchemy. (Source claim, for followers.)
  - Followers get a hunting bow and 12 iron arrows when they start
    following, hidden from their inventory. (Source claim.)
  - Mage followers given weapons "will immediately switch back to
    dual-wielding spells when an enemy is encountered. Once their Magicka
    runs out, they will resort to using their bare hands until it
    recharges." (Source claim.)
  - Archer followers use only a bow and arrow pair whose base damage sums
    to 15 to 22, otherwise reverting to their starter bow and arrows; the
    page cites an archived forum post. (Community claim, unverified.)
  - Spellsword followers after being downed may "only block ... and not
    heal themselves (or consume healing potions)". (Bug report; implies
    NPCs do drink healing potions.)
  - A follower told to pick up a giant's club "will equip the club they
    picked up and use it in combat". (Bug report: a commanded pickup.)
- *Skyrim:Disarm* (https://en.uesp.net/w/index.php?oldid=3246655):
  weapons are knocked to the floor; nothing on whether NPCs take them back.
- *Skyrim:Combat* (https://en.uesp.net/w/index.php?oldid=3605361):
  nothing on NPCs' choice of weapon, potions or targets.

No page found says when an NPC switches between bow and melee, how often
it drinks, when it picks a weapon up unprompted, or how it changes target.

## Earlier SE readings this builds on

- A disarmed fighter fighting on drew a carried dagger 2.75 to 2.79 s
  after; with nothing carried, picked its sword up 11 to 27 s after;
  taken out of combat, did neither in 60 s (autotest30). autotest23's,
  against a held opponent, hadn't drawn its dagger after 4 s.
- The Vigilant with no magicka drank a potion at once at 0.2 health
  (autotest30, `known_ambiguities/npc-healing.md`).
- A frenzied NPC goes for the nearest NPC it finds, unless the player
  cast it and is seen (autotest27, 28, 30; `known_ambiguities/magic.md`).

## Open, for autotest31

Each probe is described in `crates/tools/src/test_mods/autotest31.rs`:
rearming after combat starts again (and against a held opponent), bow
and blade both ways, potions by health and their spacing (against the two
settings above), weapons on the floor by distance and quality, changing
target after being hit or losing the target, an ally's fight seen through
a wall and in the open, and swing timing at Offensive Mult 0.25 and 1.
Limits of the setup: the pens' diagonal is about 850 units, so the archer
closes from there, not from 2000; the floor-weapon fighter had its sword
removed by script rather than knocked from its hand.
