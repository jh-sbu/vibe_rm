//! A headless fight harness (`plans/combat-ai.md` step 1): vanilla actors
//! placed in an empty, navmeshed developer cell, set up by the natives
//! scripts use, run through the engine's whole frame for some seconds, and
//! read back as a trace of what a script or an observer would see. Their
//! events (`OnHit` with its flags, `OnSpellCast`, equips, combat state,
//! bleedout, death) come from the queue the frame leaves for the scripts.
//! Swings, guards, casting, drawing, fleeing and targets are polled once
//! a frame through the queries the condition functions and natives use.
//!
//! The trace reads none of `ai::combat`'s internals. The seed is fixed
//! (or given, [`Fight::seeded`]), the frame steady, and model loads
//! settled before each frame ([`Fight::run`]). The scenarios below repeat
//! exactly, but a run doesn't always: two runs of one seeded setup in one
//! process have picked different attacks at the same moment
//! (`plans/ROADMAP.md`). The scenario snapshots below report what moved; they gate
//! nothing unless `VRM_STRICT=1` (a change meant to change nothing). What
//! gates the combat AI's steps is the conformance suite (`ai::conformance`),
//! which compares readings over many seeds with Skyrim SE's
//! (`plans/combat-ai.md`, "What counts as a regression").
//!
//! Needs Skyrim SE's data and a headless GPU adapter, like the other
//! installed-asset tests.

use super::*;
use papyrus::{ObjectId, Value};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// The developer cell autotest21's fights ran in: navmeshed, furnished, no
/// actors.
const CELL: &str = "WarehouseFurniture";
/// `PatrolIdleMarker` on the warehouse floor: the fighters' origin.
const ANCHOR: FormId = FormId(0xCCE26);
/// Frames a second the harness runs at.
const FPS: f32 = 30.0;

/// One fight's engine, its actors by label, and the trace so far.
pub(crate) struct Fight {
    pub e: Engine,
    origin: Vec3,
    names: BTreeMap<FormId, String>,
    order: Vec<FormId>,
    last: BTreeMap<FormId, Polled>,
    pub t: f32,
    pub trace: Vec<String>,
}

/// What is polled of an actor each frame; a change is a trace line.
#[derive(Clone, PartialEq, Default)]
struct Polled {
    attacking: bool,
    blocking: bool,
    casting: bool,
    drawn: bool,
    fleeing: bool,
    target: Option<FormId>,
    weapon: Option<FormId>,
}

impl Fight {
    /// The engine on the installed masters, the player in the warehouse,
    /// out of the way and made a member of `friendly` (editor ids of
    /// factions whose members would otherwise go for the player).
    pub(crate) fn new(friendly: &[&str]) -> Fight {
        Self::build(friendly, 0x5EED_F16B_7A11_0001, false)
    }

    /// As [`Fight::new`], from `seed`, with the SE probes' records loaded
    /// too (`ai::fight_setup`: `VrmFight*`).
    pub(crate) fn seeded(friendly: &[&str], seed: u64) -> Fight {
        Self::build(friendly, seed, true)
    }

    fn build(friendly: &[&str], seed: u64, setup: bool) -> Fight {
        let data = vfs::locate_data_dir().unwrap();
        let masters: Vec<_> = esp::BASE_MASTERS.iter().map(|s| s.to_string()).collect();
        let mut names = masters.clone();
        if setup {
            let path = super::fight_setup::plugin(&data);
            names.push(path.to_string_lossy().into_owned());
        }
        let mut e = crate::stats::action_tests::headless_engine_plugins(&data, &names);
        e.vfs = vfs::Vfs::new(&data, &masters).into();
        let cell = e.lo.find_editor_id(CELL).unwrap();
        e.enter_interior(cell, None).unwrap();
        // xorshift needs a seed other than 0.
        e.rng = seed.max(1);
        let origin = e.ref_position(ANCHOR).expect("the warehouse's marker");
        let away = e.nav.floor_below(origin + Vec3::new(900.0, 1350.0, 50.0));
        e.move_ref(PLAYER_REF, PLAYER_REF, away, Vec3::ZERO);
        let mut f = Fight {
            e,
            origin,
            names: BTreeMap::new(),
            order: Vec::new(),
            last: BTreeMap::new(),
            t: 0.0,
            trace: Vec::new(),
        };
        for faction in friendly {
            let id = f.form(faction);
            f.call(PLAYER_REF, "actor", "addtofaction", &[f.e.object_value(id)]);
        }
        f.names.insert(PLAYER_REF, "player".into());
        f
    }

