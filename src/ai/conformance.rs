//! The combat AI's conformance suite (`plans/combat-ai.md` step 1b): the SE
//! probes' setups rebuilt in the fight harness (`ai::fight_harness`, with
//! the probes' own records from `ai::fight_setup`), each run over several
//! seeds, their readings compared with Skyrim SE's. Each check cites the
//! research note it comes from and says its tolerance.
//!
//! Each check is marked as passing today or failing until a step of the
//! plan. A test fails when a check's state differs from its mark: a check
//! marked passing that fails is a regression, and a check marked failing
//! that passes has to be marked passing (so progress is noticed and kept).
//! What steps change is free otherwise: the order of decisions, random
//! draws and frame-exact timing.
//!
//! Runs don't repeat exactly (`plans/ROADMAP.md`): the same seed can pick
//! a different attack from one run to the next. So each check's tolerance
//! is meant to hold through that noise, as well as through the SE sample's.
//!
//! Run: `cargo test --bin vibe_rm conformance -- --include-ignored
//! --nocapture` (needs Skyrim SE's data and a headless GPU adapter, like
//! the other installed-asset tests). Each check prints its reading.

use super::combat::CombatState;
use super::fight_harness::Fight;
use super::fight_setup::{faction, npc};
use super::*;
use papyrus::Value;

