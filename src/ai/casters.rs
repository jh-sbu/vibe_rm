//! Casters in combat: an actor whose combat style favours magic and that has
//! a spell to throw (and the magicka for it) keeps its distance, faces its
//! target and casts at it. Injured fighters can instead heal themselves,
//! without needing a clear line to their enemy. The engine casts the spell
//! (`crate::casting`). Out of magicka it fights as the others do.

use esp::FormId;
use glam::Vec3;

use super::{ActorRuntime, State, World, uniform};
use crate::casting::hand_prefix;
use crate::world::inventory::{LEFT, RIGHT};

/// A spell an actor fights with: how far it reaches, and whether it is
/// channelled (concentration) rather than thrown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CombatSpell {
    pub spell: FormId,
    pub range: f32,
    pub concentration: bool,
    /// A restorative spell delivered to the caster, rather than its enemy.
    pub self_target: bool,
    /// The hand's kind of cast in the graph (`SpellAimedStart`...:
    /// `crate::casting::cast_start_event`), and its charge time (`SPIT`).
    pub start: &'static str,
    pub charge: f32,
    /// Its caster may dual cast it: both hands free and a perk letting it
    /// (`CanDualCastSpell`).
    pub dual: bool,
    /// The enchantment of the staff in its right hand, paid from its charge;
    /// the hand stays a staff's to the graph.
    pub staff: bool,
    /// A ward (a self spell accumulating `WardPower`), held facing the
    /// enemy while spells are coming at it (`crate::wards`).
    pub ward: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::combat::Blackboard;
    use crate::ai::{Clips, combat::Combat, furniture::FurnitureWorld, nav::NavWorld};
    use crate::world::animation::{AnimationLibrary, BehaviorLibrary};
    use crate::world::skeleton::Skeleton;
    use glam::Mat4;
    use std::collections::HashMap;
    use std::sync::Arc;

    fn actor() -> ActorRuntime {
        let mut actor = ActorRuntime::new(
            FormId(1),
            FormId(2),
            Arc::new(Skeleton::default()),
            Mat4::IDENTITY,
            Vec::new(),
            0.0,
        );
        let mut combat = Combat::new(FormId(3));
        combat.cooldown = 0.0;
        actor.exec.combat = Some(combat);
        actor
    }

    fn with_world(test: impl FnOnce(&mut World<'_>)) {
        let nav = NavWorld::default();
        let mut furniture = FurnitureWorld::default();
        let vfs = vfs::Vfs::new("/nonexistent-vrm-npc-healing-fixture", &[]);
        let mut anims = AnimationLibrary::default();
        let mut behaviors = BehaviorLibrary::default();
        let mut world = World {
            nav: &nav,
            furniture: &mut furniture,
            clips: Clips {
                vfs: &vfs,
                anims: &mut anims,
                behaviors: &mut behaviors,
            },
            may_use: &|_, _, _| false,
            claimed: &HashMap::new(),
            patrols: &HashMap::new(),
            targets: &HashMap::new(),
            holds: &|_, _| false,
            rand: &mut || 1,
        };
        test(&mut world);
    }

    /// The ranged actions' turn of a fighter casting `spell`.
    fn step(
        actor: &mut ActorRuntime,
        dt: f32,
        world: &mut World,
        target: Vec3,
        dist: f32,
        spell: CombatSpell,
        board: &Blackboard,
    ) -> Option<String> {
        actor.combat_spell = Some(spell);
        actor.ranged_step(dt, world, target, dist, board)
    }

    fn healing(concentration: bool) -> CombatSpell {
        CombatSpell {
            spell: FormId(4),
            range: 0.0,
            concentration,
            self_target: true,
            start: "SpellSelfStart",
            charge: 0.0,
            dual: false,
            staff: false,
            ward: false,
        }
    }

    #[test]
    fn self_heal_ignores_enemy_distance_sight_and_facing_and_precedes_bow() {
        with_world(|world| {
            let board = Blackboard::default();
            let mut actor = actor();
            actor.bow = true;
            let spell = healing(false);
            actor.combat_spell = Some(spell);
            let target = Vec3::new(0.0, -50_000.0, 0.0);
            assert_eq!(
                actor.combat_step(0.01, world, target, &board).as_deref(),
                Some("BeginCastRight")
            );
            assert_eq!(actor.exec.heading, 0.0);
            assert_eq!(actor.speed, 0.0);
            let cast = actor.casts.unwrap();
            assert_eq!(cast.spell, spell);
            assert_eq!(cast.target, actor.ref_id);
            assert_eq!(cast.landings, 1);
        });
    }

    #[test]
    fn concentration_progresses_in_quarter_second_landings_then_stops() {
        with_world(|world| {
            let board = Blackboard::default();
            let mut actor = actor();
            let spell = healing(true);
            assert_eq!(
                step(&mut actor, 0.1, world, Vec3::ZERO, 0.0, spell, &board).as_deref(),
                Some("BeginCastRight")
            );
            assert!(actor.casts.is_none());
            actor.exec.combat.as_mut().unwrap().channel = 1.0;
            assert!(step(&mut actor, 0.5, world, Vec3::ZERO, 0.0, spell, &board).is_none());
            assert_eq!(actor.casts.take().unwrap().landings, 2);
            assert_eq!(actor.exec.combat.as_ref().unwrap().channel, 0.5);
            // Its end is sent to the graph by the caster (none here).
            assert!(step(&mut actor, 1.0, world, Vec3::ZERO, 0.0, spell, &board).is_none());
            assert_eq!(actor.casts.take().unwrap().landings, 2);
            assert_eq!(actor.exec.combat.as_ref().unwrap().channel, 0.0);
            assert!(actor.exec.combat.as_ref().unwrap().cooldown > 0.0);
        });
    }

    #[test]
    fn queued_cast_keeps_original_spell_and_recipient_after_selection_changes() {
        with_world(|world| {
            let board = Blackboard::default();
            let mut actor = actor();
            let spell = healing(false);
            step(&mut actor, 0.1, world, Vec3::ZERO, 0.0, spell, &board);
            actor.combat_spell = None;
            actor.exec.combat.as_mut().unwrap().target = FormId(99);
            let queued = actor.casts.take().unwrap();
            assert_eq!(queued.spell, spell);
            assert_eq!(queued.target, actor.ref_id);
        });
    }

    #[test]
    fn a_thrown_spell_is_cast_at_its_spell_fire_and_ends_with_its_clip() {
        with_world(|world| {
            let board = Blackboard::default();
            let mut actor = actor();
            let spell = healing(false);
            let hand_cast = |phase| HandCast {
                hand: LEFT,
                phase,
                t: 0.0,
                cast: CombatCast {
                    spell,
                    target: FormId(1),
                    landings: 1,
                    dual: false,
                    announce: true,
                },
            };
            actor.exec.combat.as_mut().unwrap().hand_cast = Some(hand_cast(HandPhase::Released));
            assert!(step(&mut actor, 0.1, world, Vec3::ZERO, 0.0, spell, &board).is_none());
            assert!(actor.casts.is_none());
            // The other hand's annotation isn't this one's.
            actor.spell_fire[RIGHT] = true;
            step(&mut actor, 0.1, world, Vec3::ZERO, 0.0, spell, &board);
            assert!(actor.casts.is_none());
            actor.spell_fire[LEFT] = true;
            step(&mut actor, 0.1, world, Vec3::ZERO, 0.0, spell, &board);
            assert_eq!(actor.casts.take().unwrap().target, FormId(1));
            let c = actor.exec.combat.as_ref().unwrap();
            assert_eq!(c.hand_cast.unwrap().phase, HandPhase::Fired);
            actor.hand_equipped[LEFT] = true;
            step(&mut actor, 0.1, world, Vec3::ZERO, 0.0, spell, &board);
            let c = actor.exec.combat.as_ref().unwrap();
            assert!(c.hand_cast.is_none());
            assert!(c.cooldown > 0.0);

            // No SpellFire at all: nothing is cast.
            actor.exec.combat.as_mut().unwrap().hand_cast = Some(hand_cast(HandPhase::Released));
            for _ in 0..20 {
                step(&mut actor, 0.1, world, Vec3::ZERO, 0.0, spell, &board);
            }
            assert!(actor.casts.is_none());
            assert!(actor.exec.combat.as_ref().unwrap().hand_cast.is_none());
        });
    }

    #[test]
    fn a_ward_is_raised_towards_the_enemy_and_held() {
        with_world(|world| {
            let board = Blackboard::default();
            let mut actor = actor();
            let ward = CombatSpell {
                ward: true,
                start: "WardStart",
                ..healing(true)
            };
            // Behind it: it turns first.
            let target = Vec3::new(0.0, -1000.0, 0.0);
            assert!(step(&mut actor, 0.1, world, target, 1000.0, ward, &board).is_none());
            assert!(actor.exec.heading != 0.0);
            actor.exec.heading = std::f32::consts::PI;
            assert_eq!(
                step(&mut actor, 0.1, world, target, 1000.0, ward, &board).as_deref(),
                Some("BeginCastRight")
            );
            assert_eq!(actor.exec.combat.as_ref().unwrap().channel, WARD_HOLD);
            actor.exec.combat.as_mut().unwrap().channel = 1.0;
            step(&mut actor, 0.5, world, target, 1000.0, ward, &board);
            let cast = actor.casts.take().unwrap();
            assert_eq!(cast.target, actor.ref_id);
            assert_eq!(cast.landings, 2);
        });
    }

    #[test]
    fn offensive_spell_still_requires_a_clear_shot() {
        with_world(|world| {
            let board = Blackboard::default();
            let mut actor = actor();
            let spell = CombatSpell {
                range: 1000.0,
                self_target: false,
                ..healing(false)
            };
            assert!(
                step(
                    &mut actor,
                    0.1,
                    world,
                    Vec3::Y * 100.0,
                    100.0,
                    spell,
                    &board
                )
                .is_none()
            );
            assert!(actor.casts.is_none());
            let board = Blackboard {
                clear_shot: true,
                ..board
            };
            assert_eq!(
                step(
                    &mut actor,
                    0.1,
                    world,
                    Vec3::Y * 100.0,
                    100.0,
                    spell,
                    &board
                )
                .as_deref(),
                Some("BeginCastRight")
            );
            assert_eq!(actor.casts.take().unwrap().target, FormId(3));
        });
    }

    #[test]
    fn healing_cancels_a_pending_bow_draw_and_archery_starts_fresh() {
        use crate::ai::archery::Draw;
        for draw in [Draw::Drawing(1.0, 1.1), Draw::Loosed(0.2, false)] {
            with_world(|world| {
                let board = Blackboard::default();
                let mut actor = actor();
                actor.bow = true;
                actor.combat_spell = Some(healing(false));
                actor.exec.combat.as_mut().unwrap().draw = draw;
                actor.arrow_release = true;
                actor.loose = true;
                let target = Vec3::Y * 1000.0;
                assert_eq!(
                    actor.combat_step(0.01, world, target, &board).as_deref(),
                    Some("attackStop")
                );
                assert_eq!(actor.exec.combat.as_ref().unwrap().draw, Draw::Idle);
                assert!(!actor.arrow_release);
                assert!(!actor.loose);
                assert!(actor.casts.is_none());
                assert_eq!(
                    actor.combat_step(0.01, world, target, &board).as_deref(),
                    Some("BeginCastRight")
                );
                actor.casts.take();
                actor.combat_spell = None;
                let combat = actor.exec.combat.as_mut().unwrap();
                combat.cooldown = 0.0;
                let board = Blackboard {
                    clear_shot: true,
                    ..board
                };
                assert_eq!(
                    actor.combat_step(0.01, world, target, &board).as_deref(),
                    Some("bowAttackStart")
                );
                assert!(matches!(
                    actor.exec.combat.as_ref().unwrap().draw,
                    Draw::Drawing(0.0, _)
                ));
                assert!(!actor.loose);
            });
        }
    }
}