    /// A form by editor id.
    pub(crate) fn form(&self, edid: &str) -> FormId {
        self.e
            .lo
            .find_editor_id(edid)
            .unwrap_or_else(|| panic!("{edid}"))
    }

    /// A native on `this`, as a script would call it.
    pub(crate) fn call(&mut self, this: FormId, class: &str, func: &str, args: &[Value]) -> Value {
        let me = self.e.object_value(this);
        match crate::script::natives::call(&mut self.e, class, func, Some(&me), args) {
            papyrus::vm::NativeResult::Value(v) => v,
            _ => Value::None,
        }
    }

    /// An actor of base `edid` placed at `x`, `y` from the origin, on the
    /// floor, facing +y; traced as `label`.
    pub(crate) fn spawn(&mut self, label: &str, edid: &str, x: f32, y: f32) -> FormId {
        let base = self.form(edid);
        let id = self
            .e
            .create_ref_as(base, ANCHOR, false, false)
            .unwrap_or_else(|| panic!("placing {edid}"));
        let at = self.e.nav.floor_below(self.origin + Vec3::new(x, y, 50.0));
        self.e.move_ref(id, ANCHOR, at, Vec3::ZERO);
        self.names.insert(id, label.into());
        self.order.push(id);
        id
    }

    /// Moves the player to `x`, `y` from the origin (the harness otherwise
    /// keeps it out of the way).
    pub(crate) fn place_player(&mut self, x: f32, y: f32) {
        let at = self.e.nav.floor_below(self.origin + Vec3::new(x, y, 50.0));
        self.e.move_ref(PLAYER_REF, PLAYER_REF, at, Vec3::ZERO);
    }

    /// An object of base `edid` lying at `x`, `y` from the origin, 10
    /// above the floor.
    pub(crate) fn put(&mut self, edid: &str, x: f32, y: f32) -> FormId {
        let base = self.form(edid);
        let id = self
            .e
            .create_ref_as(base, ANCHOR, false, false)
            .unwrap_or_else(|| panic!("placing {edid}"));
        let at = self.e.nav.floor_below(self.origin + Vec3::new(x, y, 50.0)) + Vec3::Z * 10.0;
        self.e.move_ref(id, ANCHOR, at, Vec3::ZERO);
        id
    }

    /// Distance between two references.
    pub(crate) fn distance(&self, a: FormId, b: FormId) -> f32 {
        match (self.e.ref_position(a), self.e.ref_position(b)) {
            (Some(p), Some(q)) => p.distance(q),
            _ => f32::INFINITY,
        }
    }

    /// The weapon in `actor`'s hand.
    pub(crate) fn weapon(&self, actor: FormId) -> Option<FormId> {
        self.e
            .inventories
            .get(&actor)
            .and_then(|inv| inv.weapon(&self.e.lo))
    }

    /// `SetDontMove(true)` or `SetRestrained(true)`.
    pub(crate) fn hold(&mut self, actor: FormId, restrained: bool) {
        let func = if restrained {
            "setrestrained"
        } else {
            "setdontmove"
        };
        self.call(actor, "actor", func, &[Value::Bool(true)]);
    }

    pub(crate) fn remove_item(&mut self, actor: FormId, edid: &str, count: i32) {
        let item = self.e.object_value(self.form(edid));
        self.call(
            actor,
            "objectreference",
            "removeitem",
            &[item, Value::Int(count), Value::Bool(true)],
        );
    }

    pub(crate) fn unequip(&mut self, actor: FormId, edid: &str) {
        let item = self.e.object_value(self.form(edid));
        self.call(
            actor,
            "actor",
            "unequipitem",
            &[item, Value::Bool(false), Value::Bool(true)],
        );
    }

    /// `StopCombat` on each.
    pub(crate) fn stop(&mut self, actors: &[FormId]) {
        for &a in actors {
            self.call(a, "actor", "stopcombat", &[]);
        }
    }

    /// Runs until `done` holds (at most `secs`); whether it did.
    pub(crate) fn run_until(&mut self, secs: f32, mut done: impl FnMut(&Fight) -> bool) -> bool {
        let frames = (secs * FPS).round() as usize;
        for _ in 0..frames {
            if done(self) {
                return true;
            }
            self.run(1.0 / FPS);
        }
        done(self)
    }

