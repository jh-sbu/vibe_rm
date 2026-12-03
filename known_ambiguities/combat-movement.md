# Combat movement

UESP's [CSTY revision 3089071](https://en.uesp.net/w/index.php?oldid=3089071)
names the CSCR circle, fallback, flank distance and stalk time multipliers,
CSLR strafe multiplier, and DATA dueling/flanking flags. It does not give
an algorithm. Vanilla autotest19 observed walking strafes at 74–200 units,
17/40 dueling samples and 9/40 flanking samples, with some backing off.

Chosen policy: between attacks, begin a 0.7–1.7 s orbit with probability
`circle * 0.6 * dt`; flanking uses `circle * 0.25 * dt`, a side of the target
and `1 + stalk_time * 3` seconds, with radius `reach * (0.75 + flank_distance
* 0.25)`. Close fighters may instead back off according to fallback. Archers
use CSLR for lateral movement between shots. Motion is at walking speed,
faces the target, and obeys navigation heights, collisions and keep_apart.
These rules approximate the observed magnitudes; pacing, flank units and
interaction with attack selection remain unverified. No new autotest is
built for this choice in this implementation.

NPCs don't sprint to charge. In Skyrim SE (`test-mod autotest27`,
`research/autotest27.md`) two level 15 fighters with swords and 50 stamina,
fighting each other, ran (`IsRunning`) or walked to close 1500 and 2500
units after one was moved away, never sprinting. Fleeing actors run
(autotest19). Ours runs to the target in combat. Its NPC sprint attacks
were made only at the end of a charge, so ours makes none now; whether SE's
NPCs make them otherwise is unread. autotest20's fighter never
engaged its held target, so it gave no reading. Unconfirmed: other races
and actors (creatures, a fighter with more stamina) were not read, and none
sprint here.

Asset survey (kept for the player's sprint and any NPC sprint later found):
`hkb-vars meshes/actors/character sprint` exposes `iState_NPCSprinting=1`,
but no `AIControlledNPCSprinting` state. Both MOVT records have forward
speeds 500; AIControlled's turn rates are four times NPCSprinting's.

## Scripted draws and idle sheathing (autotest19)

All four test NPCs drew on DrawWeapon, including unalerted commoners and guards.
Unalerted NPCs out of combat sheathed again between the 1 s and 3 s readings;
SetAlert(true) drew by itself. The native remains unconditional. The humanoid
AI now draws while explicitly alerted, in combat, or running a Weapon Drawn
package, and sheathes an otherwise unwanted draw 2.5 s after it. Skyrim SE
(autotest28, SheatheDelay, `research/autotest28.md`): an unalerted, free
NPC told to `DrawWeapon` read drawn 0.59 to 0.72 s later and sheathed 2.46
to 2.61 s after the call, and a second `DrawWeapon` 0.55 s after it read
drawn didn't put the sheathe off; ours doesn't either (the clock restarts
only on a draw from sheathed, and while readiness is wanted). Earlier
readings were artefacts: autotest21's "sheathed 0.52 to 0.62 s later"
stopped at its loop's 0.5 s floor before `IsWeaponDrawn` read true, and
autotest27's loop never saw it drawn. Ours reads drawn as the draw starts,
not 0.6 s in: differs, open (`plans/ROADMAP.md`). Swim
state prevents automatic draws.

## Archers backing off (autotest31)

Skyrim SE (`research/autotest31.md`, BowBlade): a bow-only archer of
`csHumanMissile` (`CSCR` Fallback Mult 0.65) starting 100 from a level 1
swordsman was 261 to 273 off when its bow came out, within 0.6 s of the
fight starting, in all three pens. Nothing later was read: how long it
backs off, how often again, or from how close.

Chosen (`src/ai/combat/action/ranged.rs`, `plans/combat-ai.md` step 3c):
an archer decides whether to fall back at the melee decision points
(`melee-decisions.md`): every 0.18 s between shots and at a shot's end,
with chance its Fallback Mult, while its target is within 450 (at scale 1;
tuned by eye, no reading). Falling back, it decides again at each whether
to go on, with the same chance, so a fall-back lasts a few re-checks (0.5
s on average at 0.65) unless it gets where it was going, up to 600 off.
It backs off facing its target, at its back-run speed. The old rule (a
chance a second of Fallback Mult × 2, between shots only, then all the way)
often had it draw first, and held it backing off from a faster pursuer.
The conformance check reads the distance when its bow is out: 296 to 740
in three seeds, past SE's 273 in two.

Uncertain: the 450 line; whether SE's fall-back is a run facing away
rather than a back-run (SE's archer gained about 170 in 0.6 s, a run's
pace, while ours backs off at about 200 a second); whether casters fall
back too (ours don't: their step never did, and no SE reading has one).

## When a strike ends (step 4)

Skyrim SE (`research/autotest32.md`): a level 1 swordsman's chained
swings came 1.06 to 1.11 s apart; `attackStop` came only when it left the
attack state, after a chain or a swing followed by a pause, so it doesn't
end each swing. The vanilla humanoid graph (game assets, run with
`vrm-tool hkb-run`): a one-handed basic attack at speed 1 raises
`HitFrame` 0.4 s in, opens its chain window (`AttackWinStart`) at 0.9 s,
and leaves the attack state (`AttackWinEnd`, `attackStop`) at 1.3 s. An
`attackStart` sent before the window is held until it opens; one sent in
the window starts the chained clip at once (`AttackWinStartLeft`). The
greatsword's window opens at 1.55 s and it leaves at 2.7 s; a bash has no
window and leaves at 1.45 s (`bashExit`, `attackStop`). The wolf's,
skeever's and bear's attacks have no window and leave at 0.75 to 1.45 s.
`attackStop` comes in pairs about 0.18 s apart, and once more after a
draw.

Chosen (`ActorRuntime::combat_step`): a strike ends when its graph opens
the chain window (`AttackWinStart` or `AttackWinStartLeft`), or else
raises `attackStop` with none of its active states named for an attack
or a bash (every vanilla attack state read is: `AttackState`,
`Bash_State`, a wolf's `Attack2State`); a stop raised while the graph is
in one is a late one from the last state. Events raised in the frame the
strike started belong to the last state. A strike whose graph raises
neither ends after 3 s (`STRIKE_TIMEOUT`; a graph without these events,
or none; no source). The fighter's next decision comes a re-check after
the end (`melee-decisions.md`).

Uncertain: whether SE ends a strike for the AI's purposes at the window
or later; the state-name test (a modded graph could name its states
otherwise); the timeout. Draws already wait for the graph's
`weaponDraw`; equips (`MRh_Equipped_Event`) are step 5's.