/// Landings already requested by the AI keep the spell and recipient selected
/// at that moment, even if a blow or spell changes the fight before dispatch.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CombatCast {
    pub spell: CombatSpell,
    pub target: FormId,
    pub landings: u32,
    /// Cast from both hands.
    pub dual: bool,
    /// The cast's first landing: its caster hears `OnSpellCast` as it is paid
    /// (once a cast, a channelled one too: Skyrim SE logged one a cast).
    pub announce: bool,
}

/// Seconds between a caster's throws, and how long it channels a
/// concentration spell (chosen by eye; no source).
const THROW_COOLDOWN: (f32, f32) = (1.5, 3.0);
const CHANNEL_TIME: (f32, f32) = (1.5, 3.0);
/// The longest a ward is held at once (the engine lets it go sooner, once
/// no spell has come at its caster for a while; a choice:
/// `known_ambiguities/wards.md`).
pub(crate) const WARD_HOLD: f32 = 10.0;
/// Seconds between a channelled spell's landings (as the player's).
pub(crate) const CHANNEL_TICK: f32 = 0.25;

/// How long a spell let go may wait for its release clip's `SpellFire`,
/// and then for the clip to end (as the player's).
const FIRE_TIMEOUT: f32 = 1.5;
/// Seconds before a caster whose graph won't start a cast tries again.
const REFUSED_RETRY: f32 = 0.5;
/// How often a caster that may dual cast its spell does (a choice:
/// `known_ambiguities/casting.md`).
const DUAL_CHANCE: f32 = 0.5;

