//! Physics: static world collision and the player character controller (via rapier3d).

pub mod shapes;

use std::collections::HashMap;
use std::sync::Arc;

use glam::{Mat4, Vec3};
use rapier3d::control::{CharacterAutostep, CharacterLength, KinematicCharacterController};
use rapier3d::prelude::*;

use shapes::CollisionModel;

/// One metre in game units.
pub const METRE: f32 = 70.0;
pub const GRAVITY: f32 = 9.81 * METRE;

/// Whether a Havok collision layer (Skyrim `SKYL_*`) blocks the player's character controller.
fn layer_blocks_player(layer: u8) -> bool {
    matches!(
        layer,
        0 // unidentified
        | 1 // static
        | 2 // anim static
        | 3 // transparent
        | 4 // clutter
        | 9 // trees
        | 10 // props
        | 13 // terrain
        | 14 // trap
        | 17 // ground
        | 20 // debris large
        | 27 // invisible wall
        | 31 // stair helper
    )
}

/// Collision groups: actors' capsules, and ragdoll bodies. Ragdolls (Havok's
/// `DeadBip` layer) collide with the world and each other, not with the
/// character controllers: the player's ([`Physics::move_player`]) or actors'
/// capsules.
const ACTOR_GROUP: Group = Group::GROUP_3;
const RAGDOLL_GROUP: Group = Group::GROUP_2;

/// Keeps the bodies of one ragdoll (their colliders' `user_data`) from
/// colliding with each other: limbs overlap the body in many poses, and the
/// joints keep them in place. Different ragdolls' bodies collide.
struct RagdollHooks;

impl PhysicsHooks for RagdollHooks {
    fn filter_contact_pair(&self, c: &PairFilterContext) -> Option<SolverFlags> {
        let (a, b) = (&c.colliders[c.collider1], &c.colliders[c.collider2]);
        let one = |c: &Collider| c.active_hooks().contains(ActiveHooks::FILTER_CONTACT_PAIRS);
        if one(a) && one(b) && a.user_data == b.user_data {
            return None;
        }
        Some(SolverFlags::COMPUTE_RIGID_IMPULSES)
    }
}

/// The player's mass pushing loose objects about (kg; no source).
const PLAYER_MASS: f32 = 80.0;

/// How a loose object's body moves (Papyrus `SetMotionType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    /// Simulated: falls, rolls, is pushed.
    Dynamic,
    /// Held where it is put, pushing others aside (scripts and animations move it).
    Keyframed,
    /// Immovable.
    Fixed,
}

/// A ragdoll in the simulation: one body per ragdoll body of the description, and
/// the actor's scale.
#[derive(Clone)]
pub struct Ragdoll {
    joints: Vec<(ImpulseJointHandle, usize, usize, bool)>,
    mode: RagdollMode,
    pub bodies: Vec<RigidBodyHandle>,
    pub scale: f32,
}

/// Joint control while living, or a limp corpse. Forces use simulation units.
#[derive(Debug, Clone, Copy)]
pub enum RagdollMode {
    Limp,
    Powered {
        tau: f32,
        damping: f32,
        max_force: f32,
    },
}

/// A joint from a NIF constraint (x: the twist / hinge axis), its pivots
/// scaled as the bodies are: ball joints for ragdoll constraints, hinges for
/// hinges; the bodies it joins don't collide.
fn joint(j: &crate::world::ragdoll::RagdollJoint, scale: f32) -> GenericJoint {
    use crate::world::ragdoll::JointKind;
    let frame = |f: (Vec3, glam::Quat)| Pose::from_parts(f.0 * scale, f.1);
    if let JointKind::Rope(length) = j.kind {
        return RopeJointBuilder::new(length * scale)
            .local_anchor1(j.frame_a.0 * scale)
            .local_anchor2(j.frame_b.0 * scale)
            .contacts_enabled(false)
            .build()
            .data;
    }
    let mask = if j.limits[1].is_some() || j.kind == JointKind::Ball {
        JointAxesMask::LOCKED_SPHERICAL_AXES
    } else {
        JointAxesMask::LOCKED_REVOLUTE_AXES
    };
    let mut joint = GenericJointBuilder::new(mask)
        .local_frame1(frame(j.frame_a))
        .local_frame2(frame(j.frame_b))
        .contacts_enabled(false);
    for (axis, limit) in [JointAxis::AngX, JointAxis::AngY, JointAxis::AngZ]
        .into_iter()
        .zip(j.limits)
    {
        if let Some((lo, hi)) = limit {
            joint = joint.limits(axis, [lo.min(hi), hi.max(lo)]);
        }
    }
    joint.build()
}

/// What a collider is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Surface {
    /// A Havok material (`SKY_HAV_MAT_*`).
    Havok(u32),
    /// The landscape: its texture at that point decides.
    Terrain,
}

/// A collider found by [`Physics::probe_ray`].
pub struct ProbeHit {
    pub handle: ColliderHandle,
    pub toi: f32,
    pub in_broad_phase: bool,
    pub enabled: bool,
    pub owner: Option<esp::FormId>,
    /// The collider's world bounds (min, max).
    pub bounds: (Vec3, Vec3),
}

pub struct Physics {
    pub world: PhysicsWorld,
    controller: KinematicCharacterController,
    player_shape: SharedShape,
    /// Collider -> reference FormID that owns it.
    pub owners: HashMap<ColliderHandle, esp::FormId>,
    /// Actors' capsules (not ground to stand on).
    capsules: std::collections::HashSet<ColliderHandle>,
    /// Havok materials of the world's colliders (per triangle for meshes), and
    /// the landscape's colliders (whose material is their texture's).
    materials: HashMap<ColliderHandle, Arc<[u32]>>,
    terrain: std::collections::HashSet<ColliderHandle>,
    pub player_radius: f32,
    pub player_half_height: f32,
    /// Joints that break past an impulse (game units: kg units / s), whose
    /// object and joint index they are; and those that broke in the last step.
    breakable: Vec<(ImpulseJointHandle, f32, esp::FormId, usize)>,
    pub broken: Vec<(esp::FormId, usize)>,
    /// Loose objects' bodies their NIF fixes in place (a sign's bracket, a
    /// beehive's mount): `set_motion` leaves them be.
    anchored: std::collections::HashSet<RigidBodyHandle>,
    /// The body the player holds (`crate::grab`): the character controller
    /// passes through it rather than standing on it or pushing it.
    pub held: Option<RigidBodyHandle>,
    /// The next ragdoll's tag (its colliders' `user_data`; see `RagdollHooks`).
    next_ragdoll: u64,
    /// Shapes only the activation ray finds (plants' non-collidable ones).
    picks: Vec<Pick>,
}

/// A shape the activation ray picks and nothing collides with.
struct Pick {
    owner: esp::FormId,
    shape: SharedShape,
    pose: Pose,
}