/// What a check is expected to give today.
#[derive(Clone, Copy)]
enum Expect {
    Passes,
    /// Failing until this step of `plans/combat-ai.md` lands.
    Fails(&'static str),
}

/// A check's outcome: whether the readings agree with SE's, and what they
/// were.
struct Outcome {
    agrees: bool,
    reading: String,
}

fn agrees(agrees: bool, reading: String) -> Outcome {
    Outcome { agrees, reading }
}

/// Reports each check of a test and fails the test if any differs from
/// its mark.
fn verdict(checks: &[(&str, Expect, Outcome)]) {
    let mut wrong = Vec::new();
    for (name, expect, o) in checks {
        let state = match (expect, o.agrees) {
            (Expect::Passes, true) => "agrees".to_owned(),
            (Expect::Fails(step), false) => format!("differs, as expected until {step}"),
            (Expect::Passes, false) => {
                wrong.push(format!("{name} regressed: {}", o.reading));
                "REGRESSED".to_owned()
            }
            (Expect::Fails(step), true) => {
                wrong.push(format!(
                    "{name} now agrees (marked failing until {step}): mark it passing. {}",
                    o.reading
                ));
                "NOW AGREES".to_owned()
            }
        };
        eprintln!("{name}: {state}: {}", o.reading);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

const SEEDS: [u64; 3] = [0x5EED_0001, 0x5EED_0002, 0x5EED_0003];

fn tough(f: &mut Fight, a: FormId) {
    f.force_value(a, "Health", 5000.0);
    f.call(
        a,
        "actor",
        "restoreactorvalue",
        &[Value::String("Health".into()), Value::Float(5000.0)],
    );
}

/// A swordsman carrying a dagger (A) fighting one held by `SetDontMove`
/// (O), 250 apart, both tough, as autotest31's and autotest33's Rearm; run
/// until A swings.
fn rearm_setup(seed: u64) -> (Fight, FormId, FormId) {
    let mut f = Fight::seeded(&[], seed);
    let a = f.spawn("A", &npc("Swordsman"), 0.0, -100.0);
    let o = f.spawn("O", &npc("Swordsman"), 0.0, 150.0);
    f.add_item(a, "IronDagger", 1);
    tough(&mut f, a);
    tough(&mut f, o);
    f.hold(o, false);
    f.run(1.0);
    f.fight(a, o, true);
    assert!(f.run_until_swing(a, 15.0), "A swings:\n{}", f.dump());
    (f, a, o)
}

/// Seconds until A holds `edid`, at most `secs` (None if not).
fn until_holding(f: &mut Fight, a: FormId, edid: &str, secs: f32) -> Option<f32> {
    let want = f.form(edid);
    let t0 = f.t;
    f.run_until(secs, |f| f.weapon(a) == Some(want))
        .then(|| f.t - t0)
}

fn times(v: &[Option<f32>]) -> String {
    v.iter()
        .map(|t| t.map_or("never".into(), |t| format!("{t:.3}")))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Rearming (`research/autotest33.md`, Rearm; `known_ambiguities/disarm.md`).
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn rearming() {
    let disarm = |seed| {
        let (mut f, a, o) = rearm_setup(seed);
        let shout = f.form("VoiceDisarm1");
        assert!(f.e.disarm(a, Some(o), shout), "A is disarmed");
        until_holding(&mut f, a, "IronDagger", 6.0)
    };
    let removed = |seed| {
        let (mut f, a, _) = rearm_setup(seed);
        f.remove_item(a, "IronSword", 1);
        until_holding(&mut f, a, "IronDagger", 6.0)
    };
    let unequipped = |seed| {
        let (mut f, a, _) = rearm_setup(seed);
        f.unequip(a, "IronSword");
        until_holding(&mut f, a, "IronSword", 6.0)
    };
    // Disarmed, both stop fighting: nothing in hand for 5 s; then fighting
    // again, the dagger (autotest31, RearmAgain).
    let again = |seed| {
        let (mut f, a, o) = rearm_setup(seed);
        let shout = f.form("VoiceDisarm1");
        assert!(f.e.disarm(a, Some(o), shout));
        f.stop(&[a, o]);
        let armed_out = f.run_until(5.0, |f| f.weapon(a).is_some());
        f.fight(a, o, true);
        (armed_out, until_holding(&mut f, a, "IronDagger", 3.0))
    };
    let d: Vec<_> = SEEDS.iter().map(|&s| disarm(s)).collect();
    let r: Vec<_> = SEEDS.iter().map(|&s| removed(s)).collect();
    let u: Vec<_> = SEEDS.iter().map(|&s| unequipped(s)).collect();
    let g: Vec<_> = SEEDS.iter().map(|&s| again(s)).collect();
    let within = |v: &[Option<f32>], lo: f32, hi: f32| {
        v.iter().all(|t| t.is_some_and(|t| (lo..=hi).contains(&t)))
    };
    let out: Vec<bool> = g.iter().map(|x| x.0).collect();
    let back: Vec<Option<f32>> = g.iter().map(|x| x.1).collect();
    verdict(&[
        (
            // SE: 2.727 to 2.874 s after the loss (autotest30, 31, 33,
            // pens25, pens3d); ours disarms in the call, so 2.6 to 3.0.
            "the dagger after a disarm, 2.6 to 3.0 s",
            Expect::Passes,
            agrees(within(&d, 2.6, 3.0), times(&d)),
        ),
        (
            // SE: 0.064 to 0.068 s after the loss; a frame or two here.
            "the dagger after the sword's removal, within 0.25 s",
            Expect::Fails("step 5"),
            agrees(within(&r, 0.0, 0.25), times(&r)),
        ),
        (
            // SE: 0.21 to 0.97 s.
            "the sword again after an unequip, within 1.2 s",
            Expect::Fails("step 5"),
            agrees(within(&u, 0.0, 1.2), times(&u)),
        ),
        (
            // SE: 5 pens of 6 drew nothing in 5 s (autotest31).
            "nothing drawn out of combat after a disarm, 5 s",
            Expect::Passes,
            agrees(
                out.iter().all(|x| !x),
                format!("armed out of combat: {out:?}"),
            ),
        ),
        (
            // SE: 0.42 to 0.56 s after the fight starts again.
            "the dagger when the fight starts again, within 0.8 s",
            Expect::Fails("step 5"),
            agrees(within(&back, 0.0, 0.8), times(&back)),
        ),
    ]);
}

/// A swordsman of our style `name` against an unarmed NPC held by
/// `SetRestrained`, 150 apart, for `secs`: the blows' gaps and power share.
fn swings(seed: u64, name: &str, secs: f32) -> (Vec<f32>, usize, usize, f32) {
    let mut f = Fight::seeded(&[], seed);
    let a = f.spawn("A", &npc(name), 0.0, -100.0);
    let o = f.spawn("O", &npc("Unarmed"), 0.0, 50.0);
    tough(&mut f, a);
    tough(&mut f, o);
    f.hold(o, true);
    f.run(1.0);
    f.fight(a, o, false);
    f.run(secs);
    let blows = f.blows("O", "A");
    let gaps: Vec<f32> = blows.windows(2).map(|w| w[1].0 - w[0].0).collect();
    let power = blows.iter().filter(|b| b.1).count();
    let first = blows.first().map_or(f32::INFINITY, |b| b.0 - 1.0);
    (gaps, blows.len(), power, first)
}

/// Swing timing by Offensive Mult (`research/autotest33.md`, Swing;
/// `research/autotest32.md`).
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn swinging() {
    // SE's share of gaps of one swing's length (1.0 to 1.15 s): chained,
    // and how many gaps it is of (autotest33: blows less one a pen).
    let se = [
        ("SwordsmanOff25", 0.23, 124.0),
        ("SwordsmanOff50", 0.57, 162.0),
        ("SwordsmanOff75", 0.78, 173.0),
        ("SwordsmanOff100", 0.95, 209.0),
    ];
    let mut shares = Vec::new();
    let mut all_power = (0, 0);
    let mut keen_gaps = Vec::new();
    for &(name, want, se_gaps) in &se {
        let mut gaps = Vec::new();
        for &seed in &SEEDS {
            let (g, n, p, _) = swings(seed, name, 40.0);
            gaps.extend(g);
            all_power.0 += p;
            all_power.1 += n;
        }
        let chained = gaps.iter().filter(|g| (1.0..1.15).contains(*g)).count();
        let share = chained as f32 / gaps.len().max(1) as f32;
        // Three standard errors of the difference of the two shares.
        let n = gaps.len().max(1) as f32;
        let p = if share > 0.0 && share < 1.0 {
            share
        } else {
            want
        };
        let tolerance = 3.0 * (want * (1.0 - want) / se_gaps + p * (1.0 - p) / n).sqrt();
        shares.push((name, want, share, gaps.len(), tolerance));
        if name == "SwordsmanOff100" {
            keen_gaps = gaps;
        }
    }
    let idle: Vec<(usize, f32)> = SEEDS[..2]
        .iter()
        .map(|&s| {
            let (_, n, _, first) = swings(s, "SwordsmanOff0", 40.0);
            (n, first)
        })
        .collect();
    keen_gaps.sort_by(f32::total_cmp);
    let median = keen_gaps.get(keen_gaps.len() / 2).copied().unwrap_or(0.0);
    let power = all_power.0 as f32 / all_power.1.max(1) as f32;
    verdict(&[
        (
            // SE: 6%, 23%, 57%, 78%, 95% chained at 0 to 1; within three
            // standard errors of the difference, both samples counted (a
            // fixed 0.15 failed one run in eight by sampling alone).
            "swings chained into the next as often as Offensive Mult says",
            Expect::Passes,
            agrees(
                shares
                    .iter()
                    .all(|&(_, want, share, _, tol)| (share - want).abs() <= tol),
                shares
                    .iter()
                    .map(|(n, w, s, k, t)| format!("{n} {s:.2} of {k} (SE {w} ± {t:.2})"))
                    .collect::<Vec<_>>()
                    .join("; "),
            ),
        ),
        (
            // SE: 1.06 to 1.11 s at Offensive 1 (autotest32, 33).
            "a keen swordsman's swings 1.04 to 1.13 s apart (the median)",
            Expect::Passes,
            agrees(
                (1.04..=1.13).contains(&median),
                format!("median {median:.3}"),
            ),
        ),
        (
            // SE: 19 of 689 blows (2.8%) at 0.25 to 1, not rising with it;
            // 0.5 to 6% leaves room for this sample's ~240 blows.
            "power attacks 0.5 to 6% of blows, Offensive 0.25 to 1",
            Expect::Passes,
            agrees(
                (0.005..=0.06).contains(&power),
                format!("{} of {} ({:.1}%)", all_power.0, all_power.1, 100.0 * power),
            ),
        ),
        (
            // SE: 4 to 10 blows in 40 s at Offensive 0 (7.4 a pen).
            "at Offensive 0, at most 12 blows in 40 s",
            Expect::Passes,
            agrees(
                idle.iter().all(|&(n, _)| n <= 12),
                format!("blows, first at: {idle:?}"),
            ),
        ),
    ]);
}

/// A potion fighter (three `RestoreHealth01`), 400 health, `HealRate` 0,
/// hurt to `from`, against a swordsman held by `SetRestrained`; the times
/// a potion goes, and the most health reached, in `secs`.
fn potions(seed: u64, from: f32, secs: f32) -> (Vec<f32>, f32) {
    let mut f = Fight::seeded(&[], seed);
    let a = f.spawn("A", &npc("PotionFighter"), 0.0, -100.0);
    let o = f.spawn("O", &npc("Swordsman"), 0.0, 150.0);
    tough(&mut f, o);
    f.hold(o, true);
    f.run(1.0);
    f.call(
        a,
        "actor",
        "setactorvalue",
        &[Value::String("Health".into()), Value::Float(400.0)],
    );
    f.call(
        a,
        "actor",
        "restoreactorvalue",
        &[Value::String("Health".into()), Value::Float(10000.0)],
    );
    f.force_value(a, "HealRate", 0.0);
    f.run(0.5);
    let (_, most) = f.e.actor_health(a).unwrap();
    f.damage_value(a, "Health", most * (1.0 - from));
    f.fight(a, o, true);
    let potion = f.form("RestoreHealth01");
    let count = |f: &Fight| f.e.inventories.get(&a).map_or(0, |i| i.count(potion));
    let mut left = count(&f);
    let mut drinks = Vec::new();
    let mut highest = f.health(a);
    let t0 = f.t;
    while f.t - t0 < secs {
        f.run(1.0 / 30.0);
        let now = count(&f);
        if now < left {
            drinks.push(f.t - t0);
            left = now;
        }
        highest = highest.max(f.health(a));
    }
    (drinks, highest)
}

/// Potions (`research/autotest33.md`, Restore; `research/autotest31.md`).
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn restoring() {
    let above: Vec<(f32, usize)> = [0.18, 0.22, 0.30]
        .iter()
        .map(|&h| (h, potions(SEEDS[0], h, 30.0).0.len()))
        .collect();
    let low: Vec<(Vec<f32>, f32)> = SEEDS[..2].iter().map(|&s| potions(s, 0.15, 30.0)).collect();
    let rule = low
        .iter()
        .all(|(d, _)| d.len() == 2 && d[0] <= 0.6 && (2.5..=3.5).contains(&(d[1] - d[0])));
    verdict(&[
        (
            // SE: none in 30 s from 0.18 to 0.30 (autotest33).
            "no potion above the bleedout line (0.18 to 0.30), 30 s",
            Expect::Passes,
            agrees(above.iter().all(|x| x.1 == 0), format!("{above:?}")),
        ),
        (
            // SE: one at once on reaching bleedout (0.15), a second about
            // 3 s on below about 0.25, then none (0.31).
            "at 0.15: a potion at once, another 2.5 to 3.5 s on, then no more",
            Expect::Fails("step 7"),
            agrees(rule, format!("drinks, most health: {low:?}")),
        ),
    ]);
}

/// Changing target (`research/autotest31.md`, Retarget): A fights B 150
/// off; C, 500 off and held, is in combat with A. `hit`: C's fire hits A
/// every 3 s; else B is taken away at 10 s. A's target after.
fn retarget(seed: u64, hit: bool) -> (Option<String>, Option<f32>) {
    let mut f = Fight::seeded(&[], seed);
    let a = f.spawn("A", &npc("Swordsman"), 0.0, -100.0);
    let b = f.spawn("B", &npc("Swordsman"), 0.0, 50.0);
    let c = f.spawn("C", &npc("Swordsman"), 0.0, 400.0);
    for x in [a, b, c] {
        tough(&mut f, x);
    }
    f.hold(c, false);
    f.run(1.0);
    f.fight(a, b, true);
    f.fight(c, a, false);
    if hit {
        let firebolt = f.form("Firebolt");
        let (cv, av) = (f.e.object_value(c), f.e.object_value(a));
        let mut switched = None;
        for _ in 0..7 {
            f.run(3.0);
            f.call(firebolt, "spell", "cast", &[cv.clone(), av.clone()]);
            let t = f.e.combat_target(a);
            if switched.is_none() && t != Some(b) {
                let to = if t == Some(c) { "C" } else { "another" };
                switched = Some(format!("to {to} at {:.1}", f.t));
            }
        }
        (switched, None)
    } else {
        f.run(9.0);
        f.stop(&[b]);
        f.call(b, "objectreference", "disable", &[Value::Bool(false)]);
        f.call(b, "objectreference", "delete", &[]);
        let t0 = f.t;
        let took = f
            .run_until(5.0, |f| f.e.combat_target(a) == Some(c))
            .then(|| f.t - t0);
        (None, took)
    }
}

#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn retargeting() {
    let kept: Vec<Option<String>> = SEEDS[..2].iter().map(|&s| retarget(s, true).0).collect();
    let took: Vec<Option<f32>> = SEEDS[..2].iter().map(|&s| retarget(s, false).1).collect();
    verdict(&[
        (
            // SE: ten hits from 500 off didn't switch it in 30 s. Ours
            // turns on the caster (step 8's scoring should weigh it).
            "being hit by another enemy doesn't switch the target",
            Expect::Fails("step 8"),
            agrees(
                kept.iter().all(Option::is_none),
                format!("switched: {kept:?}"),
            ),
        ),
        (
            // SE: the other enemy, only in combat with it, at 0 to 1.03 s.
            "its target gone, the other enemy within 1.5 s",
            Expect::Fails("step 8"),
            agrees(
                took.iter().all(|t| t.is_some_and(|t| t <= 1.5)),
                times(&took),
            ),
        ),
    ]);
}

/// Archers (`research/autotest31.md`, BowBlade).
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn archery() {
    // An archer with a sword against a swordsman closing from the far
    // corner: the distance when it first holds the sword.
    let switch = |seed| {
        let mut f = Fight::seeded(&[], seed);
        let a = f.spawn("Archer", &npc("ArcherBlade"), -300.0, -300.0);
        let o = f.spawn("O", &npc("Swordsman"), 300.0, 300.0);
        tough(&mut f, a);
        tough(&mut f, o);
        f.run(1.0);
        f.fight(a, o, true);
        let sword = f.form("IronSword");
        f.run(1.0);
        f.run_until(15.0, |f| f.weapon(a) == Some(sword))
            .then(|| f.distance(a, o))
    };
    // A bow-only archer with the swordsman in reach: how far off it is
    // when its bow is out (as autotest31 read it: the distance at the
    // change from sheathed to drawn), within 1.5 s.
    let back = |seed| {
        let mut f = Fight::seeded(&[], seed);
        let a = f.spawn("Archer", &npc("ArcherOnly"), 0.0, -50.0);
        let o = f.spawn("O", &npc("Swordsman"), 0.0, 50.0);
        tough(&mut f, a);
        tough(&mut f, o);
        f.run(1.0);
        f.fight(a, o, true);
        f.run_until(1.5, |f| f.e.actor_ref(a).is_some_and(|x| x.weapon_out))
            .then(|| f.distance(a, o))
    };
    let at: Vec<Option<f32>> = SEEDS[..2].iter().map(|&s| switch(s)).collect();
    let off: Vec<Option<f32>> = SEEDS.iter().map(|&s| back(s)).collect();
    verdict(&[
        (
            // SE: the sword at 132 to 164 off, 5.7 to 6.7 s in.
            "an archer takes its sword once the swordsman is within 250",
            Expect::Fails("step 5"),
            agrees(
                at.iter().all(|d| d.is_some_and(|d| d < 250.0)),
                format!("at {}", times(&at)),
            ),
        ),
        (
            // SE: 261 to 273 off when its bow was out, within 0.6 s. It
            // backs off before drawing (step 3c: a decision point at once,
            // at Fallback Mult 0.65).
            "a bow-only archer is past 250 off when its bow is out, within 1.5 s",
            Expect::Passes,
            agrees(
                off.iter().all(|d| d.is_some_and(|d| d > 250.0)),
                format!("at {}", times(&off)),
            ),
        ),
    ]);
}

/// Weapons on the floor (`research/autotest31.md`, FloorWeapons): a
/// swordsman whose sword was taken, a sword and a dagger lying; or a dagger
/// in hand and a sword lying.
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn floor_weapons() {
    let pickup = |seed, in_hand: bool| {
        let mut f = Fight::seeded(&[], seed);
        let a = f.spawn("A", &npc("Swordsman"), 0.0, -150.0);
        let o = f.spawn("O", &npc("Swordsman"), 0.0, 150.0);
        tough(&mut f, a);
        tough(&mut f, o);
        f.run(1.0);
        f.remove_item(a, "IronSword", 1);
        if in_hand {
            f.add_item(a, "IronDagger", 1);
            f.put("IronSword", 300.0, -150.0);
        } else {
            f.put("IronSword", 100.0, -150.0);
            f.put("IronDagger", -300.0, 250.0);
        }
        f.run(1.5);
        f.fight(a, o, true);
        let sword = f.form("IronSword");
        let t0 = f.t;
        f.run_until(if in_hand { 30.0 } else { 15.0 }, |f| {
            f.weapon(a) == Some(sword)
        })
        .then(|| f.t - t0)
    };
    let near: Vec<Option<f32>> = SEEDS[..2].iter().map(|&s| pickup(s, false)).collect();
    let kept: Vec<Option<f32>> = SEEDS[..2].iter().map(|&s| pickup(s, true)).collect();
    verdict(&[
        (
            // SE: the nearer (the sword, 100 off) at 4.6 to 5.2 s.
            "unarmed, the sword 100 off taken up 3.5 to 7.5 s in",
            Expect::Fails("step 7"),
            agrees(
                near.iter()
                    .all(|t| t.is_some_and(|t| (3.5..=7.5).contains(&t))),
                times(&near),
            ),
        ),
        (
            // SE: with a dagger in hand, a sword 300 off left alone, 60 s.
            "a dagger in hand, a sword lying left alone, 30 s",
            Expect::Passes,
            agrees(kept.iter().all(|t| t.is_none()), times(&kept)),
        ),
    ]);
}

/// The Vigilant's healing (`research/autotest30.md`, Healing;
/// `known_ambiguities/npc-healing.md`): 600 health, `HealRate` 0, hurt to
/// 0.18, against a swordsman (as autotest30's pen 1, healed at 4.4 s, and
/// rose no higher than about 0.25).
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn vigilant_healing() {
    let run = |seed| {
        let mut f = Fight::seeded(&[], seed);
        let v = f.spawn("Vigilant", "EncVigilantOfStendarr01NordF", 0.0, -150.0);
        let o = f.spawn("O", &npc("Swordsman"), 0.0, 150.0);
        tough(&mut f, o);
        f.run(1.5);
        f.call(
            v,
            "actor",
            "setactorvalue",
            &[Value::String("Health".into()), Value::Float(600.0)],
        );
        f.call(
            v,
            "actor",
            "restoreactorvalue",
            &[Value::String("Health".into()), Value::Float(10000.0)],
        );
        f.force_value(v, "HealRate", 0.0);
        f.run(0.5);
        let (_, most) = f.e.actor_health(v).unwrap();
        f.damage_value(v, "Health", most * 0.82);
        f.fight(o, v, true);
        let t0 = f.t;
        let mut highest: f32 = 0.0;
        let mut first = None;
        while f.t - t0 < 30.0 {
            f.run(1.0 / 30.0);
            if first.is_none()
                && f.of("Vigilant")
                    .iter()
                    .any(|l| l.contains("casts") && l.contains("Heal"))
            {
                first = Some(f.t - t0);
            }
            if first.is_some() {
                highest = highest.max(f.health(v));
            }
        }
        (first, highest)
    };
    let r: Vec<(Option<f32>, f32)> = SEEDS[..2].iter().map(|&s| run(s)).collect();
    verdict(&[(
        // SE: healed at 4.4 s (0.178), the rise stopping near 0.25; 0.40 a
        // margin for heals landing as a fight goes on.
        "the Vigilant heals within 20 s from 0.18, and no higher than 0.40",
        Expect::Passes,
        agrees(
            r.iter()
                .all(|&(t, h)| t.is_some_and(|t| t <= 20.0) && h <= 0.40),
            format!("first heal, most health after: {r:?}"),
        ),
    )]);
}

/// A graph variable of `a`'s, as `GetAnimationVariableFloat` reads it.
fn anim(f: &mut Fight, a: FormId, name: &str) -> f32 {
    f.e.anim_variable(a, name)
}

/// Casts our setup spell `edid` from `by` at `at`, as a script would.
fn cast(f: &mut Fight, edid: &str, by: FormId, at: FormId) {
    let spell = f.form(edid);
    let (b, t) = (f.e.object_value(by), f.e.object_value(at));
    f.call(spell, "spell", "cast", &[b, t]);
}

/// What a stagger (or a disarm) does to A over `secs`, polled each frame:
/// when `IsStaggering` turns on (with `staggerMagnitude` then) and off,
/// when `bEquipOK` turns off and on, when the sword is lost and when the
/// next weapon comes, from the action. `take`: remove the sword once the
/// stagger shows (1) or once it has ended (2).
#[derive(Debug, Default)]
struct Staggered {
    on: Option<(f32, f32)>,
    off: Option<f32>,
    ok_off: Option<f32>,
    ok_on: Option<f32>,
    lost: Option<f32>,
    armed: Option<f32>,
}

fn watch_stagger(f: &mut Fight, a: FormId, secs: f32, take: u8) -> Staggered {
    let sword = f.form("IronSword");
    let mut s = Staggered::default();
    let t0 = f.t;
    let mut taken = false;
    while f.t - t0 < secs {
        f.run(1.0 / 30.0);
        let t = f.t - t0;
        let stag = anim(f, a, "IsStaggering") != 0.0;
        let ok = anim(f, a, "bEquipOK") != 0.0;
        if s.on.is_none() && stag {
            s.on = Some((t, anim(f, a, "staggerMagnitude")));
        }
        if s.on.is_some() && s.off.is_none() && !stag {
            s.off = Some(t);
        }
        if s.ok_off.is_none() && !ok {
            s.ok_off = Some(t);
        }
        if s.ok_off.is_some() && s.ok_on.is_none() && ok {
            s.ok_on = Some(t);
        }
        let held = f.weapon(a);
        if s.lost.is_none() && held != Some(sword) {
            s.lost = Some(t);
        }
        if s.lost.is_some() && s.armed.is_none() && held.is_some() {
            s.armed = Some(t);
        }
        let due = match take {
            1 => s.on.is_some(),
            2 => s.off.is_some(),
            _ => false,
        };
        if due && !taken {
            taken = true;
            f.remove_item(a, "IronSword", 1);
        }
    }
    s
}

/// Staggers and the disarm's hold (`research/autotest34.md`, Hold).
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn staggering() {
    let run = |seed, spell: &str, secs, take, no_stagger: bool| {
        let (mut f, a, o) = rearm_setup(seed);
        if no_stagger {
            f.call(
                a,
                "objectreference",
                "setanimationvariablebool",
                &[Value::String("bNoStagger".into()), Value::Bool(true)],
            );
        }
        cast(&mut f, spell, o, a);
        watch_stagger(&mut f, a, secs, take)
    };
    let seeds = &SEEDS[..2];
    let disarm: Vec<_> = seeds
        .iter()
        .map(|&s| run(s, "VrmFightDisarm", 5.0, 0, false))
        .collect();
    let no_stagger: Vec<_> = seeds
        .iter()
        .map(|&s| run(s, "VrmFightDisarm", 4.0, 0, true))
        .collect();
    let strong: Vec<_> = seeds
        .iter()
        .map(|&s| run(s, "VrmFightStagger90", 5.0, 0, false))
        .collect();
    let at_start: Vec<_> = seeds
        .iter()
        .map(|&s| run(s, "VrmFightStagger50", 4.0, 1, false))
        .collect();
    let at_end: Vec<_> = seeds
        .iter()
        .map(|&s| run(s, "VrmFightStagger90", 6.0, 2, false))
        .collect();
    let after_loss = |s: &Staggered| s.armed.zip(s.lost).map(|(a, l)| a - l);
    verdict(&[
        (
            // SE: on 0.42 s after the cast, magnitude 1.00, in all 6 pens.
            "a disarm staggers at magnitude 1",
            Expect::Fails("step 5"),
            agrees(
                disarm
                    .iter()
                    .all(|s| s.on.is_some_and(|(t, m)| t <= 1.0 && m >= 0.95)),
                format!("{disarm:?}"),
            ),
        ),
        (
            // SE: `bEquipOK` off 0.44 to 3.01 s; the dagger 0.13 to 0.15 s
            // after it returned.
            "a disarmed fighter's dagger waits for bEquipOK (off 2 s or more, then within 0.4 s)",
            Expect::Fails("step 5"),
            agrees(
                disarm.iter().all(|s| match (s.ok_off, s.ok_on, s.armed) {
                    (Some(off), Some(on), Some(armed)) => {
                        on - off >= 2.0 && armed >= on - 0.05 && armed - on <= 0.4
                    }
                    _ => false,
                }),
                format!("{disarm:?}"),
            ),
        ),
        (
            // SE: with `bNoStagger` set, no stagger and no loss, 5 pens.
            "with bNoStagger set, a disarm takes nothing",
            Expect::Fails("step 5"),
            agrees(
                no_stagger
                    .iter()
                    .all(|s| s.lost.is_none() && s.on.is_none()),
                format!("{no_stagger:?}"),
            ),
        ),
        (
            // SE: on at 0.29 to 0.30 s, off at 3.25 to 3.27 (2.96 s), and
            // `bEquipOK` off throughout.
            "a 0.9 stagger lasts 2.6 to 3.3 s, bEquipOK off through it",
            Expect::Passes,
            agrees(
                strong
                    .iter()
                    .all(|s| match (s.on, s.off, s.ok_off, s.ok_on) {
                        (Some((on, _)), Some(off), Some(ok_off), Some(ok_on)) => {
                            (2.6..=3.3).contains(&(off - on))
                                && ok_off <= on + 0.1
                                && ok_on >= off - 0.1
                        }
                        _ => false,
                    }),
                format!("{strong:?}"),
            ),
        ),
        (
            // SE: the stagger cut short 0.3 to 0.4 s after the removal; the
            // dagger 0.20 to 0.31 s after the loss.
            "the sword taken at a stagger's start: the dagger within 0.6 s",
            Expect::Fails("step 5"),
            agrees(
                at_start
                    .iter()
                    .all(|s| after_loss(s).is_some_and(|d| d <= 0.6)),
                format!("{at_start:?}"),
            ),
        ),
        (
            // SE: the dagger 0.25 to 0.40 s after the loss.
            "the sword taken once a stagger ends: the dagger within 0.6 s",
            Expect::Fails("step 5"),
            agrees(
                at_end
                    .iter()
                    .all(|s| after_loss(s).is_some_and(|d| d <= 0.6)),
                format!("{at_end:?}"),
            ),
        ),
    ]);
}

/// Fleeing (`known_ambiguities/combat-fleeing.md`: autotest4, 22, 23).
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn fleeing() {
    // `who` set on by `by` (both ways), 250 apart, `by` made tough or
    // not; `health` sets `who`'s health, and that fraction left of it
    // after 1.5 s, as the probes did. Whether and when it flees in `secs`.
    let run = |seed, who: &str, by: &str, tough_by: bool, health: Option<(f32, f32)>, secs| {
        let mut f = Fight::seeded(&[], seed);
        let a = f.spawn("A", &npc(who), 0.0, -125.0);
        let b = f.spawn("B", &npc(by), 0.0, 125.0);
        if tough_by {
            tough(&mut f, b);
        }
        if let Some((most, _)) = health {
            f.force_value(a, "Health", most);
            f.call(
                a,
                "actor",
                "restoreactorvalue",
                &[Value::String("Health".into()), Value::Float(10000.0)],
            );
        }
        f.run(1.5);
        if let Some((most, frac)) = health.filter(|h| h.1 < 1.0) {
            f.damage_value(a, "Health", most * (1.0 - frac));
        }
        f.fight(b, a, true);
        let t0 = f.t;
        f.run_until(secs, |f| f.e.is_fleeing(a)).then(|| f.t - t0)
    };
    let coward: Vec<_> = SEEDS[..2]
        .iter()
        .map(|&s| run(s, "Coward", "Brute", true, None, 3.0))
        .collect();
    let average = |health| -> Vec<_> {
        SEEDS
            .iter()
            .map(|&s| run(s, "Average", "Level20Fighter", false, Some(health), 12.0))
            .collect()
    };
    let unharmed = average((300.0, 1.0));
    let at_40 = average((300.0, 0.4));
    let at_18: Vec<_> = SEEDS
        .iter()
        .map(|&s| {
            run(
                s,
                "Average",
                "Level20Fighter",
                false,
                Some((3000.0, 0.18)),
                20.0,
            )
        })
        .collect();
    verdict(&[
        (
            // SE (autotest4): a coward set on by a level 50 brute fled at
            // once.
            "a coward flees a brute within 1 s",
            Expect::Passes,
            agrees(
                coward.iter().all(|t| t.is_some_and(|t| t <= 1.0)),
                times(&coward),
            ),
        ),
        (
            // SE (autotest22): an Average NPC at 300 health, unharmed, set
            // on a level 20 fighter, didn't flee in 12 s, its health
            // falling to 72%. The fighter (no autocalc) has 50 health.
            "an unharmed Average at 300 doesn't flee a level 20 fighter, 12 s",
            Expect::Passes,
            agrees(unharmed.iter().all(Option::is_none), times(&unharmed)),
        ),
        (
            // SE (autotest22): the same at 40%, falling to 18%.
            "an Average at 40% of 300 doesn't flee a level 20 fighter, 12 s",
            Expect::Passes,
            agrees(at_40.iter().all(Option::is_none), times(&at_40)),
        ),
        (
            // SE (autotest23): an Average NPC at 18% of 3000 fought on for
            // 20 s, `IsFleeing` 0.
            "an Average at 18% of 3000 doesn't flee a level 20 fighter, 20 s",
            Expect::Passes,
            agrees(at_18.iter().all(Option::is_none), times(&at_18)),
        ),
    ]);
}

/// Wards (`known_ambiguities/wards.md`: autotest22, 23): a Vigilant held
/// 700 from a held fire warlock casting at it.
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn warding() {
    let run = |seed| {
        let mut f = Fight::seeded(&["WarlockFaction", "VigilantOfStendarrFaction"], seed);
        let v = f.spawn("Vigilant", "EncVigilantOfStendarr01NordF", 0.0, -350.0);
        let w = f.spawn("Warlock", "EncWarlockFire03BretonM", 0.0, 350.0);
        tough(&mut f, v);
        tough(&mut f, w);
        f.hold(v, false);
        f.hold(w, false);
        f.run(1.0);
        f.fight(w, v, true);
        let mut most: f32 = 0.0;
        let mut hits = 0;
        let t0 = f.t;
        while f.t - t0 < 15.0 {
            f.run(1.0 / 30.0);
            most = most.max(f.e.actor_value_named(v, "WardPower"));
        }
        hits += f
            .of("Vigilant")
            .iter()
            .filter(|l| l.contains("hit by Warlock"))
            .count();
        (most, hits)
    };
    let r: Vec<(f32, usize)> = SEEDS[..2].iter().map(|&s| run(s)).collect();
    verdict(&[(
        // SE: `WardPower` 0 throughout 15 s, with 21 to 43 magicka and with
        // 300; held by `SetDontMove` (the note suspects the hold).
        "a held Vigilant doesn't ward a held fire warlock's spells, 15 s",
        Expect::Fails("step 6a"),
        agrees(
            r.iter().all(|&(w, _)| w == 0.0),
            format!("most WardPower, hits taken: {r:?}"),
        ),
    )]);
}

/// Disarm's level cap (`known_ambiguities/disarm.md`: autotest28): our
/// Disarm (12) at a level 15 fighter mid-swing.
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn disarm_cap() {
    let run = |seed| {
        let mut f = Fight::seeded(&[], seed);
        let a = f.spawn("A", &npc("Level15Swordsman"), 0.0, -100.0);
        let o = f.spawn("O", &npc("Swordsman"), 0.0, 150.0);
        tough(&mut f, a);
        tough(&mut f, o);
        f.hold(o, false);
        f.run(1.0);
        f.fight(a, o, true);
        assert!(f.run_until_swing(a, 15.0));
        cast(&mut f, "VrmFightDisarm", o, a);
        f.run(3.0);
        let sword = f.form("IronSword");
        f.weapon(a) == Some(sword)
    };
    let kept: Vec<bool> = SEEDS[..2].iter().map(|&s| run(s)).collect();
    verdict(&[(
        // SE: magnitude 12 at level 15 fighters mid-swing: 0 of 3 disarmed.
        "Disarm (12) leaves a level 15 fighter's sword",
        Expect::Passes,
        agrees(kept.iter().all(|&k| k), format!("kept: {kept:?}")),
    )]);
}

/// NPCs' arrows (`known_ambiguities/combat-state.md`: autotest3, the
/// archer's 40 arrows all there after; autotest31, none used in 40 s).
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn arrows() {
    let run = |seed| {
        let mut f = Fight::seeded(&[], seed);
        let a = f.spawn("Archer", &npc("ArcherOnly"), 0.0, -400.0);
        let o = f.spawn("O", &npc("Swordsman"), 0.0, 400.0);
        tough(&mut f, a);
        tough(&mut f, o);
        f.hold(o, false);
        f.run(1.0);
        let arrow = f.form("IronArrow");
        let count = |f: &Fight| f.e.inventories.get(&a).map_or(0, |i| i.count(arrow));
        let before = count(&f);
        f.fight(a, o, true);
        f.run(20.0);
        let shots = f
            .of("O")
            .iter()
            .filter(|l| l.contains("hit by Archer with HuntingBow"))
            .count();
        (shots, before - count(&f))
    };
    let r: Vec<(usize, i32)> = SEEDS[..2].iter().map(|&s| run(s)).collect();
    verdict(&[(
        // SE: arrows landed, none used up.
        "an archer's arrows land and aren't used up, 20 s",
        Expect::Passes,
        agrees(
            r.iter().all(|&(shots, used)| shots > 0 && used == 0),
            format!("arrows landed, used: {r:?}"),
        ),
    )]);
}

/// Assistance (`known_ambiguities/combat-assistance.md`: autotest4): an
/// Enemy sets on a Victim; a helper of autotest4's placed 500 off; whether
/// it is fighting the Enemy 8 s later. The warehouse holds no 2500 or 5000
/// (SE: joined from 2500, not from 5000).
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn assisting() {
    let run = |seed, helper: &str| {
        let mut f = Fight::seeded(&[], seed);
        let v = f.spawn("Victim", &npc("Victim"), 0.0, -150.0);
        let e = f.spawn("Enemy", &npc("Enemy"), 0.0, 150.0);
        let h = f.spawn("Helper", &npc(helper), 500.0, -150.0);
        for x in [v, e, h] {
            f.force_value(x, "Health", 3000.0);
            f.call(
                x,
                "actor",
                "restoreactorvalue",
                &[Value::String("Health".into()), Value::Float(3000.0)],
            );
        }
        f.run(1.0);
        f.fight(e, v, false);
        f.run(8.0);
        f.e.combat_target(h) == Some(e)
    };
    let cases = [
        // (helper, SE: joined)
        ("HelperAllyAllies", true),
        ("HelperAllyNobody", false),
        ("HelperFriendAllies", false),
        ("HelperFriendFriends", true),
    ];
    let r: Vec<(&str, bool, Vec<bool>)> = cases
        .iter()
        .map(|&(h, want)| (h, want, SEEDS[..2].iter().map(|&s| run(s, h)).collect()))
        .collect();
    // A Group member (friendly to its own faction) struck by another's
    // Firebolt, 2 s apart, 8 times: SE never turned on it (autotest4, 5).
    let hits = |seed| {
        let mut f = Fight::seeded(&[], seed);
        let a = f.spawn("A", &npc("GroupMember"), 0.0, -250.0);
        let b = f.spawn("B", &npc("GroupMember"), 0.0, 200.0);
        for x in [a, b] {
            f.force_value(x, "Health", 3000.0);
            f.call(
                x,
                "actor",
                "restoreactorvalue",
                &[Value::String("Health".into()), Value::Float(3000.0)],
            );
        }
        f.run(1.0);
        let firebolt = f.form("Firebolt");
        let (av, bv) = (f.e.object_value(a), f.e.object_value(b));
        let mut turned = None;
        for k in 0..8 {
            f.call(firebolt, "spell", "cast", &[av.clone(), bv.clone()]);
            f.run(2.0);
            if turned.is_none() && f.e.combat_target(b) == Some(a) {
                turned = Some(k + 1);
            }
        }
        let landed = f.of("B").iter().filter(|l| l.contains("hit by A")).count();
        (turned, landed)
    };
    let friendly: Vec<(Option<usize>, usize)> = SEEDS[..2].iter().map(|&s| hits(s)).collect();
    verdict(&[
        (
            // SE, 8 s on from 500 off: an ally helping allies joined and a
            // friend helping friends; an ally helping nobody and a friend
            // helping only allies didn't.
            "helpers 500 off join as their relation and assistance say",
            Expect::Passes,
            agrees(
                r.iter().all(|(_, want, got)| got.iter().all(|g| g == want)),
                format!("{r:?}"),
            ),
        ),
        (
            // SE: never turned on the caster in 8 casts. Ours: every hit
            // starts a fight (`combat-assistance.md`, Friendly hits).
            "a member struck by its own faction's fire bolts doesn't turn on the caster",
            Expect::Fails("step 8"),
            agrees(
                friendly.iter().all(|&(t, n)| t.is_none() && n > 0),
                format!("turned at cast, hits landed: {friendly:?}"),
            ),
        ),
    ]);
}

/// Closing in (`known_ambiguities/combat-movement.md`: autotest27): two
/// fighters fighting, one moved 1200 off (the warehouse's room; SE moved
/// them 1500 and 2500): the other closes, never sprinting (as the
/// `IsSprinting` condition reads it). In open floor, as SE's were: the
/// lane north from x 0 has nothing in it (placed at -600 and -450, the
/// second landed in a wall the navmesh runs under, `NorRmBgWallSide01`).
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn closing_in() {
    let run = |seed| {
        let mut f = Fight::seeded(&[], seed);
        let a = f.spawn("A", &npc("Level15Swordsman"), 0.0, -300.0);
        let b = f.spawn("B", &npc("Level15Swordsman"), 0.0, -150.0);
        tough(&mut f, a);
        tough(&mut f, b);
        f.run(1.0);
        f.fight(a, b, true);
        f.run(3.0);
        f.hold(b, false);
        let at =
            f.e.nav
                .floor_below(f.e.ref_position(a).unwrap() + Vec3::new(0.0, 1200.0, 50.0));
        f.e.move_ref(b, b, at, Vec3::ZERO);
        let mut sprinted = false;
        let t0 = f.t;
        let closed = f.run_until(15.0, |f| {
            sprinted |= f.e.actor_ref(a).is_some_and(|x| x.sprinting);
            f.distance(a, b) < 250.0
        });
        (closed.then(|| f.t - t0), sprinted)
    };
    let r: Vec<(Option<f32>, bool)> = SEEDS[..2].iter().map(|&s| run(s)).collect();
    verdict(&[(
        // SE: ran or walked to close 1500 and 2500, never sprinting. Ours
        // never sprints. (Stuck 15 s in one seed of two, 2026-11-29: the
        // fighters were placed with a wall between them, and the slide
        // kept one against it; both fixed 2026-12-02.)
        "a fighter closes 1200 to its target without sprinting, within 15 s",
        Expect::Passes,
        agrees(
            r.iter().all(|&(t, s)| t.is_some() && !s),
            format!("closed after, sprinted: {r:?}"),
        ),
    )]);
}

/// Y's combat states in order, with the time each began (s from Y's
/// placing), and when it first targeted E: read every 0.25 s.
#[derive(Debug)]
struct Stances {
    states: Vec<(CombatState, f32)>,
    targets_e: Option<f32>,
}

/// The setups of autotest35's SharedKnowledge (`research/autotest35.md`).
#[derive(Clone, Copy)]
enum Shared {
    /// Y alone with E, `y` from the pen's centre as SE's (E at (0, 50) or
    /// (300, 300): 460 or 850 from Y).
    Alone { far: bool },
    /// X fights E 150 off, Y 850 from E.
    Ally,
    /// E invisible (the vanilla `Invisibility`) and restrained, alone with
    /// Y, 460 off.
    Unseen,
}

/// Red fighters X and Y and a Green fighter E (Red takes Green as an
/// enemy; Y's assistance 0, so it never comes to an ally's aid), placed as
/// autotest35 placed them; Y placed last and read from then for `secs`.
/// The fight, if any, starts 1.375 s after Y's placing, as in SE.
fn shared_run(seed: u64, setup: Shared, secs: f32) -> Stances {
    let mut f = Fight::seeded(&[&faction("Watchers")], seed);
    let red = npc("RedFighter");
    let green = npc("GreenFighter");
    let (ex, ey) = match setup {
        Shared::Alone { far: false } | Shared::Unseen => (0.0, 50.0),
        _ => (300.0, 300.0),
    };
    let e = f.spawn("E", &green, ex, ey);
    tough(&mut f, e);
    let x = matches!(setup, Shared::Ally).then(|| f.spawn("X", &red, 300.0, 150.0));
    if let Some(x) = x {
        tough(&mut f, x);
    }
    if matches!(setup, Shared::Unseen) {
        f.hold(e, true);
        let spell = f.form("Invisibility");
        let ev = f.e.object_value(e);
        f.call(spell, "spell", "cast", &[ev.clone(), ev]);
    }
    f.run(1.5);
    let y = f.spawn("Y", &red, -300.0, -300.0);
    tough(&mut f, y);
    let mut s = Stances {
        states: Vec::new(),
        targets_e: None,
    };
    let t0 = f.t;
    let mut fought = false;
    while f.t - t0 < secs {
        let t = f.t - t0;
        if !fought && t >= 1.375 {
            fought = true;
            if let Some(x) = x {
                f.fight(x, e, true);
            }
        }
        let state = f.e.combat_state(y);
        if s.states.last().is_none_or(|&(last, _)| last != state) {
            s.states.push((state, t));
        }
        if s.targets_e.is_none() && f.e.combat_target(y) == Some(e) {
            s.targets_e = Some(t);
        }
        f.run(0.25);
    }
    s
}

/// Shared knowledge (`research/autotest35.md`, SharedKnowledge;
/// autotest31's round 2, `research/autotest31.md`, which it supersedes).
/// autotest35 found no sign of a side sharing what it knows: a Red Y went
/// straight to fighting a Green E it could see, alone or with an ally
/// fighting E, at 460 or 850, 0.9 to 1.6 s after its placing, often
/// before the ally's fight began; an invisible, restrained E alone with Y
/// was never found. autotest31's "alone, it searched first" didn't come
/// again (0 of 10): its 3 × 3 pens leaked a fight's noise
/// (`research/pens25.md`). What an ally's knowledge of an unseen enemy
/// does stays open (autotest35's X dropped its invisible target).
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn shared_knowledge() {
    let seen = [
        Shared::Alone { far: false },
        Shared::Alone { far: true },
        Shared::Ally,
    ];
    let straight: Vec<Stances> = seen
        .iter()
        .flat_map(|&setup| SEEDS[..2].iter().map(move |&s| shared_run(s, setup, 6.0)))
        .collect();
    let unseen: Vec<Stances> = SEEDS[..2]
        .iter()
        .map(|&s| shared_run(s, Shared::Unseen, 25.0))
        .collect();
    // The states after None, in order.
    let seq = |s: &Stances| -> Vec<CombatState> {
        s.states
            .iter()
            .map(|&(c, _)| c)
            .filter(|&c| c != CombatState::None)
            .collect()
    };
    verdict(&[
        (
            // SE: 15 pens of 15 (alone at 460 or 850, or with X fighting
            // E) fighting E first, 0.88 to 1.56 s after the placing, no
            // search first. Tolerance: within 2.5 s (SE's events came
            // through a script).
            "a Red goes straight to fighting a Green it sees, ally or not, within 2.5 s",
            Expect::Passes,
            agrees(
                straight.iter().all(|s| {
                    seq(s).first() == Some(&CombatState::Fighting)
                        && s.targets_e.is_some_and(|t| t <= 2.5)
                }),
                format!("{straight:?}"),
            ),
        ),
        (
            // SE: 4 pens of 4 never in combat in 25 s.
            "an invisible, restrained Green 460 off is never found, 25 s",
            Expect::Passes,
            agrees(
                unseen.iter().all(|s| seq(s).is_empty()),
                format!("{unseen:?}"),
            ),
        ),
    ]);
}

/// Hands drawn in a fight (`known_ambiguities/combat-conditions.md`:
/// autotest23, DrawnHands): a Red fighter with a torch or a shield equipped
/// by script, fighting a held target 150 off, read 3 s on.
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn drawn_hands() {
    let run = |seed, offhand: &str| {
        let mut f = Fight::seeded(&[&faction("Watchers")], seed);
        let n = f.spawn("N", &npc("RedFighter"), 0.0, -100.0);
        let t = f.spawn("T", &npc("Unarmed"), 0.0, 150.0);
        tough(&mut f, n);
        tough(&mut f, t);
        f.hold(t, false);
        f.add_item(n, offhand, 1);
        let item = f.form(offhand);
        let iv = f.e.object_value(item);
        f.call(
            n,
            "actor",
            "equipitem",
            &[iv, Value::Bool(false), Value::Bool(true)],
        );
        f.run(1.0);
        f.fight(n, t, false);
        f.run(3.0);
        (
            f.e.combat_state(n),
            f.e.weapon_drawn(n),
            f.e.torch_out(n),
            f.e.shield_out(n),
        )
    };
    let torch: Vec<_> = SEEDS[..2].iter().map(|&s| run(s, "Torch01")).collect();
    let shield: Vec<_> = SEEDS[..2]
        .iter()
        .map(|&s| run(s, "ArmorIronShield"))
        .collect();
    verdict(&[
        (
            // SE: fighting, drawn, `IsTorchOut` 1.
            "a fighter's torch is out in a fight",
            Expect::Passes,
            agrees(
                torch
                    .iter()
                    .all(|&(c, d, t, _)| c == CombatState::Fighting && d && t),
                format!("state, drawn, torch out, shield out: {torch:?}"),
            ),
        ),
        (
            // SE: fighting, drawn, `IsShieldOut` 1.
            "a fighter's shield is out in a fight",
            Expect::Passes,
            agrees(
                shield
                    .iter()
                    .all(|&(c, d, _, s)| c == CombatState::Fighting && d && s),
                format!("state, drawn, torch out, shield out: {shield:?}"),
            ),
        ),
    ]);
}

/// A fight between factions made allies (autotest22, FightAfterAlly): Red
/// and Green fighters 300 apart fighting 3 s, then
/// `RedFaction.SetAlly(GreenFaction, true, true)`; SE: both still fighting
/// each second for 8 s.
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn allied_mid_fight() {
    let run = |seed| {
        let mut f = Fight::seeded(&[&faction("Watchers")], seed);
        let a = f.spawn("A", &npc("RedFighter"), 0.0, -150.0);
        let b = f.spawn("B", &npc("GreenFighter"), 0.0, 150.0);
        tough(&mut f, a);
        tough(&mut f, b);
        f.run(1.0);
        f.fight(a, b, true);
        f.run(3.0);
        let (red, green) = (f.form(&faction("Red")), f.form(&faction("Green")));
        let gv = f.e.object_value(green);
        f.call(
            red,
            "faction",
            "setally",
            &[gv, Value::Bool(true), Value::Bool(true)],
        );
        let mut states = Vec::new();
        for _ in 0..8 {
            f.run(1.0);
            states.push((f.e.combat_state(a) as u8, f.e.combat_state(b) as u8));
        }
        states
    };
    let r: Vec<Vec<(u8, u8)>> = SEEDS[..2].iter().map(|&s| run(s)).collect();
    verdict(&[(
        // `known_ambiguities/combat-assistance.md`: fights go on.
        "Red and Green made allies mid-fight still fight, 8 s",
        Expect::Passes,
        agrees(
            r.iter().flatten().all(|&s| s == (1, 1)),
            format!("states by second: {r:?}"),
        ),
    )]);
}

/// Helping the player (`known_ambiguities/followers.md`,
/// `combat-assistance.md`): a Red fighter 400 off attacks the player, and
/// the helper (aggression 1, confidence 3, a sword) stands 300 off.
/// autotest21's Teammate: a helper of friends and allies made a teammate
/// joined, fighting the foe each second from 2 s on. autotest23's
/// FollowerHelp: a `CurrentFollowerFaction` member (rank 0, no teammate),
/// helping friends and allies or allies only, joined within 8 s. And
/// autotest23's AttackOnSightAggression (`known_ambiguities/factions.md`):
/// an aggression 1 Red (a plugin faction tracking no crime, with no
/// relation to the player) detected the player 400 off and didn't attack.
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn helping_the_player() {
    #[derive(Clone, Copy, Debug)]
    enum How {
        Teammate,
        Follower(&'static str),
    }
    let run = |seed, how: How| {
        let mut f = Fight::seeded(&[], seed);
        f.place_player(0.0, 0.0);
        f.force_value(PLAYER_REF, "Health", 5000.0);
        f.call(
            PLAYER_REF,
            "actor",
            "restoreactorvalue",
            &[Value::String("Health".into()), Value::Float(5000.0)],
        );
        let helper = match how {
            How::Teammate => "Helper",
            How::Follower(h) => h,
        };
        let h = f.spawn("H", &npc(helper), -300.0, 0.0);
        let a = f.spawn("A", &npc("RedFighter"), 400.0, 0.0);
        tough(&mut f, a);
        tough(&mut f, h);
        match how {
            How::Teammate => {
                f.call(
                    h,
                    "actor",
                    "setplayerteammate",
                    &[Value::Bool(true), Value::Bool(true)],
                );
            }
            How::Follower(_) => {
                let ff = f.form("CurrentFollowerFaction");
                let fv = f.e.object_value(ff);
                f.call(h, "actor", "addtofaction", &[fv]);
            }
        }
        f.run(2.0);
        f.fight(a, PLAYER_REF, false);
        let t0 = f.t;
        let joined = f
            .run_until(8.0, |f| f.e.combat_target(h) == Some(a))
            .then(|| f.t - t0);
        (joined, f.e.combat_target(a) == Some(PLAYER_REF))
    };
    let mates: Vec<_> = SEEDS[..2].iter().map(|&s| run(s, How::Teammate)).collect();
    let followers: Vec<_> = ["Helper", "HelperAllies"]
        .iter()
        .flat_map(|&h| SEEDS[..2].iter().map(move |&s| run(s, How::Follower(h))))
        .collect();
    // A Red 400 from the player, left alone 8 s.
    let lone = |seed| {
        let mut f = Fight::seeded(&[], seed);
        f.place_player(0.0, 0.0);
        let a = f.spawn("A", &npc("RedFighter"), 400.0, 0.0);
        f.run(8.0);
        (f.e.detects(a, PLAYER_REF), f.e.combat_target(a))
    };
    let alone: Vec<_> = SEEDS[..2].iter().map(|&s| lone(s)).collect();
    verdict(&[
        (
            // SE: detected, not attacked. Ours attacks: the rule is kept
            // so that bandits (aggression 1, no relation to the player)
            // attack (`factions.md`, open).
            "an aggressive Red of no relation to the player doesn't attack it, 8 s",
            Expect::Fails("step 8"),
            agrees(
                alone.iter().all(|&(d, t)| d && t.is_none()),
                format!("detects, target: {alone:?}"),
            ),
        ),
        (
            // SE: the teammate fighting the foe at the first reading, 2 s
            // after the attack (`GetCombatState` 1 each second after).
            // Ours joins at once since teammates are spared the aggression
            // rule (`factions.md`; it attacked the player before, fixed
            // 2026-12-01).
            "a teammate takes on the player's attacker within 2 s",
            Expect::Passes,
            agrees(
                mates
                    .iter()
                    .all(|&(j, at)| j.is_some_and(|t| t <= 2.0) && at),
                format!("joined after, attacker on the player: {mates:?}"),
            ),
        ),
        (
            // SE: both kinds of helper fighting the attacker 8 s on.
            "a follower-faction member takes on the player's attacker, 8 s",
            Expect::Passes,
            agrees(
                followers.iter().all(|&(j, at)| j.is_some() && at),
                format!("joined after, attacker on the player: {followers:?}"),
            ),
        ),
    ]);
}

/// NPCs' staffs (`known_ambiguities/staffs.md`: autotest22, NpcStaff;
/// autotest23, NpcStaffs): a fire warlock without its spells, a dagger
/// carried, given a staff by `EquipItem`, set on a held target 500 off for
/// 10 s; the staff's charge (either hand) at the start and end, which hand
/// holds it, and the casts.
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn npc_staffs() {
    #[derive(Debug)]
    struct Staffed {
        left: bool,
        spent: f32,
        /// Casting begun, as polled.
        casts: usize,
        /// `OnSpellCast` events.
        events: usize,
    }
    let run = |seed, staff: &str, mod50: bool| {
        let mut f = Fight::seeded(&["WarlockFaction"], seed);
        let s = f.spawn("S", "EncWarlockFire03BretonM", 0.0, -250.0);
        let t = f.spawn("T", &npc("Unarmed"), 0.0, 250.0);
        tough(&mut f, s);
        tough(&mut f, t);
        f.hold(t, false);
        f.run(1.0);
        for sp in f.e.actor_spells(s) {
            let sv = f.e.object_value(sp);
            f.call(s, "actor", "removespell", &[sv]);
        }
        f.force_value(s, "DestructionMod", if mod50 { 50.0 } else { 0.0 });
        f.add_item(s, "IronDagger", 1);
        f.add_item(s, staff, 1);
        let item = f.form(staff);
        let iv = f.e.object_value(item);
        f.call(
            s,
            "actor",
            "equipitem",
            &[iv, Value::Bool(false), Value::Bool(true)],
        );
        f.run(1.5);
        let charge = |f: &Fight| {
            f.e.actor_value_named(s, "RightItemCharge")
                .max(f.e.actor_value_named(s, "LeftItemCharge"))
        };
        let before = charge(&f);
        // `held` is right, left, voice.
        let left =
            f.e.inventories
                .get(&s)
                .is_some_and(|i| i.hands().0[1] == Some(item) && i.hands().0[0] != Some(item));
        f.fight(s, t, false);
        f.run(10.0);
        Staffed {
            left,
            spent: before - charge(&f),
            casts: f.of("S").iter().filter(|l| l.contains("cast on")).count(),
            events: f.of("S").iter().filter(|l| l.contains("casts")).count(),
        }
    };
    let sparks: Vec<Staffed> = SEEDS[..2]
        .iter()
        .map(|&s| run(s, "StaffSparks", false))
        .collect();
    let sparks50: Vec<Staffed> = SEEDS[..2]
        .iter()
        .map(|&s| run(s, "StaffSparks", true))
        .collect();
    let firebolt: Vec<Staffed> = SEEDS[..2]
        .iter()
        .map(|&s| run(s, "StaffFirebolt", false))
        .collect();
    let per_cast =
        |v: &[Staffed]| -> Vec<f32> { v.iter().map(|s| s.spent / s.casts.max(1) as f32).collect() };
    verdict(&[
        (
            // SE: fought with it, spending charge (both batches).
            "a warlock given a staff fights with it, spending charge",
            Expect::Passes,
            agrees(
                sparks.iter().chain(&firebolt).all(|s| s.spent > 0.0),
                format!("sparks {sparks:?}, firebolt {firebolt:?}"),
            ),
        ),
        (
            // SE: the staff in the left hand, the dagger in the right.
            // Ours takes staffs in the right (`staffs.md`).
            "the staff goes to the left hand",
            Expect::Fails("step 5"),
            agrees(sparks.iter().all(|s| s.left), format!("{sparks:?}")),
        ),
        (
            // SE: 500 to 462.8 over 10 s with `DestructionMod` 50, about
            // the rate without it: NPCs get no school reduction. Tolerance:
            // the two within a third of each other (casting time varies).
            "DestructionMod 50 doesn't cut an NPC's staff charge use",
            Expect::Passes,
            agrees(
                sparks
                    .iter()
                    .zip(&sparks50)
                    .all(|(a, b)| a.spent > 0.0 && b.spent > 0.0 && (b.spent / a.spent) > 0.67),
                format!(
                    "spent without, with: {:?}, {:?}",
                    sparks.iter().map(|s| s.spent).collect::<Vec<_>>(),
                    sparks50.iter().map(|s| s.spent).collect::<Vec<_>>()
                ),
            ),
        ),
        (
            // SE: two `OnSpellCast` events in 10.5 s of sparks (autotest22).
            // Ours sends none for a staff.
            "a staff's casts send OnSpellCast",
            Expect::Fails("staff cast events (staffs.md)"),
            agrees(sparks.iter().all(|s| s.events > 0), format!("{sparks:?}")),
        ),
        (
            // SE: 11.557 a firebolt cast at Destruction 39 (`ENIT` 41).
            // Ours pays the player's skill factor, about 2.7 times as much
            // (`staffs.md`, open). Tolerance: 20%.
            "a warlock's firebolt staff spends 9 to 14 charge a cast",
            Expect::Fails("a staff charge rule (staffs.md)"),
            agrees(
                per_cast(&firebolt)
                    .iter()
                    .all(|&c| (9.2..=13.9).contains(&c)),
                format!("per cast: {:?} ({firebolt:?})", per_cast(&firebolt)),
            ),
        ),
    ]);
}

/// Not a reading of SE's: the closing-in check's fighter stood stuck for
/// 15 s against `NorRmBgWallSide01` in the warehouse (2026-12-01), 0.97
/// off its face with its way on along the face, each frame's slide
/// meeting the wall at once and going nowhere. Replayed from where it
/// stood, with its capsule.
#[test]
#[ignore = "requires installed Skyrim SE assets and a headless GPU"]
fn a_fighter_against_the_warehouse_wall_slides_along_it() {
    let mut f = Fight::seeded(&[], SEEDS[0]);
    let a = f.spawn("A", &npc("Level15Swordsman"), 0.0, -600.0);
    f.run(0.1);
    let capsule = f.e.actor_ref(a).and_then(|x| x.capsule).unwrap();
    let from = Vec3::new(2586.0542, 4636.675, 7168.0);
    let slide = |by: Vec3| f.e.physics.slide_actor(capsule, from, from + by);
    let at = slide(Vec3::new(-1.4003906, 12.253418, 0.0));
    assert!(at.x < from.x - 1.0 && at.y <= from.y + 0.01, "{at:?}");
    // Straight into the wall: no further.
    let into = slide(Vec3::new(0.0, 12.0, 0.0));
    assert!(into.y <= from.y + 0.01, "{into:?}");
}