/// Where a hand casting through the graph is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum HandPhase {
    /// Started: a fire-and-forget spell charging, a concentration spell
    /// winding up.
    Charging,
    /// Charged (`SpellReady`), to be let go next.
    Ready,
    /// Let go (`SpellRelease`), waiting for its `SpellFire`.
    Released,
    /// Cast, its release clip playing out.
    Fired,
    /// A concentration spell flowing (`SpellRelease`).
    Flowing,
}

/// A spell cast with a hand in the caster's graph; a thrown one keeps the
/// recipient it was started at.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HandCast {
    pub hand: usize,
    pub phase: HandPhase,
    /// Seconds in this phase.
    pub t: f32,
    pub cast: CombatCast,
}

impl ActorRuntime {
    /// The Cast action's turn (`combat::action`), in range: stand facing the
    /// target and cast, a throw or a concentration spell channelled a
    /// while, once its last cast's pause is over; or carry on with the one
    /// under way. Humanoids cast with a hand in their graph
    /// (`crate::casting` has the events), once their hands are drawn; a
    /// throw is cast at its release clip's `SpellFire`, wherever its target
    /// has gone. Returns `BeginCastRight` / `BeginCastLeft` when a cast
    /// starts (already sent).
    pub(crate) fn cast_step(
        &mut self,
        dt: f32,
        w: &mut World,
        target: Vec3,
        spell: CombatSpell,
    ) -> Option<String> {
        if let Some(h) = self.exec.combat.as_ref()?.hand_cast
            && !h.cast.spell.concentration
        {
            self.throw_step(dt, w, target, h);
            return None;
        }
        self.speed = 0.0;
        self.state = State::Idle(1.0);
        let to = (target - self.exec.pos).normalize_or_zero();
        // A ward is held towards the enemy, as it covers the front only.
        let off = if spell.self_target && !spell.ward {
            0.0
        } else {
            self.turn_towards(to, dt).abs()
        };
        let c = self.exec.combat.as_mut()?;
        let recipient = if spell.self_target {
            self.ref_id
        } else {
            c.target
        };
        if c.channel > 0.0 {
            // Flowing in the hand once its state machine runs.
            if let Some(h) = c.hand_cast.as_mut()
                && h.phase == HandPhase::Charging
            {
                h.phase = HandPhase::Flowing;
                let ev = format!("{}_SpellRelease_Event", hand_prefix(h.hand));
                self.graph_event(&ev, &mut w.clips);
            }
            let c = self.exec.combat.as_mut()?;
            let dual = c.hand_cast.is_some_and(|h| h.cast.dual);
            // A landing each tick while it lasts.
            let before = (c.channel / CHANNEL_TICK).ceil();
            c.channel -= dt;
            let after = (c.channel.max(0.0) / CHANNEL_TICK).ceil();
            let landings = (before - after) as u32;
            let announce = landings > 0 && !c.channel_announced;
            c.channel_announced |= landings > 0;
            self.casts = Some(CombatCast {
                spell,
                target: recipient,
                landings,
                dual,
                announce,
            });
            if c.channel <= 0.0 {
                c.channel = 0.0;
                c.cooldown = uniform(w.rand, THROW_COOLDOWN.0, THROW_COOLDOWN.1);
                self.stop_hand_cast();
            }
            return None;
        }
        if c.cooldown > 0.0 || off > 0.2 {
            return None;
        }
        let humanoid = self.graph.as_ref().is_some_and(|g| g.project().humanoid());
        let cast = CombatCast {
            spell,
            target: recipient,
            landings: 1,
            dual: spell.dual && humanoid && uniform(w.rand, 0.0, 1.0) < DUAL_CHANCE,
            announce: true,
        };
        let mut hand = self.cast_hand.unwrap_or(RIGHT);
        if humanoid {
            let Some(started) = self.start_hand_cast(hand, cast, w) else {
                // Not drawn yet, or busy (a stagger): again shortly.
                if let Some(c) = self.exec.combat.as_mut() {
                    c.cooldown = REFUSED_RETRY;
                }
                return None;
            };
            hand = started;
        }
        let c = self.exec.combat.as_mut()?;
        c.channel_announced = false;
        if spell.ward {
            c.channel = WARD_HOLD;
        } else if spell.concentration {
            c.channel = uniform(w.rand, CHANNEL_TIME.0, CHANNEL_TIME.1);
        } else if !humanoid {
            c.cooldown = uniform(w.rand, THROW_COOLDOWN.0, THROW_COOLDOWN.1);
            self.casts = Some(cast);
        }
        Some(
            if hand == LEFT {
                "BeginCastLeft"
            } else {
                "BeginCastRight"
            }
            .into(),
        )
    }