    /// The times of the blows `target` took from `by` (its `OnHit`s from
    /// them, not by a spell), and whether each was a power attack.
    pub(crate) fn blows(&self, target: &str, by: &str) -> Vec<(f32, bool)> {
        let key = format!(" {target} hit");
        let from = format!(" by {by} with ");
        self.trace
            .iter()
            .filter(|l| l.contains(&key) && l.contains(&from))
            .filter_map(|l| {
                let t = l.split_whitespace().next()?.parse().ok()?;
                Some((t, l.contains("+power")))
            })
            .collect()
    }

    pub(crate) fn add_item(&mut self, actor: FormId, edid: &str, count: i32) {
        let item = self.e.object_value(self.form(edid));
        self.call(
            actor,
            "objectreference",
            "additem",
            &[item, Value::Int(count), Value::Bool(true)],
        );
    }

    /// `ForceActorValue` and `DamageActorValue`, as scripts set them.
    pub(crate) fn force_value(&mut self, actor: FormId, av: &str, v: f32) {
        self.call(
            actor,
            "actor",
            "forceactorvalue",
            &[Value::String(av.into()), Value::Float(v)],
        );
    }

    pub(crate) fn damage_value(&mut self, actor: FormId, av: &str, v: f32) {
        self.call(
            actor,
            "actor",
            "damageactorvalue",
            &[Value::String(av.into()), Value::Float(v)],
        );
    }

    /// `a.StartCombat(b)`, and `b.StartCombat(a)` if `both`.
    pub(crate) fn fight(&mut self, a: FormId, b: FormId, both: bool) {
        let bv = self.e.object_value(b);
        self.call(a, "actor", "startcombat", &[bv]);
        if both {
            let av = self.e.object_value(a);
            self.call(b, "actor", "startcombat", &[av]);
        }
    }

    fn name(&self, id: FormId) -> String {
        self.names.get(&id).cloned().unwrap_or_else(|| {
            self.e
                .lo
                .get(id)
                .and_then(|r| r.editor_id())
                .unwrap_or_else(|| format!("{id}"))
        })
    }

    fn form_of(&self, v: &Value) -> Option<FormId> {
        match v {
            Value::Object(ObjectId::Form(id), _) => Some(FormId(*id)),
            _ => None,
        }
    }

    fn line(&mut self, who: FormId, what: String) {
        let s = format!("{:6.2} {} {what}", self.t, self.name(who));
        self.trace.push(s);
    }

    /// Runs `secs` of whole frames, tracing as it goes.
    pub(crate) fn run(&mut self, secs: f32) {
        let frames = (secs * FPS).round() as usize;
        for _ in 0..frames {
            self.settle_loads();
            self.e.update(Default::default(), 1.0 / FPS, 20.0);
            self.t += 1.0 / FPS;
            self.take_events();
            self.poll();
        }
    }

    /// Finishes the models loading in the background and dresses every
    /// actor whose models are in, before a frame. The engine does both as
    /// time allows (`Engine::dress_waiting_actors`, a wall-clock budget),
    /// and dressing sets how an actor fights (its weapon's reach, a bow), so
    /// without this a fight's course would follow the machine's load, not
    /// only its frames.
    fn settle_loads(&mut self) {
        self.e.models.finish(&mut self.e.renderer, &self.e.vfs);
        for _ in 0..8 {
            let waiting = self.e.undressed.len();
            if waiting == 0 {
                break;
            }
            self.e.dress_waiting_actors();
            if self.e.undressed.len() == waiting {
                break;
            }
        }
    }