impl Physics {
    pub fn new() -> Self {
        let mut world = PhysicsWorld::new();
        world.gravity = Vec3::new(0.0, 0.0, -GRAVITY);
        world.integration_parameters.length_unit = METRE;
        let controller = KinematicCharacterController {
            up: Vec3::Z,
            offset: CharacterLength::Absolute(1.0),
            slide: true,
            autostep: Some(CharacterAutostep {
                max_height: CharacterLength::Absolute(36.0),
                min_width: CharacterLength::Absolute(8.0),
                include_dynamic_bodies: false,
            }),
            max_slope_climb_angle: 50f32.to_radians(),
            min_slope_slide_angle: 55f32.to_radians(),
            snap_to_ground: Some(CharacterLength::Absolute(16.0)),
            normal_nudge_factor: 1.0e-4,
        };
        let player_radius = 22.0;
        let player_half_height = 42.0;
        Physics {
            world,
            controller,
            player_shape: SharedShape::capsule_z(player_half_height, player_radius),
            owners: HashMap::new(),
            capsules: Default::default(),
            materials: HashMap::new(),
            terrain: Default::default(),
            player_radius,
            player_half_height,
            breakable: Vec::new(),
            broken: Vec::new(),
            anchored: Default::default(),
            held: None,
            next_ragdoll: 1,
            picks: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        *self = Physics::new();
    }

    /// Add the static collision of a placed object.
    /// Add a model's static collision. Returns the colliders with the animated node
    /// (e.g. a door leaf) each one moves with, if any.
    pub fn add_static_tagged(
        &mut self,
        model: &CollisionModel,
        transform: Mat4,
        owner: esp::FormId,
    ) -> Vec<(ColliderHandle, Option<String>)> {
        let mut handles = Vec::new();
        for part in &model.parts {
            if !layer_blocks_player(part.layer) {
                continue;
            }
            let (pose, scale) = shapes::decompose(transform * part.transform);
            let Some(shape) = part.shape.build(scale) else {
                continue;
            };
            let c = ColliderBuilder::new(shape).position(pose).build();
            let h = self.world.insert_collider(c, None);
            self.owners.insert(h, owner);
            self.materials.insert(h, part.materials.clone());
            handles.push((h, part.node.clone()));
        }
        handles
    }

    /// Add a model's non-collidable shapes (Havok layer 15) as shapes only
    /// the activation ray finds (`pick_ray`): how plants are picked.
    pub fn add_picks(&mut self, model: &CollisionModel, transform: Mat4, owner: esp::FormId) {
        for part in model.parts.iter().filter(|p| p.layer == 15) {
            let (pose, scale) = shapes::decompose(transform * part.transform);
            if let Some(shape) = part.shape.build(scale) {
                self.picks.push(Pick { owner, shape, pose });
            }
        }
    }

    /// Forget the pick shapes of these owners.
    pub fn remove_picks(&mut self, owners: &std::collections::HashSet<esp::FormId>) {
        self.picks.retain(|p| !owners.contains(&p.owner));
    }

    /// The nearest pick shape along a ray, within `max`.
    pub fn pick_ray(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<(f32, esp::FormId)> {
        let ray = Ray::new(origin, dir);
        self.picks
            .iter()
            .filter(|p| p.pose.translation.distance(origin) < max + 500.0)
            .filter_map(|p| Some((p.shape.cast_ray(&p.pose, &ray, max, true)?, p.owner)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Add a loose object (`CollisionModel::is_loose`) at `transform` (scale
    /// included): a body for each of the model's rigid bodies, joined as its
    /// constraints join them, the simulated ones held in place until
    /// `release`d. Masses are the NIF's (kg). Returns the bodies, by the model's
    /// body index (none for one without shapes).
    pub fn add_loose(
        &mut self,
        model: &CollisionModel,
        transform: Mat4,
        owner: esp::FormId,
        broken: &[usize],
    ) -> Vec<Option<RigidBodyHandle>> {
        let scale = shapes::decompose(transform).1;
        let mut out = Vec::with_capacity(model.bodies.len());
        for (i, desc) in model.bodies.iter().enumerate() {
            let (pose, _) = shapes::decompose(transform * desc.frame);
            let inv = pose.to_mat4().inverse();
            let parts: Vec<_> = model
                .parts
                .iter()
                .filter(|p| p.body == i && (desc.dynamic || layer_blocks_player(p.layer)))
                .filter_map(|p| {
                    let (local, s) = shapes::decompose(inv * transform * p.transform);
                    let shape = if desc.dynamic {
                        p.shape.build_solid(s)
                    } else {
                        p.shape.build(s)
                    }?;
                    Some((p, local, shape))
                })
                .collect();
            if parts.is_empty() {
                out.push(None);
                continue;
            }
            let body = if desc.dynamic {
                RigidBodyBuilder::dynamic()
                    .linear_damping(0.1)
                    .angular_damping(0.5)
                    .ccd_enabled(true)
                    .locked_axes(LockedAxes::all())
                    .sleeping(true)
            } else {
                RigidBodyBuilder::fixed()
            };
            let h = self.world.insert_body(body.pose(pose));
            if !desc.dynamic {
                self.anchored.insert(h);
            }
            let mass = desc.mass.max(0.1) / parts.len() as f32;
            for (p, local, shape) in parts {
                let c = ColliderBuilder::new(shape)
                    .position(local)
                    .mass(mass)
                    .friction(p.friction.clamp(0.0, 1.5))
                    .restitution(p.restitution.clamp(0.0, 0.9))
                    .build();
                let ch = self.world.insert_collider(c, Some(h));
                self.owners.insert(ch, owner);
                self.materials.insert(ch, p.materials.clone());
            }
            out.push(Some(h));
        }
        for (i, j) in model.joints.iter().enumerate() {
            if broken.contains(&i) {
                continue;
            }
            if let (Some(Some(a)), Some(Some(b))) = (out.get(j.a), out.get(j.b)) {
                let h = self.world.insert_impulse_joint(*a, *b, joint(j, scale));
                if let Some(t) = j.breaks {
                    self.breakable.push((h, t * METRE, owner, i));
                }
            }
        }
        out
    }

    /// Remove a loose object's body and its colliders.
    pub fn remove_body(&mut self, h: RigidBodyHandle) {
        let colliders: Vec<ColliderHandle> = self
            .world
            .bodies
            .get(h)
            .map(|b| b.colliders().to_vec())
            .unwrap_or_default();
        self.world.remove_body_with_colliders(h, true);
        self.anchored.remove(&h);
        for c in colliders {
            self.owners.remove(&c);
            self.materials.remove(&c);
        }
    }

    /// Where a body is (no scale), and whether it is asleep.
    pub fn body_pose(&self, h: RigidBodyHandle) -> Option<(Mat4, bool)> {
        let b = self.world.bodies.get(h)?;
        Some((b.position().to_mat4(), b.is_sleeping()))
    }

    /// The bounds of a body's colliders in the body's own frame (no scale).
    pub fn body_local_bounds(&self, h: RigidBodyHandle) -> Option<(Vec3, Vec3)> {
        let b = self.world.bodies.get(h)?;
        b.colliders()
            .iter()
            .filter_map(|&c| {
                let c = self.world.colliders.get(c)?;
                let at = c.position_wrt_parent().copied().unwrap_or_default();
                let aabb = c.shape().compute_aabb(&at);
                Some((aabb.mins, aabb.maxs))
            })
            .reduce(|(lo, hi), (l, h)| (lo.min(l), hi.max(h)))
    }

    /// Hand a body to scripted motion (`keyframed`: moved where it is told,
    /// carrying what it meets) or back to the simulation.
    pub fn set_body_keyframed(&mut self, h: RigidBodyHandle, keyframed: bool) {
        if let Some(b) = self.world.bodies.get_mut(h) {
            b.set_body_type(
                if keyframed {
                    RigidBodyType::KinematicPositionBased
                } else {
                    RigidBodyType::Dynamic
                },
                true,
            );
        }
    }

    /// Move a keyframed body to `m` (no scale) over the next step.
    pub fn move_keyframed(&mut self, h: RigidBodyHandle, m: Mat4) {
        if let Some(b) = self.world.bodies.get_mut(h) {
            b.set_next_kinematic_position(shapes::decompose(m).0);
        }
    }

    /// How far below `origin` (within `max`) the world's fixed collision is:
    /// the land, roads and rocks, not loose objects or actors.
    pub fn fixed_below(&self, origin: Vec3, max: f32) -> Option<f32> {
        let ray = Ray::new(origin, -Vec3::Z);
        let not_actor = |h: ColliderHandle, _: &Collider| !self.capsules.contains(&h);
        let (_, t) = self.world.cast_ray(
            &ray,
            max,
            true,
            QueryFilter::only_fixed().predicate(&not_actor),
        )?;
        Some(t)
    }

    /// Put a body somewhere (no scale), at rest.
    pub fn set_body_pose(&mut self, h: RigidBodyHandle, m: Mat4) {
        if let Some(b) = self.world.bodies.get_mut(h) {
            let (pose, _) = shapes::decompose(m);
            b.set_position(pose, true);
            b.set_linvel(Vec3::ZERO, true);
            b.set_angvel(Vec3::ZERO, true);
        }
    }

    /// Let a loose object's body move, asleep (`asleep`) until disturbed or
    /// moving already.
    pub fn release(&mut self, h: RigidBodyHandle, asleep: bool) {
        if let Some(b) = self.world.bodies.get_mut(h) {
            b.set_locked_axes(LockedAxes::empty(), !asleep);
            if asleep {
                b.sleep();
            }
        }
    }

    /// The bodies of what `owner` owns (its loose object).
    fn owner_bodies(&self, owner: esp::FormId) -> Vec<RigidBodyHandle> {
        let mut out: Vec<RigidBodyHandle> = self
            .owners
            .iter()
            .filter(|(_, o)| **o == owner)
            .filter_map(|(h, _)| self.world.colliders.get(*h)?.parent())
            .collect();
        out.sort_unstable_by_key(|h| h.into_raw_parts());
        out.dedup();
        out
    }

    /// Push what `owner` owns: an impulse (kg game units / s) through its centre
    /// of mass. False if it has no body.
    pub fn apply_impulse(&mut self, owner: esp::FormId, impulse: Vec3) -> bool {
        let bodies = self.owner_bodies(owner);
        let mass_of = |w: &PhysicsWorld, h: RigidBodyHandle| {
            w.bodies
                .get(h)
                .filter(|b| b.is_dynamic())
                .map_or(0.0, |b| b.mass())
        };
        let total: f32 = bodies.iter().map(|&h| mass_of(&self.world, h)).sum();
        for &h in &bodies {
            let share = mass_of(&self.world, h) / total.max(1e-3);
            if let Some(b) = self.world.bodies.get_mut(h)
                && b.is_dynamic()
            {
                // Shared by the object's bodies by mass (all of it for one).
                let impulse = impulse * share;
                b.apply_impulse(impulse, true);
                log::debug!(
                    "{owner}: impulse {impulse:?} on {:.2} kg: {:?}",
                    b.mass(),
                    b.linvel()
                );
            }
        }
        !bodies.is_empty()
    }

    /// Change how what `owner` owns moves (but the bodies its NIF fixes). False
    /// if it has no body.
    pub fn set_motion(&mut self, owner: esp::FormId, motion: Motion) -> bool {
        let bodies = self.owner_bodies(owner);
        for &h in bodies.iter().filter(|h| !self.anchored.contains(h)) {
            if let Some(b) = self.world.bodies.get_mut(h) {
                let t = match motion {
                    Motion::Dynamic => RigidBodyType::Dynamic,
                    Motion::Keyframed => RigidBodyType::KinematicPositionBased,
                    Motion::Fixed => RigidBodyType::Fixed,
                };
                b.set_body_type(t, true);
            }
        }
        !bodies.is_empty()
    }

    /// The middle of what `owner` owns that moves (its bodies' mean position).
    pub fn owner_center(&self, owner: esp::FormId) -> Option<Vec3> {
        let at: Vec<Vec3> = self
            .owner_bodies(owner)
            .iter()
            .filter_map(|&h| self.world.bodies.get(h))
            .filter(|b| !b.is_fixed())
            .map(|b| b.center_of_mass())
            .collect();
        (!at.is_empty()).then(|| at.iter().sum::<Vec3>() / at.len() as f32)
    }

    /// What moves (dynamic bodies' owners) with a body's centre of mass
    /// within `radius` of `centre`: (owner, that centre, the body's mass),
    /// one entry for each owner, its nearest body.
    pub fn dynamic_owners_within(
        &self,
        centre: Vec3,
        radius: f32,
    ) -> Vec<(esp::FormId, Vec3, f32)> {
        let mut out: HashMap<esp::FormId, (Vec3, f32)> = HashMap::new();
        for (h, owner) in &self.owners {
            let Some(b) = self
                .world
                .colliders
                .get(*h)
                .and_then(|c| c.parent())
                .and_then(|p| self.world.bodies.get(p))
                .filter(|b| b.is_dynamic())
            else {
                continue;
            };
            let at = b.center_of_mass();
            if at.distance(centre) > radius {
                continue;
            }
            let e = out.entry(*owner).or_insert((at, b.mass()));
            if at.distance(centre) < e.0.distance(centre) {
                *e = (at, b.mass());
            }
        }
        let mut v: Vec<_> = out.into_iter().map(|(o, (at, m))| (o, at, m)).collect();
        v.sort_by_key(|(o, _, _)| o.0);
        v
    }

    /// Whether what `owner` owns is a simulated (dynamic) body.
    pub fn is_dynamic_owner(&self, owner: esp::FormId) -> bool {
        self.owner_bodies(owner)
            .iter()
            .any(|&h| self.world.bodies.get(h).is_some_and(|b| b.is_dynamic()))
    }

    /// Combined bounds and mass of an owner's dynamic colliders.
    pub(crate) fn dynamic_bounds(&self, owner: esp::FormId) -> Option<(Vec3, Vec3, f32)> {
        self.owner_bodies(owner)
            .iter()
            .filter_map(|&h| self.world.bodies.get(h))
            .filter(|b| b.is_dynamic())
            .filter_map(|b| {
                self.colliders_bounds(b.colliders())
                    .map(|(lo, hi)| (lo, hi, b.mass()))
            })
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1), a.2 + b.2))
    }

    /// A body's mass (kg) and speed (game units / s).
    pub fn body_mass_speed(&self, h: RigidBodyHandle) -> (f32, f32) {
        self.world
            .bodies
            .get(h)
            .map_or((0.0, 0.0), |b| (b.mass(), b.linvel().length()))
    }

    /// How what `owner` owns moves, if it has a body.
    pub fn motion(&self, owner: esp::FormId) -> Option<Motion> {
        let bodies = self.owner_bodies(owner);
        let h = bodies
            .iter()
            .find(|h| !self.anchored.contains(h))
            .or(bodies.first())?;
        let b = self.world.bodies.get(*h)?;
        Some(match b.body_type() {
            RigidBodyType::Dynamic => Motion::Dynamic,
            RigidBodyType::Fixed => Motion::Fixed,
            _ => Motion::Keyframed,
        })
    }

    /// Turn colliders on or off (e.g. an open door's leaves).
    pub fn set_enabled(&mut self, handles: &[ColliderHandle], enabled: bool) {
        for &h in handles {
            if let Some(c) = self.world.colliders.get_mut(h) {
                c.set_enabled(enabled);
            }
        }
    }

    /// A capsule standing at `feet`, used for actors.
    pub fn add_actor_capsule(
        &mut self,
        feet: Vec3,
        scale: f32,
        owner: esp::FormId,
    ) -> ColliderHandle {
        let r = 20.0 * scale;
        let half = 40.0 * scale;
        let c = ColliderBuilder::new(SharedShape::capsule_z(half, r))
            .position(Pose::from_translation(feet + Vec3::Z * (half + r)))
            .collision_groups(InteractionGroups::new(
                ACTOR_GROUP,
                Group::ALL,
                InteractionTestMode::And,
            ))
            .build();
        let h = self.world.insert_collider(c, None);
        self.owners.insert(h, owner);
        self.capsules.insert(h);
        h
    }

    /// Move an actor capsule so that its feet are at `feet`.
    pub fn move_actor_capsule(&mut self, h: ColliderHandle, feet: Vec3) {
        if let Some(c) = self.world.colliders.get_mut(h) {
            let lift = c
                .shape()
                .as_capsule()
                .map(|cap| cap.half_height() + cap.radius)
                .unwrap_or(0.0);
            c.set_translation(feet + Vec3::Z * lift);
            let (pose, shape) = (*c.position(), c.shared_shape().clone());
            self.wake_touching(pose, &shape);
        }
    }

    /// Where an actor's capsule walking from `from` towards `to` (feet, in XY)
    /// ends up, sliding along what it meets: the world's fixed and keyframed
    /// collision above a step's height, not loose objects (it pushes those),
    /// other actors (they step aside) or corpses. Already overlapping
    /// something, it may move out of it but not further in. Keeps `to`'s height.
    pub fn slide_actor(&self, capsule: ColliderHandle, from: Vec3, to: Vec3) -> Vec3 {
        const STEP: f32 = 36.0;
        const SKIN: f32 = 1.0;
        let Some(cap) = self
            .world
            .colliders
            .get(capsule)
            .and_then(|c| c.shape().as_capsule())
        else {
            return to;
        };
        let (r, half) = (cap.radius, cap.half_height());
        // The capsule above a step's height (the ground and stairs below are
        // the navmesh's business), and thinner: the navmesh keeps actors off
        // walls, so this only stops them where it runs on through something
        // solid (a closed gate).
        let step = STEP.min(half);
        let shape = SharedShape::capsule_z(half - step * 0.5, r * 0.6);
        let lift = half + r + step * 0.5;
        let not_actor = |h: ColliderHandle, _: &Collider| !self.capsules.contains(&h);
        let filter = QueryFilter::exclude_dynamic()
            .exclude_sensors()
            .groups(InteractionGroups::new(
                Group::ALL,
                Group::ALL ^ RAGDOLL_GROUP ^ ACTOR_GROUP,
                InteractionTestMode::And,
            ))
            .predicate(&not_actor);
        let qp = self.world.query_pipeline_with_filter(filter);
        let options = rapier3d::parry::query::ShapeCastOptions {
            max_time_of_impact: 1.0,
            target_distance: SKIN,
            stop_at_penetration: false,
            compute_impact_geometry_on_penetration: true,
        };
        let mut at = from.with_z(from.z + lift);
        let mut left = (to - from).with_z(0.0);
        // Within the skin of something (or into it), a cast meets it at once
        // whichever way it goes, even along it or away. So first out to the
        // skin, across the ground: the casts then meet only what it comes
        // nearer to. Into something deeper than a skin or two, it comes out
        // a little a frame.
        for _ in 0..4 {
            let pose = Pose::from_translation(at);
            let mut push = Vec3::ZERO;
            let near = shape.compute_aabb(&pose).loosened(SKIN);
            for (_, c) in qp.intersect_aabb_conservative(near) {
                if let Ok(Some(k)) =
                    rapier3d::parry::query::contact(&pose, &*shape.0, c.position(), c.shape(), SKIN)
                    && k.dist < SKIN
                {
                    push -= k.normal1.with_z(0.0) * (SKIN + 0.01 - k.dist);
                }
            }
            if push.length_squared() < 1e-6 {
                break;
            }
            at += push.clamp_length_max(2.0 * SKIN);
        }
        for _ in 0..3 {
            if left.length_squared() < 1e-4 {
                break;
            }
            let pose = Pose::from_translation(at);
            let Some((_, hit)) = qp.cast_shape(&pose, left, &*shape.0, options) else {
                at += left;
                break;
            };
            let t = hit.time_of_impact.clamp(0.0, 1.0);
            at += left * t;
            left *= 1.0 - t;
            // Slide along what it met (the part of the rest not into it).
            let Some(n) = hit.normal1.with_z(0.0).try_normalize() else {
                break;
            };
            left -= n * left.dot(n).min(0.0);
        }
        at.with_z(to.z)
    }

    /// Where each of the colliders is: none for one disabled or gone.
    pub fn collider_poses(&self, hs: &[ColliderHandle]) -> Vec<Option<Pose>> {
        hs.iter()
            .map(|&h| {
                let c = self.world.colliders.get(h)?;
                c.is_enabled().then(|| *c.position())
            })
            .collect()
    }

    /// The bounds (min, max) of those of the colliders enabled.
    pub fn colliders_bounds(&self, hs: &[ColliderHandle]) -> Option<(Vec3, Vec3)> {
        hs.iter()
            .filter_map(|&h| self.world.colliders.get(h))
            .filter(|c| c.is_enabled())
            .map(|c| {
                let b = c.compute_aabb();
                (b.mins, b.maxs)
            })
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    /// Whether `shape` at `pose` overlaps any of the (enabled) colliders.
    pub fn colliders_intersect(
        &self,
        hs: &[ColliderHandle],
        shape: &dyn Shape,
        pose: &Pose,
    ) -> bool {
        let dispatcher = self.world.narrow_phase.query_dispatcher();
        hs.iter()
            .filter_map(|&h| self.world.colliders.get(h))
            .filter(|c| c.is_enabled())
            .any(|c| {
                dispatcher
                    .intersection_test(&pose.inv_mul(c.position()), shape, c.shape())
                    .is_ok_and(|hit| hit.intersecting)
            })
    }

    /// Wake the sleeping loose objects a shape overlaps (an actor walking into
    /// them): the physics engine doesn't for colliders moved by hand.
    fn wake_touching(&mut self, pose: Pose, shape: &SharedShape) {
        let qp = self.world.query_pipeline();
        let hs: Vec<RigidBodyHandle> = qp
            .intersect_shape(pose, &*shape.0)
            .filter_map(|(_, c)| c.parent())
            .collect();
        for h in hs {
            if self
                .world
                .bodies
                .get(h)
                .is_some_and(|b| b.is_dynamic() && b.is_sleeping())
            {
                self.world.wake_up(h, true);
            }
        }
    }

    /// Move all colliders owned by a reference by `delta` (a rigid transform).
    pub fn transform_owner(&mut self, owner: esp::FormId, delta: Mat4) {
        let hs: Vec<ColliderHandle> = self
            .owners
            .iter()
            .filter(|(_, o)| **o == owner)
            .map(|(h, _)| *h)
            .collect();
        for h in self.owner_bodies(owner) {
            if let Some(b) = self.world.bodies.get(h) {
                let m = delta * b.position().to_mat4();
                self.set_body_pose(h, m);
            }
        }
        for h in hs {
            if let Some(c) = self.world.colliders.get_mut(h)
                && c.parent().is_none()
            {
                let (pose, _) = shapes::decompose(delta * c.position().to_mat4());
                c.set_position(pose);
            }
        }
    }

    /// Enable or disable all colliders owned by a reference.
    pub fn set_owner_enabled(&mut self, owner: esp::FormId, enabled: bool) {
        let hs: Vec<ColliderHandle> = self
            .owners
            .iter()
            .filter(|(_, o)| **o == owner)
            .map(|(h, _)| *h)
            .collect();
        for h in hs {
            if let Some(c) = self.world.colliders.get_mut(h) {
                c.set_enabled(enabled);
            }
        }
        for h in self.owner_bodies(owner) {
            if let Some(b) = self.world.bodies.get_mut(h) {
                b.set_enabled(enabled);
            }
        }
    }

    pub fn remove_colliders(&mut self, handles: &[ColliderHandle]) {
        for &h in handles {
            self.world.remove_collider(h);
            self.owners.remove(&h);
            self.capsules.remove(&h);
            self.materials.remove(&h);
            self.terrain.remove(&h);
        }
    }

    /// Add a landscape cell as a triangle mesh.
    pub fn add_terrain(&mut self, land: &crate::world::terrain::Land) -> Option<ColliderHandle> {
        use crate::world::terrain::{CELL_SIZE, VERTS};
        let o = land.origin();
        let step = CELL_SIZE / 32.0;
        let mut v = Vec::with_capacity(VERTS * VERTS);
        for r in 0..VERTS {
            for c in 0..VERTS {
                v.push(Vec3::new(
                    o.x + c as f32 * step,
                    o.y + r as f32 * step,
                    land.heights[r * VERTS + c],
                ));
            }
        }
        let mut t = Vec::with_capacity(32 * 32 * 2);
        for r in 0..32u32 {
            for c in 0..32u32 {
                let a = r * VERTS as u32 + c;
                let b = a + 1;
                let cc = a + VERTS as u32 + 1;
                let d = a + VERTS as u32;
                t.push([a, b, cc]);
                t.push([a, cc, d]);
            }
        }
        let shape = SharedShape::trimesh(v, t).ok()?;
        let h = self
            .world
            .insert_collider(ColliderBuilder::new(shape).build(), None);
        self.terrain.insert(h);
        Some(h)
    }

    /// Update the broad phase after colliders were added.
    /// Drop a ragdoll in: each body placed where `body_world` (its bone's world
    /// transform times its offset, scale included) puts it.
    pub fn spawn_ragdoll(
        &mut self,
        desc: &crate::world::ragdoll::RagdollDesc,
        body_world: impl Fn(usize) -> Mat4,
        velocity: Vec3,
        owner: esp::FormId,
        mode: RagdollMode,
    ) -> Ragdoll {
        let groups = InteractionGroups::new(
            RAGDOLL_GROUP,
            Group::ALL ^ ACTOR_GROUP,
            InteractionTestMode::And,
        );
        let placed: Vec<(Pose, f32, SharedShape)> = desc
            .bodies
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let (pose, s) = shapes::decompose(body_world(i));
                (
                    pose,
                    s,
                    SharedShape::capsule(b.p1 * s, b.p2 * s, b.radius * s),
                )
            })
            .collect();
        // Bodies that start in the ground or a rock (feet animated into a slope
        // or through a stone) would be held there by it: lift the whole ragdoll
        // until none is, each body swept down onto what is under it from where
        // its lowest point is level with the highest body's centre. (Lifting
        // only those pulls on their joints so hard that small bodies, toes, go
        // straight back under.)
        let top = placed
            .iter()
            .map(|(p, ..)| p.translation.z)
            .fold(f32::NEG_INFINITY, f32::max);
        let filter = QueryFilter::exclude_dynamic().groups(groups);
        let lift = placed
            .iter()
            .filter_map(|(pose, _, shape)| {
                let low = shape.compute_aabb(pose).mins.z;
                let drop = top - low;
                if drop <= 0.0 {
                    return None;
                }
                let mut above = *pose;
                above.translation.z += drop;
                let (_, hit) = self.world.cast_shape(
                    &above,
                    -Vec3::Z * drop,
                    &**shape,
                    rapier3d::parry::query::ShapeCastOptions::with_max_time_of_impact(1.0),
                    filter,
                )?;
                Some((1.0 - hit.time_of_impact) * drop + 0.5)
            })
            .fold(0.0, f32::max);
        if lift > 0.0 {
            log::debug!("{owner}: ragdoll lifted {lift:.0} out of the ground");
        }
        let mut scale = 1.0;
        let mut bodies = Vec::with_capacity(desc.bodies.len());
        for (b, (mut pose, s, shape)) in desc.bodies.iter().zip(placed) {
            pose.translation.z += lift;
            scale = s;
            let body = RigidBodyBuilder::dynamic()
                .pose(pose)
                .linvel(velocity)
                .linear_damping(0.2)
                .angular_damping(1.0)
                .ccd_enabled(true);
            let collider = ColliderBuilder::new(shape)
                .mass(b.mass)
                .friction(0.8)
                .collision_groups(groups)
                .active_hooks(ActiveHooks::FILTER_CONTACT_PAIRS)
                .user_data(self.next_ragdoll as u128);
            let (h, c) = self.world.insert(body, collider);
            self.owners.insert(c, owner);
            bodies.push(h);
        }
        self.next_ragdoll += 1;
        let joints = desc
            .joints
            .iter()
            .map(|j| {
                (
                    self.world
                        .insert_impulse_joint(bodies[j.a], bodies[j.b], joint(j, scale)),
                    j.a,
                    j.b,
                    !matches!(j.kind, crate::world::ragdoll::JointKind::Rope(_)),
                )
            })
            .collect();
        Ragdoll {
            bodies,
            scale,
            joints,
            mode,
        }
    }

    /// An actor-level velocity impulse, distributed by body mass. Applying the
    /// same velocity change to every body avoids tearing a joint chain apart.
    /// `at`, when supplied, is a world-space application point.
    pub fn apply_ragdoll_impulse(&mut self, r: &Ragdoll, delta_velocity: Vec3, at: Option<Vec3>) {
        if !delta_velocity.is_finite() {
            return;
        }
        for &h in &r.bodies {
            if let Some(b) = self.world.bodies.get_mut(h) {
                let impulse = delta_velocity * b.mass();
                if let Some(at) = at {
                    b.apply_impulse_at_point(impulse, at, true);
                } else {
                    b.apply_impulse(impulse, true);
                }
            }
        }
    }

    /// Drive joint-local angular targets from desired body rotations. Locked
    /// axes and rope joints are never motorized. A zero authored force is limp.
    pub fn set_ragdoll_targets(
        &mut self,
        r: &mut Ragdoll,
        rotations: &[glam::Quat],
        weights: &[f32],
        mode: RagdollMode,
    ) {
        r.mode = mode;
        let (tau, damping, force) = match mode {
            RagdollMode::Limp => (0.0, 0.0, 0.0),
            RagdollMode::Powered {
                tau,
                damping,
                max_force,
            } => (tau.max(0.0), damping.max(0.0), max_force.max(0.0)),
        };
        for &(h, a, b, motorized) in &r.joints {
            if !motorized {
                continue;
            }
            let Some(j) = self.world.impulse_joints.get_mut(h, force > 0.0) else {
                continue;
            };
            let (Some(ra), Some(rb)) = (rotations.get(a), rotations.get(b)) else {
                continue;
            };
            let relative = (j.data.local_frame1.rotation.inverse()
                * ra.inverse()
                * *rb
                * j.data.local_frame2.rotation)
                .normalize();
            let target = relative.to_scaled_axis();
            let weight = weights.get(b).copied().unwrap_or(1.0).clamp(0.0, 1.0);
            j.data.motor_axes = JointAxesMask::empty();
            if !target.is_finite() || !force.is_finite() || force == 0.0 {
                continue;
            }
            for (axis, angle) in [JointAxis::AngX, JointAxis::AngY, JointAxis::AngZ]
                .into_iter()
                .zip(target.to_array())
            {
                if j.data.locked_axes.contains(axis.into()) {
                    continue;
                }
                // Acceleration motors make the response independent of the
                // actor's mass. Havok-to-Rapier gain mapping is provisional.
                j.data.set_motor_model(axis, MotorModel::AccelerationBased);
                j.data
                    .set_motor_position(axis, angle, tau * 40.0 * weight, damping * 8.0 * weight);
                j.data.set_motor_max_force(axis, force * weight);
            }
        }
    }

    pub fn keyframe_ragdoll(&mut self, r: &Ragdoll, transforms: &[Mat4], dt: f32) {
        if dt <= 0.0 {
            return;
        }
        for (&h, &m) in r.bodies.iter().zip(transforms) {
            if !m.is_finite() {
                continue;
            }
            if let Some(b) = self.world.bodies.get_mut(h) {
                b.set_body_type(RigidBodyType::KinematicPositionBased, true);
                b.set_next_kinematic_position(shapes::decompose(m).0);
            }
        }
    }

    pub fn ragdoll_velocities(&self, r: &Ragdoll) -> Vec<(Vec3, Vec3)> {
        r.bodies
            .iter()
            .map(|&h| {
                self.world
                    .bodies
                    .get(h)
                    .map_or((Vec3::ZERO, Vec3::ZERO), |b| (b.linvel(), b.angvel()))
            })
            .collect()
    }
    pub fn place_ragdoll(&mut self, r: &Ragdoll, transforms: &[Mat4], velocities: &[(Vec3, Vec3)]) {
        for (i, (&h, &m)) in r.bodies.iter().zip(transforms).enumerate() {
            if let Some(b) = self.world.bodies.get_mut(h) {
                b.set_position(shapes::decompose(m).0, true);
                if let Some(&(v, w)) = velocities.get(i) {
                    b.set_linvel(v, true);
                    b.set_angvel(w, true);
                }
            }
        }
    }

    pub fn ragdoll_at_rest(&self, r: &Ragdoll, linear: f32, angular: f32) -> bool {
        !r.bodies.is_empty()
            && r.bodies.iter().all(|&h| {
                self.world.bodies.get(h).is_some_and(|b| {
                    b.linvel().length() <= linear && b.angvel().length() <= angular
                })
            })
    }

    /// Keep every body and joint, disabling motors and releasing keyframes.
    pub fn ragdoll_into_corpse(&mut self, r: &mut Ragdoll) {
        r.mode = RagdollMode::Limp;
        for &(h, _, _, _) in &r.joints {
            if let Some(j) = self.world.impulse_joints.get_mut(h, true) {
                j.data.motor_axes = JointAxesMask::empty();
            }
        }
        for &h in &r.bodies {
            if let Some(b) = self.world.bodies.get_mut(h) {
                let keyframed = b.is_kinematic();
                b.set_body_type(RigidBodyType::Dynamic, true);
                if keyframed {
                    b.set_linvel(Vec3::ZERO, true);
                    b.set_angvel(Vec3::ZERO, true);
                }
            }
        }
    }

    /// A ball-and-socket joint between two bodies at the points given in
    /// each (`AddHavokBallAndSocketConstraint`); both are woken.
    pub fn add_ball_socket(
        &mut self,
        a: RigidBodyHandle,
        local_a: Vec3,
        b: RigidBodyHandle,
        local_b: Vec3,
    ) -> ImpulseJointHandle {
        let joint = SphericalJointBuilder::new()
            .local_anchor1(local_a)
            .local_anchor2(local_b);
        let h = self.world.insert_impulse_joint(a, b, joint);
        for body in [a, b] {
            self.world.wake_up(body, true);
        }
        h
    }

    /// A fixed body with no shape to hang a joint on, at `at`.
    pub fn add_anchor(&mut self, at: Mat4) -> RigidBodyHandle {
        let (pose, _) = shapes::decompose(at);
        self.world.insert_body(RigidBodyBuilder::fixed().pose(pose))
    }

    /// Remove a joint (and an anchor body made for it).
    pub fn remove_joint(&mut self, h: ImpulseJointHandle, anchor: Option<RigidBodyHandle>) {
        self.world.remove_impulse_joint(h);
        if let Some(a) = anchor {
            self.world.remove_body_with_colliders(a, true);
        }
    }

    /// Whether a joint is still there (its bodies weren't removed).
    pub fn has_joint(&self, h: ImpulseJointHandle) -> bool {
        self.world.impulse_joints.get(h).is_some()
    }

    /// Where a ragdoll's bodies are now (world, with the actor's scale).
    pub fn ragdoll_bodies(&self, r: &Ragdoll) -> Vec<Mat4> {
        r.bodies
            .iter()
            .map(|&h| {
                self.world.bodies.get(h).map_or(Mat4::IDENTITY, |b| {
                    b.position().to_mat4() * Mat4::from_scale(Vec3::splat(r.scale))
                })
            })
            .collect()
    }

    pub fn remove_ragdoll(&mut self, r: &Ragdoll) {
        for &h in &r.bodies {
            self.remove_body(h);
        }
    }

    pub fn step(&mut self, dt: f32) {
        self.world.integration_parameters.dt = dt.clamp(1.0 / 240.0, 1.0 / 30.0);
        self.world.step_with_events(&RagdollHooks, &());
        self.break_joints();
    }

    /// Breakable joints whose last step's linear impulse passed their
    /// threshold come apart (`broken`).
    fn break_joints(&mut self) {
        let mut gone = Vec::new();
        self.breakable.retain(|&(h, threshold, owner, i)| {
            let Some(j) = self.world.impulse_joints.get(h) else {
                return false;
            };
            // Locked axes' impulses and the linear limits' (a rope's length).
            let locked = Vec3::new(j.impulses[0], j.impulses[1], j.impulses[2]);
            let limits = Vec3::new(
                j.data.limits[0].impulse,
                j.data.limits[1].impulse,
                j.data.limits[2].impulse,
            );
            let impulse = (locked.length_squared() + limits.length_squared()).sqrt();
            if impulse > 1.0 {
                log::trace!("{owner} joint {i} impulse {impulse:.0}");
            }
            if impulse <= threshold {
                return true;
            }
            log::info!("{owner}: joint {i} breaks ({impulse:.0} > {threshold:.0})");
            gone.push((h, owner, i));
            false
        });
        for (h, owner, i) in gone {
            self.world.remove_impulse_joint(h);
            self.broken.push((owner, i));
        }
    }

    /// Move the player capsule (centre position) by `desired`. Returns (new position, grounded).
    /// Loose objects in the way are pushed aside.
    pub fn move_player(&mut self, pos: Vec3, desired: Vec3, dt: f32) -> (Vec3, bool) {
        let pose = Pose::from_translation(pos);
        let mut hits = Vec::new();
        // Corpses don't stop the player, and aren't pushed.
        let filter = QueryFilter::default().groups(InteractionGroups::new(
            Group::ALL,
            Group::ALL ^ RAGDOLL_GROUP,
            InteractionTestMode::And,
        ));
        let filter = match self.held {
            Some(h) => filter.exclude_rigid_body(h),
            None => filter,
        };
        let m = {
            let qp = self.world.query_pipeline_with_filter(filter);
            self.controller
                .move_shape(dt, &qp, &*self.player_shape.0, &pose, desired, |c| {
                    hits.push(c)
                })
        };
        if !hits.is_empty() {
            let w = &mut self.world;
            let mut qp = w.broad_phase.as_query_pipeline_mut(
                w.narrow_phase.query_dispatcher(),
                &mut w.bodies,
                &mut w.colliders,
                filter,
            );
            self.controller.solve_character_collision_impulses(
                dt,
                &mut qp,
                &*self.player_shape.0,
                PLAYER_MASS,
                &hits,
            );
        }
        (pos + m.translation, m.grounded)
    }

    /// Cast a ray at the ground and what stands on it, ignoring actors: the hit
    /// distance and surface normal.
    pub fn ground_ray(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<(f32, Vec3)> {
        let ray = Ray::new(origin, dir);
        let not_actor = |h: ColliderHandle, _: &Collider| !self.capsules.contains(&h);
        let (_, hit) = self.world.cast_ray_and_get_normal(
            &ray,
            max,
            true,
            QueryFilter::default().predicate(&not_actor),
        )?;
        Some((hit.time_of_impact, hit.normal))
    }

    /// Resolve initial overlaps when returning a character controller to the
    /// world. Each contact pushes out along its separating normal; dynamic
    /// bodies and other actors do not choose the standing location.
    pub fn recover_actor_position(&self, capsule: Option<ColliderHandle>, feet: Vec3) -> Vec3 {
        let shape = capsule
            .and_then(|h| self.world.colliders.get(h))
            .map_or_else(|| self.player_shape.clone(), |c| c.shared_shape().clone());
        let lift = shape
            .as_capsule()
            .map_or(self.player_half_height + self.player_radius, |c| {
                c.half_height() + c.radius
            });
        let filter =
            QueryFilter::exclude_dynamic()
                .exclude_sensors()
                .groups(InteractionGroups::new(
                    Group::ALL,
                    Group::ALL ^ RAGDOLL_GROUP ^ ACTOR_GROUP,
                    InteractionTestMode::And,
                ));
        let qp = self.world.query_pipeline_with_filter(filter);
        let mut at = feet + Vec3::Z * lift;
        for _ in 0..8 {
            let pose = Pose::from_translation(at);
            let mut correction = Vec3::ZERO;
            for (_, c) in qp.intersect_shape(pose, &*shape.0) {
                if let Ok(Some(contact)) =
                    rapier3d::parry::query::contact(&pose, &*shape.0, c.position(), c.shape(), 0.0)
                {
                    if contact.dist < -0.05 {
                        correction -= contact.normal1 * (0.1 - contact.dist);
                    }
                }
            }
            if correction.length_squared() < 1e-4 {
                break;
            }
            at += correction.clamp_length_max(64.0);
        }
        at - Vec3::Z * lift
    }

    /// Support below a recovering actor, excluding its own physical bodies.
    pub fn recovery_ground(&self, origin: Vec3, max: f32) -> Option<(f32, Vec3)> {
        let filter =
            QueryFilter::exclude_dynamic()
                .exclude_sensors()
                .groups(InteractionGroups::new(
                    Group::ALL,
                    Group::ALL ^ RAGDOLL_GROUP ^ ACTOR_GROUP,
                    InteractionTestMode::And,
                ));
        let (_, hit) =
            self.world
                .cast_ray_and_get_normal(&Ray::new(origin, -Vec3::Z), max, true, filter)?;
        Some((hit.time_of_impact, hit.normal))
    }

    /// What the ground straight below `origin` (within `max`) is made of, ignoring
    /// actors: the hit distance and the surface.
    pub fn surface_below(&self, origin: Vec3, max: f32) -> Option<(f32, Surface)> {
        self.surface_ray(origin, -Vec3::Z, max)
            .map(|(t, _, s)| (t, s))
    }

    /// What a ray from `origin` along `dir` (within `max`) meets, ignoring
    /// actors: the hit distance, the surface normal and what it's made of.
    pub fn surface_ray(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<(f32, Vec3, Surface)> {
        let ray = Ray::new(origin, dir);
        let not_actor = |h: ColliderHandle, _: &Collider| !self.capsules.contains(&h);
        let (h, hit) = self.world.cast_ray_and_get_normal(
            &ray,
            max,
            true,
            QueryFilter::default().predicate(&not_actor),
        )?;
        if self.terrain.contains(&h) {
            return Some((hit.time_of_impact, hit.normal, Surface::Terrain));
        }
        let m = self.materials.get(&h)?;
        // Mesh faces are numbered past the triangle count when hit from behind.
        let i = match hit.feature {
            FeatureId::Face(i) if m.len() > 1 => i as usize % m.len(),
            _ => 0,
        };
        Some((hit.time_of_impact, hit.normal, Surface::Havok(*m.get(i)?)))
    }

    /// Cast a ray past what `owner` owns (its capsule, its ragdoll), returning
    /// the hit distance and the owning reference (if any).
    pub fn raycast_excluding(
        &self,
        origin: Vec3,
        dir: Vec3,
        max: f32,
        owner: esp::FormId,
    ) -> Option<(f32, Option<esp::FormId>)> {
        let ray = Ray::new(origin, dir);
        let not_owner = |h: ColliderHandle, _: &Collider| self.owners.get(&h) != Some(&owner);
        let (h, toi) = self.world.cast_ray(
            &ray,
            max,
            true,
            QueryFilter::default().predicate(&not_owner),
        )?;
        Some((toi, self.owners.get(&h).copied()))
    }

    /// [`Self::raycast_excluding`], passing through actors' capsules and
    /// ragdolls too (what explosions see past: Skyrim SE, `test-mod
    /// explosions`).
    pub fn raycast_past_actors(
        &self,
        origin: Vec3,
        dir: Vec3,
        max: f32,
        owner: esp::FormId,
    ) -> Option<(f32, Option<esp::FormId>)> {
        let ray = Ray::new(origin, dir);
        let pass = |h: ColliderHandle, c: &Collider| {
            self.owners.get(&h) != Some(&owner) && !self.capsules.contains(&h) && c.user_data == 0
        };
        let (h, toi) =
            self.world
                .cast_ray(&ray, max, true, QueryFilter::default().predicate(&pass))?;
        Some((toi, self.owners.get(&h).copied()))
    }

    /// Diagnostics: every collider a ray passes through, tested one by one rather
    /// than through the broad phase, nearest first. Each hit says whether scene
    /// queries (the broad phase) also see it, and whether it is enabled.
    pub fn probe_ray(&self, origin: Vec3, dir: Vec3, max: f32) -> Vec<ProbeHit> {
        let ray = Ray::new(origin, dir);
        let seen: std::collections::HashSet<ColliderHandle> = self
            .world
            .intersect_ray(ray, max, true, QueryFilter::default())
            .map(|(h, _, _)| h)
            .collect();
        let mut hits: Vec<ProbeHit> = self
            .world
            .colliders
            .iter()
            .filter_map(|(h, co)| {
                let hit = co
                    .shape()
                    .cast_ray_and_get_normal(co.position(), &ray, max, true)?;
                Some(ProbeHit {
                    handle: h,
                    toi: hit.time_of_impact,
                    in_broad_phase: seen.contains(&h),
                    enabled: co.is_enabled(),
                    owner: self.owners.get(&h).copied(),
                    bounds: {
                        let b = co.compute_aabb();
                        (b.mins, b.maxs)
                    },
                })
            })
            .collect();
        hits.sort_by(|a, b| a.toi.total_cmp(&b.toi));
        hits
    }

    /// Whether the collider still exists.
    pub fn has_collider(&self, h: ColliderHandle) -> bool {
        self.world.colliders.contains(h)
    }

    /// Cast a ray: the hit distance, the owning reference (if any) and the
    /// body hit (none for the world's fixed collision).
    pub fn raycast_body(
        &self,
        origin: Vec3,
        dir: Vec3,
        max: f32,
    ) -> Option<(f32, Option<esp::FormId>, Option<RigidBodyHandle>)> {
        let ray = Ray::new(origin, dir);
        let (h, toi) = self
            .world
            .cast_ray(&ray, max, true, QueryFilter::default())?;
        let body = self.world.colliders.get(h).and_then(|c| c.parent());
        Some((toi, self.owners.get(&h).copied(), body))
    }

    /// Whether a body is simulated, and its point at `world` in its own frame.
    pub fn body_local_point(&self, h: RigidBodyHandle, world: Vec3) -> Option<(bool, Vec3)> {
        let b = self.world.bodies.get(h)?;
        Some((b.is_dynamic(), b.position().inverse_transform_point(world)))
    }

    /// Pull a held body's point `local` (in its frame) towards `target` for the
    /// next step of `dt`, as if `mass` hung there (the whole object, or the
    /// whole ragdoll), with at most `max_force`, its weight held up within it;
    /// its spin damped. Returns how far the point is from the target, none if
    /// the body is gone.
    pub fn drive_held(
        &mut self,
        h: RigidBodyHandle,
        local: Vec3,
        target: Vec3,
        mass: f32,
        max_force: f32,
        dt: f32,
    ) -> Option<f32> {
        /// How fast the point closes on the target (per second), its top speed
        /// (game units / s), and the spin kept per step (no source).
        const GAIN: f32 = 12.0;
        const TOP_SPEED: f32 = 1200.0;
        const SPIN_KEPT: f32 = 0.85;
        let b = self.world.bodies.get_mut(h)?;
        let p = b.position().transform_point(local);
        let off = target.distance(p);
        if !b.is_dynamic() {
            return Some(off);
        }
        let desired = ((target - p) * GAIN).clamp_length_max(TOP_SPEED);
        let need = (desired - b.velocity_at_point(p)) * mass + Vec3::Z * GRAVITY * mass * dt;
        b.apply_impulse_at_point(need.clamp_length_max(max_force * dt), p, true);
        b.set_angvel(b.angvel() * SPIN_KEPT, true);
        Some(off)
    }

    /// What body `h` touches (within `margin`) of the actors' capsules and the
    /// player's (centred at `player`, if given): the actor (none for the
    /// player), the contact point, the body's velocity there (game units / s)
    /// and the Havok material of its collider.
    pub fn body_touches(
        &self,
        h: RigidBodyHandle,
        player: Option<Vec3>,
        margin: f32,
    ) -> Vec<(Option<esp::FormId>, Vec3, Vec3, u32)> {
        let Some(b) = self.world.bodies.get(h) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for &ch in b.colliders() {
            self.collider_touches(ch, player, margin, &|p| b.velocity_at_point(p), &mut out);
        }
        out
    }

    /// [`Physics::body_touches`] for one collider, its velocity at a point
    /// given by `vel`; added to `out`, one touch per actor (or the player).
    pub fn collider_touches(
        &self,
        ch: ColliderHandle,
        player: Option<Vec3>,
        margin: f32,
        vel: &dyn Fn(Vec3) -> Vec3,
        out: &mut Vec<(Option<esp::FormId>, Vec3, Vec3, u32)>,
    ) {
        let Some(c) = self.world.colliders.get(ch) else {
            return;
        };
        let aabb = c.compute_aabb().loosened(margin);
        let material = self
            .materials
            .get(&ch)
            .and_then(|m| m.first().copied())
            .unwrap_or(0);
        let mut touch = |who: Option<esp::FormId>, pose: &Pose, shape: &dyn Shape| {
            if out.iter().any(|(w, ..)| *w == who) {
                return;
            }
            if let Ok(Some(k)) =
                rapier3d::parry::query::contact(c.position(), c.shape(), pose, shape, margin)
            {
                out.push((who, k.point1, vel(k.point1), material));
            }
        };
        for &cap in &self.capsules {
            let Some(o) = self.world.colliders.get(cap).filter(|o| o.is_enabled()) else {
                continue;
            };
            if o.compute_aabb().intersects(&aabb) {
                touch(self.owners.get(&cap).copied(), o.position(), o.shape());
            }
        }
        if let Some(p) = player {
            let pose = Pose::from_translation(p);
            if self.player_shape.compute_aabb(&pose).intersects(&aabb) {
                touch(None, &pose, &*self.player_shape.0);
            }
        }
    }

    /// Slow a body to at most `speed` (game units / s).
    pub fn cap_speed(&mut self, h: RigidBodyHandle, speed: f32) {
        if let Some(b) = self.world.bodies.get_mut(h) {
            let v = b.linvel().clamp_length_max(speed);
            b.set_linvel(v, true);
        }
    }

    /// The mass of a body and of the bodies joined to it, all told (kg).
    pub fn joined_mass(&self, h: RigidBodyHandle) -> f32 {
        let mut seen = vec![h];
        let mut i = 0;
        while let Some(&b) = seen.get(i) {
            i += 1;
            for (a, c, _, _) in self.world.impulse_joints.attached_joints(b) {
                for o in [a, c] {
                    if !seen.contains(&o) {
                        seen.push(o);
                    }
                }
            }
        }
        seen.iter()
            .filter_map(|&b| self.world.bodies.get(b))
            .filter(|b| b.is_dynamic())
            .map(|b| b.mass())
            .sum()
    }

    /// Cast a ray, returning the hit distance and the owning reference (if any).
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<(f32, Option<esp::FormId>)> {
        let ray = Ray::new(origin, dir);
        let (h, toi) = self
            .world
            .cast_ray(&ray, max, true, QueryFilter::default())?;
        Some((toi, self.owners.get(&h).copied()))
    }
}

pub type CollisionCache = HashMap<String, Option<Arc<CollisionModel>>>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::ragdoll::{RagdollBody, RagdollDesc};

    /// A free ball of `mass` at the origin, and the world.
    fn ball(mass: f32) -> (Physics, RigidBodyHandle) {
        let mut p = Physics::new();
        let h = p.world.insert_body(RigidBodyBuilder::dynamic());
        p.world
            .insert_collider(ColliderBuilder::ball(5.0).mass(mass).build(), Some(h));
        (p, h)
    }

    /// Hold the ball's centre towards `target` for `steps` steps; where it ends.
    fn hold(p: &mut Physics, h: RigidBodyHandle, target: Vec3, max_force: f32, steps: u32) -> Vec3 {
        let dt = 1.0 / 60.0;
        for _ in 0..steps {
            let mass = p.joined_mass(h);
            p.drive_held(h, Vec3::ZERO, target, mass, max_force, dt);
            p.step(dt);
        }
        p.body_pose(h).unwrap().0.w_axis.truncate()
    }

    #[test]
    fn held_body_comes_to_the_target() {
        let (mut p, h) = ball(5.0);
        let target = Vec3::new(30.0, 0.0, 40.0);
        let at = hold(&mut p, h, target, 150.0 * GRAVITY, 120);
        assert!(at.distance(target) < 2.0, "{at:?}");
    }

    #[test]
    fn touching_capsules_and_the_player() {
        let (mut p, h) = ball(5.0);
        let actor = esp::FormId(0x1234);
        // An actor standing beside the ball, the player further off.
        p.add_actor_capsule(Vec3::new(24.0, 0.0, -40.0), 1.0, actor);
        p.set_body_pose(h, Mat4::IDENTITY);
        let far = Vec3::new(-200.0, 0.0, 0.0);
        let touches = p.body_touches(h, Some(far), 2.0);
        assert_eq!(touches.len(), 1);
        assert_eq!(touches[0].0, Some(actor));
        // The player's capsule right on it.
        let touches = p.body_touches(h, Some(Vec3::new(0.0, 25.0, 0.0)), 2.0);
        assert!(touches.iter().any(|t| t.0.is_none()));
    }

    #[test]
    fn actors_slide_along_solid_walls_but_not_steps() {
        let mut p = floor();
        // A wall across +Y at y = 100, and a step 20 high at y = 50.
        p.world.insert_collider(
            ColliderBuilder::cuboid(500.0, 5.0, 150.0)
                .translation(Vec3::new(0.0, 100.0, 150.0))
                .build(),
            None,
        );
        p.world.insert_collider(
            ColliderBuilder::cuboid(500.0, 10.0, 10.0)
                .translation(Vec3::new(0.0, 50.0, 10.0))
                .build(),
            None,
        );
        let c = p.add_actor_capsule(Vec3::ZERO, 1.0, esp::FormId(0x1234));
        p.step(1.0 / 60.0);
        // Straight at the wall: stops short of it, over the step.
        let at = p.slide_actor(c, Vec3::ZERO, Vec3::new(0.0, 150.0, 0.0));
        assert!(at.y > 60.0 && at.y < 95.0, "{at:?}");
        // At it slantwise: slides along it.
        let at = p.slide_actor(c, Vec3::ZERO, Vec3::new(100.0, 150.0, 0.0));
        assert!(at.y < 95.0 && at.x > 90.0, "{at:?}");
        // Clear of it: on to where it was going.
        let to = Vec3::new(40.0, 20.0, 0.0);
        assert!(p.slide_actor(c, Vec3::ZERO, to).distance(to) < 0.01);
    }

    #[test]
    fn actors_against_a_wall_slide_along_it_and_step_away() {
        let mut p = floor();
        // A wall of two triangles across +Y at y = 100, as a model's
        // collision mesh is. (The case that stuck an actor, against
        // `NorRmBgWallSide01`, is replayed against the game's own mesh in
        // `ai::fight_harness`.)
        let v = vec![
            Vec3::new(-500.0, 100.0, 0.0),
            Vec3::new(500.0, 100.0, 0.0),
            Vec3::new(500.0, 100.0, 300.0),
            Vec3::new(-500.0, 100.0, 300.0),
        ];
        p.world.insert_collider(
            ColliderBuilder::trimesh(v, vec![[0, 1, 2], [0, 2, 3]])
                .unwrap()
                .build(),
            None,
        );
        let c = p.add_actor_capsule(Vec3::ZERO, 1.0, esp::FormId(0x1234));
        p.step(1.0 / 60.0);
        // Up against it, within the cast's skin (where the slide stops it,
        // and a little nearer: 0.97 off, as the stuck actor was).
        let wall = p.slide_actor(c, Vec3::ZERO, Vec3::new(0.0, 150.0, 0.0)) + Vec3::Y * 0.03;
        // Along it with a trace of a push into it (what's left of a push
        // slantwise once the part into the wall is taken off: a rounding's
        // worth): along it, a frame's step, no further in.
        let at = p.slide_actor(c, wall, wall + Vec3::new(-1.4, 6e-6, 0.0));
        assert!(
            at.x < wall.x - 1.0 && at.y <= wall.y + 0.01,
            "{wall:?} {at:?}"
        );
        // Pressing on slantwise: the same.
        let at = p.slide_actor(c, wall, wall + Vec3::new(-1.4, 12.0, 0.0));
        assert!(
            at.x < wall.x - 1.0 && at.y <= wall.y + 0.01,
            "{wall:?} {at:?}"
        );
        // Straight along it, and away from it (out of the skin first: a
        // few hundredths further off).
        let along = wall + Vec3::new(10.0, 0.0, 0.0);
        assert!(p.slide_actor(c, wall, along).distance(along) < 0.1);
        let away = wall - Vec3::new(0.0, 10.0, 0.0);
        assert!(p.slide_actor(c, wall, away).distance(away) < 0.1);
        // Straight into it: no further in.
        let into = p.slide_actor(c, wall, wall + Vec3::new(0.0, 10.0, 0.0));
        assert!(into.y <= wall.y + 0.01 && into.x.abs() < 0.01, "{into:?}");
    }

    #[test]
    fn mesh_colliders_overlap_slabs() {
        let mut p = Physics::new();
        // A wall of two triangles in the plane y = 0.
        let v = vec![
            Vec3::new(-50.0, 0.0, 0.0),
            Vec3::new(50.0, 0.0, 0.0),
            Vec3::new(50.0, 0.0, 200.0),
            Vec3::new(-50.0, 0.0, 200.0),
        ];
        let h = p.world.insert_collider(
            ColliderBuilder::trimesh(v, vec![[0, 1, 2], [0, 2, 3]])
                .unwrap()
                .build(),
            None,
        );
        let slab = |y: f32| {
            let pts: Vec<Vec3> = [16.0, 96.0]
                .iter()
                .flat_map(|&z| {
                    [
                        Vec3::new(0.0, y - 20.0, z),
                        Vec3::new(20.0, y + 20.0, z),
                        Vec3::new(-20.0, y + 20.0, z),
                    ]
                })
                .collect();
            SharedShape::convex_hull(&pts).unwrap()
        };
        assert!(p.colliders_intersect(&[h], &*slab(0.0).0, &Pose::IDENTITY));
        assert!(!p.colliders_intersect(&[h], &*slab(100.0).0, &Pose::IDENTITY));
        p.set_enabled(&[h], false);
        assert!(!p.colliders_intersect(&[h], &*slab(0.0).0, &Pose::IDENTITY));
    }

    #[test]
    fn too_heavy_to_lift() {
        let (mut p, h) = ball(300.0);
        let at = hold(&mut p, h, Vec3::new(0.0, 0.0, 40.0), 150.0 * GRAVITY, 60);
        assert!(at.z < 0.0, "{at:?}");
    }

    /// A world with a floor whose top is at z = 0.
    fn floor() -> Physics {
        let mut p = Physics::new();
        p.world.insert_collider(
            ColliderBuilder::cuboid(1000.0, 1000.0, 10.0)
                .translation(Vec3::Z * -10.0)
                .build(),
            None,
        );
        p
    }

    /// A ragdoll body: a capsule of 10 kg.
    fn capsule(p1: Vec3, p2: Vec3, radius: f32) -> RagdollBody {
        RagdollBody {
            bone: 0,
            offset: Mat4::IDENTITY,
            p1,
            p2,
            radius,
            mass: 10.0,
        }
    }

    /// A one-body ragdoll lying along x at `at`.
    fn corpse(p: &mut Physics, at: Vec3, owner: u32) -> RigidBodyHandle {
        let desc = RagdollDesc {
            bodies: vec![capsule(Vec3::X * -30.0, Vec3::X * 30.0, 10.0)],
            joints: Vec::new(),
        };
        let rd = p.spawn_ragdoll(
            &desc,
            |_| Mat4::from_translation(at),
            Vec3::ZERO,
            esp::FormId(owner),
            RagdollMode::Limp,
        );
        rd.bodies[0]
    }

    fn settle(p: &mut Physics, steps: u32) {
        for _ in 0..steps {
            p.step(1.0 / 60.0);
        }
    }

    #[test]
    fn living_ragdoll_impulses_rest_keyframes_and_corpse_handoff() {
        let mut p = floor();
        let desc = RagdollDesc {
            bodies: vec![capsule(-Vec3::X * 10.0, Vec3::X * 10.0, 5.0)],
            joints: vec![],
        };
        let mut r = p.spawn_ragdoll(
            &desc,
            |_| Mat4::from_translation(Vec3::Z * 20.0),
            Vec3::ZERO,
            esp::FormId(1),
            RagdollMode::Limp,
        );
        assert!(p.ragdoll_at_rest(&r, 1.0, 0.1));
        p.apply_ragdoll_impulse(&r, Vec3::X * 100.0, None);
        assert!(!p.ragdoll_at_rest(&r, 1.0, 0.1));
        settle(&mut p, 300);
        assert!(p.ragdoll_bodies(&r)[0].w_axis.x > 10.0);
        assert!(p.ragdoll_at_rest(&r, 2.0, 0.1));
        let at = Mat4::from_translation(Vec3::new(0.0, 0.0, 50.0));
        p.keyframe_ragdoll(&r, &[at], 1.0 / 60.0);
        p.step(1.0 / 60.0);
        assert!((p.ragdoll_bodies(&r)[0].w_axis.z - 50.0).abs() < 0.01);
        let handles = r.bodies.clone();
        p.ragdoll_into_corpse(&mut r);
        assert_eq!(r.bodies, handles);
        settle(&mut p, 60);
        assert!(
            p.ragdoll_bodies(&r)[0].w_axis.z < 10.0,
            "corpse height {}",
            p.ragdoll_bodies(&r)[0].w_axis.z
        );
    }

    #[test]
    fn powered_joint_returns_toward_its_target_and_zero_force_is_limp() {
        let mut p = Physics::new();
        p.world.gravity = Vec3::ZERO;
        let desc = RagdollDesc {
            bodies: vec![
                capsule(-Vec3::X, Vec3::X, 1.0),
                capsule(-Vec3::X, Vec3::X, 1.0),
            ],
            joints: vec![crate::world::ragdoll::RagdollJoint {
                a: 0,
                b: 1,
                frame_a: (Vec3::ZERO, glam::Quat::IDENTITY),
                frame_b: (Vec3::ZERO, glam::Quat::IDENTITY),
                limits: [Some((-2.0, 2.0)); 3],
                kind: crate::world::ragdoll::JointKind::Limited,
                breaks: None,
            }],
        };
        let mut r = p.spawn_ragdoll(
            &desc,
            |i| Mat4::from_rotation_z(i as f32),
            Vec3::ZERO,
            esp::FormId(1),
            RagdollMode::Limp,
        );
        let targets = [glam::Quat::IDENTITY; 2];
        p.set_ragdoll_targets(
            &mut r,
            &targets,
            &[1.0; 2],
            RagdollMode::Powered {
                tau: 0.8,
                damping: 1.0,
                max_force: 0.0,
            },
        );
        settle(&mut p, 10);
        let handles = r.bodies.clone();
        let error = |p: &Physics| {
            let a = p.world.bodies[handles[0]].rotation();
            let b = p.world.bodies[handles[1]].rotation();
            a.angle_between(*b).abs()
        };
        assert!(error(&p) > 0.9);
        p.set_ragdoll_targets(
            &mut r,
            &targets,
            &[1.0; 2],
            RagdollMode::Powered {
                tau: 0.8,
                damping: 1.0,
                max_force: 200.0,
            },
        );
        settle(&mut p, 180);
        assert!(error(&p) < 0.2, "remaining angle {}", error(&p));
    }

    #[test]
    fn corpses_pile_up() {
        let mut p = floor();
        let below = corpse(&mut p, Vec3::Z * 10.0, 1);
        let above = corpse(&mut p, Vec3::Z * 60.0, 2);
        settle(&mut p, 120);
        let z = |h| p.body_pose(h).unwrap().0.w_axis.z;
        assert!(z(below) < 12.0, "{}", z(below));
        assert!(z(above) > 25.0, "fell through the other: {}", z(above));
    }

    #[test]
    fn one_ragdolls_bodies_pass_through_each_other() {
        let mut p = floor();
        let desc = RagdollDesc {
            bodies: vec![
                capsule(Vec3::X * -30.0, Vec3::X * 30.0, 10.0),
                capsule(Vec3::Y * -30.0, Vec3::Y * 30.0, 10.0),
            ],
            joints: Vec::new(),
        };
        let rd = p.spawn_ragdoll(
            &desc,
            |_| Mat4::from_translation(Vec3::Z * 10.0),
            Vec3::ZERO,
            esp::FormId(1),
            RagdollMode::Limp,
        );
        settle(&mut p, 60);
        for h in rd.bodies {
            let at = p.body_pose(h).unwrap().0.w_axis;
            assert!(
                at.x.hypot(at.y) < 1.0 && at.z < 12.0,
                "pushed apart: {at:?}"
            );
        }
    }

    #[test]
    fn the_player_walks_through_corpses() {
        let mut p = floor();
        let body = corpse(&mut p, Vec3::new(0.0, 0.0, 10.0), 1);
        settle(&mut p, 60);
        let start = p.body_pose(body).unwrap().0.w_axis;
        let centre = p.player_half_height + p.player_radius + 1.0;
        let mut pos = Vec3::new(0.0, -80.0, centre);
        for _ in 0..60 {
            pos = p.move_player(pos, Vec3::Y * 4.0, 1.0 / 60.0).0;
            p.step(1.0 / 60.0);
        }
        assert!(
            pos.y > 100.0 && pos.z < centre + 2.0,
            "stopped or climbed: {pos:?}"
        );
        let end = p.body_pose(body).unwrap().0.w_axis;
        assert!(start.distance(end) < 1.0, "pushed: {start:?} -> {end:?}");
    }

    /// A torso beside a rock (a closed mesh, as rocks are), a leg hanging from
    /// it with its foot through the rock.
    #[test]
    fn ragdoll_starting_in_a_rock_is_lifted_out_and_drags() {
        let mut p = floor();
        let (v, t) = rapier3d::parry::shape::Cuboid::new(Vec3::splat(30.0)).to_trimesh();
        let v = v.into_iter().map(|v| v + Vec3::Z * 10.0).collect();
        p.world
            .insert_collider(ColliderBuilder::trimesh(v, t).unwrap().build(), None);
        // Scene queries see them after a step.
        p.step(1.0 / 60.0);
        let desc = RagdollDesc {
            bodies: vec![
                capsule(Vec3::Y * -25.0, Vec3::Y * 25.0, 10.0),
                capsule(Vec3::Z * -20.0, Vec3::Z * 20.0, 5.0),
            ],
            joints: vec![crate::world::ragdoll::ball(
                0,
                1,
                [
                    Vec3::new(0.0, 20.0, -2.0) / nif::HAVOK_SCALE,
                    Vec3::new(0.0, 0.0, 23.0) / nif::HAVOK_SCALE,
                ],
            )],
        };
        let at = [Vec3::new(0.0, -45.0, 60.0), Vec3::new(0.0, -25.0, 35.0)];
        let rd = p.spawn_ragdoll(
            &desc,
            |i| Mat4::from_translation(at[i]),
            Vec3::ZERO,
            esp::FormId(1),
            RagdollMode::Limp,
        );
        let leg = p.body_pose(rd.bodies[1]).unwrap().0.w_axis;
        assert!(
            leg.z - 25.0 > 40.0,
            "the foot is still in the rock: {leg:?}"
        );
        let dt = 1.0 / 60.0;
        for _ in 0..120 {
            p.step(dt);
        }
        let torso = rd.bodies[0];
        let start = p.body_pose(torso).unwrap().0.w_axis.truncate();
        let target = start + Vec3::new(0.0, -150.0, 40.0);
        let end = hold(&mut p, torso, target, 150.0 * GRAVITY, 180);
        assert!(end.distance(target) < 20.0, "{start:?} -> {end:?}");
    }
}