    /// Stop channelling a concentration spell (or a ward): the cast is
    /// over in the graph.
    pub(crate) fn stop_channel(&mut self) {
        if let Some(c) = self.exec.combat.as_mut().filter(|c| c.channel > 0.0) {
            c.channel = 0.0;
            self.stop_hand_cast();
        }
    }

    /// Into the graph's casting state (ignored there already), then the
    /// hand's kind of cast; a dual cast on the left hand's state machine
    /// (`DualMagic_...Start`), or with `hand` alone if the graph won't. The
    /// hand casting, or `None` if the graph won't.
    fn start_hand_cast(&mut self, hand: usize, cast: CombatCast, w: &mut World) -> Option<usize> {
        let h = self.begin_hand_cast(hand, cast, w)?;
        if let Some(c) = self.exec.combat.as_mut() {
            c.hand_cast = Some(h);
        }
        Some(h.hand)
    }

    /// The graph events that start a hand's cast (`start_hand_cast` for the
    /// one a fight keeps; casting practice keeps its own): the cast, with the
    /// hand that took it, or `None` if the graph won't.
    pub(crate) fn begin_hand_cast(
        &mut self,
        hand: usize,
        mut cast: CombatCast,
        w: &mut World,
    ) -> Option<HandCast> {
        if !self.drawn || !self.weapon_out {
            return None;
        }
        let mut hand = hand;
        if cast.dual {
            let began = self.graph_event("BeginCastLeft", &mut w.clips);
            let start = format!("DualMagic_{}", cast.spell.start);
            if self.graph_event(&start, &mut w.clips) {
                hand = LEFT;
            } else {
                log::debug!("{}: the graph won't take {start}", self.ref_id);
                if began {
                    self.graph_event("CastStop", &mut w.clips);
                }
                cast.dual = false;
            }
        }
        if !cast.dual {
            let begin = if hand == LEFT {
                "BeginCastLeft"
            } else {
                "BeginCastRight"
            };
            let began = self.graph_event(begin, &mut w.clips);
            let start = format!("{}_{}", hand_prefix(hand), cast.spell.start);
            if !self.graph_event(&start, &mut w.clips) {
                log::debug!("{}: the graph won't take {start}", self.ref_id);
                if began {
                    self.graph_event("CastStop", &mut w.clips);
                }
                return None;
            }
        }
        self.spell_fire = [false; 2];
        self.hand_equipped = [false; 2];
        Some(HandCast {
            hand,
            phase: HandPhase::Charging,
            t: 0.0,
            cast,
        })
    }