    fn take_events(&mut self) {
        let events: Vec<_> = self
            .e
            .scripts
            .pending_events
            .iter()
            .filter_map(|(obj, ev, args)| match obj {
                ObjectId::Form(id) if self.names.contains_key(&FormId(*id)) => {
                    Some((FormId(*id), ev.clone(), args.clone()))
                }
                _ => None,
            })
            .collect();
        for (who, ev, args) in events {
            let text = match ev.as_str() {
                "OnHit" => {
                    let mut s = "hit".to_owned();
                    for (i, flag) in [(3, "power"), (4, "sneak"), (5, "bash"), (6, "blocked")] {
                        if matches!(args.get(i), Some(Value::Bool(true))) {
                            let _ = write!(s, "+{flag}");
                        }
                    }
                    let by = args.first().and_then(|v| self.form_of(v));
                    let with = args.get(1).and_then(|v| self.form_of(v));
                    let _ = write!(
                        s,
                        " by {} with {}",
                        by.map_or("none".into(), |b| self.name(b)),
                        with.map_or("none".into(), |w| self.name(w))
                    );
                    s
                }
                "OnSpellCast" => format!(
                    "casts {}",
                    args.first()
                        .and_then(|v| self.form_of(v))
                        .map_or("none".into(), |s| self.name(s))
                ),
                "OnObjectEquipped" | "OnObjectUnequipped" => format!(
                    "{} {}",
                    if ev == "OnObjectEquipped" {
                        "equips"
                    } else {
                        "unequips"
                    },
                    args.first()
                        .and_then(|v| self.form_of(v))
                        .map_or("none".into(), |s| self.name(s))
                ),
                "OnCombatStateChanged" => format!(
                    "combat state {} at {}",
                    match args.get(1) {
                        Some(Value::Int(i)) => *i,
                        _ => -1,
                    },
                    args.first()
                        .and_then(|v| self.form_of(v))
                        .map_or("none".into(), |s| self.name(s))
                ),
                "OnEnterBleedout" => "bleeds out".into(),
                "OnDying" => "dying".into(),
                "OnDeath" => "dies".into(),
                _ => continue,
            };
            self.line(who, text);
        }
    }

    fn poll(&mut self) {
        for id in self.order.clone() {
            let now = Polled {
                attacking: self.e.is_attacking(id),
                blocking: self.e.is_blocking(id),
                casting: self.e.is_casting(id),
                drawn: self.e.weapon_drawn(id),
                fleeing: self.e.is_fleeing(id),
                target: self.e.combat_target(id),
                weapon: self
                    .e
                    .inventories
                    .get(&id)
                    .and_then(|inv| inv.weapon(&self.e.lo)),
            };
            let was = self.last.get(&id).cloned().unwrap_or_default();
            if now == was {
                continue;
            }
            for (on, off, name) in [
                (now.attacking, was.attacking, "swing"),
                (now.blocking, was.blocking, "guard"),
                (now.casting, was.casting, "cast"),
                (now.drawn, was.drawn, "drawn"),
                (now.fleeing, was.fleeing, "flee"),
            ] {
                if on != off {
                    let text = format!("{name} {}", if on { "on" } else { "off" });
                    self.line(id, text);
                }
            }
            if now.target != was.target {
                let t = now.target.map_or("none".into(), |t| self.name(t));
                self.line(id, format!("targets {t}"));
            }
            if now.weapon != was.weapon {
                let w = now.weapon.map_or("none".into(), |w| self.name(w));
                self.line(id, format!("holds {w}"));
            }
            self.last.insert(id, now);
        }
    }

    /// Health of `actor` as a fraction of its most.
    pub(crate) fn health(&self, actor: FormId) -> f32 {
        self.e
            .actor_health(actor)
            .map_or(0.0, |(h, most)| if most > 0.0 { h / most } else { 0.0 })
    }

    /// The trace with every line containing `label` (a label and a space).
    pub(crate) fn of(&self, label: &str) -> Vec<&str> {
        let key = format!(" {label} ");
        self.trace
            .iter()
            .filter(|l| l.contains(&key))
            .map(String::as_str)
            .collect()
    }

    /// The times of lines matching `pat` for `label`.
    pub(crate) fn times(&self, label: &str, pat: &str) -> Vec<f32> {
        self.of(label)
            .into_iter()
            .filter(|l| l.contains(pat))
            .filter_map(|l| l.split_whitespace().next()?.parse().ok())
            .collect()
    }

    pub(crate) fn dump(&self) -> String {
        self.trace.join("\n")
    }
}

impl Fight {
    /// Runs until `actor` swings (at most `secs`); whether it did.
    pub(crate) fn run_until_swing(&mut self, actor: FormId, secs: f32) -> bool {
        let frames = (secs * FPS).round() as usize;
        for _ in 0..frames {
            if self.e.is_attacking(actor) {
                return true;
            }
            self.run(1.0 / FPS);
        }
        false
    }

    /// The trace, then each actor's health at the end, as compared with
    /// the snapshot.
    pub(crate) fn snapshot(&self) -> String {
        let mut s = self.dump();
        for &id in &self.order {
            let _ = write!(s, "\nend {} health {:.3}", self.name(id), self.health(id));
        }
        s.push('\n');
        s
    }