    /// A thrown spell through the graph: charged for its charge time, let
    /// go, cast at its hand's `SpellFire`, done when its release clip ends.
    fn throw_step(&mut self, dt: f32, w: &mut World, target: Vec3, h: HandCast) {
        self.speed = 0.0;
        self.state = State::Idle(1.0);
        if !h.cast.spell.self_target {
            self.turn_towards((target - self.exec.pos).normalize_or_zero(), dt);
        }
        match self.advance_throw(dt, w, h) {
            Some(h) => {
                if let Some(c) = self.exec.combat.as_mut() {
                    c.hand_cast = Some(h);
                }
            }
            None => self.end_throw(w),
        }
    }

    /// A thrown spell's hand a moment on: the graph events its phase calls
    /// for, the cast queued once released, and `None` when it is over (the
    /// clip ended, or the graph never reached the release).
    pub(crate) fn advance_throw(
        &mut self,
        dt: f32,
        w: &mut World,
        mut h: HandCast,
    ) -> Option<HandCast> {
        h.t += dt;
        let p = hand_prefix(h.hand);
        let fired = std::mem::take(&mut self.spell_fire[h.hand]);
        let ended = std::mem::take(&mut self.hand_equipped[h.hand]);
        let next = match h.phase {
            HandPhase::Charging if h.t >= h.cast.spell.charge => {
                self.graph_event(&format!("{p}_SpellReady_Event"), &mut w.clips);
                Some(HandPhase::Ready)
            }
            HandPhase::Ready => {
                if self.graph_event(&format!("{p}_SpellRelease_Event"), &mut w.clips) {
                    Some(HandPhase::Released)
                } else {
                    return None;
                }
            }
            HandPhase::Released if fired => {
                self.casts = Some(h.cast);
                Some(HandPhase::Fired)
            }
            HandPhase::Released if h.t >= FIRE_TIMEOUT => {
                log::debug!("{}: its release never reached its SpellFire", self.ref_id);
                return None;
            }
            HandPhase::Fired if ended || h.t >= FIRE_TIMEOUT => return None,
            _ => None,
        };
        if let Some(phase) = next {
            h.phase = phase;
            h.t = 0.0;
        }
        Some(h)
    }

    fn end_throw(&mut self, w: &mut World) {
        self.stop_hand_cast();
        if let Some(c) = self.exec.combat.as_mut() {
            c.cooldown = uniform(w.rand, THROW_COOLDOWN.0, THROW_COOLDOWN.1);
        }
    }

    /// The hand stops casting in the graph: back to ready (its own
    /// `Equipped` event, as for the player), and out of the casting state.
    pub(crate) fn stop_hand_cast(&mut self) {
        let Some(h) = self.exec.combat.as_mut().and_then(|c| c.hand_cast.take()) else {
            return;
        };
        self.release_hand(h.hand);
    }

    /// The graph's side of a hand done casting (`stop_hand_cast`).
    pub(crate) fn release_hand(&mut self, hand: usize) {
        if let Some(g) = self.graph.as_mut() {
            g.send_event(&format!("{}_Equipped_Event", hand_prefix(hand)));
            g.send_event("CastStop");
        }
    }

    /// The graph's hand types, with the hand an actor casts with (set by the
    /// engine while it fights with a spell) holding a spell: the left beside
    /// a one-handed weapon, else both. Drawn, a change between hands that draw
    /// into the graph's magic states and its weapon's is redrawn across
    /// (`behavior::redraw_event`).
    pub(crate) fn set_hand_vars(&mut self, vars: [(&'static str, f32); 4]) {
        let Some(g) = self.graph.as_mut() else {
            return;
        };
        for (var, value) in vars {
            g.set_variable(var, value);
        }
        let spell = crate::world::inventory::HandType::Spell.for_graph();
        if !self.combat_spell.is_some_and(|s| s.staff) {
            match self.cast_hand {
                Some(LEFT) => {
                    g.set_variable("iLeftHandType", spell);
                }
                Some(_) => {
                    g.set_variable("iRightHandType", spell);
                    g.set_variable("iLeftHandType", spell);
                }
                None => {}
            }
        }
        // Drawn, the hands changed between what draws into the graph's magic
        // states and what draws into its weapon's: redraw across.
        let magic = g.draws_magic();
        if self.drawn && magic != self.drawn_magic && g.send_event(g.redraw_event()) {
            self.drawn_magic = magic;
        }
    }
}