    /// Compares the trace with `src/ai/fight_traces/<name>.trace`, or writes
    /// it there with `VRM_BLESS=1` set. A difference is reported, and fails
    /// only with `VRM_STRICT=1`.
    pub(crate) fn check(&self, name: &str) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/ai/fight_traces")
            .join(format!("{name}.trace"));
        let now = self.snapshot();
        let at_player: Vec<_> = self
            .trace
            .iter()
            .filter(|l| l.ends_with("targets player") || l.ends_with("at player"))
            .collect();
        assert!(
            at_player.is_empty(),
            "{name}: the player is meant to stay out of the fight (`Fight::new`'s factions): {at_player:?}"
        );
        if std::env::var_os("VRM_BLESS").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &now).unwrap();
            return;
        }
        let was = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("no snapshot {}: run with VRM_BLESS=1", path.display()));
        if was != now && std::env::var_os("VRM_STRICT").is_none() {
            let first = was
                .lines()
                .zip(now.lines())
                .position(|(a, b)| a != b)
                .unwrap_or(was.lines().count().min(now.lines().count()));
            eprintln!(
                "{name}: the trace moved from {} at line {} (VRM_BLESS=1 to take it):\n  was: {}\n  now: {}",
                path.display(),
                first + 1,
                was.lines().nth(first).unwrap_or("(end)"),
                now.lines().nth(first).unwrap_or("(end)"),
            );
        } else if was != now {
            let first = was
                .lines()
                .zip(now.lines())
                .position(|(a, b)| a != b)
                .unwrap_or(was.lines().count().min(now.lines().count()));
            panic!(
                "{name}: the trace differs from {} at line {}:\n  was: {}\n  now: {}",
                path.display(),
                first + 1,
                was.lines().nth(first).unwrap_or("(end)"),
                now.lines().nth(first).unwrap_or("(end)"),
            );
        }
    }
}

#[cfg(test)]
mod scenarios {
    //! Today's combat AI, recorded (`plans/combat-ai.md` step 1): each
    //! scenario's whole trace is a snapshot, reported when it moves (and
    //! gating only under `VRM_STRICT=1`, for step 2, which changes nothing).
    //! A step that changes behaviour blesses the new ones (`VRM_BLESS=1`).
    //! The assertions say what each scenario is about.
    use super::*;

    /// Two one-handed bandits, 200 apart, for 20 s.
    fn duel() -> Fight {
        let mut f = Fight::new(&["BanditFaction"]);
        let a = f.spawn("A", "EncBandit01Melee1HNordM", 0.0, -100.0);
        let b = f.spawn("B", "EncBandit01Melee1HNordM", 0.0, 100.0);
        f.run(1.0);
        f.fight(a, b, true);
        f.run(20.0);
        f
    }

    #[test]
    #[ignore = "requires installed Skyrim SE assets and a headless GPU"]
    fn a_run_repeats_exactly() {
        assert_eq!(duel().snapshot(), duel().snapshot());
    }

    #[test]
    #[ignore = "requires installed Skyrim SE assets and a headless GPU"]
    fn melee_duel() {
        let f = duel();
        assert!(f.times("A", "swing on").len() >= 3, "{}", f.dump());
        assert!(!f.times("B", "hit by A").is_empty());
        assert!(!f.times("A", "hit by B").is_empty());
        f.check("melee_duel");
    }

    /// A bandit archer against a one-handed bandit closing from 800.
    #[test]
    #[ignore = "requires installed Skyrim SE assets and a headless GPU"]
    fn archer_against_a_closing_fighter() {
        let mut f = Fight::new(&["BanditFaction"]);
        let a = f.spawn("Archer", "EncBandit01MissileNordM", 0.0, -400.0);
        let b = f.spawn("B", "EncBandit01Melee1HNordM", 0.0, 400.0);
        f.run(1.0);
        f.fight(a, b, true);
        f.run(20.0);
        let shot = f
            .of("B")
            .iter()
            .any(|l| l.contains("hit by Archer with") && l.contains("Bow"));
        assert!(shot, "the archer's arrows land:\n{}", f.dump());
        f.check("archer_against_a_closing_fighter");
    }

    /// A fire warlock with no magicka against a one-handed bandit.
    #[test]
    #[ignore = "requires installed Skyrim SE assets and a headless GPU"]
    fn caster_out_of_magicka() {
        let mut f = Fight::new(&["BanditFaction", "WarlockFaction"]);
        let w = f.spawn("Warlock", "EncWarlockFire03BretonM", 0.0, -250.0);
        let b = f.spawn("B", "EncBandit01Melee1HNordM", 0.0, 250.0);
        f.run(1.0);
        let most = f.e.actor_value_named(w, "Magicka");
        f.damage_value(w, "Magicka", most);
        f.fight(w, b, true);
        f.run(20.0);
        assert!(
            f.times("Warlock", "casts").iter().all(|&t| t > 3.0),
            "no spell at once with no magicka:\n{}",
            f.dump()
        );
        f.check("caster_out_of_magicka");
    }

    /// The Vigilant (no health regeneration) hurt to 0.2 against a bandit:
    /// she heals herself (`known_ambiguities/npc-healing.md`). The player is
    /// of her faction too, or a bandit to her.
    #[test]
    #[ignore = "requires installed Skyrim SE assets and a headless GPU"]
    fn vigilant_heals_at_a_fifth() {
        let mut f = Fight::new(&["BanditFaction", "VigilantOfStendarrFaction"]);
        let v = f.spawn("Vigilant", "EncVigilantOfStendarr01NordF", 0.0, -150.0);
        let b = f.spawn("B", "EncBandit01Melee1HNordM", 0.0, 150.0);
        f.run(1.0);
        f.force_value(v, "HealRate", 0.0);
        let (_, most) = f.e.actor_health(v).unwrap();
        f.damage_value(v, "Health", most * 0.8);
        f.fight(v, b, true);
        f.run(20.0);
        let heals = f
            .of("Vigilant")
            .iter()
            .filter(|l| l.contains("casts") && l.contains("Heal"))
            .count();
        assert!(heals >= 1, "she heals:\n{}", f.dump());
        f.check("vigilant_heals_at_a_fifth");
    }

    /// A cowardly bandit (Confidence 0) against a two-handed one: it flees.
    #[test]
    #[ignore = "requires installed Skyrim SE assets and a headless GPU"]
    fn a_coward_flees() {
        let mut f = Fight::new(&["BanditFaction"]);
        let c = f.spawn("Coward", "EncBandit01Melee1HNordM", 0.0, -150.0);
        let b = f.spawn("B", "EncBandit01Melee2HNordM", 0.0, 150.0);
        f.run(1.0);
        f.force_value(c, "Confidence", 0.0);
        f.fight(c, b, true);
        f.run(20.0);
        assert!(!f.times("Coward", "flee on").is_empty(), "{}", f.dump());
        f.check("a_coward_flees");
    }

    /// A one-handed bandit disarmed mid-swing (the Disarm shout's spell, as
    /// `Engine::disarm` takes it), with a dagger carried or none, then 15 s.
    fn disarmed(dagger: bool) -> Fight {
        let mut f = Fight::new(&["BanditFaction"]);
        let a = f.spawn("A", "EncBandit01Melee1HNordM", 0.0, -100.0);
        let b = f.spawn("B", "EncBandit01Melee1HNordM", 0.0, 100.0);
        if dagger {
            f.add_item(a, "IronDagger", 1);
        }
        f.run(1.0);
        f.fight(a, b, true);
        assert!(f.run_until_swing(a, 15.0), "A swings:\n{}", f.dump());
        let shout = f.form("VoiceDisarm1");
        assert!(f.e.disarm(a, Some(b), shout), "A is disarmed");
        let at = f.t;
        f.trace.push(format!("{at:6.2} A disarmed"));
        f.run(15.0);
        f
    }

    #[test]
    #[ignore = "requires installed Skyrim SE assets and a headless GPU"]
    fn disarmed_with_a_dagger() {
        let f = disarmed(true);
        let at = f.times("A", "disarmed")[0];
        let armed = f.times("A", "holds IronDagger");
        assert!(
            armed.iter().any(|&t| t > at + 2.5 && t < at + 3.2),
            "the dagger about 2.8 s after (REARM_DELAY):\n{}",
            f.dump()
        );
        f.check("disarmed_with_a_dagger");
    }

    #[test]
    #[ignore = "requires installed Skyrim SE assets and a headless GPU"]
    fn disarmed_without_a_dagger() {
        let f = disarmed(false);
        let at = f.times("A", "disarmed")[0];
        let after: Vec<_> = f
            .of("A")
            .into_iter()
            .filter(|l| l.contains("holds") && !l.contains("holds none"))
            .filter(|l| l.split_whitespace().next().unwrap().parse::<f32>().unwrap() > at)
            .collect();
        assert!(after.is_empty(), "nothing in hand again: {after:?}");
        f.check("disarmed_without_a_dagger");
    }
}
