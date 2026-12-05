//! Running behaviour graphs: one [`Instance`] per character, fed events and
//! variables by the engine, producing weighted clip samples and the events the
//! graph raises (`AnimObjDraw`, `SoundPlay`...).
//!
//! The model follows Havok Behavior: active state machines take transitions on
//! events (their current state's, their wildcards, and global wildcards of state
//! machines nested in their states) or when a transition's condition holds,
//! cross-fading over the transition's blend time; clips advance and fire their
//! triggers; blenders weight their children by (bound) variables; selectors pick a
//! child by a variable; modifiers that steer control flow run alongside their
//! generators. Pose settings (twist, foot IK, look-at) are exposed to the engine,
//! which applies them to the sampled pose.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use super::expr::{self, Expr, Statement};
use super::*;

mod snapshot;
pub use snapshot::SnapshotError;

/// Supplies clip lengths (seconds) for animation paths relative to the project
/// (`Animations\male\MT_Idle.hkx`).
pub trait ClipSource {
    fn duration(&mut self, animation: &str) -> Option<f32>;
    /// Model-space pose in Havok bone order, used only by pose matchers.
    fn model_pose(&mut self, _animation: &str, _time: f32) -> Option<Vec<glam::Mat4>> {
        None
    }
    fn sequence_looping(&mut self, _name: &str) -> bool {
        false
    }

    /// Whether the animation is additive (an offset to apply on top of a pose,
    /// `hkaAnimationBinding::blendHint`).
    fn additive(&mut self, _animation: &str) -> bool {
        false
    }
}

impl<F: FnMut(&str) -> Option<f32>> ClipSource for F {
    fn duration(&mut self, animation: &str) -> Option<f32> {
        self(animation)
    }
}

/// One clip contributing to the pose.
#[derive(Debug, Clone)]
pub struct Sample {
    pub graph: usize,
    pub generator: GenId,
    /// Animation path as written in the graph.
    pub animation: Arc<str>,
    /// Time in the animation file now and at the previous update (crop and
    /// backwards playback applied); `wrapped` when a loop restarted in between.
    pub time: f32,
    pub prev_time: f32,
    pub wrapped: bool,
    pub weight: f32,
    /// Added on top of the blended pose (with `weight`) rather than blended into it.
    pub additive: bool,
    /// Per-bone factors (Havok skeleton order) when only some bones take part.
    pub mask: Option<BoneMask>,
}

impl Sample {
    pub fn bone_weight(&self, bone: usize) -> f32 {
        self.mask.as_ref().map_or(1.0, |m| m.get(bone))
    }
}

/// Per-bone weights in Havok skeleton order, and the weight of every bone
/// past the authored entries. The tail differs by generator: blender
/// children's short arrays leave out trailing ones (`tail` 1), while
/// bone-switch children take only the bones they list (`tail` 0). See
/// research/first-person.md and known_ambiguities/bone-weight-tails.md.
#[derive(Debug, Clone, PartialEq)]
pub struct BoneMask {
    pub weights: Arc<[f32]>,
    pub tail: f32,
}

impl BoneMask {
    pub fn new(weights: &[f32], tail: f32) -> Self {
        Self {
            weights: weights.into(),
            tail,
        }
    }
    pub fn get(&self, bone: usize) -> f32 {
        self.weights.get(bone).copied().unwrap_or(self.tail)
    }
}

/// An event the graph raised, for the engine (anim objects, sounds, head tracking...).
#[derive(Debug, Clone, PartialEq)]
pub struct Raised {
    pub event: String,
    pub payload: Option<String>,
    /// Some state machine changed state on it. An event no active machine
    /// listens for goes untaken (an arm offset raised while in furniture).
    pub taken: bool,
}

#[derive(Debug, Clone)]
struct Event {
    id: usize,
    /// Index in `raised` of the event the graph raised itself.
    raised: Option<usize>,
}

/// Graph-local -> project-wide indices.
struct Maps {
    vars: Vec<usize>,
    events: Vec<usize>,
}

/// Project-wide tables shared by all instances of a project.
pub struct Shared {
    pub project: Arc<Project>,
    maps: Vec<Maps>,
    var_names: Vec<String>,
    var_index: HashMap<String, usize>,
    var_defaults: Vec<f32>,
    event_names: Vec<String>,
    event_index: HashMap<String, usize>,
    /// Parsed conditions and expression lines.
    conditions: HashMap<String, Option<Expr>>,
    statements: HashMap<String, Option<Statement>>,
    /// Per (graph, state machine): global wildcards of state machines nested in its
    /// states, as (state containing them, transition with nested target).
    promoted: HashMap<(usize, GenId), Vec<(i32, Transition)>>,
    /// Per (graph, bone switch): mask for its default child.
    default_masks: HashMap<(usize, GenId), BoneMask>,
    /// Bone switches' children's weights, character properties resolved.
    switch_weights: HashMap<(usize, GenId), Vec<BoneMask>>,
    /// Blender children's masks, including character-property bindings.
    blend_masks: HashMap<(usize, GenId), Vec<Option<BoneMask>>>,
    /// Global ids of pose matchers' start-playing / start-matching events, so
    /// handling an event needn't scan every generator.
    pose_play_events: HashSet<usize>,
    pose_match_events: HashSet<usize>,
}

impl Shared {
    pub fn new(project: Arc<Project>) -> Arc<Shared> {
        let mut s = Shared {
            maps: Vec::new(),
            var_names: Vec::new(),
            var_index: HashMap::new(),
            var_defaults: Vec::new(),
            event_names: Vec::new(),
            event_index: HashMap::new(),
            conditions: HashMap::new(),
            statements: HashMap::new(),
            promoted: HashMap::new(),
            default_masks: HashMap::new(),
            switch_weights: HashMap::new(),
            blend_masks: HashMap::new(),
            pose_play_events: HashSet::new(),
            pose_match_events: HashSet::new(),
            project: project.clone(),
        };
        for (gi, (_, g)) in project.graphs.iter().enumerate() {
            let vars = g
                .variables
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    let key = name.to_ascii_lowercase();
                    *s.var_index.entry(key).or_insert_with(|| {
                        s.var_names.push(name.clone());
                        s.var_defaults.push(g.variable_default(i));
                        s.var_names.len() - 1
                    })
                })
                .collect();
            let events = g
                .events
                .iter()
                .map(|name| {
                    *s.event_index
                        .entry(name.to_ascii_lowercase())
                        .or_insert_with(|| {
                            s.event_names.push(name.clone());
                            s.event_names.len() - 1
                        })
                })
                .collect();
            s.maps.push(Maps { vars, events });
            for (id, node) in g.generators.iter().enumerate() {
                if let Generator::PoseMatching { settings, .. } = node {
                    let global = |local: i32| {
                        usize::try_from(local)
                            .ok()
                            .and_then(|l| s.maps[gi].events.get(l).copied())
                    };
                    if let Some(e) = global(settings.start_playing_event) {
                        s.pose_play_events.insert(e);
                    }
                    if let Some(e) = global(settings.start_matching_event) {
                        s.pose_match_events.insert(e);
                    }
                }
                match node {
                    Generator::StateMachine { states, .. } => {
                        let mut promoted = Vec::new();
                        for st in states {
                            for (_, nested) in nested_machines(g, st.generator) {
                                let Generator::StateMachine { wildcards, .. } =
                                    &g.generators[nested]
                                else {
                                    continue;
                                };
                                for w in wildcards
                                    .iter()
                                    .filter(|w| w.global_wildcard() && !w.disabled())
                                {
                                    let mut t = w.clone();
                                    t.to_nested = Some(w.to_state);
                                    t.to_state = st.id;
                                    promoted.push((st.id, t));
                                }
                            }
                            for t in st.transitions.iter().chain(wildcards_of(node)) {
                                if let Some(c) = &t.condition {
                                    s.conditions
                                        .entry(c.clone())
                                        .or_insert_with(|| expr::parse(c));
                                }
                            }
                        }
                        if !promoted.is_empty() {
                            s.promoted.insert((gi, id), promoted);
                        }
                    }
                    Generator::Blender { children, .. } => {
                        let masks = children
                            .iter()
                            .map(|c| {
                                c.bone_weights_property
                                    .as_ref()
                                    .and_then(|p| {
                                        s.project
                                            .character
                                            .as_ref()?
                                            .bone_weights
                                            .get(&p.to_ascii_lowercase())
                                    })
                                    .or(c.bone_weights.as_ref())
                                    .map(|w| BoneMask::new(w, 1.0))
                            })
                            .collect();
                        s.blend_masks.insert((gi, id), masks);
                    }
                    Generator::BoneSwitch {
                        children,
                        properties,
                        ..
                    } => {
                        let character = s.project.character.as_ref();
                        let weights: Vec<BoneMask> = children
                            .iter()
                            .enumerate()
                            .map(|(i, c)| {
                                let bound =
                                    properties.get(i).and_then(|p| p.as_ref()).and_then(|p| {
                                        character?.bone_weights.get(&p.to_ascii_lowercase())
                                    });
                                BoneMask::new(bound.unwrap_or(&c.1), 0.0)
                            })
                            .collect();
                        // The default takes what no child does, past the
                        // children's entries too.
                        let n = weights.iter().map(|w| w.weights.len()).max().unwrap_or(0);
                        let uncovered = |at: &dyn Fn(&BoneMask) -> f32| {
                            1.0 - weights.iter().map(at).fold(0.0, f32::max)
                        };
                        let mask: Vec<f32> = (0..n).map(|b| uncovered(&|w| w.get(b))).collect();
                        let tail = uncovered(&|w| w.tail);
                        s.default_masks.insert((gi, id), BoneMask::new(&mask, tail));
                        s.switch_weights.insert((gi, id), weights);
                    }
                    _ => {}
                }
            }
            for m in &g.modifiers {
                if let Modifier::Expressions(lines) = m {
                    for l in lines {
                        s.statements
                            .entry(l.clone())
                            .or_insert_with(|| expr::parse_statement(l));
                    }
                }
            }
        }
        Arc::new(s)
    }

    /// Variables shared across the project's graphs, with their defaults.
    pub fn variables(&self) -> impl Iterator<Item = (&str, f32)> {
        self.var_names
            .iter()
            .map(String::as_str)
            .zip(self.var_defaults.iter().copied())
    }

    pub fn event_id(&self, name: &str) -> Option<usize> {
        self.event_index.get(&name.to_ascii_lowercase()).copied()
    }

    pub fn variable_id(&self, name: &str) -> Option<usize> {
        self.var_index.get(&name.to_ascii_lowercase()).copied()
    }

    fn graph(&self, gi: usize) -> &BehaviorGraph {
        &self.project.graphs[gi].1
    }

    fn modifier_properties(&self, gi: usize, m: ModId) -> impl Iterator<Item = (&str, f32)> {
        self.graph(gi)
            .modifier_property_bindings
            .get(m)
            .into_iter()
            .flatten()
            .filter_map(|b| {
                let value = self
                    .project
                    .character
                    .as_ref()?
                    .scalar_properties
                    .get(&b.property.to_ascii_lowercase())?;
                Some((b.member.as_str(), *value))
            })
    }

    fn modifier_input(&self, gi: usize, m: ModId, member: &str, values: &[f32]) -> Option<f32> {
        self.graph(gi)
            .modifier_bindings
            .get(m)
            .into_iter()
            .flatten()
            .find(|b| b.member == member)
            .and_then(|b| self.maps[gi].vars.get(b.variable))
            .and_then(|&v| values.get(v))
            .copied()
            .or_else(|| {
                self.modifier_properties(gi, m)
                    .find(|(name, _)| *name == member)
                    .map(|(_, value)| value)
            })
    }
}

fn wildcards_of(g: &Generator) -> &[Transition] {
    match g {
        Generator::StateMachine { wildcards, .. } => wildcards,
        _ => &[],
    }
}

/// State machines directly below `g` (not inside other state machines), with depth.
fn nested_machines(graph: &BehaviorGraph, g: Option<GenId>) -> Vec<(usize, GenId)> {
    let mut out = Vec::new();
    let mut stack: Vec<(GenId, usize)> = g.into_iter().map(|g| (g, 0)).collect();
    while let Some((g, d)) = stack.pop() {
        if d > 32 {
            continue;
        }
        match &graph.generators[g] {
            Generator::StateMachine { .. } => out.push((d, g)),
            other => stack.extend(other.children().into_iter().map(|c| (c, d + 1))),
        }
    }
    out
}

#[derive(Debug)]
struct Node {
    gi: usize,
    g: GenId,
    kind: Kind,
}

#[derive(Debug)]
enum Kind {
    Clip(ClipState),
    Machine(MachineState),
    Blend {
        children: Vec<Option<Node>>,
        phase: f32,
    },
    Select {
        index: usize,
        child: Option<Box<Node>>,
    },
    Wrap {
        child: Option<Box<Node>>,
        modifier: Option<ModState>,
    },
    Switch {
        default: Option<Box<Node>>,
        children: Vec<Node>,
    },
    Empty,
}

#[derive(Debug, Clone)]
struct ClipState {
    animation: Arc<str>,
    /// Progress through the (cropped) clip, 0..length.
    t: f32,
    prev: f32,
    length: f32,
    offset: f32,
    reverse: bool,
    additive: bool,
    looping: bool,
    /// Held where `userControlledTimeFraction` puts it.
    user: bool,
    /// Turns round at either end.
    ping_pong: bool,
    wrapped: bool,
    started: bool,
}

#[derive(Debug)]
struct MachineState {
    state: i32,
    /// Resolved graph-local synchronization target, fixed for this activation.
    sync_variable: Option<usize>,
    child: Option<Box<Node>>,
    /// The state being left: its node, seconds into the blend, blend length.
    from: Option<(Box<Node>, f32, f32)>,
    /// Curve selected when the current cross-fade committed.
    from_curve: BlendCurve,
    /// Seconds since the state was entered.
    elapsed: f32,
    /// Graph-local events seen in this state, with the order they last came in
    /// (for event-bounded transition intervals).
    seen: Vec<(i32, u32)>,
    seq: u32,
    /// A transition triggered outside its initiate interval, waiting for it.
    pending: Option<Transition>,
    /// An uninterruptible transition's blend is playing.
    locked: bool,
    /// The blend's effect lets the state being left hear events too.
    from_hears: bool,
}

impl MachineState {
    fn new(state: i32, child: Option<Box<Node>>, sync_variable: Option<usize>) -> MachineState {
        MachineState {
            state,
            sync_variable,
            child,
            from: None,
            from_curve: BlendCurve::Smooth,
            elapsed: 0.0,
            seen: Vec::new(),
            seq: 0,
            pending: None,
            locked: false,
            from_hears: false,
        }
    }

    fn see(&mut self, event: i32) {
        self.seq += 1;
        match self.seen.iter_mut().find(|(e, _)| *e == event) {
            Some(s) => s.1 = self.seq,
            None => self.seen.push((event, self.seq)),
        }
    }

    /// Whether `i` is open now: by time in the state, or between its enter event
    /// (or the state's start, without one) and its exit event.
    fn within(&self, i: &Interval) -> bool {
        if i.timed() {
            return i.contains_time(self.elapsed);
        }
        let last = |e: i32| self.seen.iter().find(|(x, _)| *x == e).map(|s| s.1);
        let opened = if i.enter_event < 0 {
            Some(0)
        } else {
            last(i.enter_event)
        };
        opened.is_some_and(|o| last(i.exit_event).is_none_or(|x| x < o))
    }
}

/// What a state machine did with an event.
#[derive(PartialEq)]
enum Took {
    Nothing,
    /// Changed state.
    Transition,
    /// Triggered a transition that waits for its initiate interval.
    Pending,
}

#[derive(Debug)]
struct ModState {
    gi: usize,
    m: ModId,
    kind: ModKind,
}

#[derive(Debug)]
enum ModKind {
    List(Vec<ModState>),
    Timer {
        elapsed: f32,
        fired: bool,
    },
    EveryN {
        count: u32,
        target: u32,
    },
    Driven {
        active: bool,
        child: Option<Box<ModState>>,
    },
    Expressions {
        was_true: Vec<bool>,
    },
    Damping {
        damped: f32,
        error_sum: f32,
        previous: f32,
    },
    Plain,
}

/// A running behaviour graph.
pub struct Instance {
    shared: Arc<Shared>,
    values: Vec<f32>,
    root: Option<Node>,
    queue: VecDeque<Event>,
    raised: Vec<Raised>,
    rng: u64,
    ragdoll_pose: Vec<Option<glam::Mat4>>,
    pose_playing: bool,
    matching_yaw: Option<f32>,
    modifier_times: HashMap<(usize, ModId), f32>,
    /// State changes so far (see [`Instance::changes`]).
    changes: u64,
    /// Transitions taken, when tracing.
    trace: Option<Vec<String>>,
}

/// Passed down while activating / updating.
struct Ctx<'a> {
    ragdoll_pose: &'a [Option<glam::Mat4>],
    pose_playing: &'a mut bool,
    matching_yaw: &'a mut Option<f32>,
    modifier_times: &'a mut HashMap<(usize, ModId), f32>,
    shared: &'a Shared,
    values: &'a mut Vec<f32>,
    queue: &'a mut VecDeque<Event>,
    raised: &'a mut Vec<Raised>,
    rng: &'a mut u64,
    changes: &'a mut u64,
    clips: &'a mut dyn ClipSource,
    trace: Option<&'a mut Vec<String>>,
    /// Inside a state being left whose cross-fade doesn't let it hear
    /// events (any event mode but `ProcessAll`): what it raises reaches the
    /// engine but drives no state machine (`raise_event`).
    deaf: u32,
}

impl Ctx<'_> {
    fn var(&self, gi: usize, local: usize) -> f32 {
        self.shared.maps[gi]
            .vars
            .get(local)
            .and_then(|&v| self.values.get(v))
            .copied()
            .unwrap_or(0.0)
    }

    fn set_var(&mut self, gi: usize, local: usize, value: f32) {
        if let Some(&v) = self.shared.maps[gi].vars.get(local) {
            self.values[v] = value;
        }
    }

    fn bound(&self, gi: usize, g: GenId, member: &str) -> Option<f32> {
        self.shared
            .graph(gi)
            .bound(g, member)
            .map(|v| self.var(gi, v))
            .or_else(|| {
                let binding = self
                    .shared
                    .graph(gi)
                    .property_bindings
                    .get(g)?
                    .iter()
                    .find(|b| b.member == member)?;
                self.shared
                    .project
                    .character
                    .as_ref()?
                    .scalar_properties
                    .get(&binding.property.to_ascii_lowercase())
                    .copied()
            })
    }

    /// Resolve the clip's current playback-rate magnitude from its speed and
    /// enforced duration. A positive duration determines the magnitude needed
    /// to traverse the activated cropped length in that many seconds; the
    /// `ClipState` keeps the direction selected when it activated.
    /// User-controlled and ping-pong timing keep the existing speed path.
    fn effective_clip_speed(&self, gi: usize, g: GenId, length: f32, enforce: bool) -> f32 {
        if matches!(
            self.shared.graph(gi).generators[g],
            Generator::Sequence { .. }
        ) {
            return 1.0;
        }
        let Generator::Clip {
            speed,
            enforced_duration,
            ..
        } = &self.shared.graph(gi).generators[g]
        else {
            return 0.0;
        };
        let playback_speed = self.bound(gi, g, "playbackSpeed").unwrap_or(*speed);
        if !enforce || !length.is_finite() || length <= 0.0 || !playback_speed.is_finite() {
            return playback_speed.abs();
        }
        let authored_duration = if enforced_duration.is_finite() {
            *enforced_duration
        } else {
            0.0
        };
        let duration = self
            .bound(gi, g, "enforcedDuration")
            .filter(|value| value.is_finite())
            .unwrap_or(authored_duration);
        if duration <= 0.0 {
            return playback_speed.abs();
        }
        let magnitude = length / duration;
        if !magnitude.is_finite() || magnitude <= 0.0 {
            return playback_speed.abs();
        }
        magnitude
    }

    /// Share the same flags between pose weighting and synchronized timing.
    /// Reject invalid integer inputs before casting; a bound variable still
    /// takes precedence over a duplicate property even when it is invalid.
    fn blend_flags(&self, gi: usize, g: GenId, authored: u16) -> u16 {
        self.bound(gi, g, "flags")
            .filter(|v| v.is_finite() && *v >= 0.0 && *v <= u16::MAX as f32 && v.fract() == 0.0)
            .map_or(authored, |v| v as u16)
    }

    /// Publish the state ID (not its index in `states`) through an authored
    /// output binding. Do this before activating the state's child, whose
    /// selectors / start states may read the variable.
    fn set_current_state(&mut self, gi: usize, g: GenId, state: i32) {
        if let Some(v) = self.shared.graph(gi).bound(g, "currentStateId") {
            self.set_var(gi, v, state as f32);
        }
    }

    /// Value of the variable bound to `member` of modifier `m`.
    fn modifier_bound(&self, gi: usize, m: ModId, member: &str) -> Option<f32> {
        self.shared.modifier_input(gi, m, member, self.values)
    }

    /// Write `value` to the variable bound to `member` of modifier `m`, if any.
    fn set_modifier_output(&mut self, gi: usize, m: ModId, member: &str, value: f32) {
        if let Some(v) = self.shared.graph(gi).modifier_bindings[m]
            .iter()
            .find(|b| b.member == member)
            .map(|b| b.variable)
        {
            self.set_var(gi, v, value);
        }
    }

    fn by_name(&self, name: &str) -> f32 {
        self.shared
            .variable_id(name)
            .map_or(0.0, |v| self.values[v])
    }

    fn condition(&self, c: &str) -> bool {
        match self.shared.conditions.get(c) {
            Some(Some(e)) => e.test(&|n| self.by_name(n)),
            // Unparsed conditions don't block.
            _ => true,
        }
    }

    /// Raise a graph event: handled by the graph next, and reported to the engine.
    fn raise(&mut self, gi: usize, local: i32, payload: Option<String>) {
        let Some(&id) = usize::try_from(local)
            .ok()
            .and_then(|l| self.shared.maps[gi].events.get(l))
        else {
            return;
        };
        self.raise_event(id, payload);
    }

    /// Report a graph event to the engine and, unless it comes from a state
    /// being left that is deaf to events (`deaf`), queue it for the graph's
    /// state machines. Skyrim SE landed chained swings started in the last
    /// 0.15 s of an attack's window (`research/autotest33.md`), which the
    /// outgoing clip's `attackStop`, raised during the `blendAttackCombo`
    /// cross-fade, would otherwise end
    /// (`known_ambiguities/state-machine-events.md`).
    fn raise_event(&mut self, id: usize, payload: Option<String>) {
        self.raised.push(Raised {
            event: self.shared.event_names[id].clone(),
            payload,
            taken: false,
        });
        if self.deaf == 0 {
            self.queue.push_back(Event {
                id,
                raised: Some(self.raised.len() - 1),
            });
        }
    }

    fn rand(&mut self) -> u64 {
        *self.rng ^= *self.rng << 13;
        *self.rng ^= *self.rng >> 7;
        *self.rng ^= *self.rng << 17;
        *self.rng
    }

    fn local_event(&self, gi: usize, global: usize) -> Option<i32> {
        self.shared.maps[gi]
            .events
            .iter()
            .position(|&e| e == global)
            .map(|i| i as i32)
    }

    fn first_pose(&mut self, gi: usize, g: GenId, depth: usize) -> Option<Vec<glam::Mat4>> {
        if depth > 32 {
            return None;
        }
        match &self.shared.graph(gi).generators[g] {
            Generator::Clip {
                animation,
                crop_start,
                start_time,
                ..
            } => self.clips.model_pose(animation, *crop_start + *start_time),
            other => {
                let children = other.children();
                children
                    .into_iter()
                    .find_map(|c| self.first_pose(gi, c, depth + 1))
            }
        }
    }

    fn match_child(
        &mut self,
        gi: usize,
        children: &[GenId],
        settings: &ragdoll::PoseMatching,
    ) -> (usize, Option<f32>) {
        let mut best = None;
        for (i, &c) in children.iter().enumerate() {
            if let Some(pose) = self.first_pose(gi, c, 0) {
                if let Some((error, yaw)) =
                    ragdoll::match_error(self.ragdoll_pose, &pose, &settings.bones)
                {
                    if best.is_none_or(|(_, e, _)| error < e) {
                        best = Some((i, error, yaw));
                    }
                }
            }
        }
        best.map_or((0, None), |(i, _, yaw)| (i, Some(yaw)))
    }

    // ------------------------------------------------------------ activation

    fn activate(&mut self, gi: usize, g: GenId, nested: &mut Option<i32>, depth: usize) -> Node {
        let graph = self.shared.graph(gi);
        let kind = if depth > 64 {
            Kind::Empty
        } else {
            match &graph.generators[g] {
                Generator::Sequence { sequence, .. } => {
                    let length = self.clips.duration(sequence).unwrap_or(0.0).max(0.0);
                    let looping = self.clips.sequence_looping(sequence);
                    Kind::Clip(ClipState {
                        animation: sequence.as_str().into(),
                        t: 0.0,
                        prev: 0.0,
                        length,
                        offset: 0.0,
                        reverse: false,
                        additive: false,
                        looping,
                        user: false,
                        ping_pong: false,
                        wrapped: false,
                        started: false,
                    })
                }
                Generator::Clip {
                    animation,
                    mode,
                    speed,
                    crop_start,
                    crop_end,
                    start_time,
                    ..
                } => {
                    // Mode determines the active clip's timing state. Resolve it
                    // once with the other activation inputs; unsupported enum
                    // values keep the authored mode rather than casting to zero.
                    let mode = match self.bound(gi, g, "mode") {
                        Some(0.0) => ClipMode::SinglePlay,
                        Some(1.0) => ClipMode::Looping,
                        Some(2.0) => ClipMode::UserControlled,
                        Some(3.0) => ClipMode::PingPong,
                        _ => *mode,
                    };
                    let speed = self.bound(gi, g, "playbackSpeed").unwrap_or(*speed);
                    let full = self.clips.duration(animation).unwrap_or(0.0);
                    // Crops are activation inputs, like startTime. Keep one resolved
                    // length/offset for samples, triggers and synchronized timing.
                    let resolved_start = self
                        .bound(gi, g, "cropStartAmountLocalTime")
                        .filter(|v| v.is_finite())
                        .unwrap_or(*crop_start);
                    let resolved_end = self
                        .bound(gi, g, "cropEndAmountLocalTime")
                        .filter(|v| v.is_finite())
                        .unwrap_or(*crop_end);
                    let resolved_length = (full - resolved_start - resolved_end).max(0.0);
                    // Invalid bound inputs must not introduce an infinite cycle.
                    // Preserve the authored crop policy when their sum overflows.
                    let (offset, length) = if resolved_length.is_finite() {
                        (resolved_start, resolved_length)
                    } else {
                        (*crop_start, (full - crop_start - crop_end).max(0.0))
                    };
                    let start = self
                        .bound(gi, g, "startTime")
                        .unwrap_or(*start_time)
                        .clamp(0.0, length);
                    let additive = self.clips.additive(animation);
                    Kind::Clip(ClipState {
                        animation: animation.as_str().into(),
                        t: start,
                        prev: start,
                        length,
                        offset,
                        reverse: speed < 0.0,
                        additive,
                        looping: !matches!(mode, ClipMode::SinglePlay | ClipMode::UserControlled),
                        user: mode == ClipMode::UserControlled,
                        ping_pong: mode == ClipMode::PingPong,
                        wrapped: false,
                        started: false,
                    })
                }
                Generator::StateMachine {
                    start,
                    start_variable,
                    start_mode,
                    sync_variable,
                    states,
                    ..
                } => {
                    // Keep the explicit variable field for graphs built in code;
                    // parsed variable/property bindings use the common input path.
                    let bound = start_variable
                        .map(|v| self.var(gi, v) as i32)
                        .or_else(|| self.bound(gi, g, "startStateId").map(|v| v as i32));
                    let authored_sync = sync_variable.or(match *start_mode {
                        StartMode::Sync(v) => Some(v),
                        _ => None,
                    });
                    // Bindings address this graph's variable table, never the
                    // project's merged table. -1 is the authored no-variable
                    // sentinel; malformed inputs preserve the authored index.
                    let sync_variable = match self.bound(gi, g, "syncVariableIndex") {
                        Some(-1.0) => None,
                        Some(v)
                            if v.is_finite()
                                && v >= 0.0
                                && v.fract() == 0.0
                                && (v as f64) < graph.variables.len() as f64 =>
                        {
                            Some(v as usize)
                        }
                        _ => authored_sync,
                    };
                    let mode = match self.bound(gi, g, "startStateMode") {
                        Some(0.0) => StartMode::Default,
                        Some(1.0) => sync_variable.map_or(StartMode::Default, StartMode::Sync),
                        Some(2.0) => StartMode::Random,
                        // Chooser and malformed enums retain the existing mode.
                        _ => match *start_mode {
                            StartMode::Sync(_) => {
                                sync_variable.map_or(StartMode::Default, StartMode::Sync)
                            }
                            mode => mode,
                        },
                    };
                    let active_sync = match mode {
                        StartMode::Sync(v) => Some(v),
                        _ => None,
                    };
                    let by_mode = match mode {
                        StartMode::Sync(v) => Some(self.var(gi, v) as i32),
                        StartMode::Random if !states.is_empty() => {
                            Some(states[(self.rand() % states.len() as u64) as usize].id)
                        }
                        _ => None,
                    };
                    let want = nested.take().or(bound).or(by_mode).unwrap_or(*start);
                    match states.iter().find(|s| s.id == want).or(states.first()) {
                        Some(s) => {
                            let (id, generator) = (s.id, s.generator);
                            let enters = s.enter_events.clone();
                            self.set_current_state(gi, g, id);
                            for e in enters {
                                self.raise(gi, e.event, e.payload);
                            }
                            let child = generator
                                .map(|c| Box::new(self.activate(gi, c, nested, depth + 1)));
                            Kind::Machine(MachineState::new(id, child, active_sync))
                        }
                        None => Kind::Empty,
                    }
                }
                Generator::Blender { children, .. } => {
                    let gens: Vec<Option<GenId>> = children.iter().map(|c| c.generator).collect();
                    // A nested target applies down the first (dominant) child only.
                    let mut first = true;
                    let children = gens
                        .into_iter()
                        .map(|c| {
                            let mut none = None;
                            let n = if std::mem::take(&mut first) {
                                &mut *nested
                            } else {
                                &mut none
                            };
                            c.map(|c| self.activate(gi, c, n, depth + 1))
                        })
                        .collect();
                    Kind::Blend {
                        children,
                        phase: 0.0,
                    }
                }
                Generator::PoseMatching {
                    children, settings, ..
                } => {
                    let (i, yaw) = self.match_child(gi, children, settings);
                    *self.matching_yaw = yaw;
                    let child = children
                        .get(i)
                        .map(|&c| Box::new(self.activate(gi, c, nested, depth + 1)));
                    Kind::Select { index: i, child }
                }
                Generator::Selector {
                    children, index, ..
                } => {
                    let i = self
                        .bound(gi, g, "selectedGeneratorIndex")
                        .map_or(*index as i32, |v| v as i32);
                    let i = (i.max(0) as usize).min(children.len().saturating_sub(1));
                    let child = children
                        .get(i)
                        .copied()
                        .map(|c| Box::new(self.activate(gi, c, nested, depth + 1)));
                    Kind::Select { index: i, child }
                }
                Generator::Wrap {
                    child, modifier, ..
                } => {
                    let (child, modifier) = (*child, *modifier);
                    let modifier = modifier.map(|m| self.activate_modifier(gi, m, 0));
                    Kind::Wrap {
                        child: child.map(|c| Box::new(self.activate(gi, c, nested, depth + 1))),
                        modifier,
                    }
                }
                Generator::BoneSwitch {
                    default, children, ..
                } => {
                    let kids: Vec<GenId> = children.iter().map(|c| c.0).collect();
                    let default = *default;
                    Kind::Switch {
                        default: default.map(|c| Box::new(self.activate(gi, c, nested, depth + 1))),
                        children: kids
                            .into_iter()
                            .map(|c| self.activate(gi, c, &mut None, depth + 1))
                            .collect(),
                    }
                }
                Generator::Reference { behavior, .. } => {
                    let target = self
                        .shared
                        .project
                        .graph_index(behavior)
                        .and_then(|o| Some((o, self.shared.graph(o).root?)));
                    match target {
                        Some((o, root)) => {
                            let n = self.activate(o, root, nested, depth + 1);
                            Kind::Wrap {
                                child: Some(Box::new(n)),
                                modifier: None,
                            }
                        }
                        None => Kind::Empty,
                    }
                }
                Generator::Other(_) => Kind::Empty,
            }
        };
        Node { gi, g, kind }
    }

    fn activate_modifier(&mut self, gi: usize, m: ModId, depth: usize) -> ModState {
        let graph = self.shared.graph(gi);
        let kind = match &graph.modifiers[m] {
            _ if depth > 16 => ModKind::Plain,
            Modifier::List(list) => {
                let list = list.clone();
                ModKind::List(
                    list.into_iter()
                        .map(|c| self.activate_modifier(gi, c, depth + 1))
                        .collect(),
                )
            }
            Modifier::Timer { .. } => ModKind::Timer {
                elapsed: 0.0,
                fired: false,
            },
            Modifier::EveryN { n, min, random, .. } => {
                let (n, min, random) = (*n, *min, *random);
                ModKind::EveryN {
                    count: 0,
                    target: self.every_n_target(n, min, random),
                }
            }
            Modifier::EventDriven {
                child,
                active_by_default,
                ..
            } => {
                let (child, active) = (*child, *active_by_default);
                ModKind::Driven {
                    active,
                    child: child.map(|c| Box::new(self.activate_modifier(gi, c, depth + 1))),
                }
            }
            Modifier::Expressions(lines) => ModKind::Expressions {
                was_true: vec![false; lines.len()],
            },
            Modifier::IsActive { .. } => {
                self.is_active_outputs(gi, m, true);
                ModKind::Plain
            }
            Modifier::Damping { damped, .. } => {
                // Picks up from the bound output (a re-entered state carries on smoothly).
                let damped = self.modifier_bound(gi, m, "dampedValue").unwrap_or(*damped);
                ModKind::Damping {
                    damped,
                    error_sum: 0.0,
                    previous: 0.0,
                }
            }
            _ => ModKind::Plain,
        };
        self.modifier_times.insert((gi, m), 0.0);
        ModState { gi, m, kind }
    }

    fn every_n_target(&mut self, n: u8, min: u8, random: bool) -> u32 {
        let (lo, hi) = (min.max(1).min(n.max(1)) as u32, n.max(1) as u32);
        if random && hi > lo {
            lo + (self.rand() % (hi - lo + 1) as u64) as u32
        } else {
            hi
        }
    }

    fn is_active_outputs(&mut self, gi: usize, m: ModId, active: bool) {
        let graph = self.shared.graph(gi);
        let Modifier::IsActive { invert } = &graph.modifiers[m] else {
            return;
        };
        let invert = *invert;
        let outs: Vec<(usize, usize)> = graph.modifier_bindings[m]
            .iter()
            .filter_map(|b| {
                Some((
                    b.member.strip_prefix("bIsActive")?.parse::<usize>().ok()?,
                    b.variable,
                ))
            })
            .collect();
        for (i, v) in outs {
            let on = active != invert.get(i).copied().unwrap_or(false);
            self.set_var(gi, v, if on { 1.0 } else { 0.0 });
        }
    }

    // ---------------------------------------------------------- deactivation

    fn deactivate(&mut self, node: Node) {
        match node.kind {
            Kind::Machine(m) => {
                if let Some(c) = m.child {
                    self.deactivate(*c);
                }
                if let Some((f, _, _)) = m.from {
                    self.deactivate(*f);
                }
            }
            Kind::Blend { children, .. } => children
                .into_iter()
                .flatten()
                .for_each(|c| self.deactivate(c)),
            Kind::Select { child, .. } => {
                if let Some(c) = child {
                    self.deactivate(*c);
                }
            }
            Kind::Wrap { child, modifier } => {
                if let Some(m) = modifier {
                    self.deactivate_modifier(m);
                }
                if let Some(c) = child {
                    self.deactivate(*c);
                }
            }
            Kind::Switch { default, children } => {
                if let Some(c) = default {
                    self.deactivate(*c);
                }
                children.into_iter().for_each(|c| self.deactivate(c));
            }
            Kind::Clip(_) | Kind::Empty => {}
        }
    }

    fn deactivate_modifier(&mut self, m: ModState) {
        match &self.shared.graph(m.gi).modifiers[m.m] {
            Modifier::OnDeactivate(e) => {
                let e = e.clone();
                self.raise(m.gi, e.event, e.payload);
            }
            Modifier::IsActive { .. } => self.is_active_outputs(m.gi, m.m, false),
            _ => {}
        }
        match m.kind {
            ModKind::List(list) => list.into_iter().for_each(|c| self.deactivate_modifier(c)),
            ModKind::Driven { child: Some(c), .. } => self.deactivate_modifier(*c),
            _ => {}
        }
    }

    // --------------------------------------------------------------- events

    /// Offer `ev` to the active tree, outer state machines first. True when some
    /// state machine changed state.
    fn handle(&mut self, node: &mut Node, ev: &Event) -> bool {
        // One flag for all of a graph's matchers: vanilla's share their events.
        if self.shared.pose_play_events.contains(&ev.id) {
            *self.pose_playing = true;
        }
        if self.shared.pose_match_events.contains(&ev.id) {
            *self.pose_playing = false;
        }

        let gi = node.gi;
        match &mut node.kind {
            Kind::Machine(m) => {
                if let Some(local) = self.local_event(gi, ev.id) {
                    m.see(local);
                }
                // The event may have opened a pending transition's window.
                if self.take_pending(node) {
                    return true;
                }
                let took = self.try_transition(node, Some(ev.id));
                if took == Took::Transition {
                    return true;
                }
                let Kind::Machine(m) = &mut node.kind else {
                    unreachable!()
                };
                let mut any = m.child.as_mut().is_some_and(|c| self.handle(c, ev));
                if m.from_hears
                    && let Some((f, _, _)) = &mut m.from
                {
                    any |= self.handle(f, ev);
                }
                any || took == Took::Pending
            }
            Kind::Blend { children, .. } => children
                .iter_mut()
                .flatten()
                .fold(false, |acc, c| self.handle(c, ev) | acc),
            Kind::Select { child, .. } => child.as_mut().is_some_and(|c| self.handle(c, ev)),
            Kind::Wrap { child, modifier } => {
                if let Some(m) = modifier {
                    self.modifier_event(m, ev);
                }
                child.as_mut().is_some_and(|c| self.handle(c, ev))
            }
            Kind::Switch { default, children } => {
                let mut any = default.as_mut().is_some_and(|c| self.handle(c, ev));
                for c in children {
                    any |= self.handle(c, ev);
                }
                any
            }
            Kind::Clip(_) | Kind::Empty => {
                let _ = gi;
                false
            }
        }
    }

    fn modifier_event(&mut self, m: &mut ModState, ev: &Event) {
        let gi = m.gi;
        let local = self.local_event(gi, ev.id);
        match (&mut m.kind, &self.shared.graph(gi).modifiers[m.m]) {
            (ModKind::List(list), _) => list.iter_mut().for_each(|c| self.modifier_event(c, ev)),
            (
                ModKind::EveryN { count, target },
                Modifier::EveryN {
                    check,
                    send,
                    n,
                    min,
                    random,
                },
            ) if local == Some(*check) => {
                *count += 1;
                if *count >= *target {
                    let (send, n, min, random) = (send.clone(), *n, *min, *random);
                    *count = 0;
                    *target = self.every_n_target(n, min, random);
                    self.raise(gi, send.event, send.payload);
                }
            }
            (
                ModKind::Driven { active, child },
                Modifier::EventDriven {
                    activate,
                    deactivate,
                    ..
                },
            ) => {
                if local == Some(*activate) {
                    *active = true;
                } else if local == Some(*deactivate) {
                    *active = false;
                }
                if *active && let Some(c) = child {
                    self.modifier_event(c, ev);
                }
            }
            _ => {}
        }
    }

    /// Take the machine's pending transition if its initiate interval has opened.
    fn take_pending(&mut self, node: &mut Node) -> bool {
        let Kind::Machine(m) = &mut node.kind else {
            return false;
        };
        match &m.pending {
            Some(t) if !m.locked && t.initiate.as_ref().is_none_or(|i| m.within(i)) => {
                let t = m.pending.take().unwrap();
                self.transition(node, &t);
                true
            }
            _ => false,
        }
    }

    /// Take a transition of the state machine at `node` on `event` (or, for `None`,
    /// a condition-only transition whose condition holds).
    fn try_transition(&mut self, node: &mut Node, event: Option<usize>) -> Took {
        let (gi, sm) = (node.gi, node.g);
        let Kind::Machine(m) = &node.kind else {
            return Took::Nothing;
        };
        if m.locked {
            return Took::Nothing;
        }
        let graph = self.shared.graph(gi);
        let Generator::StateMachine {
            states, wildcards, ..
        } = &graph.generators[sm]
        else {
            return Took::Nothing;
        };
        let local = match event {
            Some(e) => match self.local_event(gi, e) {
                Some(l) => l,
                None => return Took::Nothing,
            },
            None => -1,
        };
        let current = m.state;
        let here = states.iter().find(|s| s.id == current);
        let promoted = self
            .shared
            .promoted
            .get(&(gi, sm))
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let candidates = here
            .into_iter()
            .flat_map(|s| s.transitions.iter().map(|t| (t, false)))
            .chain(wildcards.iter().map(|t| (t, true)))
            // A nested machine already running handles its own wildcards.
            .chain(
                promoted
                    .iter()
                    .filter(|(s, _)| *s != current)
                    .map(|(_, t)| (t, true)),
            );
        let mut chosen: Option<Transition> = None;
        for (t, wildcard) in candidates {
            if t.event != local || t.disabled() {
                continue;
            }
            // Wildcards don't re-enter the current state unless allowed to.
            if wildcard && t.to_state == current && !t.allows_self() && t.to_nested.is_none() {
                continue;
            }
            if event.is_none() && t.condition.is_none() {
                continue;
            }
            if let Some(c) = &t.condition
                && (event.is_none() || t.flags & 0x100 == 0)
                && !self.condition(c)
            {
                continue;
            }
            if !states.iter().any(|s| s.id == t.to_state) {
                continue;
            }
            // Events outside the trigger interval are ignored.
            if t.trigger.as_ref().is_some_and(|i| !m.within(i)) {
                continue;
            }
            // Condition transitions wait by not being taken yet.
            if event.is_none() && t.initiate.as_ref().is_some_and(|i| !m.within(i)) {
                continue;
            }
            chosen = Some(t.clone());
            break;
        }
        let Some(t) = chosen else {
            return Took::Nothing;
        };
        if t.initiate.as_ref().is_some_and(|i| !m.within(i)) {
            let Kind::Machine(m) = &mut node.kind else {
                unreachable!()
            };
            m.pending = Some(t);
            return Took::Pending;
        }
        self.transition(node, &t);
        Took::Transition
    }

    fn transition(&mut self, node: &mut Node, t: &Transition) {
        let (gi, sm) = (node.gi, node.g);
        let graph = self.shared.graph(gi);
        let Generator::StateMachine {
            states,
            change_event,
            ..
        } = &graph.generators[sm]
        else {
            return;
        };
        let Kind::Machine(m) = &mut node.kind else {
            return;
        };
        let old = states.iter().find(|s| s.id == m.state);
        let new = states.iter().find(|s| s.id == t.to_state).expect("checked");
        // Like duration, the effect's mode is an input at transition commit.
        // Invalid bound enums retain the authored mode; a variable still takes
        // precedence over a duplicate property even when its value is invalid.
        let mode_input = if let Some(v) = t.self_mode_variable {
            self.shared.maps[gi]
                .vars
                .get(v)
                .and_then(|&mapped| self.values.get(mapped))
                .copied()
        } else {
            t.self_mode_property.as_ref().and_then(|property| {
                self.shared
                    .project
                    .character
                    .as_ref()?
                    .scalar_properties
                    .get(&property.to_ascii_lowercase())
                    .copied()
            })
        };
        let self_mode = match mode_input {
            Some(0.0) => SelfTransitionMode::ContinueIfCyclicBlendIfAcyclic,
            Some(1.0) => SelfTransitionMode::Continue,
            Some(2.0) => SelfTransitionMode::Reset,
            Some(3.0) => SelfTransitionMode::Blend,
            _ => t.self_mode,
        };
        let event_mode_input = if let Some(v) = t.event_mode_variable {
            self.shared.maps[gi]
                .vars
                .get(v)
                .and_then(|&mapped| self.values.get(mapped))
                .copied()
        } else {
            t.event_mode_property.as_ref().and_then(|property| {
                self.shared
                    .project
                    .character
                    .as_ref()?
                    .scalar_properties
                    .get(&property.to_ascii_lowercase())
                    .copied()
            })
        };
        let event_mode = match event_mode_input {
            Some(0.0) => EventMode::Default,
            Some(1.0) => EventMode::ProcessAll,
            Some(2.0) => EventMode::IgnoreFromGenerator,
            Some(3.0) => EventMode::IgnoreToGenerator,
            _ => t.event_mode,
        };
        // Into the state it is in: the effect says whether that restarts it.
        let again = t.to_nested.is_none() && old.is_some_and(|s| s.id == new.id);
        if again
            && match self_mode {
                SelfTransitionMode::Continue => true,
                SelfTransitionMode::ContinueIfCyclicBlendIfAcyclic => {
                    m.child.as_deref().is_some_and(cyclic)
                }
                _ => false,
            }
        {
            return;
        }
        let exits = old.map(|s| s.exit_events.clone()).unwrap_or_default();
        let (enters, generator, id) = (new.enter_events.clone(), new.generator, new.id);
        let blend = t
            .blend_variable
            .map(|v| self.var(gi, v))
            .or_else(|| {
                self.shared
                    .project
                    .character
                    .as_ref()?
                    .scalar_properties
                    .get(&t.blend_property.as_ref()?.to_ascii_lowercase())
                    .copied()
            })
            .or(t.blend)
            .unwrap_or(0.0);
        // The community-authored enum names describe source-end policies, but
        // do not specify their exact interaction with `duration`. For a direct
        // single-play clip (or transparent wrapper), model "until end" as the
        // source's remaining wall-clock time and "cap" as min(duration, remain).
        // Other generators retain the existing duration.
        let end_mode_input = if let Some(v) = t.end_mode_variable {
            self.shared.maps[gi]
                .vars
                .get(v)
                .and_then(|&mapped| self.values.get(mapped))
                .copied()
        } else {
            t.end_mode_property.as_ref().and_then(|property| {
                self.shared
                    .project
                    .character
                    .as_ref()?
                    .scalar_properties
                    .get(&property.to_ascii_lowercase())
                    .copied()
            })
        };
        let end_mode = end_mode_input
            .and_then(TransitionEndMode::from_input)
            .unwrap_or(t.end_mode);
        let source_remaining = m
            .child
            .as_deref()
            .and_then(|from| self.single_play_clip_remaining(from));
        let blend = if again && self_mode == SelfTransitionMode::Reset {
            0.0
        } else {
            match (end_mode, source_remaining) {
                (TransitionEndMode::UntilFromEnd, Some(remaining)) => remaining,
                (TransitionEndMode::CapAtFromEnd, Some(remaining)) => blend.min(remaining),
                _ => blend,
            }
        };
        // Blend-curve bindings are whole enum inputs. Variables take
        // precedence over character properties; invalid or unsupported values
        // retain the authored curve. The selection is sampled at commit and
        // held for this cross-fade, like its duration.
        let curve_input = if let Some(v) = t.blend_curve_variable {
            self.shared.maps[gi]
                .vars
                .get(v)
                .and_then(|&mapped| self.values.get(mapped))
                .copied()
        } else {
            t.blend_curve_property.as_ref().and_then(|property| {
                self.shared
                    .project
                    .character
                    .as_ref()?
                    .scalar_properties
                    .get(&property.to_ascii_lowercase())
                    .copied()
            })
        };
        let blend_curve = curve_input
            .and_then(BlendCurve::from_input)
            .unwrap_or(t.blend_curve);
        // Preserve the authored clip startTime when the effect uses its default
        // zero fraction. Invalid bound values fall back to the authored fraction;
        // an invalid authored value safely behaves like zero.
        let start_fraction_input = if let Some(v) = t.target_start_fraction_variable {
            self.shared.maps[gi]
                .vars
                .get(v)
                .and_then(|&mapped| self.values.get(mapped))
                .copied()
        } else {
            t.target_start_fraction_property
                .as_ref()
                .and_then(|property| {
                    self.shared
                        .project
                        .character
                        .as_ref()?
                        .scalar_properties
                        .get(&property.to_ascii_lowercase())
                        .copied()
                })
        };
        let authored_start_fraction = if t.target_start_fraction.is_finite() {
            t.target_start_fraction
        } else {
            0.0
        };
        let target_start_fraction = start_fraction_input
            .filter(|fraction| fraction.is_finite())
            .unwrap_or(authored_start_fraction)
            .clamp(0.0, 1.0);
        let old_child = m.child.take();
        let old_from = m.from.take();
        let sync_variable = m.sync_variable;
        for e in exits {
            self.raise(gi, e.event, e.payload);
        }
        for e in enters {
            self.raise(gi, e.event, e.payload);
        }
        *self.changes += 1;
        if let Some(trace) = self.trace.as_deref_mut() {
            let name = |id: i32| {
                states
                    .iter()
                    .find(|s| s.id == id)
                    .map_or("?", |s| s.name.as_str())
            };
            let why = match graph.event_name(t.event) {
                Some(e) => e.to_owned(),
                None => format!("if {:?}", t.condition.as_deref().unwrap_or("")),
            };
            trace.push(format!(
                "{}: {} -> {} ({why}, blend {blend})",
                graph.generators[sm].name(),
                old.map_or("?", |s| s.name.as_str()),
                name(id)
            ));
        }
        let mut nested = t.to_nested;
        self.set_current_state(gi, sm, id);
        let mut child = generator.map(|c| Box::new(self.activate(gi, c, &mut nested, 1)));
        if target_start_fraction > 0.0
            && let Some(child) = child.as_deref_mut()
        {
            Self::apply_transition_start_fraction(child, target_start_fraction);
        }
        if let Some((f, _, _)) = old_from {
            self.deactivate(*f);
        }
        let from = match old_child {
            Some(c) if blend > 0.0 => Some((c, 0.0, blend)),
            Some(c) => {
                self.deactivate(*c);
                None
            }
            None => None,
        };
        let locked = t.uninterruptible() && from.is_some();
        let Kind::Machine(m) = &mut node.kind else {
            return;
        };
        *m = MachineState::new(id, child, sync_variable);
        // Retain existing routing: IgnoreToGenerator is a valid enum, but its
        // source-only delivery is unresolved and not implemented here. See
        // known_ambiguities/transition-event-mode-properties.md.
        m.from_hears = from.is_some() && event_mode == EventMode::ProcessAll;
        m.from = from;
        m.from_curve = blend_curve;
        m.locked = locked;
        // Queue the notification after installing the destination: the event
        // may itself trigger another transition (including in a parent graph).
        // Activation / blend-end notification timing remains unresolved; see
        // known_ambiguities/state-machine-events.md.
        if let Some(e) = change_event {
            self.raise(gi, e.event, e.payload.clone());
        }
        if let Some(v) = sync_variable {
            self.set_var(gi, v, id as f32);
        }
    }

    /// Seek one directly reachable clip through wrappers represented as
    /// transparent by this runtime. Compound selectors, blends, state machines
    /// and bone switches need separate synchronization / trigger policies.
    fn apply_transition_start_fraction(node: &mut Node, fraction: f32) -> bool {
        match &mut node.kind {
            Kind::Clip(clip) if !clip.user && clip.length.is_finite() && clip.length > 0.0 => {
                let start = clip.length * fraction;
                if !start.is_finite() {
                    return false;
                }
                clip.t = start;
                clip.prev = start;
                // Treat time before the seek as already elapsed so the initial
                // trigger sweep cannot fire events that the target skipped.
                clip.started = true;
                true
            }
            Kind::Wrap {
                child: Some(child), ..
            } => Self::apply_transition_start_fraction(child, fraction),
            _ => false,
        }
    }

    /// Remaining wall-clock time for a direct single-play clip through runtime
    /// wrappers. Cropping is already reflected by `ClipState::length`; reverse
    /// playback advances the same clip-local elapsed time. Speed is sampled at
    /// transition commit just as `advance_clip` resolves its input while running.
    fn single_play_clip_remaining(&self, node: &Node) -> Option<f32> {
        match &node.kind {
            Kind::Clip(clip)
                if !clip.looping
                    && !clip.user
                    && !clip.ping_pong
                    && clip.length.is_finite()
                    && clip.t.is_finite() =>
            {
                let speed = self.effective_clip_speed(node.gi, node.g, clip.length, true);
                if !speed.is_finite() || speed <= 0.0 {
                    return None;
                }
                let remaining = (clip.length - clip.t).max(0.0) / speed;
                remaining.is_finite().then_some(remaining)
            }
            Kind::Wrap {
                child: Some(child), ..
            } => self.single_play_clip_remaining(child),
            _ => None,
        }
    }

    // ---------------------------------------------------------------- update

    fn advance(&mut self, node: &mut Node, dt: f32) {
        let (gi, g) = (node.gi, node.g);
        match &mut node.kind {
            Kind::Clip(c) => self.advance_clip(gi, g, c, dt),
            Kind::Machine(m) => {
                m.elapsed += dt;
                let hears = m.from_hears;
                if let Some((f, t, len)) = &mut m.from {
                    *t += dt;
                    if *t >= *len {
                        let (f, _, _) = m.from.take().unwrap();
                        m.locked = false;
                        m.from_hears = false;
                        self.deactivate(*f);
                    } else {
                        // A state being left deaf to events raises them to
                        // the engine only.
                        self.deaf += u32::from(!hears);
                        self.advance(f, dt);
                        self.deaf -= u32::from(!hears);
                    }
                }
                let Kind::Machine(m) = &mut node.kind else {
                    unreachable!()
                };
                if let Some(c) = &mut m.child {
                    self.advance(c, dt);
                }
                if !self.take_pending(node) {
                    self.try_transition(node, None);
                }
            }
            Kind::Blend { children, phase } => {
                let graph = self.shared.graph(gi);
                let Generator::Blender { flags, .. } = &graph.generators[g] else {
                    return;
                };
                if self.blend_flags(gi, g, *flags) & BLEND_SYNC != 0 {
                    // Synchronised cyclic children share a phase; the cycle length is
                    // the weighted mix of theirs.
                    // Keep the existing weighted cycle-duration policy; the
                    // additive-aware weights are used only to choose triggers.
                    let weights = self.blend_weights(gi, g, &[]);
                    let lengths: Vec<f32> = children
                        .iter()
                        .map(|c| c.as_ref().map_or(0.0, |c| self.cycle_length(c)))
                        .collect();
                    let total: f32 = weights.iter().zip(&lengths).map(|(w, l)| w * l).sum();
                    if total > 1e-4 {
                        *phase += dt / total;
                        // Single-play children (attacks) end rather than cycle.
                        let looping = children.iter().flatten().any(|c| self.loops(c));
                        let wrapped = looping && *phase >= 1.0;
                        *phase = if looping {
                            *phase % 1.0
                        } else {
                            phase.min(1.0)
                        };
                        let p = *phase;
                        // The selected sync master raises triggers; other children
                        // follow phase without swallowing events when absent/disabled.
                        let master = self.sync_master_child(gi, g, children);
                        for (i, c) in children.iter_mut().enumerate() {
                            if let Some(c) = c {
                                self.set_phase(c, p, wrapped, Some(i) == master);
                            }
                        }
                        return;
                    }
                }
                for c in children.iter_mut().flatten() {
                    self.advance(c, dt);
                }
            }
            Kind::Select { index, child } => {
                let graph = self.shared.graph(gi);
                if let Generator::PoseMatching {
                    children, settings, ..
                } = &graph.generators[g]
                {
                    let playing = *self.pose_playing || settings.mode == 1;
                    if !playing {
                        let (want, yaw) = self.match_child(gi, children, settings);
                        *self.matching_yaw = yaw;
                        if want != *index {
                            if let Some(old) = child.take() {
                                self.deactivate(*old);
                            }
                            *child = children
                                .get(want)
                                .map(|&c| Box::new(self.activate(gi, c, &mut None, 1)));
                            *index = want;
                        }
                    } else if let Some(c) = child {
                        self.advance(c, dt);
                    }
                    return;
                }
                let Generator::Selector {
                    children,
                    index: fixed,
                    ..
                } = &graph.generators[g]
                else {
                    return;
                };
                let want = self
                    .bound(gi, g, "selectedGeneratorIndex")
                    .map_or(*fixed as i32, |v| v as i32);
                let want = (want.max(0) as usize).min(children.len().saturating_sub(1));
                if want != *index
                    && let Some(&c) = children.get(want)
                {
                    *self.changes += 1;
                    if let Some(trace) = self.trace.as_deref_mut() {
                        let var = graph
                            .bound(g, "selectedGeneratorIndex")
                            .and_then(|v| graph.variables.get(v));
                        trace.push(format!(
                            "{}: child {} -> {want} ({var:?})",
                            graph.generators[g].name(),
                            *index
                        ));
                    }
                    if let Some(old) = child.take() {
                        self.deactivate(*old);
                    }
                    *child = Some(Box::new(self.activate(gi, c, &mut None, 1)));
                    *index = want;
                }
                if let Some(c) = child {
                    self.advance(c, dt);
                }
            }
            Kind::Wrap { child, modifier } => {
                if let Some(m) = modifier {
                    self.advance_modifier(m, dt);
                }
                if let Some(c) = child {
                    self.advance(c, dt);
                }
            }
            Kind::Switch { default, children } => {
                if let Some(c) = default {
                    self.advance(c, dt);
                }
                for c in children {
                    self.advance(c, dt);
                }
            }
            Kind::Empty => {}
        }
    }

    fn advance_clip(&mut self, gi: usize, g: GenId, c: &mut ClipState, dt: f32) {
        let graph = self.shared.graph(gi);
        let user_fraction = match &graph.generators[g] {
            Generator::Clip { user_fraction, .. } => *user_fraction,
            Generator::Sequence { .. } => 0.0,
            _ => return,
        };
        let speed = self.effective_clip_speed(gi, g, c.length, !c.user && !c.ping_pong);
        let first = !c.started;
        c.started = true;
        c.prev = c.t;
        c.wrapped = false;
        let mut t = c.t + dt * speed;
        if c.length <= 0.0 {
            t = 0.0;
        } else if c.user {
            let f = self
                .bound(gi, g, "userControlledTimeFraction")
                .unwrap_or(user_fraction);
            t = f.clamp(0.0, 1.0) * c.length;
        } else if c.ping_pong && t >= c.length {
            // Back the other way from the end.
            t = (t - c.length) % c.length;
            c.reverse = !c.reverse;
            c.wrapped = true;
        } else if c.looping && t >= c.length {
            t %= c.length;
            c.wrapped = true;
        } else {
            t = t.min(c.length);
        }
        c.t = t;
        self.clip_triggers(gi, g, c, first);
    }

    /// Raise a clip's triggers between its previous and current time (a trigger at 0
    /// fires on start).
    fn clip_triggers(&mut self, gi: usize, g: GenId, c: &ClipState, first: bool) {
        let graph = self.shared.graph(gi);
        let Generator::Clip { triggers, .. } = &graph.generators[g] else {
            return;
        };
        let mut due = Vec::new();
        for tr in triggers {
            // Trigger times are clip-local; played backwards, local time runs down
            // from the end (a trigger at 0 fires as the clip finishes).
            let local = if tr.from_end {
                c.length + tr.time
            } else {
                tr.time
            }
            .clamp(0.0, c.length);
            let at = if c.reverse { c.length - local } else { local };
            let hit = if c.wrapped {
                at > c.prev || at <= c.t
            } else {
                (at > c.prev || (first && at <= c.prev)) && at <= c.t
            };
            if hit {
                due.push((tr.event, tr.payload.clone()));
            }
        }
        for (e, p) in due {
            self.raise(gi, e, p);
        }
    }

    /// Move a node in a synchronised blend to `phase`; `fire` raises the triggers
    /// its clips pass on the way.
    fn set_phase(&mut self, node: &mut Node, phase: f32, wrapped: bool, fire: bool) {
        let (gi, g) = (node.gi, node.g);
        match &mut node.kind {
            Kind::Clip(c) => {
                let first = !c.started;
                c.prev = c.t;
                c.t = phase * c.length;
                c.wrapped = wrapped;
                c.started = true;
                if fire {
                    let c = c.clone();
                    self.clip_triggers(gi, g, &c, first);
                }
            }
            Kind::Wrap {
                child: Some(c),
                modifier,
            } => {
                if let Some(m) = modifier {
                    self.advance_modifier(m, 0.0);
                }
                self.set_phase(c, phase, wrapped, fire);
            }
            Kind::Select { child: Some(c), .. } => self.set_phase(c, phase, wrapped, fire),
            // A blend inside a synchronised one (left / centre / right leans) follows its phase.
            Kind::Blend {
                children,
                phase: own,
            } => {
                *own = phase;
                let master = self.sync_master_child(gi, g, children);
                for (i, c) in children.iter_mut().enumerate() {
                    if let Some(c) = c {
                        self.set_phase(c, phase, wrapped, fire && Some(i) == master);
                    }
                }
            }
            _ => self.advance(node, 0.0),
        }
    }

    /// Seconds a node takes to play one cycle: a clip's length over its playback
    /// speed, a blend's children mixed by weight.
    /// Whether any clip under `node` loops.
    fn loops(&self, node: &Node) -> bool {
        match &node.kind {
            Kind::Clip(c) => c.looping,
            Kind::Wrap { child: Some(c), .. } | Kind::Select { child: Some(c), .. } => {
                self.loops(c)
            }
            Kind::Blend { children, .. } => children.iter().flatten().any(|c| self.loops(c)),
            _ => false,
        }
    }

    fn cycle_length(&self, node: &Node) -> f32 {
        match &node.kind {
            Kind::Clip(c) => {
                let speed =
                    self.effective_clip_speed(node.gi, node.g, c.length, !c.user && !c.ping_pong);
                if speed.is_finite() && speed > 0.0 {
                    // Do not apply the legacy small-speed cutoff here: a
                    // positive enforcedDuration can intentionally create a
                    // long cycle with a rate below 1e-3.
                    let cycle = c.length / speed;
                    if cycle.is_finite() { cycle } else { 0.0 }
                } else {
                    0.0
                }
            }
            Kind::Wrap { child: Some(c), .. } | Kind::Select { child: Some(c), .. } => {
                self.cycle_length(c)
            }
            Kind::Blend { children, .. } => {
                let weights = self.blend_weights(node.gi, node.g, &[]);
                children
                    .iter()
                    .zip(&weights)
                    .map(|(c, w)| c.as_ref().map_or(0.0, |c| self.cycle_length(c)) * w)
                    .sum()
            }
            _ => 0.0,
        }
    }

    fn advance_modifier(&mut self, m: &mut ModState, dt: f32) {
        *self.modifier_times.entry((m.gi, m.m)).or_default() += dt;
        let gi = m.gi;
        let graph = self.shared.graph(gi);
        if self
            .modifier_bound(gi, m.m, "enable")
            .is_some_and(|v| v == 0.0)
        {
            return;
        }
        match (&mut m.kind, &graph.modifiers[m.m]) {
            (ModKind::List(list), _) => list.iter_mut().for_each(|c| self.advance_modifier(c, dt)),
            (ModKind::Timer { elapsed, fired }, Modifier::Timer { seconds, alarm }) => {
                *elapsed += dt;
                // Read at the existing comparison so bindings can adjust an
                // active timer without resetting its elapsed time or rearming it.
                let seconds = self
                    .modifier_bound(gi, m.m, "alarmTimeSeconds")
                    .filter(|v| v.is_finite())
                    .unwrap_or(*seconds);
                if !*fired && *elapsed >= seconds {
                    *fired = true;
                    let alarm = alarm.clone();
                    self.raise(gi, alarm.event, alarm.payload);
                }
            }
            (
                ModKind::Driven {
                    active: true,
                    child: Some(c),
                },
                _,
            ) => self.advance_modifier(c, dt),
            (_, Modifier::SpeedSampler { goal_speed }) => {
                let goal = self
                    .modifier_bound(gi, m.m, "goalSpeed")
                    .unwrap_or(*goal_speed);
                self.set_modifier_output(gi, m.m, "speedOut", goal);
            }
            (
                _,
                Modifier::InterpValue {
                    source,
                    target,
                    result,
                    duration,
                },
            ) => {
                // A step of the way each update: dt of the duration (all of it
                // past the end), from wherever `source` is now.
                let from = self.modifier_bound(gi, m.m, "source").unwrap_or(*source);
                let to = self.modifier_bound(gi, m.m, "target").unwrap_or(*target);
                let f = if *duration > 1e-4 {
                    (dt / duration).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let _ = result;
                self.set_modifier_output(gi, m.m, "result", from + (to - from) * f);
            }
            (
                ModKind::Damping {
                    damped,
                    error_sum,
                    previous,
                },
                Modifier::Damping {
                    kp, ki, kd, raw, ..
                },
            ) => {
                // Havok's step is per frame at 30 Hz: take as many as the update covers.
                let raw = self.modifier_bound(gi, m.m, "rawValue").unwrap_or(*raw);
                let steps = (dt * 30.0)
                    .round()
                    .clamp(if dt > 0.0 { 1.0 } else { 0.0 }, 8.0)
                    as usize;
                for _ in 0..steps {
                    let error = raw - *damped;
                    *error_sum += error;
                    *damped += kp * error + ki * *error_sum + kd * (error - *previous);
                    *previous = error;
                }
                let d = *damped;
                self.set_modifier_output(gi, m.m, "dampedValue", d);
            }
            (ModKind::Expressions { was_true }, Modifier::Expressions(lines)) => {
                for (i, line) in lines.iter().enumerate() {
                    let Some(Some(st)) = self.shared.statements.get(line) else {
                        continue;
                    };
                    match st {
                        Statement::Assign(var, e) => {
                            let v = e.eval(&|n| self.by_name(n));
                            if let Some(id) = self.shared.variable_id(var) {
                                self.values[id] = v;
                            }
                        }
                        Statement::Raise(event, cond) => {
                            let now = cond.test(&|n| self.by_name(n));
                            if now
                                && !was_true[i]
                                && let Some(id) = self.shared.event_id(event)
                            {
                                self.raise_event(id, None);
                            }
                            was_true[i] = now;
                        }
                        Statement::Test(_) => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// What a sequence generator's blend mode makes of its (bound) `fPercent`,
    /// as a factor on its weight in a blender; 1 for anything else.
    fn sequence_blend(&self, gi: usize, g: GenId) -> f32 {
        let Generator::Sequence {
            blend_mode,
            percent,
            ..
        } = &self.shared.graph(gi).generators[g]
        else {
            return 1.0;
        };
        let p = self.bound(gi, g, "fPercent").unwrap_or(*percent);
        let p = if p.is_finite() {
            p.clamp(0.0, 1.0)
        } else {
            1.0
        };
        match *blend_mode {
            SEQUENCE_BLEND_PERCENT => p,
            SEQUENCE_BLEND_ONE_MINUS_PERCENT => 1.0 - p,
            _ => 1.0,
        }
    }

    /// Normalised weights of a blender's children. Children flagged in `additive`
    /// keep their own weight (0..1) and don't take part in the normalisation;
    /// sequence children's blend modes scale theirs first.
    fn blend_weights(&self, gi: usize, g: GenId, additive: &[bool]) -> Vec<f32> {
        let graph = self.shared.graph(gi);
        let Generator::Blender {
            parameter,
            min_cyclic,
            max_cyclic,
            flags,
            children,
            ..
        } = &graph.generators[g]
        else {
            return Vec::new();
        };
        let flags = self.blend_flags(gi, g, *flags);
        let raw: Vec<f32> = children
            .iter()
            .map(|c| {
                c.weight_variable
                    .map(|v| self.var(gi, v))
                    .or_else(|| {
                        let property = c.weight_property.as_ref()?;
                        self.shared
                            .project
                            .character
                            .as_ref()?
                            .scalar_properties
                            .get(&property.to_ascii_lowercase())
                            .copied()
                    })
                    .unwrap_or(c.weight)
            })
            .collect();
        let mut w = vec![0.0; children.len()];
        if flags & BLEND_PARAMETRIC != 0 && !children.is_empty() {
            // Children sit at their weights along the blend parameter; blend the two
            // around it (wrapping for cyclic blends such as direction).
            let mut p = self.bound(gi, g, "blendParameter").unwrap_or(*parameter);
            let min_cyclic = self
                .bound(gi, g, "minCyclicBlendParameter")
                .filter(|v| v.is_finite())
                .unwrap_or(*min_cyclic);
            let max_cyclic = self
                .bound(gi, g, "maxCyclicBlendParameter")
                .filter(|v| v.is_finite())
                .unwrap_or(*max_cyclic);
            let period = max_cyclic - min_cyclic;
            // Invalid ranges retain the existing non-cyclic endpoint policy.
            // Reject overflow as well as non-finite authored endpoints before
            // modulo can contaminate pose weights and synchronized clip times.
            let cyclic = flags & BLEND_CYCLIC != 0
                && min_cyclic.is_finite()
                && max_cyclic.is_finite()
                && period.is_finite()
                && period > 0.0;
            let wide_period = max_cyclic as f64 - min_cyclic as f64;
            if cyclic {
                // Even finite endpoints and a finite period can overflow a
                // shifted f32 parameter. Widen the arithmetic, then return to
                // the finite authored interval before computing child weights.
                p = (min_cyclic as f64 + (p as f64 - min_cyclic as f64).rem_euclid(wide_period))
                    as f32;
            }
            let mut order: Vec<usize> = (0..raw.len()).collect();
            order.sort_by(|&a, &b| raw[a].total_cmp(&raw[b]));
            let first = order[0];
            let last = *order.last().unwrap();
            if p <= raw[first] {
                if cyclic && order.len() > 1 {
                    let span = raw[first] as f64 + wide_period - raw[last] as f64;
                    let f = if span > 0.0 {
                        ((p as f64 + wide_period - raw[last] as f64) / span) as f32
                    } else {
                        1.0
                    };
                    w[last] = 1.0 - f;
                    w[first] = f;
                } else {
                    w[first] = 1.0;
                }
            } else if p >= raw[last] {
                if cyclic && order.len() > 1 {
                    let span = raw[first] as f64 + wide_period - raw[last] as f64;
                    let f = if span > 0.0 {
                        ((p as f64 - raw[last] as f64) / span) as f32
                    } else {
                        0.0
                    };
                    w[last] = 1.0 - f;
                    w[first] = f;
                } else {
                    w[last] = 1.0;
                }
            } else {
                for pair in order.windows(2) {
                    let (a, b) = (pair[0], pair[1]);
                    if p >= raw[a] && p <= raw[b] {
                        let f = if raw[b] > raw[a] {
                            (p - raw[a]) / (raw[b] - raw[a])
                        } else {
                            0.0
                        };
                        w[a] = 1.0 - f;
                        w[b] = f;
                        break;
                    }
                }
            }
        } else {
            let raw: Vec<f32> = raw
                .iter()
                .zip(children)
                .map(|(r, c)| r * c.generator.map_or(1.0, |cg| self.sequence_blend(gi, cg)))
                .collect();
            let add = |i: usize| additive.get(i).copied().unwrap_or(false);
            let total: f32 = raw
                .iter()
                .enumerate()
                .filter(|(i, _)| !add(*i))
                .map(|(_, x)| x.max(0.0))
                .sum();
            for (i, (o, r)) in w.iter_mut().zip(&raw).enumerate() {
                *o = if add(i) {
                    r.clamp(0.0, 1.0)
                } else if total > 1e-6 {
                    r.max(0.0) / total
                } else {
                    0.0
                };
            }
            if total <= 1e-6
                && let Some(i) = (0..w.len()).find(|&i| !add(i))
            {
                w[i] = 1.0;
            }
        }
        w
    }

    /// Select the trigger-producing child for synchronized playback. An authored
    /// index is honored only when its child is active, non-additive, and has a
    /// positive resolved weight. Invalid or unusable selections fall back to the
    /// heaviest eligible child; if every active child is additive, retain one as
    /// a last-resort trigger source rather than suppressing all events.
    fn sync_master_child(&self, gi: usize, g: GenId, active: &[Option<Node>]) -> Option<usize> {
        let Generator::Blender {
            sync_master_child,
            children,
            ..
        } = &self.shared.graph(gi).generators[g]
        else {
            return None;
        };
        let authored = (*sync_master_child >= 0).then_some(*sync_master_child as usize);
        let bound = self
            .bound(gi, g, "indexOfSyncMasterChild")
            .filter(|value| value.is_finite() && value.fract() == 0.0)
            .map(|value| value as i64);
        // -1 is the explicit automatic-selection sentinel. Invalid bindings
        // (fractional/nonfinite or other negative indices) retain authored data.
        let resolved = match bound {
            Some(-1) => None,
            Some(index) if index >= 0 => usize::try_from(index).ok(),
            Some(_) => authored,
            None => authored,
        };
        let additive: Vec<bool> = active
            .iter()
            .map(|child| child.as_ref().is_some_and(is_additive))
            .collect();
        let weights = self.blend_weights(gi, g, &additive);
        let active_weighted = |index: usize| {
            children
                .get(index)
                .is_some_and(|child| child.generator.is_some())
                && active.get(index).is_some_and(Option::is_some)
                && weights
                    .get(index)
                    .is_some_and(|weight| weight.is_finite() && *weight > 0.0)
        };
        let eligible =
            |index: usize| active_weighted(index) && !additive.get(index).copied().unwrap_or(false);
        resolved
            .filter(|&index| eligible(index))
            .or_else(|| {
                weights
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| eligible(*index))
                    .max_by(|a, b| a.1.total_cmp(b.1))
                    .map(|(index, _)| index)
            })
            .or_else(|| {
                weights
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| active_weighted(*index))
                    .max_by(|a, b| a.1.total_cmp(b.1))
                    .map(|(index, _)| index)
            })
    }

    // ---------------------------------------------------------------- output

    fn collect(&self, node: &Node, weight: f32, mask: Option<&BoneMask>, out: &mut Vec<Sample>) {
        if weight <= 1e-4 {
            return;
        }
        let (gi, g) = (node.gi, node.g);
        match &node.kind {
            Kind::Clip(c) => {
                let file_time = |t: f32| {
                    if c.reverse {
                        c.offset + c.length - t
                    } else {
                        c.offset + t
                    }
                };
                out.push(Sample {
                    graph: gi,
                    generator: g,
                    animation: c.animation.clone(),
                    time: file_time(c.t),
                    prev_time: file_time(c.prev),
                    wrapped: c.wrapped,
                    weight,
                    additive: c.additive,
                    mask: mask.cloned(),
                });
            }
            Kind::Machine(m) => {
                let f = match &m.from {
                    Some((from, t, len)) => {
                        let x = (t / len).clamp(0.0, 1.0);
                        let f = m.from_curve.crossfade_weight(x);
                        self.collect(from, weight * (1.0 - f), mask, out);
                        f
                    }
                    None => 1.0,
                };
                if let Some(c) = &m.child {
                    self.collect(c, weight * f, mask, out);
                }
            }
            Kind::Blend { children, .. } => {
                let Some(masks) = self.shared.blend_masks.get(&(gi, g)) else {
                    return;
                };
                let additive: Vec<bool> = children
                    .iter()
                    .map(|c| c.as_ref().is_some_and(is_additive))
                    .collect();
                let w = self.blend_weights(gi, g, &additive);
                for ((c, wi), child_mask) in children.iter().zip(w).zip(masks) {
                    let Some(c) = c else { continue };
                    match child_mask {
                        Some(bw) if !bw.weights.is_empty() => {
                            let m = combine(mask, bw);
                            self.collect(c, weight * wi, Some(&m), out);
                        }
                        _ => self.collect(c, weight * wi, mask, out),
                    }
                }
            }
            Kind::Select { child, .. } => {
                if let Some(c) = child {
                    self.collect(c, weight, mask, out);
                }
            }
            Kind::Wrap { child, .. } => {
                if let Some(c) = child {
                    self.collect(c, weight, mask, out);
                }
            }
            Kind::Switch { default, children } => {
                let Some(weights) = self.shared.switch_weights.get(&(gi, g)) else {
                    return;
                };
                if let Some(d) = default {
                    match self.shared.default_masks.get(&(gi, g)) {
                        // No child weights at all: the default takes every bone.
                        Some(dm) if !dm.weights.is_empty() || dm.tail != 1.0 => {
                            let m = combine(mask, dm);
                            self.collect(d, weight, Some(&m), out);
                        }
                        _ => self.collect(d, weight, mask, out),
                    }
                }
                for (c, bw) in children.iter().zip(weights) {
                    let m = combine(mask, bw);
                    self.collect(c, weight, Some(&m), out);
                }
            }
            Kind::Empty => {}
        }
    }
}

fn combine(outer: Option<&BoneMask>, inner: &BoneMask) -> BoneMask {
    match outer {
        None => inner.clone(),
        Some(o) => BoneMask {
            weights: (0..o.weights.len().max(inner.weights.len()))
                .map(|b| o.get(b) * inner.get(b))
                .collect(),
            tail: o.tail * inner.tail,
        },
    }
}

/// A clip (or a wrapper around one) whose animation is additive.
fn is_additive(node: &Node) -> bool {
    match &node.kind {
        Kind::Clip(c) => c.additive,
        Kind::Wrap { child: Some(c), .. } | Kind::Select { child: Some(c), .. } => is_additive(c),
        _ => false,
    }
}

/// Whether the generator plays on forever: a looping or ping-pong clip, or a
/// wrapper or blend of only such clips.
fn cyclic(node: &Node) -> bool {
    match &node.kind {
        Kind::Clip(c) => c.looping || c.ping_pong,
        Kind::Wrap { child: Some(c), .. } | Kind::Select { child: Some(c), .. } => cyclic(c),
        Kind::Blend { children, .. } => {
            children.iter().flatten().all(cyclic) && children.iter().flatten().next().is_some()
        }
        _ => false,
    }
}

/// Cycle length of a synchronised blend child (its first clip's).
impl Instance {
    /// An instance of `shared`'s project. It starts at the root graph (the first
    /// loaded, `0_master`) on the first update or event, so that variables set
    /// before then (`i1stPerson`, `IsNPC`...) pick its start states.
    pub fn new(shared: Arc<Shared>, seed: u64) -> Instance {
        let values = shared.var_defaults.clone();
        Instance {
            shared,
            values,
            root: None,
            queue: VecDeque::new(),
            raised: Vec::new(),
            rng: seed | 1,
            changes: 0,
            trace: None,
            ragdoll_pose: Vec::new(),
            pose_playing: false,
            matching_yaw: None,
            modifier_times: HashMap::new(),
        }
    }

    /// Restart playback at the authored start states, retaining inputs and RNG.
    pub fn restart(&mut self) {
        self.root = None;
        self.queue.clear();
        self.raised.clear();
        self.ragdoll_pose.clear();
        self.pose_playing = false;
        self.matching_yaw = None;
        self.modifier_times.clear();
        // Sync outputs describe the old active states, not external inputs.
        for (gi, (_, graph)) in self.shared.project.graphs.iter().enumerate() {
            for g in &graph.generators {
                if let Generator::StateMachine {
                    sync_variable,
                    start_mode,
                    ..
                } = g
                {
                    let start = match start_mode {
                        StartMode::Sync(v) => Some(*v),
                        _ => None,
                    };
                    for local in sync_variable.iter().copied().chain(start) {
                        if let Some(&v) = self.shared.maps[gi].vars.get(local) {
                            self.values[v] = self.shared.var_defaults[v];
                        }
                    }
                }
            }
        }
        self.changes += 1;
    }

    /// The active tree, activating the root graph the first time.
    fn take_root(&mut self, clips: &mut dyn ClipSource) -> Option<Node> {
        if self.root.is_none() {
            let r = self
                .shared
                .project
                .graphs
                .first()
                .and_then(|(_, g)| g.root)?;
            let mut ctx = self.ctx(clips);
            return Some(ctx.activate(0, r, &mut None, 0));
        }
        self.root.take()
    }

    fn ctx<'a>(&'a mut self, clips: &'a mut dyn ClipSource) -> Ctx<'a> {
        Ctx {
            ragdoll_pose: &self.ragdoll_pose,
            pose_playing: &mut self.pose_playing,
            matching_yaw: &mut self.matching_yaw,
            modifier_times: &mut self.modifier_times,
            shared: &self.shared,
            values: &mut self.values,
            queue: &mut self.queue,
            raised: &mut self.raised,
            rng: &mut self.rng,
            changes: &mut self.changes,
            clips,
            trace: self.trace.as_mut(),
            deaf: 0,
        }
    }

    /// How many times a state machine changed state, or a selector its
    /// child, so far: a caller keeping the graph in some state (moving,
    /// say) sees when the graph may have left it.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// Record transitions taken (see [`Instance::take_trace`]).
    pub fn set_tracing(&mut self, on: bool) {
        self.trace = on.then(Vec::new);
    }

    pub fn take_trace(&mut self) -> Vec<String> {
        self.trace.as_mut().map(std::mem::take).unwrap_or_default()
    }

    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    pub fn set_variable(&mut self, name: &str, value: f32) -> bool {
        match self.shared.variable_id(name) {
            Some(v) => {
                self.values[v] = value;
                true
            }
            None => false,
        }
    }

    pub fn variable(&self, name: &str) -> Option<f32> {
        self.shared.variable_id(name).map(|v| self.values[v])
    }

    /// Queue an event for the next update. False if no graph of the project knows it.
    pub fn send_event(&mut self, name: &str) -> bool {
        match self.shared.event_id(name) {
            Some(id) => {
                self.queue.push_back(Event { id, raised: None });
                true
            }
            None => false,
        }
    }

    /// Handle an event now (with everything it sets off). True when it changed
    /// some state machine's state: the graph accepted it.
    pub fn handle_event(&mut self, name: &str, clips: &mut dyn ClipSource) -> bool {
        let Some(id) = self.shared.event_id(name) else {
            return false;
        };
        let Some(mut root) = self.take_root(clips) else {
            return false;
        };
        let accepted = {
            let mut ctx = self.ctx(clips);
            let r = ctx.handle(&mut root, &Event { id, raised: None });
            ctx.drain(&mut root);
            r
        };
        self.root = Some(root);
        accepted
    }

    /// Advance by `dt` seconds: queued events, clips, triggers, modifiers,
    /// condition transitions.
    pub fn update(&mut self, dt: f32, clips: &mut dyn ClipSource) {
        let Some(mut root) = self.take_root(clips) else {
            return;
        };
        {
            let mut ctx = self.ctx(clips);
            ctx.drain(&mut root);
            ctx.advance(&mut root, dt);
            ctx.drain(&mut root);
        }
        self.root = Some(root);
    }

    /// Clips making up the pose now, with weights summing to 1 (per bone, where masked).
    pub fn samples(&self) -> Vec<Sample> {
        self.all_samples()
            .into_iter()
            .filter(|s| {
                !matches!(
                    self.shared.graph(s.graph).generators[s.generator],
                    Generator::Sequence { .. }
                )
            })
            .collect()
    }

    /// Active NIF sequence leaves, with graph transition/blender weights.
    pub fn sequence_samples(&self) -> Vec<Sample> {
        self.all_samples()
            .into_iter()
            .filter(|s| {
                matches!(
                    self.shared.graph(s.graph).generators[s.generator],
                    Generator::Sequence { .. }
                )
            })
            .collect()
    }

    fn all_samples(&self) -> Vec<Sample> {
        let mut out = Vec::new();
        if let Some(root) = &self.root {
            let ctx = Ctx {
                ragdoll_pose: &self.ragdoll_pose,
                pose_playing: &mut self.pose_playing.clone(),
                matching_yaw: &mut self.matching_yaw.clone(),
                modifier_times: &mut self.modifier_times.clone(),
                shared: &self.shared,
                values: &mut self.values.clone(),
                queue: &mut VecDeque::new(),
                raised: &mut Vec::new(),
                rng: &mut self.rng.clone(),
                changes: &mut 0,
                clips: &mut |_: &str| None,
                trace: None,
                deaf: 0,
            };
            ctx.collect(root, 1.0, None, &mut out);
        }
        out
    }

    /// Whether some state machine holds a transition waiting for its initiate
    /// interval (an exit finishing its swing first...).
    pub fn waiting(&self) -> bool {
        fn walk(n: &Node) -> bool {
            match &n.kind {
                Kind::Machine(m) => m.pending.is_some() || m.child.as_deref().is_some_and(walk),
                Kind::Blend { children, .. } => children.iter().flatten().any(walk),
                Kind::Select { child, .. } | Kind::Wrap { child, .. } => {
                    child.as_deref().is_some_and(walk)
                }
                Kind::Switch { default, children } => {
                    default.as_deref().is_some_and(walk) || children.iter().any(walk)
                }
                Kind::Clip(_) | Kind::Empty => false,
            }
        }
        self.root.as_ref().is_some_and(walk)
    }

    /// Events raised since the last call.
    pub fn take_raised(&mut self) -> Vec<Raised> {
        std::mem::take(&mut self.raised)
    }

    /// Modifiers running now and enabled (graph, modifier), lists and event-driven
    /// modifiers opened up.
    fn running_modifiers(&self) -> Vec<(usize, ModId)> {
        fn mods(shared: &Shared, m: &ModState, values: &[f32], out: &mut Vec<(usize, ModId)>) {
            let enabled = shared
                .modifier_input(m.gi, m.m, "enable", values)
                .is_none_or(|v| v != 0.0);
            if !enabled {
                return;
            }
            match &m.kind {
                ModKind::List(l) => l.iter().for_each(|c| mods(shared, c, values, out)),
                ModKind::Driven {
                    active: true,
                    child: Some(c),
                } => mods(shared, c, values, out),
                _ => out.push((m.gi, m.m)),
            }
        }
        fn walk(shared: &Shared, n: &Node, values: &[f32], out: &mut Vec<(usize, ModId)>) {
            match &n.kind {
                Kind::Machine(m) => {
                    if let Some(c) = &m.child {
                        walk(shared, c, values, out);
                    }
                }
                Kind::Blend { children, .. } => children
                    .iter()
                    .flatten()
                    .for_each(|c| walk(shared, c, values, out)),
                Kind::Select { child: Some(c), .. } => walk(shared, c, values, out),
                Kind::Wrap { child, modifier } => {
                    if let Some(m) = modifier {
                        mods(shared, m, values, out);
                    }
                    if let Some(c) = child {
                        walk(shared, c, values, out);
                    }
                }
                Kind::Switch { default, children } => {
                    if let Some(d) = default {
                        walk(shared, d, values, out);
                    }
                    children.iter().for_each(|c| walk(shared, c, values, out));
                }
                _ => {}
            }
        }
        let mut active = Vec::new();
        if let Some(r) = &self.root {
            walk(&self.shared, r, &self.values, &mut active);
        }
        active
    }

    /// Counter-clockwise yaw in radians the running character-rotation modifiers turn the
    /// character through in `dt` seconds: rate times multiplier along the vertical part of
    /// each axis (see `known_ambiguities/rotate-character.md`). Unit-length axes are not
    /// assumed; a zero or non-finite axis turns nothing.
    pub fn character_turn(&self, dt: f32) -> f32 {
        self.character_rotations()
            .iter()
            .map(|r| {
                let axis = r.axis.truncate();
                let up = if axis.length() > 1e-6 && axis.is_finite() {
                    axis.normalize().z
                } else {
                    0.0
                };
                let turn = (r.degrees_per_second * r.speed_multiplier).to_radians() * dt * up;
                if turn.is_finite() { turn } else { 0.0 }
            })
            .sum()
    }

    /// Bound members of modifier `m` and their variables' values.
    fn bound_members(&self, gi: usize, m: ModId) -> impl Iterator<Item = (&str, f32)> {
        self.shared.graph(gi).modifier_bindings[m]
            .iter()
            .filter_map(move |b| {
                let v = self.shared.maps[gi]
                    .vars
                    .get(b.variable)
                    .and_then(|&v| self.values.get(v))?;
                Some((b.member.as_str(), *v))
            })
            .chain(
                self.shared
                    .modifier_properties(gi, m)
                    .filter(move |(member, _)| {
                        !self.shared.graph(gi).modifier_bindings[m]
                            .iter()
                            .any(|b| b.member == *member)
                    }),
            )
    }

    /// Physics input stays separate from simulation; the engine supplies it in
    /// Havok bone order before updating the graph. `None` marks bones the
    /// ragdoll doesn't move (no body on them or above them), which pose
    /// matching must not compare.
    pub fn set_ragdoll_pose(&mut self, pose: Vec<Option<glam::Mat4>>) {
        self.ragdoll_pose = pose;
    }

    pub fn ragdoll_controls(&self) -> ragdoll::FrameOutput {
        let mut out = ragdoll::FrameOutput {
            matching_yaw: self.matching_yaw,
            ..Default::default()
        };
        for (gi, m) in self.running_modifiers() {
            match &self.shared.graph(gi).modifiers[m] {
                Modifier::GetUp(g) => {
                    let mut g = g.clone();
                    for (name, v) in self.bound_members(gi, m) {
                        match name {
                            "enable" => g.enabled = v.is_finite() && v != 0.0,
                            "duration" => g.duration = v,
                            "alignWithGroundDuration" => g.align_duration = v,
                            _ => {}
                        }
                    }
                    if g.enabled {
                        out.get_up =
                            Some((g, self.modifier_times.get(&(gi, m)).copied().unwrap_or(0.0)));
                    }
                }
                Modifier::PoweredRagdoll(p) => {
                    let mut p = p.clone();
                    for (name, v) in self.bound_members(gi, m) {
                        match name {
                            "enable" => p.enabled = v.is_finite() && v != 0.0,
                            "controlData/maxForce" => p.max_force = v,
                            "controlData/tau" => p.tau = v,
                            "controlData/damping" => p.damping = v,
                            "controlData/proportionalRecoveryVelocity" => {
                                p.proportional_recovery_velocity = v
                            }
                            "controlData/constantRecoveryVelocity" => {
                                p.constant_recovery_velocity = v
                            }
                            "mode" => p.mode = v as u8,
                            _ => {}
                        }
                    }
                    if p.enabled {
                        out.powered.push(p);
                    }
                }
                Modifier::RigidBodyRagdoll(r) => {
                    let mut r = r.clone();
                    let fields = [
                        "hierarchyGain",
                        "velocityDamping",
                        "accelerationGain",
                        "velocityGain",
                        "positionGain",
                        "positionMaxLinearVelocity",
                        "positionMaxAngularVelocity",
                        "snapGain",
                        "snapMaxLinearVelocity",
                        "snapMaxAngularVelocity",
                        "snapMaxLinearDistance",
                        "snapMaxAngularDistance",
                    ];
                    for (name, v) in self.bound_members(gi, m) {
                        if name == "enable" {
                            r.enabled = v.is_finite() && v != 0.0;
                        } else if name == "durationToBlend" {
                            r.blend = v;
                        } else if let Some(index) = name
                            .strip_prefix("controlData/")
                            .and_then(|n| fields.iter().position(|f| *f == n))
                        {
                            r.gains[index] = v;
                        }
                    }
                    if r.enabled {
                        out.rigid.push(r);
                    }
                }
                Modifier::KeyframeBones(k) => {
                    let mut k = k.clone();
                    for (name, v) in self.bound_members(gi, m) {
                        if name == "enable" {
                            k.enabled = v.is_finite() && v != 0.0;
                        }
                    }
                    if k.enabled {
                        out.keyframe.push(k);
                    }
                }
                Modifier::ContactListener(c) => {
                    let mut c = c.clone();
                    for (name, v) in self.bound_members(gi, m) {
                        if name == "enable" {
                            c.enabled = v.is_finite() && v != 0.0;
                        }
                    }
                    if c.enabled {
                        out.contacts.push(c);
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// Running character-rotation modifiers with scalar inputs resolved. Unsupported bindings omit the modifier rather than
    /// exposing an authored value in place of a bound vector.
    pub fn character_rotations(&self) -> Vec<RotateCharacter> {
        self.running_modifiers()
            .into_iter()
            .filter_map(|(gi, m)| {
                let Modifier::RotateCharacter(r) = &self.shared.graph(gi).modifiers[m] else {
                    return None;
                };
                let graph = self.shared.graph(gi);
                let members = graph.modifier_bindings[m]
                    .iter()
                    .map(|b| b.member.as_str())
                    .chain(
                        graph
                            .modifier_property_bindings
                            .get(m)
                            .into_iter()
                            .flatten()
                            .map(|b| b.member.as_str()),
                    );
                for member in members {
                    if !matches!(member, "enable" | "degreesPerSecond" | "speedMultiplier")
                        || self
                            .shared
                            .modifier_input(gi, m, member, &self.values)
                            .is_none()
                    {
                        return None;
                    }
                }
                let mut r = r.clone();
                for (member, v) in self.bound_members(gi, m) {
                    match member {
                        "enable" => r.enabled = v.is_finite() && v != 0.0,
                        "degreesPerSecond" => r.degrees_per_second = v,
                        "speedMultiplier" => r.speed_multiplier = v,
                        _ => return None,
                    }
                }
                r.enabled.then_some(r)
            })
            .collect()
    }

    /// Twist modifiers running now, with bound angle and enable resolved. The
    /// pose consumer chooses which authored modes it can apply.
    pub fn twists(&self) -> Vec<Twist> {
        self.running_modifiers()
            .into_iter()
            .filter_map(|(gi, m)| {
                let Modifier::Twist(t) = &self.shared.graph(gi).modifiers[m] else {
                    return None;
                };
                let mut t = t.clone();
                for (member, v) in self.bound_members(gi, m) {
                    match member {
                        "enable" => t.enabled = v.is_finite() && v != 0.0,
                        "twistAngle" => t.angle_degrees = v,
                        // Other bindings require typed/vector graph variables;
                        // fail closed instead of applying stale authored data.
                        _ => return None,
                    }
                }
                t.enabled.then_some(t)
            })
            .collect()
    }

    /// Look-at modifiers running now (enabled), with their bound members resolved:
    /// target on / off, per-bone `enabled` and gains.
    pub fn look_ats(&self) -> Vec<LookAt> {
        self.running_modifiers()
            .into_iter()
            .filter_map(|(gi, m)| {
                let graph = self.shared.graph(gi);
                let Modifier::LookAt(l) = &graph.modifiers[m] else {
                    return None;
                };
                let mut l = l.clone();
                for (member, v) in self.bound_members(gi, m) {
                    match member {
                        "lookAtTarget" => l.look_at_target = v != 0.0,
                        "onGain" => l.on_gain = v,
                        "offGain" => l.off_gain = v,
                        "limitAngleDegrees" => l.limit_degrees = v,
                        _ => {
                            // bones:N/field, eyeBones:N/field
                            let Some((list, rest)) = member.split_once(':') else {
                                continue;
                            };
                            let Some((i, field)) = rest.split_once('/') else {
                                continue;
                            };
                            let Ok(i) = i.parse::<usize>() else { continue };
                            let bones = if list == "eyeBones" {
                                &mut l.eye_bones
                            } else {
                                &mut l.bones
                            };
                            let Some(bone) = bones.get_mut(i) else {
                                continue;
                            };
                            match field {
                                "enabled" => bone.enabled = v != 0.0,
                                "onGain" => bone.on_gain = v,
                                "offGain" => bone.off_gain = v,
                                "limitAngleDegrees" => bone.limit_degrees = v,
                                _ => {}
                            }
                        }
                    }
                }
                Some(l)
            })
            .collect()
    }

    /// The foot IK controls running now (enabled), with bound gains resolved; foot
    /// placement is off without one.
    pub fn foot_ik_controls(&self) -> Option<FootIkGains> {
        self.running_modifiers().into_iter().find_map(|(gi, m)| {
            let Modifier::FootIkControls(g) = &self.shared.graph(gi).modifiers[m] else {
                return None;
            };
            let mut g = g.clone();
            for (member, v) in self.bound_members(gi, m) {
                let Some(field) = member.strip_prefix("controlData/gains/") else {
                    continue;
                };
                *match field {
                    "onOffGain" => &mut g.on_off,
                    "groundAscendingGain" => &mut g.ground_ascending,
                    "groundDescendingGain" => &mut g.ground_descending,
                    "footPlantedGain" => &mut g.foot_planted,
                    "footRaisedGain" => &mut g.foot_raised,
                    "footUnlockGain" => &mut g.foot_unlock,
                    "worldFromModelFeedbackGain" => &mut g.world_from_model_feedback,
                    "errorUpDownBias" => &mut g.error_up_down_bias,
                    "alignWorldFromModelGain" => &mut g.align_world_from_model,
                    "hipOrientationGain" => &mut g.hip_orientation,
                    "maxKneeAngleDifference" => &mut g.max_knee_angle_difference,
                    "ankleOrientationGain" => &mut g.ankle_orientation,
                    _ => continue,
                } = v;
            }
            Some(g)
        })
    }

    /// Names of the active states, outermost first (for debugging).
    pub fn active_states(&self) -> Vec<String> {
        fn walk(shared: &Shared, n: &Node, out: &mut Vec<String>) {
            match &n.kind {
                Kind::Machine(m) => {
                    let graph = shared.graph(n.gi);
                    if let Generator::StateMachine { states, .. } = &graph.generators[n.g]
                        && let Some(s) = states.iter().find(|s| s.id == m.state)
                    {
                        out.push(s.name.clone());
                    }
                    if let Some(c) = &m.child {
                        walk(shared, c, out);
                    }
                }
                Kind::Blend { children, .. } => {
                    children.iter().flatten().for_each(|c| walk(shared, c, out))
                }
                Kind::Select { child: Some(c), .. } | Kind::Wrap { child: Some(c), .. } => {
                    walk(shared, c, out)
                }
                Kind::Switch { default, children } => {
                    if let Some(d) = default {
                        walk(shared, d, out);
                    }
                    children.iter().for_each(|c| walk(shared, c, out));
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        if let Some(r) = &self.root {
            walk(&self.shared, r, &mut out);
        }
        out
    }
}

impl Ctx<'_> {
    /// Handle queued events (and those they raise), up to a limit per update.
    fn drain(&mut self, root: &mut Node) {
        for _ in 0..64 {
            let Some(ev) = self.queue.pop_front() else {
                return;
            };
            if self.handle(root, &ev)
                && let Some(r) = ev.raised.and_then(|i| self.raised.get_mut(i))
            {
                r.taken = true;
            }
        }
        self.queue.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(name: &str, mode: ClipMode, triggers: Vec<Trigger>) -> Generator {
        Generator::Clip {
            name: name.into(),
            animation: name.into(),
            mode,
            speed: 1.0,
            enforced_duration: 0.0,
            user_fraction: 0.0,
            triggers,
            crop_start: 0.0,
            crop_end: 0.0,
            start_time: 0.0,
        }
    }

    #[test]
    fn restart_discards_pending_events_and_sync_states_but_keeps_inputs() {
        let mut graph = BehaviorGraph::new(
            "restart",
            Some(0),
            vec![
                Generator::StateMachine {
                    name: "Root".into(),
                    start: 0,
                    start_variable: None,
                    start_mode: StartMode::Sync(0),
                    sync_variable: Some(0),
                    change_event: None,
                    states: vec![
                        state(0, 1, vec![Transition::new(0, 1, None)]),
                        state(1, 2, vec![]),
                    ],
                    wildcards: vec![],
                },
                clip("idle", ClipMode::Looping, vec![]),
                clip("down", ClipMode::Looping, vec![]),
            ],
            vec!["Knock".into()],
        );
        graph.add_variable("State", VarType::Int, 0.0);
        graph.add_variable("Input", VarType::Int, 0.0);
        let mut inst = Instance::new(
            Shared::new(Arc::new(Project {
                graphs: vec![("restart.hkx".into(), graph)],
                character: None,
            })),
            42,
        );
        inst.set_variable("Input", 5.0);
        inst.send_event("Knock");
        inst.update(0.1, &mut durations);
        assert_eq!(&*inst.samples()[0].animation, "down");
        inst.send_event("Knock");
        inst.restart();
        inst.update(0.1, &mut durations);
        assert_eq!(&*inst.samples()[0].animation, "idle");
        assert_eq!(inst.variable("Input"), Some(5.0));
    }

    #[test]
    fn pose_matching_selects_facing_and_only_advances_after_play_event() {
        use glam::{Mat4, Quat, Vec3};
        fn pose(front: bool) -> Vec<Mat4> {
            let q = Quat::from_rotation_x(if front { 1.5 } else { -1.5 });
            vec![
                Mat4::from_quat(q),
                Mat4::from_rotation_translation(q, Vec3::Z * 10.0),
            ]
        }
        struct Clips;
        impl ClipSource for Clips {
            fn duration(&mut self, _: &str) -> Option<f32> {
                Some(2.0)
            }
            fn model_pose(&mut self, name: &str, _: f32) -> Option<Vec<Mat4>> {
                Some(pose(name == "front"))
            }
        }
        let graph = BehaviorGraph::new(
            "match",
            Some(0),
            vec![
                Generator::PoseMatching {
                    name: "matcher".into(),
                    children: vec![1, 2],
                    settings: ragdoll::PoseMatching {
                        world_from_model_rotation: Quat::IDENTITY,
                        blend_speed: 1.0,
                        min_speed_to_switch: 0.2,
                        min_switch_time_no_error: 0.2,
                        min_switch_time_full_error: 0.0,
                        start_playing_event: 0,
                        start_matching_event: 1,
                        bones: [0, 1, 1, 0],
                        mode: 0,
                    },
                },
                clip("front", ClipMode::SinglePlay, vec![]),
                clip("back", ClipMode::SinglePlay, vec![]),
            ],
            vec!["Play".into(), "Match".into()],
        );
        let shared = Shared::new(Arc::new(Project {
            graphs: vec![("match.hkx".into(), graph)],
            character: None,
        }));
        for front in [false, true] {
            let mut inst = Instance::new(shared.clone(), 1);
            // Translation and yaw don't affect which side faces up.
            let offset = Mat4::from_rotation_translation(
                Quat::from_rotation_z(0.8),
                Vec3::new(30.0, 40.0, 50.0),
            );
            inst.set_ragdoll_pose(pose(front).into_iter().map(|m| Some(offset * m)).collect());
            inst.update(0.25, &mut Clips);
            assert_eq!(
                &*inst.samples()[0].animation,
                if front { "front" } else { "back" }
            );
            assert_eq!(inst.samples()[0].time, 0.0);
            inst.send_event("Play");
            inst.update(0.25, &mut Clips);
            assert!(inst.samples()[0].time > 0.2);
            inst.send_event("Match");
            inst.update(0.25, &mut Clips);
            assert_eq!(inst.samples()[0].time, 0.25);
        }
    }

    fn state(id: i32, g: GenId, transitions: Vec<Transition>) -> State {
        State {
            id,
            name: format!("s{id}"),
            generator: Some(g),
            transitions,
            enter_events: vec![],
            exit_events: vec![],
        }
    }

    fn durations(name: &str) -> Option<f32> {
        Some(match name {
            "Enter" => 1.0,
            "Loop" => 2.0,
            "Exit" => 0.5,
            _ => 1.0,
        })
    }

    /// Idle (0) -> Sit event -> Enter clip whose end trigger moves on to a Loop;
    /// Stand event blends (0.5 s) to an Exit clip, which returns to idle at its end.
    fn graph() -> BehaviorGraph {
        let events = ["Sit", "Next", "Stand", "Done", "Draw"]
            .map(String::from)
            .to_vec();
        let next = Trigger {
            time: 0.0,
            from_end: true,
            event: 1,
            payload: None,
        };
        let done = Trigger {
            time: 0.0,
            from_end: true,
            event: 3,
            payload: None,
        };
        let draw = Trigger {
            time: 0.5,
            from_end: false,
            event: 4,
            payload: Some("Tankard".into()),
        };
        let mut stand = Transition::new(2, 3, None);
        stand.blend = Some(0.5);
        let gens = vec![
            Generator::StateMachine {
                name: "Root".into(),
                start: 0,
                start_variable: None,
                start_mode: Default::default(),
                sync_variable: None,
                change_event: None,
                states: vec![
                    state(0, 1, vec![Transition::new(0, 1, None)]),
                    state(1, 2, vec![Transition::new(1, 2, None)]),
                    state(2, 3, vec![stand]),
                    state(3, 4, vec![Transition::new(3, 0, None)]),
                ],
                wildcards: vec![],
            },
            clip("Idle", ClipMode::Looping, vec![]),
            clip("Enter", ClipMode::SinglePlay, vec![next, draw]),
            clip("Loop", ClipMode::Looping, vec![]),
            clip("Exit", ClipMode::SinglePlay, vec![done]),
        ];
        // States map to generators 1..=4 via their index + 1.
        let mut g = BehaviorGraph::new("G", Some(0), gens, events);
        if let Generator::StateMachine { states, .. } = &mut g.generators[0] {
            for (i, s) in states.iter_mut().enumerate() {
                s.generator = Some(i + 1);
            }
        }
        g
    }

    fn instance(g: BehaviorGraph) -> Instance {
        let shared = Shared::new(Arc::new(Project {
            graphs: vec![("g".into(), g)],
            character: None,
        }));
        let mut i = Instance::new(shared, 1);
        i.update(0.0, &mut durations);
        i
    }

    #[test]
    fn sequence_leaves_keep_transition_weights_and_are_separate_from_clips() {
        let mut g = graph();
        for index in 1..g.generators.len() {
            let name = g.generators[index].name().to_owned();
            g.generators[index] = Generator::Sequence {
                name: name.clone(),
                sequence: name,
                blend_mode: 255,
                percent: 3.0,
            };
        }
        let mut i = instance(g);
        assert!(i.samples().is_empty());
        assert_eq!(i.sequence_samples()[0].animation.as_ref(), "Idle");
        i.send_event("Sit");
        i.update(0.25, &mut durations);
        assert_eq!(i.sequence_samples()[0].animation.as_ref(), "Enter");
        assert_eq!(i.sequence_samples()[0].time, 0.25);
        i.send_event("Next");
        i.update(0.0, &mut durations);
        i.send_event("Stand");
        i.update(0.25, &mut durations);
        let samples = i.sequence_samples();
        assert_eq!(samples.len(), 2);
        assert!((samples.iter().map(|s| s.weight).sum::<f32>() - 1.0).abs() < 1e-6);
        assert!(samples.iter().all(|s| s.weight > 0.0 && s.weight < 1.0));
    }

    #[test]
    fn sequence_blend_modes_weigh_blender_children_by_bound_percent() {
        let graph = |bound: bool| {
            let sequence = |name: &str, blend_mode| Generator::Sequence {
                name: name.into(),
                sequence: name.into(),
                blend_mode,
                percent: 1.0,
            };
            let mut g = BehaviorGraph::new(
                "Spray",
                Some(0),
                vec![
                    Generator::Blender {
                        name: "Blend".into(),
                        parameter: 1.0,
                        min_cyclic: 0.0,
                        max_cyclic: 1.0,
                        sync_master_child: -1,
                        flags: 0,
                        children: vec![masked_child(1, None, None), masked_child(2, None, None)],
                    },
                    sequence("Long", SEQUENCE_BLEND_PERCENT),
                    sequence("Short", SEQUENCE_BLEND_ONE_MINUS_PERCENT),
                ],
                vec![],
            );
            let variable = g.add_variable("fFlameProjectileLength", VarType::Real, 0.0);
            if bound {
                for gen_id in [1, 2] {
                    g.bindings[gen_id] = vec![Binding {
                        member: "fPercent".into(),
                        variable,
                    }];
                }
            }
            g
        };
        let weights = |i: &Instance| {
            i.sequence_samples()
                .iter()
                .map(|s| (s.animation.to_string(), (s.weight * 100.0).round() / 100.0))
                .collect::<Vec<_>>()
        };
        let mut i = instance(graph(true));
        assert_eq!(weights(&i), [("Short".into(), 1.0)]);
        assert!(i.set_variable("fFlameProjectileLength", 0.25));
        i.update(0.0, &mut durations);
        assert_eq!(weights(&i), [("Long".into(), 0.25), ("Short".into(), 0.75)]);
        assert!(i.set_variable("fFlameProjectileLength", 4.0));
        i.update(0.0, &mut durations);
        assert_eq!(weights(&i), [("Long".into(), 1.0)]);
        // Unbound, the authored percent applies.
        assert_eq!(weights(&instance(graph(false))), [("Long".into(), 1.0)]);
    }

    fn playing(i: &Instance) -> Vec<(String, f32)> {
        i.samples()
            .iter()
            .map(|s| (s.animation.to_string(), (s.weight * 100.0).round() / 100.0))
            .collect()
    }

    /// A graph of one clip in `mode`, 2 s long.
    fn one_clip(mode: ClipMode, user_fraction: f32) -> Instance {
        let mut c = clip("Loop", mode, vec![]);
        if let Generator::Clip {
            user_fraction: f, ..
        } = &mut c
        {
            *f = user_fraction;
        }
        instance(BehaviorGraph::new("G", Some(0), vec![c], vec![]))
    }

    fn property(member: &str, name: &str) -> PropertyBinding {
        PropertyBinding {
            member: member.into(),
            property: name.into(),
        }
    }

    fn property_instance(g: BehaviorGraph, properties: &[(&str, f32)]) -> Instance {
        let character = Character {
            scalar_properties: properties
                .iter()
                .map(|(name, value)| (name.to_ascii_lowercase(), *value))
                .collect(),
            ..Default::default()
        };
        let mut i = Instance::new(
            Shared::new(Arc::new(Project {
                graphs: vec![("g".into(), g)],
                character: Some(character),
            })),
            1,
        );
        i.update(0.0, &mut durations);
        i
    }

    fn timer_property_graph() -> BehaviorGraph {
        let mut g = BehaviorGraph::new(
            "Timer",
            Some(0),
            vec![
                Generator::StateMachine {
                    name: "Timer activation".into(),
                    start: 0,
                    start_variable: None,
                    start_mode: StartMode::Default,
                    sync_variable: None,
                    change_event: None,
                    states: vec![
                        state(0, 1, vec![Transition::new(1, 1, None)]),
                        state(1, 2, vec![Transition::new(0, 0, None)]),
                    ],
                    wildcards: vec![],
                },
                Generator::Wrap {
                    name: "Timer wrapper".into(),
                    class: "hkbModifierGenerator".into(),
                    child: None,
                    modifier: Some(0),
                },
                Generator::Other("Inactive".into()),
            ],
            vec!["On".into(), "Off".into(), "Alarm".into()],
        );
        g.modifiers = vec![
            Modifier::EventDriven {
                child: Some(1),
                activate: 0,
                deactivate: 1,
                active_by_default: true,
            },
            Modifier::Timer {
                seconds: 1.0,
                alarm: EventProperty {
                    event: 2,
                    payload: Some("timer payload".into()),
                },
            },
        ];
        g.modifier_bindings = vec![vec![], vec![]];
        g.modifier_property_bindings = vec![vec![], vec![property("alarmTimeSeconds", "DELAY")]];
        g
    }

    #[test]
    fn timer_properties_are_per_character_and_keep_event_payloads() {
        for delay in [0.5, 2.0] {
            let mut i = property_instance(timer_property_graph(), &[("delay", delay)]);
            assert_eq!(i.variable("Delay"), None);
            assert!(!i.set_variable("Delay", 0.0));
            i.update(delay - 0.25, &mut durations);
            assert!(i.take_raised().is_empty());
            i.update(0.25, &mut durations);
            assert_eq!(
                i.take_raised(),
                vec![Raised {
                    event: "Alarm".into(),
                    payload: Some("timer payload".into()),
                    taken: false,
                }]
            );
            i.update(5.0, &mut durations);
            assert!(i.take_raised().is_empty());
            // A fresh activation rearms the timer and resets elapsed time.
            i.handle_event("Off", &mut durations);
            i.update(5.0, &mut durations);
            assert!(i.take_raised().is_empty());
            i.handle_event("On", &mut durations);
            i.update(delay - 0.25, &mut durations);
            assert!(i.take_raised().is_empty());
            i.update(0.25, &mut durations);
            assert_eq!(i.take_raised().len(), 1);
        }
    }

    #[test]
    fn timer_variables_override_properties_and_adjust_active_deadlines() {
        let mut g = timer_property_graph();
        let delay = g.add_variable("Deadline", VarType::Real, 3.0);
        let enable = g.add_variable("Enabled", VarType::Bool, 1.0);
        g.modifier_bindings[1] = vec![
            Binding {
                member: "alarmTimeSeconds".into(),
                variable: delay,
            },
            Binding {
                member: "enable".into(),
                variable: enable,
            },
        ];
        let mut i = property_instance(g, &[("delay", 0.25)]);
        i.update(0.5, &mut durations);
        assert!(i.take_raised().is_empty());
        i.set_variable("Enabled", 0.0);
        i.update(10.0, &mut durations);
        assert!(i.take_raised().is_empty());
        i.set_variable("Enabled", 1.0);
        i.set_variable("Deadline", 2.0);
        i.update(0.5, &mut durations);
        assert!(i.take_raised().is_empty());
        // Lowering the deadline past already elapsed time fires on the next
        // comparison, without waiting for another full duration.
        i.set_variable("Deadline", 0.75);
        i.update(0.0, &mut durations);
        assert_eq!(i.take_raised().len(), 1);
        i.set_variable("Deadline", 0.0);
        i.update(1.0, &mut durations);
        assert!(i.take_raised().is_empty());
        assert_eq!(i.variable("Deadline"), Some(0.0));
    }

    #[test]
    fn unavailable_or_nonfinite_timer_inputs_keep_authored_deadlines() {
        let mut cases = vec![
            instance(timer_property_graph()),
            property_instance(timer_property_graph(), &[]),
            property_instance(timer_property_graph(), &[("delay", f32::NAN)]),
            property_instance(timer_property_graph(), &[("delay", f32::INFINITY)]),
            property_instance(timer_property_graph(), &[("delay", f32::NEG_INFINITY)]),
        ];
        let mut invalid_variable = timer_property_graph();
        let delay = invalid_variable.add_variable("Deadline", VarType::Real, f32::NAN);
        invalid_variable.modifier_bindings[1].push(Binding {
            member: "alarmTimeSeconds".into(),
            variable: delay,
        });
        // An invalid variable retains authored seconds rather than falling
        // through to the duplicate, otherwise valid property.
        cases.push(property_instance(invalid_variable, &[("delay", 0.25)]));
        for mut i in cases {
            i.update(0.5, &mut durations);
            assert!(i.take_raised().is_empty());
            i.update(0.5, &mut durations);
            assert_eq!(i.take_raised().len(), 1);
        }
    }

    #[test]
    fn nonpositive_timer_properties_fire_once_at_the_first_update() {
        for delay in [0.0, -1.0] {
            let mut i = property_instance(timer_property_graph(), &[("delay", delay)]);
            assert_eq!(i.take_raised().len(), 1);
            i.update(1.0, &mut durations);
            assert!(i.take_raised().is_empty());
        }
    }

    fn mode_property_graph() -> BehaviorGraph {
        let mut c = clip(
            "Loop",
            ClipMode::SinglePlay,
            vec![Trigger {
                time: 0.0,
                from_end: true,
                event: 0,
                payload: Some("end".into()),
            }],
        );
        if let Generator::Clip { user_fraction, .. } = &mut c {
            *user_fraction = 0.25;
        }
        let mut g = BehaviorGraph::new("Modes", Some(0), vec![c], vec!["End".into()]);
        g.property_bindings[0] = vec![property("mode", "PLAYBACK")];
        g
    }

    #[test]
    fn clip_mode_properties_drive_samples_wrapping_and_end_triggers() {
        for (mode, expected_time, wrapped, end_event) in [
            (0.0, 2.0, false, true),
            (1.0, 0.5, true, true),
            (2.0, 0.5, false, false),
            (3.0, 1.5, true, true),
        ] {
            let mut i = property_instance(mode_property_graph(), &[("playback", mode)]);
            assert_eq!(time(&i), if mode == 2.0 { 0.5 } else { 0.0 });
            i.update(2.5, &mut durations);
            let samples = i.samples();
            assert_eq!(samples[0].time, expected_time, "mode {mode}");
            assert_eq!(samples[0].wrapped, wrapped, "mode {mode}");
            assert_eq!(i.take_raised().len(), usize::from(end_event), "mode {mode}");
            assert!(!i.set_variable("Playback", 0.0));
        }
    }

    #[test]
    fn clip_mode_properties_keep_authored_fallback_for_missing_or_invalid_inputs() {
        let mut absent = instance(mode_property_graph());
        absent.update(2.5, &mut durations);
        assert_eq!(time(&absent), 2.0);
        // A pointer property with the same name cannot be used as an enum.
        let mut non_scalar = Instance::new(
            Shared::new(Arc::new(Project {
                graphs: vec![("g".into(), mode_property_graph())],
                character: Some(Character {
                    bone_weights: [("playback".into(), vec![1.0])].into(),
                    ..Default::default()
                }),
            })),
            1,
        );
        non_scalar.update(2.5, &mut durations);
        assert_eq!(time(&non_scalar), 2.0);
        for properties in [vec![], vec![("unrelated", 1.0)]] {
            let mut i = property_instance(mode_property_graph(), &properties);
            i.update(2.5, &mut durations);
            assert_eq!(time(&i), 2.0);
            assert!(!i.samples()[0].wrapped);
        }
        for mode in [
            -1.0,
            0.5,
            4.0,
            256.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            let mut i = property_instance(mode_property_graph(), &[("playback", mode)]);
            i.update(2.5, &mut durations);
            assert_eq!(time(&i), 2.0, "invalid mode {mode}");
            assert!(!i.samples()[0].wrapped);
        }
    }

    #[test]
    fn clip_mode_variables_take_precedence_and_resample_on_activation() {
        let bound = mode_property_graph();
        let mut g = BehaviorGraph::new(
            "Modes",
            Some(0),
            vec![
                Generator::StateMachine {
                    name: "Root".into(),
                    start: 0,
                    start_variable: None,
                    start_mode: Default::default(),
                    sync_variable: None,
                    change_event: None,
                    states: vec![
                        state(0, 1, vec![Transition::new(0, 1, None)]),
                        state(1, 2, vec![Transition::new(1, 0, None)]),
                    ],
                    wildcards: vec![],
                },
                clip("Loop", ClipMode::SinglePlay, vec![]),
                clip("Idle", ClipMode::Looping, vec![]),
            ],
            vec!["Switch".into(), "Back".into()],
        );
        g.property_bindings[1] = bound.property_bindings[0].clone();
        let variable = g.add_variable("Mode", VarType::Int, 0.0);
        g.bindings[1] = vec![Binding {
            member: "mode".into(),
            variable,
        }];
        let mut i = property_instance(g, &[("playback", 2.0)]);
        i.update(2.5, &mut durations);
        assert_eq!(time(&i), 2.0); // The variable overrides the user-controlled property.
        assert!(i.set_variable("Mode", 1.0));
        i.update(1.0, &mut durations);
        assert_eq!(time(&i), 2.0); // The active clip retains its mode.
        i.handle_event("Switch", &mut durations);
        i.handle_event("Back", &mut durations);
        i.update(2.5, &mut durations);
        assert_eq!(time(&i), 0.5); // Reactivation resolves the looping variable.

        assert!(i.set_variable("Mode", f32::NAN));
        i.handle_event("Switch", &mut durations);
        i.handle_event("Back", &mut durations);
        i.update(2.5, &mut durations);
        assert_eq!(time(&i), 2.0); // An invalid variable keeps authored mode, not the property.
    }

    #[test]
    fn clip_mode_properties_supply_synchronized_looping_state() {
        for mode in [0.0, 1.0] {
            let mut blend = masked_blend(
                "Sync",
                vec![masked_child(1, None, None), masked_child(2, None, None)],
            );
            if let Generator::Blender { flags, .. } = &mut blend {
                *flags = BLEND_SYNC;
            }
            let mut g = BehaviorGraph::new(
                "ModeSync",
                Some(0),
                vec![
                    blend,
                    clip("Enter", ClipMode::SinglePlay, vec![]),
                    clip("Loop", ClipMode::SinglePlay, vec![]),
                ],
                vec![],
            );
            g.property_bindings[1] = vec![property("mode", "Playback")];
            let mut i = property_instance(g, &[("playback", mode)]);
            i.update(2.0, &mut durations);
            let samples = i.samples();
            let phase = if mode == 0.0 { 1.0 } else { 1.0 / 3.0 };
            assert!((samples[0].time - phase).abs() < 1e-6);
            assert!((samples[1].time - phase * 2.0).abs() < 1e-6);
            assert!(samples.iter().all(|s| s.wrapped == (mode == 1.0)));
        }
    }

    #[test]
    fn clip_crop_properties_drive_forward_reverse_samples_and_end_triggers() {
        for (start, end, speed, initial, halfway, final_time) in [
            (0.5, 0.25, 1.0, 0.5, 1.0, 1.75),
            (0.25, 0.5, -1.0, 1.5, 1.0, 0.25),
        ] {
            let mut g = cropped_property_graph(ClipMode::SinglePlay);
            g.events = vec!["End".into()];
            if let Generator::Clip { triggers, .. } = &mut g.generators[0] {
                triggers.push(Trigger {
                    time: if speed < 0.0 { 0.0 } else { 1.25 },
                    from_end: false,
                    event: 0,
                    payload: None,
                });
            }
            let mut i = property_instance(
                g,
                &[("cropstart", start), ("cropend", end), ("speed", speed)],
            );
            assert_eq!(time(&i), initial);
            assert!(i.take_raised().is_empty());
            i.update(0.5, &mut durations);
            assert_eq!(time(&i), halfway);
            assert_eq!(i.samples()[0].prev_time, initial);
            assert!(i.take_raised().is_empty());
            i.update(1.0, &mut durations);
            assert_eq!(time(&i), final_time);
            assert_eq!(i.take_raised()[0].event, "End");
            assert!(!i.set_variable("CropStart", 0.0));
            assert_eq!(i.variable("CropStart"), None);
            assert_eq!(
                i.shared
                    .project
                    .character
                    .as_ref()
                    .unwrap()
                    .scalar_properties["cropstart"],
                start
            );
        }
    }

    fn cropped_property_graph(mode: ClipMode) -> BehaviorGraph {
        let mut c = clip("Loop", mode, vec![]);
        if let Generator::Clip {
            crop_start,
            crop_end,
            user_fraction,
            ..
        } = &mut c
        {
            *crop_start = 0.25;
            *crop_end = 0.25;
            *user_fraction = 0.5;
        }
        let mut g = BehaviorGraph::new("Cropped", Some(0), vec![c], vec![]);
        g.property_bindings[0] = vec![
            property("cropStartAmountLocalTime", "CROPSTART"),
            property("cropEndAmountLocalTime", "CropEnd"),
            property("playbackSpeed", "Speed"),
        ];
        g
    }

    #[test]
    fn clip_crop_properties_keep_authored_fallback_and_existing_length_policy() {
        for mut i in [
            instance(cropped_property_graph(ClipMode::UserControlled)),
            property_instance(cropped_property_graph(ClipMode::UserControlled), &[]),
        ] {
            assert_eq!(time(&i), 1.0); // Authored .25 offset + half of 1.5 s.
            i.update(1.0, &mut durations);
            assert_eq!(time(&i), 1.0);
        }
        let i = property_instance(
            cropped_property_graph(ClipMode::UserControlled),
            &[("cropstart", 0.5), ("cropend", 0.25)],
        );
        assert_eq!(i.samples()[0].time, 1.125);
        let i = property_instance(
            cropped_property_graph(ClipMode::UserControlled),
            &[("cropstart", 1.5), ("cropend", 1.0)],
        );
        assert_eq!(time(&i), 1.5); // Overcropped clips retain a zero usable length.

        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -f32::MAX] {
            let mut i = property_instance(
                cropped_property_graph(ClipMode::SinglePlay),
                &[("cropstart", invalid), ("cropend", invalid)],
            );
            assert_eq!(time(&i), 0.25);
            i.update(0.5, &mut durations);
            assert_eq!(time(&i), 0.75);
        }
        let mut i = property_instance(
            cropped_property_graph(ClipMode::SinglePlay),
            &[("cropstart", -0.25), ("cropend", 0.0)],
        );
        assert_eq!(time(&i), -0.25); // Finite negative crops keep the authored policy.
        i.update(0.5, &mut durations);
        assert_eq!(time(&i), 0.25);
    }

    #[test]
    fn clip_crop_variables_take_precedence_and_resample_on_activation() {
        let cropped = cropped_property_graph(ClipMode::SinglePlay);
        let mut g = BehaviorGraph::new(
            "Cropped",
            Some(0),
            vec![
                Generator::StateMachine {
                    name: "Root".into(),
                    start: 0,
                    start_variable: None,
                    start_mode: Default::default(),
                    sync_variable: None,
                    change_event: None,
                    states: vec![
                        state(0, 1, vec![Transition::new(0, 1, None)]),
                        state(1, 2, vec![Transition::new(1, 0, None)]),
                    ],
                    wildcards: vec![],
                },
                cropped.generators[0].clone(),
                clip("Idle", ClipMode::Looping, vec![]),
            ],
            vec!["Switch".into(), "Back".into()],
        );
        g.property_bindings[1] = cropped.property_bindings[0].clone();
        let start = g.add_variable("Start", VarType::Real, 0.25);
        let end = g.add_variable("End", VarType::Real, 0.25);
        g.bindings[1] = vec![
            Binding {
                member: "cropStartAmountLocalTime".into(),
                variable: start,
            },
            Binding {
                member: "cropEndAmountLocalTime".into(),
                variable: end,
            },
        ];
        let mut i = property_instance(g, &[("cropstart", 0.5), ("cropend", 0.5)]);
        assert_eq!(time(&i), 0.25);
        assert!(i.set_variable("Start", 0.75));
        assert!(i.set_variable("End", 0.75));
        i.update(0.5, &mut durations);
        assert_eq!(time(&i), 0.75); // Active clips keep the activation's crop pair.
        i.handle_event("Switch", &mut durations);
        i.handle_event("Back", &mut durations);
        assert_eq!(time(&i), 0.75);
        i.update(1.0, &mut durations);
        assert_eq!(time(&i), 1.25); // The new activation has only .5 s to play.
    }

    #[test]
    fn clip_crop_properties_supply_synchronized_cycle_lengths() {
        for (start, end, expected_first, expected_second) in
            [(0.5, 0.5, 0.25, 0.75), (0.25, 0.25, 0.2, 0.55)]
        {
            let cropped = cropped_property_graph(ClipMode::Looping);
            let mut blend = masked_blend(
                "Sync",
                vec![masked_child(1, None, None), masked_child(2, None, None)],
            );
            if let Generator::Blender { flags, .. } = &mut blend {
                *flags = BLEND_SYNC;
            }
            let mut g = BehaviorGraph::new(
                "CroppedSync",
                Some(0),
                vec![
                    blend,
                    clip("Enter", ClipMode::Looping, vec![]),
                    cropped.generators[0].clone(),
                ],
                vec![],
            );
            g.property_bindings[2] = cropped.property_bindings[0].clone();
            let mut i = property_instance(g, &[("cropstart", start), ("cropend", end)]);
            i.update(0.25, &mut durations);
            let samples = i.samples();
            assert!((samples[0].time - expected_first).abs() < 1e-6);
            assert!((samples[1].time - expected_second).abs() < 1e-6);
        }
    }

    #[test]
    fn scalar_generator_properties_drive_clip_start_speed_and_user_time() {
        let mut g = BehaviorGraph::new(
            "G",
            Some(0),
            vec![clip("Loop", ClipMode::SinglePlay, vec![])],
            vec![],
        );
        g.property_bindings[0] = vec![
            property("startTime", "START"),
            property("playbackSpeed", "Speed"),
        ];
        let mut i = property_instance(g, &[("start", 0.25), ("speed", -2.0)]);
        assert_eq!(time(&i), 1.75); // Reverse starts at end minus startTime.
        i.update(0.25, &mut durations);
        assert_eq!(time(&i), 1.25);
        assert_eq!(i.samples()[0].prev_time, 1.75);
        assert!(!i.set_variable("Speed", 7.0));
        i.update(0.25, &mut durations);
        assert_eq!(time(&i), 0.75);

        let mut g = BehaviorGraph::new(
            "G",
            Some(0),
            vec![clip("Loop", ClipMode::UserControlled, vec![])],
            vec![],
        );
        g.property_bindings[0] = vec![property("userControlledTimeFraction", "Fraction")];
        let mut i = property_instance(g, &[("fraction", 0.75)]);
        assert_eq!(time(&i), 1.5);
        i.update(3.0, &mut durations);
        assert_eq!(time(&i), 1.5);
    }

    #[test]
    fn clip_enforced_duration_completes_the_cropped_clip_and_keeps_reverse_start_time() {
        let mut g = BehaviorGraph::new(
            "Enforced",
            Some(0),
            vec![clip("Old", ClipMode::SinglePlay, vec![])],
            vec![],
        );
        let Generator::Clip {
            enforced_duration, ..
        } = &mut g.generators[0]
        else {
            unreachable!()
        };
        *enforced_duration = 0.5;
        let mut i = instance(g);
        i.update(0.5, &mut durations);
        assert_eq!(time(&i), 1.0);

        let mut g = BehaviorGraph::new(
            "CroppedReverseEnforced",
            Some(0),
            vec![clip("Old", ClipMode::SinglePlay, vec![])],
            vec![],
        );
        let Generator::Clip {
            speed,
            enforced_duration,
            crop_start,
            crop_end,
            start_time,
            ..
        } = &mut g.generators[0]
        else {
            unreachable!()
        };
        *speed = -5.0;
        *enforced_duration = 0.35;
        *crop_start = 0.2;
        *crop_end = 0.1;
        *start_time = 0.1;
        let mut i = instance(g);
        i.update(0.1, &mut durations);
        // Cropped length 0.7 / enforced time 0.35 = rate 2. Reverse sample
        // time is offset + length - (startTime + elapsed local time).
        assert!((time(&i) - 0.6).abs() < 1e-6);
        assert!((i.samples()[0].prev_time - 0.8).abs() < 1e-6);
    }

    #[test]
    fn clip_enforced_duration_bindings_use_precedence_and_finite_authored_fallbacks() {
        let mut g = BehaviorGraph::new(
            "EnforcedBindings",
            Some(0),
            vec![clip("Old", ClipMode::SinglePlay, vec![])],
            vec![],
        );
        let Generator::Clip {
            enforced_duration, ..
        } = &mut g.generators[0]
        else {
            unreachable!()
        };
        *enforced_duration = 0.75;
        g.property_bindings[0] = vec![property("enforcedDuration", "Duration")];
        let variable = g.add_variable("DurationInput", VarType::Real, 0.25);
        g.bindings[0] = vec![Binding {
            member: "enforcedDuration".into(),
            variable,
        }];
        let mut i = property_instance(g, &[("duration", 0.5)]);
        i.update(0.125, &mut durations);
        assert!((time(&i) - 0.5).abs() < 1e-6); // Variable wins over property.
        assert!(i.set_variable("DurationInput", f32::NAN));
        i.update(0.125, &mut durations);
        assert!(
            (i.samples()[0].time - (2.0 / 3.0)).abs() < 1e-6,
            "time after invalid variable: {}",
            i.samples()[0].time
        ); // Invalid variable uses authored .75.

        let mut property_graph = BehaviorGraph::new(
            "EnforcedProperty",
            Some(0),
            vec![clip("Old", ClipMode::SinglePlay, vec![])],
            vec![],
        );
        property_graph.property_bindings[0] = vec![property("enforcedDuration", "Duration")];
        let mut property = property_instance(property_graph, &[("duration", 0.25)]);
        property.update(0.125, &mut durations);
        assert_eq!(time(&property), 0.5);

        let mut invalid_authored = BehaviorGraph::new(
            "InvalidEnforced",
            Some(0),
            vec![clip("Old", ClipMode::SinglePlay, vec![])],
            vec![],
        );
        let Generator::Clip {
            enforced_duration, ..
        } = &mut invalid_authored.generators[0]
        else {
            unreachable!()
        };
        *enforced_duration = f32::NAN;
        let mut fallback = instance(invalid_authored);
        fallback.update(0.25, &mut durations);
        assert_eq!(time(&fallback), 0.25); // Nonfinite authored duration disables override.
    }

    #[test]
    fn clip_enforced_duration_is_shared_by_synchronized_cycle_timing() {
        let mut blend = masked_blend(
            "Sync",
            vec![masked_child(1, None, None), masked_child(2, None, None)],
        );
        if let Generator::Blender { flags, .. } = &mut blend {
            *flags = BLEND_SYNC;
        }
        let mut enforced = clip("Old", ClipMode::Looping, vec![]);
        let Generator::Clip {
            enforced_duration, ..
        } = &mut enforced
        else {
            unreachable!()
        };
        *enforced_duration = 2.0;
        let g = BehaviorGraph::new(
            "EnforcedSync",
            Some(0),
            vec![blend, enforced, clip("Enter", ClipMode::Looping, vec![])],
            vec![],
        );
        let mut i = instance(g);
        i.update(0.75, &mut durations);
        let samples = i.samples();
        assert!((samples[0].time - 0.5).abs() < 1e-6);
        assert!((samples[1].time - 0.5).abs() < 1e-6);
    }

    #[test]
    fn clip_enforced_duration_keeps_user_controlled_and_ping_pong_timing() {
        for mode in [ClipMode::UserControlled, ClipMode::PingPong] {
            let mut g = BehaviorGraph::new(
                "UnsupportedEnforcedMode",
                Some(0),
                vec![clip("Loop", mode, vec![])],
                vec![],
            );
            let Generator::Clip {
                enforced_duration, ..
            } = &mut g.generators[0]
            else {
                unreachable!()
            };
            *enforced_duration = 0.25;
            let mut i = instance(g);
            i.update(0.25, &mut durations);
            let expected = if mode == ClipMode::UserControlled {
                0.0
            } else {
                0.25
            };
            assert!((time(&i) - expected).abs() < 1e-6);
        }
    }

    #[test]
    fn enforced_duration_rate_is_shared_with_transition_end_modes() {
        let mut graph = end_mode_graph(TransitionEndMode::UntilFromEnd);
        let Generator::Clip {
            enforced_duration, ..
        } = &mut graph.generators[1]
        else {
            unreachable!()
        };
        *enforced_duration = 0.5;
        let mut i = instance(graph);
        i.update(0.1, &mut durations);
        assert!(i.handle_event("Switch", &mut durations));
        // Effective speed 2 means 0.8 clip-local seconds remain / 2 = 0.4 s.
        assert_eq!(active_blend_length(&i), Some(0.4));
    }

    #[test]
    fn scalar_generator_properties_select_children_with_live_variable_precedence() {
        let mut g = BehaviorGraph::new(
            "G",
            Some(0),
            vec![
                Generator::Selector {
                    name: "Select".into(),
                    children: vec![1, 2],
                    index: 0,
                },
                clip("First", ClipMode::Looping, vec![]),
                clip("Second", ClipMode::Looping, vec![]),
            ],
            vec![],
        );
        g.property_bindings[0] = vec![property("selectedGeneratorIndex", "Choice")];
        let mut i = property_instance(g, &[("choice", 1.0)]);
        assert_eq!(playing(&i), [("Second".into(), 1.0)]);
        i.update(0.25, &mut durations);
        assert_eq!(playing(&i), [("Second".into(), 1.0)]);
        let mut g = BehaviorGraph::new(
            "G",
            Some(0),
            vec![
                Generator::Selector {
                    name: "Select".into(),
                    children: vec![1, 2],
                    index: 1,
                },
                clip("First", ClipMode::Looping, vec![]),
                clip("Second", ClipMode::Looping, vec![]),
            ],
            vec![],
        );
        g.property_bindings[0] = vec![property("selectedGeneratorIndex", "Choice")];
        let choice = g.add_variable("Choice", VarType::Int, 0.0);
        g.bindings[0] = vec![Binding {
            member: "selectedGeneratorIndex".into(),
            variable: choice,
        }];
        let mut i = property_instance(g, &[("choice", 1.0)]);
        assert_eq!(playing(&i), [("First".into(), 1.0)]);
        assert!(i.set_variable("Choice", 1.0));
        i.update(0.0, &mut durations);
        assert_eq!(playing(&i), [("Second".into(), 1.0)]);
        assert!(i.set_variable("Choice", 0.0));
        i.update(0.0, &mut durations);
        assert_eq!(playing(&i), [("First".into(), 1.0)]);
    }

    #[test]
    fn scalar_generator_properties_supply_start_states_but_never_receive_outputs() {
        let mut g = graph();
        g.property_bindings[0] = vec![
            property("startStateId", "Start"),
            property("currentStateId", "Output"),
        ];
        let mut i = property_instance(g, &[("start", 2.0), ("output", -7.0)]);
        assert_eq!(i.active_states(), ["s2"]);
        assert!(i.handle_event("Stand", &mut durations));
        i.update(0.6, &mut durations);
        assert_eq!(i.active_states(), ["s0"]);
        assert_eq!(
            i.shared
                .project
                .character
                .as_ref()
                .unwrap()
                .scalar_properties["output"],
            -7.0
        );
        assert_eq!(i.variable("Output"), None);
    }

    fn start_property_graph() -> BehaviorGraph {
        let mut g = BehaviorGraph::new(
            "Starts",
            Some(0),
            vec![
                Generator::StateMachine {
                    name: "Root".into(),
                    start: 10,
                    start_variable: None,
                    start_mode: StartMode::Default,
                    sync_variable: Some(0),
                    change_event: None,
                    states: vec![
                        state(10, 1, vec![Transition::new(0, 20, None)]),
                        state(20, 2, vec![Transition::new(0, 30, None)]),
                        state(30, 3, vec![Transition::new(0, 10, None)]),
                    ],
                    wildcards: vec![],
                },
                clip("Ten", ClipMode::Looping, vec![]),
                clip("Twenty", ClipMode::Looping, vec![]),
                clip("Thirty", ClipMode::Looping, vec![]),
            ],
            vec!["Cycle".into()],
        );
        g.add_variable("KeepA", VarType::Int, 20.0);
        g.add_variable("KeepB", VarType::Int, 30.0);
        g.property_bindings[0] = vec![
            property("startStateMode", "MODE"),
            property("syncVariableIndex", "Index"),
        ];
        g
    }

    #[test]
    fn state_start_properties_select_per_character_modes_and_sync_variables() {
        for (mode, index, expected) in [(0.0, 1.0, "s10"), (1.0, 0.0, "s20"), (1.0, 1.0, "s30")] {
            let mut i =
                property_instance(start_property_graph(), &[("mode", mode), ("index", index)]);
            assert_eq!(i.active_states(), [expected]);
            assert!(!i.set_variable("Mode", 0.0));
            assert!(!i.set_variable("Index", 0.0));
            assert!(i.handle_event("Cycle", &mut durations));
            assert_eq!(
                i.shared
                    .project
                    .character
                    .as_ref()
                    .unwrap()
                    .scalar_properties["mode"],
                mode
            );
            assert_eq!(
                i.shared
                    .project
                    .character
                    .as_ref()
                    .unwrap()
                    .scalar_properties["index"],
                index
            );
            assert_eq!(
                i.variable("KeepA"),
                Some(if mode == 1.0 && index == 0.0 {
                    30.0
                } else {
                    20.0
                })
            );
            assert_eq!(
                i.variable("KeepB"),
                Some(if mode == 1.0 && index == 1.0 {
                    10.0
                } else {
                    30.0
                })
            );
        }
        // A bound random mode follows the existing seeded random algorithm.
        let mut authored = start_property_graph();
        if let Generator::StateMachine { start_mode, .. } = &mut authored.generators[0] {
            *start_mode = StartMode::Random;
        }
        let random = property_instance(start_property_graph(), &[("mode", 2.0)]);
        let authored = instance(authored);
        let mut random = Instance::new(random.shared.clone(), 17);
        let mut authored = Instance::new(authored.shared.clone(), 17);
        random.update(0.0, &mut durations);
        authored.update(0.0, &mut durations);
        assert_eq!(random.active_states(), authored.active_states());
        assert_eq!(random.active_states(), ["s30"]); // Differs from default and sync starts.
    }

    #[test]
    fn state_start_properties_preserve_authored_fallbacks_for_unsupported_values() {
        let synced = || {
            let mut g = start_property_graph();
            if let Generator::StateMachine { start_mode, .. } = &mut g.generators[0] {
                *start_mode = StartMode::Sync(0);
            }
            g
        };
        for invalid in [
            -2.0,
            0.5,
            3.0,
            999.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            assert_eq!(
                property_instance(synced(), &[("mode", invalid)]).active_states(),
                ["s20"]
            );
        }
        for invalid in [
            -2.0,
            0.5,
            2.0,
            999.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            assert_eq!(
                property_instance(synced(), &[("index", invalid)]).active_states(),
                ["s20"]
            );
        }
        for mut i in [instance(synced()), property_instance(synced(), &[])] {
            assert_eq!(i.active_states(), ["s20"]);
            assert!(i.handle_event("Cycle", &mut durations));
            assert_eq!(i.variable("KeepA"), Some(30.0));
        }
        let mut non_scalar = property_instance(synced(), &[]);
        Arc::get_mut(&mut Arc::get_mut(&mut non_scalar.shared).unwrap().project)
            .unwrap()
            .character
            .as_mut()
            .unwrap()
            .bone_weights
            .extend([("mode".into(), vec![0.0]), ("index".into(), vec![1.0])]);
        // Re-activate after installing only array properties.
        non_scalar.root = None;
        non_scalar.update(0.0, &mut durations);
        assert_eq!(non_scalar.active_states(), ["s20"]);

        let mut disabled = property_instance(synced(), &[("index", -1.0)]);
        assert_eq!(disabled.active_states(), ["s10"]);
        assert!(disabled.handle_event("Cycle", &mut durations));
        assert!(disabled.handle_event("Cycle", &mut durations));
        assert_eq!(disabled.variable("KeepA"), Some(20.0));
        let mut default = property_instance(synced(), &[("mode", 0.0)]);
        assert_eq!(default.active_states(), ["s10"]);
        assert!(default.handle_event("Cycle", &mut durations));
        assert!(default.handle_event("Cycle", &mut durations));
        assert_eq!(default.variable("KeepA"), Some(20.0));
        // A sync-mode binding cannot fabricate an absent authored index.
        let mut no_index = start_property_graph();
        if let Generator::StateMachine { sync_variable, .. } = &mut no_index.generators[0] {
            *sync_variable = None;
        }
        assert_eq!(
            property_instance(no_index, &[("mode", 1.0)]).active_states(),
            ["s10"]
        );
    }

    #[test]
    fn state_start_bindings_map_referenced_graph_local_sync_indices() {
        let mut root = BehaviorGraph::new(
            "Root",
            Some(0),
            vec![Generator::Reference {
                name: "Ref".into(),
                behavior: "g".into(),
            }],
            vec![],
        );
        root.add_variable("Unrelated", VarType::Int, 999.0);
        let mut g = start_property_graph();
        let mode = g.add_variable("ModeInput", VarType::Int, 1.0);
        let index = g.add_variable("IndexInput", VarType::Int, 1.0);
        g.bindings[0] = vec![
            Binding {
                member: "startStateMode".into(),
                variable: mode,
            },
            Binding {
                member: "syncVariableIndex".into(),
                variable: index,
            },
        ];
        let shared = Shared::new(Arc::new(Project {
            graphs: vec![("root".into(), root), ("g".into(), g)],
            character: Some(Character {
                scalar_properties: [("mode".into(), 0.0), ("index".into(), 0.0)].into(),
                ..Default::default()
            }),
        }));
        let mut i = Instance::new(shared, 1);
        i.update(0.0, &mut durations);
        assert_eq!(i.active_states(), ["s30"]);
        assert!(i.handle_event("Cycle", &mut durations));
        assert_eq!(i.variable("KeepB"), Some(10.0));
        assert_eq!(i.variable("KeepA"), Some(20.0));
        assert_eq!(i.variable("Unrelated"), Some(999.0));
    }

    #[test]
    fn state_start_variables_keep_precedence_and_resample_only_on_activation() {
        let mut g = start_property_graph();
        let mode = g.add_variable("ModeInput", VarType::Int, 1.0);
        let index = g.add_variable("IndexInput", VarType::Int, 0.0);
        let selected = g.add_variable("Selected", VarType::Int, 0.0);
        g.bindings[0] = vec![
            Binding {
                member: "startStateMode".into(),
                variable: mode,
            },
            Binding {
                member: "syncVariableIndex".into(),
                variable: index,
            },
        ];
        g.generators.push(Generator::Selector {
            name: "Select".into(),
            children: vec![0, 1],
            index: 0,
        });
        g.bindings.push(vec![Binding {
            member: "selectedGeneratorIndex".into(),
            variable: selected,
        }]);
        g.property_bindings.push(vec![]);
        g.root = Some(4);
        let mut i = property_instance(g, &[("mode", 0.0), ("index", 1.0)]);
        assert_eq!(i.active_states(), ["s20"]);
        i.set_variable("ModeInput", 0.0);
        i.set_variable("IndexInput", 1.0);
        i.set_variable("KeepB", 10.0);
        i.update(0.0, &mut durations);
        assert_eq!(i.active_states(), ["s20"]);
        assert!(i.handle_event("Cycle", &mut durations));
        assert_eq!(i.variable("KeepA"), Some(30.0)); // Frozen output slot.
        assert_eq!(i.variable("KeepB"), Some(10.0));
        let reactivate = |i: &mut Instance| {
            i.set_variable("Selected", 1.0);
            i.update(0.0, &mut durations);
            i.set_variable("Selected", 0.0);
            i.update(0.0, &mut durations);
        };
        reactivate(&mut i);
        assert_eq!(i.active_states(), ["s10"]); // Bound default mode now applies.
        i.set_variable("ModeInput", 1.0);
        assert!(i.handle_event("Cycle", &mut durations));
        assert_eq!(i.variable("KeepB"), Some(10.0)); // Default activation has no sync output.
        i.set_variable("KeepB", 30.0);
        reactivate(&mut i);
        assert_eq!(i.active_states(), ["s30"]);
        assert!(i.handle_event("Cycle", &mut durations));
        assert_eq!(i.variable("KeepB"), Some(10.0));
        assert_eq!(i.variable("KeepA"), Some(30.0));
        // Invalid variables retain authored inputs and cannot fall through to
        // duplicate valid properties.
        i.set_variable("ModeInput", 3.0);
        i.set_variable("IndexInput", f32::NAN);
        reactivate(&mut i);
        assert_eq!(i.active_states(), ["s10"]);
    }

    #[test]
    fn state_start_property_changes_wait_for_reactivation_and_preserve_start_id_precedence() {
        let mut g = start_property_graph();
        g.property_bindings[0].push(property("startStateId", "Start"));
        let mut i = property_instance(g, &[("mode", 1.0), ("index", 0.0), ("start", 30.0)]);
        assert_eq!(i.active_states(), ["s30"]); // Explicit start ID still takes precedence.
        let props = &mut Arc::get_mut(&mut Arc::get_mut(&mut i.shared).unwrap().project)
            .unwrap()
            .character
            .as_mut()
            .unwrap()
            .scalar_properties;
        props.insert("mode".into(), 0.0);
        props.insert("index".into(), 1.0);
        props.remove("start");
        i.update(0.0, &mut durations);
        assert_eq!(i.active_states(), ["s30"]);
        assert!(i.handle_event("Cycle", &mut durations));
        assert_eq!(i.variable("KeepA"), Some(10.0));
        assert_eq!(i.variable("KeepB"), Some(30.0));
        i.root = None;
        i.update(0.0, &mut durations);
        assert_eq!(i.active_states(), ["s10"]);
    }

    fn duration_property_graph() -> BehaviorGraph {
        let mut transition = Transition::new(0, 1, None);
        transition.blend = Some(0.75);
        transition.blend_property = Some("DURATION".into());
        BehaviorGraph::new(
            "G",
            Some(0),
            vec![
                Generator::StateMachine {
                    name: "Root".into(),
                    start: 0,
                    start_variable: None,
                    start_mode: Default::default(),
                    sync_variable: None,
                    change_event: None,
                    states: vec![state(0, 1, vec![transition]), state(1, 2, vec![])],
                    wildcards: vec![],
                },
                clip("Old", ClipMode::Looping, vec![]),
                clip("New", ClipMode::Looping, vec![]),
            ],
            vec!["Switch".into()],
        )
    }

    fn end_mode_graph(mode: TransitionEndMode) -> BehaviorGraph {
        let mut graph = duration_property_graph();
        let Generator::StateMachine { states, .. } = &mut graph.generators[0] else {
            unreachable!()
        };
        states[0].transitions[0].end_mode = mode;
        graph.generators[1] = clip("Old", ClipMode::SinglePlay, vec![]);
        graph
    }

    fn active_blend_length(instance: &Instance) -> Option<f32> {
        let Kind::Machine(machine) = &instance.root.as_ref()?.kind else {
            return None;
        };
        machine.from.as_ref().map(|(_, _, length)| *length)
    }

    #[test]
    fn transition_end_modes_use_crop_reverse_and_speed_aware_source_time() {
        for (mode, authored_speed, crop_start, crop_end, source_elapsed, expected) in [
            (TransitionEndMode::UntilFromEnd, 1.0, 0.0, 0.0, 0.1, 0.9),
            (TransitionEndMode::CapAtFromEnd, 1.0, 0.0, 0.0, 0.1, 0.75),
            (TransitionEndMode::CapAtFromEnd, 1.0, 0.0, 0.0, 0.5, 0.5),
            // Cropped length is 0.7; reverse playback still advances clip-local
            // elapsed time, and speed 2 turns the remaining 0.5 into 0.25 sec.
            (TransitionEndMode::UntilFromEnd, -2.0, 0.2, 0.1, 0.1, 0.25),
        ] {
            let mut graph = end_mode_graph(mode);
            let Generator::Clip {
                speed,
                crop_start: start,
                crop_end: end,
                ..
            } = &mut graph.generators[1]
            else {
                unreachable!()
            };
            *speed = authored_speed;
            *start = crop_start;
            *end = crop_end;
            let mut instance = instance(graph);
            instance.update(source_elapsed, &mut durations);
            assert!(instance.handle_event("Switch", &mut durations));
            assert_eq!(active_blend_length(&instance), Some(expected));
        }
    }

    #[test]
    fn transition_end_modes_keep_authored_duration_when_source_end_is_unavailable() {
        // A completed source has no remaining wall-clock duration, so the
        // transition ends immediately.
        let mut completed = instance(end_mode_graph(TransitionEndMode::UntilFromEnd));
        completed.update(1.0, &mut durations);
        assert!(completed.handle_event("Switch", &mut durations));
        assert_eq!(active_blend_length(&completed), None);

        // Zero playback speed has no finite end estimate; preserve the existing
        // authored blend duration rather than divide by zero.
        let mut graph = end_mode_graph(TransitionEndMode::UntilFromEnd);
        let Generator::Clip { speed, .. } = &mut graph.generators[1] else {
            unreachable!()
        };
        *speed = 0.0;
        let mut stopped = instance(graph);
        assert!(stopped.handle_event("Switch", &mut durations));
        assert_eq!(active_blend_length(&stopped), Some(0.75));

        for source_mode in [ClipMode::Looping, ClipMode::UserControlled] {
            let mut graph = end_mode_graph(TransitionEndMode::UntilFromEnd);
            graph.generators[1] = clip("Old", source_mode, vec![]);
            let mut unsupported = instance(graph);
            unsupported.update(0.1, &mut durations);
            assert!(unsupported.handle_event("Switch", &mut durations));
            assert_eq!(active_blend_length(&unsupported), Some(0.75));
        }
    }

    #[test]
    fn transition_end_mode_variable_is_sampled_at_pending_commit_and_wins() {
        let mut graph = end_mode_graph(TransitionEndMode::None);
        let variable = graph.add_variable("EndPolicy", VarType::Int, 2.0);
        let Generator::StateMachine { states, .. } = &mut graph.generators[0] else {
            unreachable!()
        };
        let transition = &mut states[0].transitions[0];
        transition.end_mode_variable = Some(variable);
        transition.end_mode_property = Some("ENDPOLICY".into());
        transition.initiate = Some(Interval {
            enter_event: -1,
            exit_event: -1,
            enter_time: 0.1,
            exit_time: 0.0,
        });
        let mut instance = property_instance(graph, &[("endpolicy", 2.0)]);
        assert!(instance.handle_event("Switch", &mut durations));
        assert!(instance.set_variable("EndPolicy", 1.0));
        instance.update(0.1, &mut durations);
        assert_eq!(active_blend_length(&instance), Some(0.9));
        assert!(instance.set_variable("EndPolicy", 2.0));
        assert_eq!(active_blend_length(&instance), Some(0.9));
    }

    #[test]
    fn transition_end_mode_property_and_invalid_variable_use_authored_policy() {
        let mut property_graph = end_mode_graph(TransitionEndMode::None);
        let Generator::StateMachine { states, .. } = &mut property_graph.generators[0] else {
            unreachable!()
        };
        states[0].transitions[0].end_mode_property = Some("ENDPOLICY".into());
        let mut property = property_instance(property_graph, &[("endpolicy", 1.0)]);
        property.update(0.1, &mut durations);
        assert!(property.handle_event("Switch", &mut durations));
        assert_eq!(active_blend_length(&property), Some(0.9));

        // Invalid variable values do not fall through to a valid duplicate
        // property; the authored cap mode therefore remains active.
        let mut invalid_graph = end_mode_graph(TransitionEndMode::CapAtFromEnd);
        let variable = invalid_graph.add_variable("EndPolicy", VarType::Real, 1.5);
        let Generator::StateMachine { states, .. } = &mut invalid_graph.generators[0] else {
            unreachable!()
        };
        let transition = &mut states[0].transitions[0];
        transition.end_mode_variable = Some(variable);
        transition.end_mode_property = Some("ENDPOLICY".into());
        let mut invalid = property_instance(invalid_graph, &[("endpolicy", 1.0)]);
        invalid.update(0.1, &mut durations);
        assert!(invalid.handle_event("Switch", &mut durations));
        assert_eq!(active_blend_length(&invalid), Some(0.75));
    }

    #[test]
    fn transition_end_mode_reaches_source_clips_through_transparent_wrappers() {
        let mut graph = end_mode_graph(TransitionEndMode::UntilFromEnd);
        graph.generators.push(Generator::Wrap {
            name: "OldWrapper".into(),
            class: "BSiStateTaggingGenerator".into(),
            child: Some(1),
            modifier: None,
        });
        let Generator::StateMachine { states, .. } = &mut graph.generators[0] else {
            unreachable!()
        };
        states[0].generator = Some(3);
        let mut instance = instance(graph);
        instance.update(0.1, &mut durations);
        assert!(instance.handle_event("Switch", &mut durations));
        assert_eq!(active_blend_length(&instance), Some(0.9));
    }

    fn target_start_fraction_graph() -> BehaviorGraph {
        let mut graph = duration_property_graph();
        let Generator::StateMachine { states, .. } = &mut graph.generators[0] else {
            unreachable!()
        };
        let transition = &mut states[0].transitions[0];
        transition.target_start_fraction = 0.25;
        transition.target_start_fraction_property = Some("STARTFRACTION".into());
        graph
    }

    fn target_clip_mut(graph: &mut BehaviorGraph) -> &mut Generator {
        &mut graph.generators[2]
    }

    #[test]
    fn transition_target_start_fraction_is_crop_and_reverse_aware() {
        for (speed, expected_time) in [(1.0, 0.35), (-1.0, 0.65)] {
            let mut graph = target_start_fraction_graph();
            let Generator::Clip {
                speed: authored_speed,
                crop_start,
                crop_end,
                start_time,
                ..
            } = target_clip_mut(&mut graph)
            else {
                unreachable!()
            };
            *authored_speed = speed;
            *crop_start = 0.2;
            *crop_end = 0.2;
            *start_time = 0.4;
            let mut i = property_instance(graph, &[("startfraction", 0.25)]);
            assert!(i.handle_event("Switch", &mut durations));
            i.update(0.25, &mut durations);
            let target = i
                .samples()
                .into_iter()
                .find(|sample| sample.animation.as_ref() == "New")
                .unwrap();
            assert!((target.prev_time - expected_time).abs() < 1e-6);
        }
    }

    #[test]
    fn zero_transition_target_start_fraction_preserves_authored_start_time() {
        let mut graph = target_start_fraction_graph();
        let Generator::Clip { start_time, .. } = target_clip_mut(&mut graph) else {
            unreachable!()
        };
        *start_time = 0.4;
        let mut i = property_instance(graph, &[("startfraction", 0.0)]);
        assert!(i.handle_event("Switch", &mut durations));
        i.update(0.25, &mut durations);
        let target = i
            .samples()
            .into_iter()
            .find(|sample| sample.animation.as_ref() == "New")
            .unwrap();
        assert_eq!(target.prev_time, 0.4);
    }

    #[test]
    fn transition_target_start_fraction_variable_wins_at_pending_commit() {
        let mut graph = target_start_fraction_graph();
        let variable = graph.add_variable("StartFraction", VarType::Real, 0.5);
        let Generator::StateMachine { states, .. } = &mut graph.generators[0] else {
            unreachable!()
        };
        let transition = &mut states[0].transitions[0];
        transition.target_start_fraction_variable = Some(variable);
        transition.initiate = Some(Interval {
            enter_event: -1,
            exit_event: -1,
            enter_time: 0.5,
            exit_time: 0.0,
        });
        let mut i = property_instance(graph, &[("startfraction", 0.75)]);
        assert!(i.handle_event("Switch", &mut durations));
        assert!(i.set_variable("StartFraction", 0.25));
        i.update(0.5, &mut durations);
        assert!(i.set_variable("StartFraction", 0.75));
        i.update(0.25, &mut durations);
        let target_start = |instance: &Instance| {
            instance
                .samples()
                .into_iter()
                .find(|sample| sample.animation.as_ref() == "New")
                .unwrap()
                .prev_time
        };
        assert_eq!(target_start(&i), 0.25);
    }

    #[test]
    fn invalid_transition_target_start_fraction_keeps_authored_fallback() {
        let mut authored_nonfinite = target_start_fraction_graph();
        let Generator::StateMachine { states, .. } = &mut authored_nonfinite.generators[0] else {
            unreachable!()
        };
        states[0].transitions[0].target_start_fraction = f32::NAN;

        let mut invalid_variable = target_start_fraction_graph();
        let Generator::StateMachine { states, .. } = &mut invalid_variable.generators[0] else {
            unreachable!()
        };
        states[0].transitions[0].target_start_fraction_variable = Some(99);

        let mut non_scalar_instance = property_instance(target_start_fraction_graph(), &[]);
        Arc::get_mut(
            &mut Arc::get_mut(&mut non_scalar_instance.shared)
                .unwrap()
                .project,
        )
        .unwrap()
        .character
        .as_mut()
        .unwrap()
        .bone_weights
        .insert("startfraction".into(), vec![0.75]);
        // Keep the fixture's character property absent while a same-named
        // pointer property exists.
        let cases = [
            (target_start_fraction_graph(), vec![], 0.25),
            (invalid_variable, vec![("startfraction", 0.75)], 0.25),
            (authored_nonfinite, vec![], 0.0),
        ];
        for (graph, properties, expected) in cases {
            let mut i = property_instance(graph, &properties);
            assert!(i.handle_event("Switch", &mut durations));
            i.update(0.25, &mut durations);
            let target = i
                .samples()
                .into_iter()
                .find(|sample| sample.animation.as_ref() == "New")
                .unwrap();
            assert_eq!(target.prev_time, expected);
        }
        assert!(non_scalar_instance.handle_event("Switch", &mut durations));
        non_scalar_instance.update(0.25, &mut durations);
        let target = non_scalar_instance
            .samples()
            .into_iter()
            .find(|sample| sample.animation.as_ref() == "New")
            .unwrap();
        assert_eq!(target.prev_time, 0.25);
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut i =
                property_instance(target_start_fraction_graph(), &[("startfraction", value)]);
            assert!(i.handle_event("Switch", &mut durations));
            i.update(0.25, &mut durations);
            let target = i
                .samples()
                .into_iter()
                .find(|sample| sample.animation.as_ref() == "New")
                .unwrap();
            assert_eq!(target.prev_time, 0.25);
        }
    }

    #[test]
    fn transition_target_start_fraction_skips_prior_triggers_and_supports_transparent_wrappers() {
        let mut graph = target_start_fraction_graph();
        let events = vec![
            "Switch".into(),
            "Before".into(),
            "After".into(),
            "AtStart".into(),
        ];
        let Generator::Clip { triggers, .. } = target_clip_mut(&mut graph) else {
            unreachable!()
        };
        *triggers = vec![
            Trigger {
                time: 0.25,
                from_end: false,
                event: 1,
                payload: None,
            },
            Trigger {
                time: 0.7,
                from_end: false,
                event: 2,
                payload: None,
            },
            Trigger {
                time: 0.5,
                from_end: false,
                event: 3,
                payload: None,
            },
        ];
        graph.events = events;
        graph.generators.push(Generator::Wrap {
            name: "Tag".into(),
            class: "BSiStateTaggingGenerator".into(),
            child: Some(2),
            modifier: None,
        });
        let Generator::StateMachine { states, .. } = &mut graph.generators[0] else {
            unreachable!()
        };
        states[1].generator = Some(3);

        let mut i = property_instance(graph, &[("startfraction", 0.5)]);
        assert!(i.handle_event("Switch", &mut durations));
        assert!(i.take_raised().is_empty());
        i.update(0.25, &mut durations);
        assert_eq!(
            i.take_raised()
                .iter()
                .map(|e| e.event.as_str())
                .collect::<Vec<_>>(),
            ["After"]
        );
    }

    #[test]
    fn transition_target_start_fraction_does_not_seek_compound_or_user_controlled_targets() {
        let mut compound = target_start_fraction_graph();
        compound.generators.push(Generator::Blender {
            name: "Compound".into(),
            parameter: 0.0,
            min_cyclic: 0.0,
            max_cyclic: 0.0,
            sync_master_child: -1,
            flags: 0,
            children: vec![BlendChild {
                generator: Some(2),
                weight: 1.0,
                weight_variable: None,
                weight_property: None,
                bone_weights: None,
                bone_weights_property: None,
            }],
        });
        let Generator::StateMachine { states, .. } = &mut compound.generators[0] else {
            unreachable!()
        };
        states[1].generator = Some(3);
        let mut i = property_instance(compound, &[("startfraction", 0.5)]);
        assert!(i.handle_event("Switch", &mut durations));
        i.update(0.25, &mut durations);
        assert_eq!(
            i.samples()
                .into_iter()
                .find(|sample| sample.animation.as_ref() == "New")
                .unwrap()
                .prev_time,
            0.0
        );

        let mut user_controlled = target_start_fraction_graph();
        let Generator::Clip {
            mode,
            user_fraction,
            ..
        } = target_clip_mut(&mut user_controlled)
        else {
            unreachable!()
        };
        *mode = ClipMode::UserControlled;
        *user_fraction = 0.8;
        let mut i = property_instance(user_controlled, &[("startfraction", 0.5)]);
        assert!(i.handle_event("Switch", &mut durations));
        i.update(0.25, &mut durations);
        assert_eq!(
            i.samples()
                .into_iter()
                .find(|sample| sample.animation.as_ref() == "New")
                .unwrap()
                .time,
            0.8
        );
    }

    fn blend_curve_property_graph() -> BehaviorGraph {
        let mut graph = duration_property_graph();
        let Generator::StateMachine { states, .. } = &mut graph.generators[0] else {
            unreachable!()
        };
        let transition = &mut states[0].transitions[0];
        transition.blend = Some(1.0);
        transition.blend_curve = BlendCurve::Smooth;
        transition.blend_curve_property = Some("CURVE".into());
        graph
    }

    fn authored_linear_blend_curve_graph() -> BehaviorGraph {
        let mut graph = blend_curve_property_graph();
        let Generator::StateMachine { states, .. } = &mut graph.generators[0] else {
            unreachable!()
        };
        states[0].transitions[0].blend_curve = BlendCurve::Linear;
        graph
    }

    #[test]
    fn transition_blend_curve_properties_select_linear_or_smooth_at_commit() {
        for (curve, old_weight, new_weight) in [(0.0, 0.84, 0.16), (1.0, 0.75, 0.25)] {
            let mut i = property_instance(blend_curve_property_graph(), &[("curve", curve)]);
            assert!(i.handle_event("Switch", &mut durations));
            i.update(0.25, &mut durations);
            assert_eq!(
                playing(&i),
                [("Old".into(), old_weight), ("New".into(), new_weight)]
            );
        }
    }

    #[test]
    fn transition_blend_curve_variable_wins_and_is_sampled_when_pending_transition_commits() {
        let mut graph = blend_curve_property_graph();
        let variable = graph.add_variable("Curve", VarType::Int, 0.0);
        let Generator::StateMachine { states, .. } = &mut graph.generators[0] else {
            unreachable!()
        };
        let transition = &mut states[0].transitions[0];
        transition.blend_curve_variable = Some(variable);
        transition.initiate = Some(Interval {
            enter_event: -1,
            exit_event: -1,
            enter_time: 0.5,
            exit_time: 0.0,
        });
        let mut i = property_instance(graph, &[("curve", 1.0)]);
        assert!(i.handle_event("Switch", &mut durations));
        assert!(i.set_variable("Curve", 1.0));
        i.update(0.5, &mut durations);
        assert_eq!(i.active_states(), ["s1"]);
        assert!(i.set_variable("Curve", 0.0));
        i.update(0.25, &mut durations);
        assert_eq!(playing(&i), [("Old".into(), 0.75), ("New".into(), 0.25)]);
    }

    #[test]
    fn invalid_or_unavailable_transition_blend_curves_keep_authored_curve() {
        let mut non_scalar = property_instance(authored_linear_blend_curve_graph(), &[]);
        Arc::get_mut(&mut Arc::get_mut(&mut non_scalar.shared).unwrap().project)
            .unwrap()
            .character
            .as_mut()
            .unwrap()
            .bone_weights
            .insert("curve".into(), vec![1.0]);
        let mut cases = vec![
            (instance(authored_linear_blend_curve_graph()), 0.25),
            (
                property_instance(authored_linear_blend_curve_graph(), &[]),
                0.25,
            ),
            (non_scalar, 0.25),
        ];
        for value in [-1.0, 0.5, 2.0, 3.0, 4.0, f32::NAN, f32::INFINITY] {
            cases.push((
                property_instance(authored_linear_blend_curve_graph(), &[("curve", value)]),
                0.25,
            ));
        }
        let mut invalid_variable = blend_curve_property_graph();
        let Generator::StateMachine { states, .. } = &mut invalid_variable.generators[0] else {
            unreachable!()
        };
        states[0].transitions[0].blend_curve_variable = Some(99);
        // An invalid variable binding still takes precedence over a valid
        // duplicate property and therefore preserves the authored smooth curve.
        cases.push((property_instance(invalid_variable, &[("curve", 1.0)]), 0.16));
        for (mut i, expected) in cases {
            assert!(i.handle_event("Switch", &mut durations));
            i.update(0.25, &mut durations);
            let old = if expected == 0.16 { 0.84 } else { 0.75 };
            assert_eq!(playing(&i), [("Old".into(), old), ("New".into(), expected)]);
        }
    }

    #[test]
    fn transition_duration_properties_are_per_character_and_read_only() {
        // Existing cross-fades use smoothstep, so a quarter of a 1 s blend
        // gives the new clip weight 0.15625 (rounded by playing()).
        for (duration, old_weight, new_weight) in [(1.0, 0.84, 0.16), (0.5, 0.5, 0.5)] {
            let mut i = property_instance(duration_property_graph(), &[("duration", duration)]);
            assert!(i.handle_event("Switch", &mut durations));
            i.update(0.25, &mut durations);
            assert_eq!(
                playing(&i),
                [("Old".into(), old_weight), ("New".into(), new_weight)]
            );
            assert!(!i.set_variable("Duration", 7.0));
            assert_eq!(i.variable("Duration"), None);
            assert_eq!(
                i.shared
                    .project
                    .character
                    .as_ref()
                    .unwrap()
                    .scalar_properties["duration"],
                duration
            );
            i.update(duration, &mut durations);
            assert_eq!(playing(&i), [("New".into(), 1.0)]);
        }
    }

    #[test]
    fn unavailable_transition_duration_properties_preserve_authored_fallback() {
        let mut non_scalar = property_instance(duration_property_graph(), &[]);
        Arc::get_mut(&mut Arc::get_mut(&mut non_scalar.shared).unwrap().project)
            .unwrap()
            .character
            .as_mut()
            .unwrap()
            .bone_weights
            .insert("duration".into(), vec![0.5]);
        for mut i in [
            instance(duration_property_graph()),
            property_instance(duration_property_graph(), &[]),
            non_scalar,
        ] {
            assert!(i.handle_event("Switch", &mut durations));
            i.update(0.375, &mut durations);
            assert_eq!(playing(&i), [("Old".into(), 0.5), ("New".into(), 0.5)]);
        }
    }

    #[test]
    fn transition_duration_variables_win_and_are_sampled_when_pending_transition_commits() {
        let mut g = duration_property_graph();
        let duration = g.add_variable("Duration", VarType::Real, 0.25);
        let Generator::StateMachine { states, .. } = &mut g.generators[0] else {
            panic!("expected state machine");
        };
        let t = &mut states[0].transitions[0];
        t.blend_variable = Some(duration);
        t.initiate = Some(Interval {
            enter_event: -1,
            exit_event: -1,
            enter_time: 0.5,
            exit_time: 0.0,
        });
        let mut i = property_instance(g, &[("duration", 4.0)]);
        i.handle_event("Switch", &mut durations);
        assert_eq!(playing(&i), [("Old".into(), 1.0)]);
        assert!(i.set_variable("Duration", 1.0));
        i.update(0.5, &mut durations);
        assert_eq!(i.active_states(), ["s1"]);
        assert!(i.set_variable("Duration", 0.0));
        i.update(0.5, &mut durations);
        assert_eq!(playing(&i), [("Old".into(), 0.5), ("New".into(), 0.5)]);
        i.update(0.5, &mut durations);
        assert_eq!(playing(&i), [("New".into(), 1.0)]);
    }

    #[test]
    fn scalar_generator_properties_drive_synchronised_parametric_blends() {
        let mut g = BehaviorGraph::new(
            "G",
            Some(0),
            vec![
                Generator::Blender {
                    name: "Blend".into(),
                    parameter: 0.0,
                    min_cyclic: 0.0,
                    max_cyclic: 1.0,
                    sync_master_child: -1,
                    flags: BLEND_PARAMETRIC | BLEND_SYNC,
                    children: vec![
                        BlendChild {
                            generator: Some(1),
                            weight: 0.0,
                            weight_variable: None,
                            weight_property: None,
                            bone_weights: None,
                            bone_weights_property: None,
                        },
                        BlendChild {
                            generator: Some(2),
                            weight: 1.0,
                            weight_variable: None,
                            weight_property: None,
                            bone_weights: None,
                            bone_weights_property: None,
                        },
                    ],
                },
                clip("Enter", ClipMode::SinglePlay, vec![]),
                clip("Loop", ClipMode::SinglePlay, vec![]),
            ],
            vec![],
        );
        g.property_bindings[0] = vec![property("blendParameter", "Blend")];
        g.property_bindings[2] = vec![property("playbackSpeed", "Speed")];
        let mut i = property_instance(g, &[("blend", 0.5), ("speed", 2.0)]);
        assert_eq!(playing(&i), [("Enter".into(), 0.5), ("Loop".into(), 0.5)]);
        i.update(0.25, &mut durations);
        let samples = i.samples();
        // Both child cycles are 1 s after the property scales Loop's 2 s clip.
        assert_eq!(samples[0].time, 0.25);
        assert_eq!(samples[1].time, 0.5);
    }

    fn cyclic_property_graph() -> BehaviorGraph {
        let mut g = BehaviorGraph::new(
            "Cyclic",
            Some(0),
            vec![
                Generator::Wrap {
                    name: "Direction".into(),
                    class: "BSCyclicBlendTransitionGenerator".into(),
                    child: Some(1),
                    modifier: None,
                },
                Generator::Blender {
                    name: "Blend".into(),
                    parameter: 0.125,
                    min_cyclic: 0.0,
                    max_cyclic: 1.0,
                    sync_master_child: -1,
                    flags: BLEND_PARAMETRIC | BLEND_CYCLIC | BLEND_SYNC,
                    children: vec![
                        BlendChild {
                            weight: 0.0,
                            ..masked_child(2, None, None)
                        },
                        BlendChild {
                            weight: 0.5,
                            ..masked_child(3, None, None)
                        },
                    ],
                },
                clip("Enter", ClipMode::Looping, vec![]),
                clip("Loop", ClipMode::Looping, vec![]),
            ],
            vec![],
        );
        g.property_bindings[0] = vec![property("fBlendParameter", "DIRECTION")];
        g
    }

    #[test]
    fn cyclic_wrapper_properties_drive_per_character_weights_and_synchronization() {
        for (direction, expected) in [(0.25, [0.5, 0.5]), (1.375, [0.25, 0.75])] {
            let mut g = cyclic_property_graph();
            g.forward_cyclic_blend_inputs();
            g.forward_cyclic_blend_inputs(); // Shared nodes must not duplicate bindings.
            assert_eq!(g.property_bindings[1].len(), 1);
            let mut i = property_instance(g, &[("direction", direction)]);
            assert_eq!(
                playing(&i),
                [("Enter".into(), expected[0]), ("Loop".into(), expected[1])]
            );
            assert!(!i.set_variable("Direction", 0.0));
            i.update(0.25, &mut durations);
            let samples = i.samples();
            let cycle = expected[0] + 2.0 * expected[1];
            assert!((samples[0].time - 0.25 / cycle).abs() < 1e-6);
            assert!((samples[1].time - 0.5 / cycle).abs() < 1e-6);
        }
    }

    #[test]
    fn unavailable_cyclic_wrapper_properties_keep_authored_blender_parameter() {
        let graph = || {
            let mut g = cyclic_property_graph();
            g.forward_cyclic_blend_inputs();
            g
        };
        let mut non_scalar = property_instance(graph(), &[]);
        Arc::get_mut(&mut Arc::get_mut(&mut non_scalar.shared).unwrap().project)
            .unwrap()
            .character
            .as_mut()
            .unwrap()
            .bone_weights
            .insert("direction".into(), vec![0.5]);
        for i in [
            instance(graph()),
            property_instance(graph(), &[]),
            non_scalar,
        ] {
            assert_eq!(playing(&i), [("Enter".into(), 0.75), ("Loop".into(), 0.25)]);
        }
    }

    #[test]
    fn cyclic_wrapper_variables_keep_precedence_and_update_live() {
        let mut g = cyclic_property_graph();
        let direction = g.add_variable("Direction", VarType::Real, 0.0);
        g.bindings[0] = vec![Binding {
            member: "fBlendParameter".into(),
            variable: direction,
        }];
        g.forward_cyclic_blend_inputs();
        assert!(g.property_bindings[1].is_empty());
        let mut i = property_instance(g, &[("direction", 0.25)]);
        assert_eq!(playing(&i), [("Enter".into(), 1.0)]);
        assert!(i.set_variable("Direction", 0.5));
        i.update(0.0, &mut durations);
        assert_eq!(playing(&i), [("Loop".into(), 1.0)]);
    }

    fn cyclic_bounds_graph(wrapped: bool) -> BehaviorGraph {
        let mut g = cyclic_property_graph();
        if !wrapped {
            g.root = Some(1);
            g.property_bindings[1] = vec![property("blendParameter", "Direction")];
        }
        g.property_bindings[1].extend([
            property("minCyclicBlendParameter", "MINIMUM"),
            property("maxCyclicBlendParameter", "MAXIMUM"),
        ]);
        g.forward_cyclic_blend_inputs();
        g
    }

    #[test]
    fn cyclic_bound_properties_drive_direct_and_wrapped_weights_and_sync() {
        for wrapped in [false, true] {
            for (minimum, maximum, expected) in [(0.0, 2.0, [0.5, 0.5]), (-0.5, 1.0, [0.75, 0.25])]
            {
                let mut i = property_instance(
                    cyclic_bounds_graph(wrapped),
                    &[
                        ("direction", 1.25),
                        ("minimum", minimum),
                        ("maximum", maximum),
                    ],
                );
                assert_eq!(
                    playing(&i),
                    [("Enter".into(), expected[0]), ("Loop".into(), expected[1])]
                );
                assert!(!i.set_variable("Minimum", 99.0));
                i.update(0.375, &mut durations);
                let samples = i.samples();
                let cycle = expected[0] + 2.0 * expected[1];
                assert!((samples[0].time - 0.375 / cycle).abs() < 1e-6);
                assert!((samples[1].time - 0.75 / cycle).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn cyclic_bound_variables_take_precedence_and_update_live() {
        for wrapped in [false, true] {
            let mut g = cyclic_bounds_graph(wrapped);
            let minimum = g.add_variable("Minimum", VarType::Real, 0.0);
            let maximum = g.add_variable("Maximum", VarType::Real, 2.0);
            g.bindings[1] = vec![
                Binding {
                    member: "minCyclicBlendParameter".into(),
                    variable: minimum,
                },
                Binding {
                    member: "maxCyclicBlendParameter".into(),
                    variable: maximum,
                },
            ];
            let mut i = property_instance(
                g,
                &[("direction", 1.25), ("minimum", -0.5), ("maximum", 1.0)],
            );
            assert_eq!(playing(&i), [("Enter".into(), 0.5), ("Loop".into(), 0.5)]);
            assert!(i.set_variable("Minimum", -0.5));
            assert!(i.set_variable("Maximum", 1.0));
            i.update(0.0, &mut durations);
            assert_eq!(playing(&i), [("Enter".into(), 0.75), ("Loop".into(), 0.25)]);
            i.update(0.3125, &mut durations);
            let samples = i.samples();
            assert_eq!(samples[0].time, 0.25);
            assert_eq!(samples[1].time, 0.5);
            // An invalid variable still wins over its property; its authored
            // endpoint is used instead of falling through to that property.
            assert!(i.set_variable("Minimum", f32::NAN));
            assert!(i.set_variable("Maximum", f32::INFINITY));
            i.update(0.0, &mut durations);
            assert_eq!(playing(&i), [("Enter".into(), 0.5), ("Loop".into(), 0.5)]);
        }
    }

    #[test]
    fn unavailable_cyclic_bound_properties_keep_authored_endpoints() {
        for wrapped in [false, true] {
            for character in [
                None,
                Some(Character::default()),
                Some(Character {
                    bone_weights: [
                        ("minimum".into(), vec![-1.0]),
                        ("maximum".into(), vec![2.0]),
                    ]
                    .into(),
                    ..Default::default()
                }),
            ] {
                let mut g = cyclic_bounds_graph(wrapped);
                // Keep the parameter independent of the unavailable character.
                g.property_bindings[1].retain(|b| b.member != "blendParameter");
                let Generator::Blender { parameter, .. } = &mut g.generators[1] else {
                    unreachable!();
                };
                *parameter = 1.25;
                let shared = Shared::new(Arc::new(Project {
                    graphs: vec![("g".into(), g)],
                    character,
                }));
                let mut i = Instance::new(shared, 1);
                i.update(0.375, &mut durations);
                assert_eq!(playing(&i), [("Enter".into(), 0.5), ("Loop".into(), 0.5)]);
                assert_eq!(i.samples()[0].time, 0.25);
                assert_eq!(i.samples()[1].time, 0.5);
            }
        }
    }

    #[test]
    fn invalid_cyclic_bounds_use_finite_fallbacks_or_disable_wrapping() {
        for wrapped in [false, true] {
            for (minimum, maximum, expected) in [
                (
                    f32::NAN,
                    f32::INFINITY,
                    vec![("Enter".into(), 0.5), ("Loop".into(), 0.5)],
                ),
                (0.0, 0.0, vec![("Loop".into(), 1.0)]),
                (1.0, 0.0, vec![("Loop".into(), 1.0)]),
                (-f32::MAX, f32::MAX, vec![("Loop".into(), 1.0)]),
            ] {
                let mut i = property_instance(
                    cyclic_bounds_graph(wrapped),
                    &[
                        ("direction", 1.25),
                        ("minimum", minimum),
                        ("maximum", maximum),
                    ],
                );
                assert_eq!(playing(&i), expected);
                i.update(0.25, &mut durations);
                assert!(
                    i.samples()
                        .iter()
                        .all(|s| s.weight.is_finite() && s.time.is_finite())
                );
            }
            let mut g = cyclic_bounds_graph(wrapped);
            let Generator::Blender { max_cyclic, .. } = &mut g.generators[1] else {
                unreachable!();
            };
            *max_cyclic = f32::INFINITY;
            let mut i = property_instance(g, &[("direction", 1.25)]);
            assert_eq!(playing(&i), [("Loop".into(), 1.0)]);
            i.update(0.25, &mut durations);
            assert_eq!(i.samples()[0].time, 0.25);
        }
    }

    #[test]
    fn finite_cyclic_bounds_wrap_extreme_parameters_without_overflow() {
        for wrapped in [false, true] {
            // The first case overflows p - minimum in f32. The second
            // overflows p + period and first-child-position + period.
            for (minimum, maximum, direction, positions) in [
                (
                    -f32::MAX,
                    -f32::MAX / 2.0,
                    f32::MAX,
                    [-f32::MAX, -f32::MAX * 0.75],
                ),
                (
                    f32::MAX / 2.0,
                    f32::MAX,
                    f32::MAX * 0.875,
                    [f32::MAX / 2.0, f32::MAX * 0.75],
                ),
            ] {
                let mut g = cyclic_bounds_graph(wrapped);
                let Generator::Blender { children, .. } = &mut g.generators[1] else {
                    unreachable!();
                };
                for (child, position) in children.iter_mut().zip(positions) {
                    child.weight = position;
                }
                let mut i = property_instance(
                    g,
                    &[
                        ("direction", direction),
                        ("minimum", minimum),
                        ("maximum", maximum),
                    ],
                );
                let samples = i.samples();
                assert!(!samples.is_empty());
                assert!(
                    samples
                        .iter()
                        .all(|s| s.weight.is_finite() && s.weight >= 0.0)
                );
                assert!((samples.iter().map(|s| s.weight).sum::<f32>() - 1.0).abs() < 1e-6);
                let cycle: f32 = samples
                    .iter()
                    .map(|s| s.weight * durations(&s.animation).unwrap())
                    .sum();
                i.update(0.25, &mut durations);
                for sample in i.samples() {
                    let expected = 0.25 / cycle * durations(&sample.animation).unwrap();
                    assert!((sample.time - expected).abs() < 1e-6);
                }
            }
        }
    }

    #[test]
    fn cyclic_wrapper_properties_preserve_explicit_child_inputs_and_other_wrappers() {
        let mut direct = cyclic_property_graph();
        direct.property_bindings[1] = vec![property("blendParameter", "Direct")];
        direct.forward_cyclic_blend_inputs();
        assert_eq!(direct.property_bindings[1].len(), 1);
        assert_eq!(
            playing(&property_instance(
                direct,
                &[("direction", 0.25), ("direct", 0.5)]
            )),
            [("Loop".into(), 1.0)]
        );

        let mut variable = cyclic_property_graph();
        let direct = variable.add_variable("Direct", VarType::Real, 0.0);
        variable.bindings[1] = vec![Binding {
            member: "blendParameter".into(),
            variable: direct,
        }];
        variable.forward_cyclic_blend_inputs();
        assert!(variable.property_bindings[1].is_empty());
        assert_eq!(
            playing(&property_instance(variable, &[("direction", 0.25)])),
            [("Enter".into(), 1.0)]
        );

        let mut unrelated = cyclic_property_graph();
        let Generator::Wrap { class, .. } = &mut unrelated.generators[0] else {
            unreachable!();
        };
        *class = "BSiStateTaggingGenerator".into();
        unrelated.forward_cyclic_blend_inputs();
        assert!(unrelated.property_bindings[1].is_empty());

        let mut non_blender = cyclic_property_graph();
        non_blender.generators[1] = clip("Enter", ClipMode::Looping, vec![]);
        non_blender.forward_cyclic_blend_inputs();
        assert!(non_blender.property_bindings[1].is_empty());
    }

    #[test]
    fn unavailable_generator_properties_keep_authored_inputs() {
        let mut c = clip("Loop", ClipMode::SinglePlay, vec![]);
        if let Generator::Clip {
            start_time, speed, ..
        } = &mut c
        {
            *start_time = 0.5;
            *speed = 2.0;
        }
        let mut g = BehaviorGraph::new("G", Some(0), vec![c], vec![]);
        g.property_bindings[0] = vec![
            property("startTime", "Absent"),
            property("playbackSpeed", "NonScalar"),
        ];
        let mut i = property_instance(g, &[]);
        assert_eq!(time(&i), 0.5);
        i.update(0.25, &mut durations);
        assert_eq!(time(&i), 1.0);
    }

    fn masked_blend(name: &str, children: Vec<BlendChild>) -> Generator {
        Generator::Blender {
            name: name.into(),
            parameter: 0.0,
            min_cyclic: 0.0,
            max_cyclic: 1.0,
            sync_master_child: -1,
            flags: 0,
            children,
        }
    }

    fn masked_child(
        generator: GenId,
        property: Option<&str>,
        mask: Option<Vec<f32>>,
    ) -> BlendChild {
        BlendChild {
            generator: Some(generator),
            weight: 1.0,
            weight_variable: None,
            weight_property: None,
            bone_weights: mask,
            bone_weights_property: property.map(String::from),
        }
    }

    fn child_weight_graph(flags: u16) -> BehaviorGraph {
        let mut first = masked_child(1, None, None);
        first.weight_property = Some("WEIGHT".into());
        let mut second = masked_child(2, None, None);
        second.weight = 3.0;
        BehaviorGraph::new(
            "Weights",
            Some(0),
            vec![
                Generator::Blender {
                    name: "Blend".into(),
                    parameter: 1.0,
                    min_cyclic: 0.0,
                    max_cyclic: 4.0,
                    sync_master_child: -1,
                    flags,
                    children: vec![first, second],
                },
                clip("Enter", ClipMode::Looping, vec![]),
                clip("Loop", ClipMode::Looping, vec![]),
            ],
            vec![],
        )
    }

    fn flags_property_graph(authored: u16) -> BehaviorGraph {
        let mut g = child_weight_graph(authored);
        let Generator::Blender {
            parameter,
            children,
            ..
        } = &mut g.generators[0]
        else {
            unreachable!();
        };
        *parameter = 0.0;
        children[0].weight_property = None;
        g.property_bindings[0] = vec![property("flags", "BlendFlags")];
        g.events = vec!["First".into(), "Second".into()];
        for (id, time, event) in [(1, 0.2, 0), (2, 0.4, 1)] {
            let Generator::Clip { triggers, .. } = &mut g.generators[id] else {
                unreachable!();
            };
            triggers.push(Trigger {
                time,
                from_end: false,
                event,
                payload: None,
            });
        }
        g
    }

    #[test]
    fn blender_flag_properties_share_pose_sync_and_trigger_inputs() {
        for (flags, weights, times, events) in [
            (
                0,
                vec![("Enter".into(), 0.25), ("Loop".into(), 0.75)],
                vec![0.375, 0.375],
                vec!["First"],
            ),
            (
                BLEND_PARAMETRIC,
                vec![("Enter".into(), 1.0)],
                vec![0.375],
                vec!["First"],
            ),
            (
                BLEND_PARAMETRIC | BLEND_CYCLIC,
                vec![("Enter".into(), 0.5), ("Loop".into(), 0.5)],
                vec![0.375, 0.375],
                vec!["First"],
            ),
            (
                BLEND_SYNC,
                vec![("Enter".into(), 0.25), ("Loop".into(), 0.75)],
                vec![0.375 / 1.75, 0.75 / 1.75],
                vec!["Second"],
            ),
            (
                BLEND_SYNC | BLEND_PARAMETRIC | BLEND_CYCLIC,
                vec![("Enter".into(), 0.5), ("Loop".into(), 0.5)],
                vec![0.25, 0.5],
                vec!["Second"],
            ),
            (
                0x8000,
                vec![("Enter".into(), 0.25), ("Loop".into(), 0.75)],
                vec![0.375, 0.375],
                vec!["First"],
            ),
        ] {
            let mut i = property_instance(flags_property_graph(0), &[("blendflags", flags as f32)]);
            assert!(!i.set_variable("BlendFlags", 0.0));
            assert_eq!(playing(&i), weights);
            i.update(0.375, &mut durations);
            for (sample, expected) in i.samples().iter().zip(times) {
                assert!((sample.time - expected).abs() < 1e-6);
            }
            assert_eq!(
                i.take_raised()
                    .iter()
                    .map(|e| e.event.as_str())
                    .collect::<Vec<_>>(),
                events
            );
            assert_eq!(
                i.shared
                    .project
                    .character
                    .as_ref()
                    .unwrap()
                    .scalar_properties["blendflags"],
                flags as f32
            );
        }

        let mut i = property_instance(
            flags_property_graph(0),
            &[(
                "blendflags",
                (BLEND_SYNC | BLEND_PARAMETRIC | BLEND_CYCLIC) as f32,
            )],
        );
        i.update(1.875, &mut durations);
        assert_eq!(i.samples()[0].time, 0.25);
        assert_eq!(i.samples()[1].time, 0.5);
        assert!(i.samples().iter().all(|s| s.wrapped));
    }

    #[test]
    fn sync_master_index_bindings_override_authored_and_invalid_values_fall_back() {
        for (variable_value, property_value, expected) in [
            (Some(1.0), 0.0, "Second"), // Variable overrides the property.
            (Some(0.0), 1.0, "First"),
            (Some(f32::NAN), 1.0, "First"), // Invalid variable keeps authored index.
            (Some(0.5), 0.0, "First"),      // Fractional variable keeps authored index.
            (Some(99.0), 0.0, "Second"),    // Out of range uses automatic selection.
            (Some(-1.0), 0.0, "Second"),    // -1 explicitly requests automatic choice.
            (None, 0.0, "First"),           // Property overrides authored index.
        ] {
            let mut g = flags_property_graph(0);
            if let Generator::Blender {
                sync_master_child, ..
            } = &mut g.generators[0]
            {
                *sync_master_child = 0;
            }
            g.property_bindings[0].push(property("indexOfSyncMasterChild", "Master"));
            if let Some(value) = variable_value {
                let index = g.add_variable("MasterIndex", VarType::Int, value);
                g.bindings[0].push(Binding {
                    member: "indexOfSyncMasterChild".into(),
                    variable: index,
                });
            }
            let mut i = property_instance(
                g,
                &[
                    ("blendflags", BLEND_SYNC as f32),
                    ("master", property_value),
                ],
            );
            i.update(0.45, &mut durations);
            assert_eq!(
                i.take_raised()
                    .iter()
                    .map(|event| event.event.as_str())
                    .collect::<Vec<_>>(),
                [expected]
            );
        }
    }

    #[test]
    fn sync_master_variable_changes_trigger_source_while_playing() {
        let mut g = flags_property_graph(BLEND_SYNC);
        let variable = g.add_variable("MasterIndex", VarType::Int, 0.0);
        g.bindings[0].push(Binding {
            member: "indexOfSyncMasterChild".into(),
            variable,
        });
        let Generator::Clip { triggers, .. } = &mut g.generators[2] else {
            unreachable!();
        };
        triggers[0].time = 0.8;
        let mut i = instance(g);
        i.update(0.4, &mut durations);
        assert_eq!(
            i.take_raised()
                .iter()
                .map(|event| event.event.as_str())
                .collect::<Vec<_>>(),
            ["First"]
        );
        assert!(i.set_variable("MasterIndex", 1.0));
        i.update(0.4, &mut durations);
        assert_eq!(
            i.take_raised()
                .iter()
                .map(|event| event.event.as_str())
                .collect::<Vec<_>>(),
            ["Second"]
        );
    }

    #[test]
    fn sync_master_selection_is_shared_by_nested_blends_and_ignores_additive_or_absent_children() {
        let a = clip(
            "A",
            ClipMode::Looping,
            vec![Trigger {
                time: 0.2,
                from_end: false,
                event: 0,
                payload: None,
            }],
        );
        let b = clip(
            "B",
            ClipMode::Looping,
            vec![Trigger {
                time: 0.4,
                from_end: false,
                event: 1,
                payload: None,
            }],
        );
        let c = clip(
            "C",
            ClipMode::Looping,
            vec![Trigger {
                time: 0.1,
                from_end: false,
                event: 2,
                payload: None,
            }],
        );
        // An absent explicit child must fall back rather than swallowing events.
        let mut direct = flags_property_graph(BLEND_SYNC);
        let Generator::Blender {
            children,
            sync_master_child,
            ..
        } = &mut direct.generators[0]
        else {
            unreachable!();
        };
        *sync_master_child = 99;
        children[0].generator = None;
        direct.generators[1] = a.clone();
        direct.generators[2] = b.clone();
        let mut i = instance(direct);
        i.update(0.45, &mut durations);
        assert_eq!(
            i.take_raised()
                .iter()
                .map(|event| event.event.as_str())
                .collect::<Vec<_>>(),
            ["Second"]
        );

        struct AdditiveClips;
        impl ClipSource for AdditiveClips {
            fn duration(&mut self, animation: &str) -> Option<f32> {
                durations(animation)
            }
            fn additive(&mut self, animation: &str) -> bool {
                animation == "Loop"
            }
        }
        let mut additive = flags_property_graph(BLEND_SYNC);
        if let Generator::Blender {
            sync_master_child, ..
        } = &mut additive.generators[0]
        {
            *sync_master_child = 1;
        }
        let mut i = Instance::new(
            Shared::new(Arc::new(Project {
                graphs: vec![("g".into(), additive)],
                character: None,
            })),
            1,
        );
        i.update(0.45, &mut AdditiveClips);
        assert_eq!(
            i.take_raised()
                .iter()
                .map(|event| event.event.as_str())
                .collect::<Vec<_>>(),
            ["First"]
        );

        let mut inner = masked_blend(
            "Inner",
            vec![masked_child(2, None, None), masked_child(3, None, None)],
        );
        if let Generator::Blender {
            sync_master_child, ..
        } = &mut inner
        {
            *sync_master_child = 1;
        }
        let mut outer = masked_blend(
            "Outer",
            vec![masked_child(1, None, None), masked_child(4, None, None)],
        );
        if let Generator::Blender {
            flags,
            sync_master_child,
            ..
        } = &mut outer
        {
            *flags = BLEND_SYNC;
            *sync_master_child = 0;
        }
        let g = BehaviorGraph::new(
            "NestedSync",
            Some(0),
            vec![outer, inner, a, b, c],
            vec!["First".into(), "Second".into(), "Outer".into()],
        );
        let mut i = instance(g);
        i.update(0.45, &mut durations);
        assert_eq!(
            i.take_raised()
                .iter()
                .map(|event| event.event.as_str())
                .collect::<Vec<_>>(),
            ["Second"]
        );

        // Trigger-master selection is only used for synchronized playback.
        let unsynced = flags_property_graph(0);
        let mut i = instance(unsynced);
        i.update(0.45, &mut durations);
        assert_eq!(i.take_raised().len(), 2);
    }

    #[test]
    fn blender_flags_keep_authored_fallbacks_and_live_variable_precedence() {
        for character in [
            None,
            Some(Character::default()),
            Some(Character {
                bone_weights: [("blendflags".into(), vec![0.0])].into(),
                ..Default::default()
            }),
        ] {
            let mut i = Instance::new(
                Shared::new(Arc::new(Project {
                    graphs: vec![("g".into(), flags_property_graph(BLEND_PARAMETRIC))],
                    character,
                })),
                1,
            );
            i.update(0.0, &mut durations);
            assert_eq!(playing(&i), [("Enter".into(), 1.0)]);
        }
        for bad in [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            -1.0,
            65536.0,
            16.5,
        ] {
            let mut g = flags_property_graph(BLEND_PARAMETRIC);
            let variable = g.add_variable("Flags", VarType::Int, BLEND_PARAMETRIC as f32);
            g.bindings[0] = vec![Binding {
                member: "flags".into(),
                variable,
            }];
            let mut i = property_instance(g, &[("blendflags", 0.0)]);
            assert_eq!(playing(&i), [("Enter".into(), 1.0)]);
            assert!(i.set_variable("Flags", bad));
            assert_eq!(playing(&i), [("Enter".into(), 1.0)]);
            assert!(i.set_variable("Flags", (BLEND_PARAMETRIC | BLEND_CYCLIC) as f32));
            assert_eq!(playing(&i), [("Enter".into(), 0.5), ("Loop".into(), 0.5)]);
            assert!(i.set_variable("Flags", 0.0));
            assert_eq!(playing(&i), [("Enter".into(), 0.25), ("Loop".into(), 0.75)]);

            // Invalid properties also preserve the authored member.
            let i = property_instance(
                flags_property_graph(BLEND_PARAMETRIC),
                &[("blendflags", bad)],
            );
            assert_eq!(playing(&i), [("Enter".into(), 1.0)]);
        }
    }

    #[test]
    fn nested_blender_flag_properties_drive_parent_cycle_and_master_selection() {
        let mut g = flags_property_graph(0);
        g.generators
            .push(masked_blend("Outer", vec![masked_child(0, None, None)]));
        let Generator::Blender { flags, .. } = &mut g.generators[3] else {
            unreachable!()
        };
        *flags = BLEND_SYNC;
        g.bindings.push(vec![]);
        g.property_bindings.push(vec![]);
        g.root = Some(3);
        let mut i = property_instance(
            g,
            &[("blendflags", (BLEND_PARAMETRIC | BLEND_CYCLIC) as f32)],
        );
        i.update(0.375, &mut durations);
        assert_eq!(playing(&i), [("Enter".into(), 0.5), ("Loop".into(), 0.5)]);
        assert_eq!(i.samples()[0].time, 0.25);
        assert_eq!(i.samples()[1].time, 0.5);
        assert_eq!(
            i.take_raised()
                .iter()
                .map(|e| e.event.as_str())
                .collect::<Vec<_>>(),
            ["Second"]
        );
    }

    #[test]
    fn blender_flag_properties_preserve_existing_additive_normalization() {
        struct AdditiveClips;
        impl ClipSource for AdditiveClips {
            fn duration(&mut self, animation: &str) -> Option<f32> {
                durations(animation)
            }
            fn additive(&mut self, animation: &str) -> bool {
                animation == "Loop"
            }
        }
        let shared = Shared::new(Arc::new(Project {
            graphs: vec![("g".into(), flags_property_graph(BLEND_PARAMETRIC))],
            character: Some(Character {
                scalar_properties: [("blendflags".into(), 0.0)].into(),
                ..Default::default()
            }),
        }));
        let mut i = Instance::new(shared, 1);
        i.update(0.0, &mut AdditiveClips);
        let samples = i.samples();
        assert_eq!(samples.len(), 2);
        assert_eq!(samples[0].weight, 1.0);
        assert!(!samples[0].additive);
        assert_eq!(samples[1].weight, 1.0); // Existing additive clamp of authored weight 3.
        assert!(samples[1].additive);
    }

    #[test]
    fn scalar_blender_child_properties_normalize_per_character_and_stay_read_only() {
        for (weight, expected) in [(1.0, 0.25), (3.0, 0.5)] {
            let mut i = property_instance(child_weight_graph(0), &[("weight", weight)]);
            assert_eq!(
                playing(&i),
                [("Enter".into(), expected), ("Loop".into(), 1.0 - expected)]
            );
            assert!(!i.set_variable("Weight", 99.0));
            i.update(0.25, &mut durations);
            assert_eq!(i.samples()[0].weight, expected);
            assert_eq!(
                i.shared
                    .project
                    .character
                    .as_ref()
                    .unwrap()
                    .scalar_properties["weight"],
                weight
            );
        }
        let i = property_instance(child_weight_graph(0), &[("weight", -2.0)]);
        assert_eq!(playing(&i), [("Loop".into(), 1.0)]);
    }

    #[test]
    fn scalar_blender_child_properties_preserve_live_variable_precedence() {
        let mut g = child_weight_graph(0);
        let weight = g.add_variable("Weight", VarType::Real, 9.0);
        let Generator::Blender { children, .. } = &mut g.generators[0] else {
            unreachable!();
        };
        children[0].weight_variable = Some(weight);
        let mut i = property_instance(g, &[("weight", 3.0)]);
        assert_eq!(playing(&i), [("Enter".into(), 0.75), ("Loop".into(), 0.25)]);
        assert!(i.set_variable("Weight", 0.0));
        i.update(0.0, &mut durations);
        assert_eq!(playing(&i), [("Loop".into(), 1.0)]);
        assert!(i.set_variable("Weight", 1.0));
        i.update(0.0, &mut durations);
        assert_eq!(playing(&i), [("Enter".into(), 0.25), ("Loop".into(), 0.75)]);
    }

    #[test]
    fn unavailable_scalar_blender_child_properties_keep_authored_weights() {
        for character in [
            None,
            Some(Character::default()),
            Some(Character {
                bone_weights: [("weight".into(), vec![99.0])].into(),
                ..Default::default()
            }),
        ] {
            let shared = Shared::new(Arc::new(Project {
                graphs: vec![("g".into(), child_weight_graph(0))],
                character,
            }));
            let mut i = Instance::new(shared, 1);
            i.update(0.0, &mut durations);
            assert_eq!(playing(&i), [("Enter".into(), 0.25), ("Loop".into(), 0.75)]);
        }
    }

    #[test]
    fn scalar_blender_child_properties_drive_parametric_positions_and_sync() {
        let mut i = property_instance(
            child_weight_graph(BLEND_PARAMETRIC | BLEND_SYNC),
            &[("weight", -1.0)],
        );
        assert_eq!(playing(&i), [("Enter".into(), 0.5), ("Loop".into(), 0.5)]);
        i.update(0.75, &mut durations);
        let samples = i.samples();
        // Halfway through the 1.5 s weighted cycle: 1 s and 2 s clips
        // follow the same phase using the property-derived weights.
        assert!((samples[0].time - 0.5).abs() < 1e-6);
        assert!((samples[1].time - 1.0).abs() < 1e-6);
    }

    #[test]
    fn scalar_blender_child_properties_keep_additive_weights_out_of_normalization() {
        struct AdditiveClips;
        impl ClipSource for AdditiveClips {
            fn duration(&mut self, animation: &str) -> Option<f32> {
                durations(animation)
            }

            fn additive(&mut self, animation: &str) -> bool {
                animation == "Loop"
            }
        }

        for (overlay, expected) in [(0.25, 0.25), (2.0, 1.0), (-1.0, 0.0)] {
            let mut g = child_weight_graph(0);
            let Generator::Blender { children, .. } = &mut g.generators[0] else {
                unreachable!();
            };
            children[1].weight_property = Some("Overlay".into());
            let shared = Shared::new(Arc::new(Project {
                graphs: vec![("g".into(), g)],
                character: Some(Character {
                    scalar_properties: [("weight".into(), 3.0), ("overlay".into(), overlay)].into(),
                    ..Default::default()
                }),
            }));
            let mut i = Instance::new(shared, 1);
            i.update(0.0, &mut AdditiveClips);
            let samples = i.samples();
            assert_eq!(samples[0].animation.as_ref(), "Enter");
            assert_eq!(samples[0].weight, 1.0);
            assert!(!samples[0].additive);
            assert_eq!(samples.get(1).map_or(0.0, |s| s.weight), expected);
            if let Some(additive) = samples.get(1) {
                assert!(additive.additive);
            }
        }
    }

    #[test]
    fn blender_character_masks_replace_authored_masks_and_compose_with_parent() {
        let graph = || {
            BehaviorGraph::new(
                "Masks",
                Some(0),
                vec![
                    masked_blend("Parent", vec![masked_child(1, Some("OUTER"), None)]),
                    masked_blend(
                        "Inner",
                        vec![
                            masked_child(2, Some("Arm"), Some(vec![0.0, 0.0, 0.0])),
                            masked_child(3, None, None),
                        ],
                    ),
                    clip("Arm", ClipMode::Looping, vec![]),
                    clip("Full", ClipMode::Looping, vec![]),
                ],
                vec![],
            )
        };
        // The same graph has a different resolved mask for each character.
        for (arm, expected) in [
            (vec![1.0, 0.5, 0.0], vec![0.5, 0.5, 0.0]),
            (vec![0.0, 0.25, 1.0], vec![0.0, 0.25, 0.25]),
        ] {
            let shared = Shared::new(Arc::new(Project {
                graphs: vec![("g".into(), graph())],
                character: Some(Character {
                    bone_weights: [("outer".into(), vec![0.5, 1.0, 0.25]), ("arm".into(), arm)]
                        .into(),
                    ..Default::default()
                }),
            }));
            let mut i = Instance::new(shared, 1);
            i.update(0.1, &mut durations);
            let samples = i.samples();
            assert_eq!(samples.len(), 2);
            assert_eq!(samples[0].mask, Some(BoneMask::new(&expected, 1.0)));
            assert_eq!(samples[1].mask, Some(BoneMask::new(&[0.5, 1.0, 0.25], 1.0)));
            assert_eq!(samples[0].weight, 0.5);
            assert_eq!(samples[1].weight, 0.5);
        }
    }

    #[test]
    fn unavailable_blender_character_masks_keep_authored_fallbacks() {
        for character in [
            None,
            Some(Character::default()),
            Some(Character {
                // A scalar property is not a bone-weight array, even with the same name.
                scalar_properties: [("mask".into(), 1.0)].into(),
                ..Default::default()
            }),
        ] {
            let g = BehaviorGraph::new(
                "Fallback",
                Some(0),
                vec![
                    masked_blend(
                        "Blend",
                        vec![
                            masked_child(1, Some("Mask"), Some(vec![0.25, 1.0])),
                            masked_child(2, Some("Mask"), None),
                        ],
                    ),
                    clip("Authored", ClipMode::Looping, vec![]),
                    clip("Unmasked", ClipMode::Looping, vec![]),
                ],
                vec![],
            );
            let shared = Shared::new(Arc::new(Project {
                graphs: vec![("g".into(), g)],
                character,
            }));
            let mut i = Instance::new(shared, 1);
            i.update(0.0, &mut durations);
            let samples = i.samples();
            assert_eq!(samples[0].mask, Some(BoneMask::new(&[0.25, 1.0], 1.0)));
            assert!(samples[1].mask.is_none());
        }
    }

    fn switch_samples(
        outer: Option<Vec<f32>>,
        children: Vec<Vec<f32>>,
    ) -> std::collections::HashMap<String, Sample> {
        let n = children.len();
        let mut generators = vec![
            masked_blend("Outer", vec![masked_child(1, None, outer)]),
            Generator::BoneSwitch {
                name: "Switch".into(),
                default: Some(2),
                children: children
                    .into_iter()
                    .enumerate()
                    .map(|(i, w)| (3 + i, w))
                    .collect(),
                properties: vec![None; n],
            },
            clip("Default", ClipMode::Looping, vec![]),
        ];
        for i in 0..n {
            generators.push(clip(&format!("Child{i}"), ClipMode::Looping, vec![]));
        }
        let samples =
            instance(BehaviorGraph::new("Switches", Some(0), generators, vec![])).samples();
        samples
            .into_iter()
            .map(|s| (s.animation.to_string(), s))
            .collect()
    }

    #[test]
    fn bone_switch_children_take_only_listed_bones_and_default_takes_the_rest() {
        // Werewolf shape: one child listing only the root.
        let s = switch_samples(None, vec![vec![1.0]]);
        let (default, child) = (&s["Default"], &s["Child0"]);
        assert_eq!(child.bone_weight(0), 1.0);
        assert_eq!(default.bone_weight(0), 0.0);
        for bone in [1, 2, 50, 98] {
            assert_eq!(child.bone_weight(bone), 0.0, "bone {bone}");
            assert_eq!(default.bone_weight(bone), 1.0, "bone {bone}");
        }
    }

    #[test]
    fn bone_switch_default_complements_children_of_unequal_lengths() {
        let s = switch_samples(None, vec![vec![0.0, 1.0], vec![0.0, 0.0, 0.5]]);
        let weights = |name: &str| (0..5).map(|b| s[name].bone_weight(b)).collect::<Vec<_>>();
        assert_eq!(weights("Child0"), [0.0, 1.0, 0.0, 0.0, 0.0]);
        assert_eq!(weights("Child1"), [0.0, 0.0, 0.5, 0.0, 0.0]);
        assert_eq!(weights("Default"), [1.0, 0.0, 0.5, 1.0, 1.0]);
    }

    #[test]
    fn bone_switch_tails_compose_with_an_outer_blender_mask() {
        // The outer blender mask leaves out trailing ones; the switch's do not.
        let s = switch_samples(Some(vec![0.5, 0.0]), vec![vec![1.0]]);
        let weights = |name: &str| (0..4).map(|b| s[name].bone_weight(b)).collect::<Vec<_>>();
        assert_eq!(weights("Child0"), [0.5, 0.0, 0.0, 0.0]);
        assert_eq!(weights("Default"), [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn bone_switch_without_child_weights_leaves_the_default_unmasked() {
        let s = switch_samples(None, vec![vec![]]);
        assert!(s["Default"].mask.is_none());
        assert_eq!(s["Child0"].bone_weight(0), 0.0);
        assert_eq!(s["Child0"].bone_weight(40), 0.0);
    }

    #[test]
    fn character_rotations_follow_scalar_inputs_and_event_lifecycle() {
        let mut g = BehaviorGraph::new(
            "Rotation",
            Some(0),
            vec![Generator::Wrap {
                name: "Wrapped".into(),
                class: "hkbModifierGenerator".into(),
                child: None,
                modifier: Some(0),
            }],
            vec!["On".into(), "Off".into()],
        );
        let rate = g.add_variable("Rate", VarType::Real, -45.0);
        let multiplier = g.add_variable("Multiplier", VarType::Real, 0.5);
        let enabled = g.add_variable("Enabled", VarType::Bool, 1.0);
        g.modifiers = vec![
            Modifier::EventDriven {
                child: Some(1),
                activate: 0,
                deactivate: 1,
                active_by_default: false,
            },
            Modifier::RotateCharacter(RotateCharacter {
                enabled: false,
                degrees_per_second: 90.0,
                speed_multiplier: 1.0,
                axis: glam::Vec4::new(0.0, 0.0, 1.0, 0.0),
            }),
        ];
        g.modifier_bindings = vec![
            vec![],
            vec![
                Binding {
                    member: "degreesPerSecond".into(),
                    variable: rate,
                },
                Binding {
                    member: "speedMultiplier".into(),
                    variable: multiplier,
                },
                Binding {
                    member: "enable".into(),
                    variable: enabled,
                },
            ],
        ];
        let mut i = instance(g);
        assert!(i.character_rotations().is_empty());
        i.handle_event("On", &mut durations);
        let r = i.character_rotations();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].degrees_per_second, -45.0);
        assert_eq!(r[0].speed_multiplier, 0.5);
        assert_eq!(r[0].axis, glam::Vec4::new(0.0, 0.0, 1.0, 0.0));
        i.set_variable("Rate", 30.0);
        i.set_variable("Multiplier", -2.0);
        assert_eq!(i.character_rotations()[0].degrees_per_second, 30.0);
        assert_eq!(i.character_rotations()[0].speed_multiplier, -2.0);
        i.set_variable("Enabled", 0.0);
        assert!(i.character_rotations().is_empty());
        i.set_variable("Enabled", f32::NAN);
        assert!(i.character_rotations().is_empty());
        i.set_variable("Enabled", 1.0);
        assert_eq!(i.character_rotations().len(), 1);
        i.handle_event("Off", &mut durations);
        assert!(i.character_rotations().is_empty());
    }

    #[test]
    fn character_turn_scales_rate_by_multiplier_axis_and_time() {
        let turn = |rate: f32, mult: f32, axis: glam::Vec4, dt: f32| {
            let mut g = BehaviorGraph::new(
                "Rotation",
                Some(0),
                vec![Generator::Wrap {
                    name: "Wrapped".into(),
                    class: "hkbModifierGenerator".into(),
                    child: None,
                    modifier: Some(0),
                }],
                vec![],
            );
            g.modifiers = vec![Modifier::RotateCharacter(RotateCharacter {
                enabled: true,
                degrees_per_second: rate,
                speed_multiplier: mult,
                axis,
            })];
            g.modifier_bindings = vec![vec![]];
            instance(g).character_turn(dt)
        };
        let up = glam::Vec4::Z;
        assert!((turn(90.0, 1.0, up, 1.0) - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        assert!((turn(90.0, 0.5, up, 0.5) - std::f32::consts::FRAC_PI_2 / 4.0).abs() < 1e-5);
        assert!(turn(-90.0, 1.0, up, 1.0) < 0.0);
        // A downward axis reverses the turn; a longer one is normalized; a horizontal or
        // zero one does not yaw.
        assert!(turn(90.0, 1.0, -up, 1.0) < 0.0);
        let long = glam::Vec4::new(0.0, 0.0, 4.0, 0.0);
        assert!((turn(90.0, 1.0, long, 1.0) - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        assert_eq!(turn(90.0, 1.0, glam::Vec4::X, 1.0), 0.0);
        assert_eq!(turn(90.0, 1.0, glam::Vec4::ZERO, 1.0), 0.0);
        assert_eq!(turn(f32::NAN, 1.0, up, 1.0), 0.0);
    }

    #[test]
    fn character_rotations_retain_authored_inputs_and_omit_unsupported_bindings() {
        for case in 0..5 {
            let enabled = case != 1;
            let mut g = BehaviorGraph::new(
                "Rotation",
                Some(0),
                vec![Generator::Wrap {
                    name: "Wrapped".into(),
                    class: "hkbModifierGenerator".into(),
                    child: None,
                    modifier: Some(0),
                }],
                vec![],
            );
            g.modifiers = vec![Modifier::RotateCharacter(RotateCharacter {
                enabled,
                degrees_per_second: -60.0,
                speed_multiplier: 0.75,
                axis: glam::Vec4::new(2.0, 3.0, 4.0, 5.0),
            })];
            let axis = g.add_variable("Axis", VarType::Real, 1.0);
            g.modifier_bindings = vec![if case == 2 {
                vec![Binding {
                    member: "axisOfRotation".into(),
                    variable: axis,
                }]
            } else {
                vec![]
            }];
            g.modifier_property_bindings = vec![match case {
                3 => vec![PropertyBinding {
                    member: "axisOfRotation".into(),
                    property: "Axis".into(),
                }],
                4 => vec![PropertyBinding {
                    member: "degreesPerSecond".into(),
                    property: "MissingRate".into(),
                }],
                _ => vec![],
            }];
            let r = instance(g).character_rotations();
            if case == 0 {
                assert_eq!(r.len(), 1);
                assert_eq!(r[0].degrees_per_second, -60.0);
                assert_eq!(r[0].speed_multiplier, 0.75);
                assert_eq!(r[0].axis, glam::Vec4::new(2.0, 3.0, 4.0, 5.0));
            } else {
                assert!(r.is_empty());
            }
        }
    }

    #[test]
    fn character_rotation_properties_supply_inputs_with_variable_precedence() {
        let mut g = BehaviorGraph::new(
            "Rotation",
            Some(0),
            vec![Generator::Wrap {
                name: "Wrapped".into(),
                class: "hkbModifierGenerator".into(),
                child: None,
                modifier: Some(0),
            }],
            vec![],
        );
        g.modifiers = vec![Modifier::RotateCharacter(RotateCharacter {
            enabled: false,
            degrees_per_second: 90.0,
            speed_multiplier: 1.0,
            axis: glam::Vec4::Z,
        })];
        let multiplier = g.add_variable("Multiplier", VarType::Real, -0.25);
        g.modifier_bindings = vec![vec![Binding {
            member: "speedMultiplier".into(),
            variable: multiplier,
        }]];
        g.modifier_property_bindings = vec![vec![
            PropertyBinding {
                member: "enable".into(),
                property: "Enabled".into(),
            },
            PropertyBinding {
                member: "degreesPerSecond".into(),
                property: "Rate".into(),
            },
            PropertyBinding {
                member: "speedMultiplier".into(),
                property: "Multiplier".into(),
            },
        ]];
        let mut character = Character::default();
        character.scalar_properties = HashMap::from([
            ("enabled".into(), 1.0),
            ("rate".into(), -120.0),
            ("multiplier".into(), 2.0),
        ]);
        let mut i = Instance::new(
            Shared::new(Arc::new(Project {
                graphs: vec![("root.hkx".into(), g)],
                character: Some(character),
            })),
            1,
        );
        i.update(0.0, &mut durations);
        let r = i.character_rotations();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].degrees_per_second, -120.0);
        assert_eq!(r[0].speed_multiplier, -0.25);
        assert_eq!(
            i.variable("Rate"),
            None,
            "property stays separate from variables"
        );
        i.set_variable("Multiplier", 0.5);
        assert_eq!(i.character_rotations()[0].speed_multiplier, 0.5);
    }

    #[test]
    fn twists_resolve_angle_enable_and_event_driven_activation() {
        let mut g = BehaviorGraph::new(
            "Twist",
            Some(0),
            vec![
                Generator::Wrap {
                    name: "Wrapped".into(),
                    class: "hkbModifierGenerator".into(),
                    child: Some(1),
                    modifier: Some(0),
                },
                clip("Loop", ClipMode::Looping, vec![]),
            ],
            vec!["On".into(), "Off".into()],
        );
        let angle = g.add_variable("Angle", VarType::Real, 20.0);
        let enabled = g.add_variable("Enabled", VarType::Bool, 1.0);
        g.modifiers = vec![
            Modifier::EventDriven {
                child: Some(1),
                activate: 0,
                deactivate: 1,
                active_by_default: false,
            },
            Modifier::Twist(Twist {
                enabled: false,
                axis: glam::Vec3::X,
                angle_degrees: 5.0,
                start_bone: 1,
                end_bone: 1,
                set_angle_method: 0,
                axis_coordinates: 0,
                additive: true,
            }),
        ];
        g.modifier_bindings = vec![
            vec![],
            vec![
                Binding {
                    member: "twistAngle".into(),
                    variable: angle,
                },
                Binding {
                    member: "enable".into(),
                    variable: enabled,
                },
            ],
        ];
        let mut i = instance(g);
        assert!(i.twists().is_empty());
        i.handle_event("On", &mut durations);
        assert_eq!(i.twists()[0].angle_degrees, 20.0);
        i.set_variable("Angle", -40.0);
        assert_eq!(i.twists()[0].angle_degrees, -40.0);
        i.set_variable("Enabled", 0.0);
        assert!(i.twists().is_empty());
        i.set_variable("Enabled", 1.0);
        assert_eq!(i.twists().len(), 1);
        i.handle_event("Off", &mut durations);
        assert!(i.twists().is_empty());
    }

    #[test]
    fn character_properties_gate_updates_and_poses_without_becoming_variables() {
        fn character_instance(enabled: bool) -> Instance {
            let mut g = BehaviorGraph::new(
                "Properties",
                Some(0),
                vec![Generator::Wrap {
                    name: "Wrapped".into(),
                    class: "hkbModifierGenerator".into(),
                    child: None,
                    modifier: Some(0),
                }],
                vec![],
            );
            g.add_variable("Result", VarType::Real, 0.0);
            g.modifiers = vec![
                Modifier::List(vec![1, 2]),
                Modifier::Expressions(vec!["Result = 7".into()]),
                Modifier::Twist(Twist {
                    enabled: true,
                    axis: glam::Vec3::Z,
                    angle_degrees: 9.0,
                    start_bone: 0,
                    end_bone: 0,
                    set_angle_method: 0,
                    axis_coordinates: 0,
                    additive: true,
                }),
            ];
            g.modifier_bindings = vec![vec![], vec![], vec![]];
            let gate = || PropertyBinding {
                member: "enable".into(),
                property: "ISMALE".into(),
            };
            g.modifier_property_bindings = vec![
                vec![],
                vec![gate()],
                vec![
                    gate(),
                    PropertyBinding {
                        member: "twistAngle".into(),
                        property: "angle".into(),
                    },
                ],
            ];
            let character = Character {
                scalar_properties: [
                    ("ismale".into(), f32::from(enabled)),
                    ("angle".into(), -25.0),
                ]
                .into_iter()
                .collect(),
                ..Default::default()
            };
            let project = Project {
                graphs: vec![("root.hkx".into(), g)],
                character: Some(character),
            };
            Instance::new(Shared::new(Arc::new(project)), 1)
        }
        let mut enabled = character_instance(true);
        let mut disabled = character_instance(false);
        enabled.update(0.1, &mut durations);
        disabled.update(0.1, &mut durations);
        assert_eq!(enabled.variable("Result"), Some(7.0));
        assert_eq!(disabled.variable("Result"), Some(0.0));
        assert_eq!(enabled.twists()[0].angle_degrees, -25.0);
        assert!(disabled.twists().is_empty());
        assert!(!enabled.set_variable("IsMale", 0.0));
        assert_eq!(enabled.variable("IsMale"), None);
        assert_eq!(enabled.twists().len(), 1);
    }

    #[test]
    fn scalar_modifier_properties_supply_inputs_but_do_not_receive_outputs() {
        let mut g = BehaviorGraph::new(
            "Properties",
            Some(0),
            vec![Generator::Wrap {
                name: "Wrapped".into(),
                class: "hkbModifierGenerator".into(),
                child: None,
                modifier: Some(0),
            }],
            vec![],
        );
        let output = g.add_variable("SpeedOut", VarType::Real, 0.0);
        g.modifiers = vec![Modifier::SpeedSampler { goal_speed: 1.0 }];
        g.modifier_bindings = vec![vec![Binding {
            member: "speedOut".into(),
            variable: output,
        }]];
        g.modifier_property_bindings = vec![vec![
            PropertyBinding {
                member: "goalSpeed".into(),
                property: "speed".into(),
            },
            PropertyBinding {
                member: "speedOut".into(),
                property: "unchanged".into(),
            },
        ]];
        let character = Character {
            scalar_properties: [("speed".into(), 42.0), ("unchanged".into(), 9.0)]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let mut i = Instance::new(
            Shared::new(Arc::new(Project {
                graphs: vec![("root.hkx".into(), g)],
                character: Some(character),
            })),
            1,
        );
        i.update(0.1, &mut durations);
        assert_eq!(i.variable("SpeedOut"), Some(42.0));
        assert_eq!(
            i.shared
                .project
                .character
                .as_ref()
                .unwrap()
                .scalar_properties["unchanged"],
            9.0
        );
        assert_eq!(
            i.bound_members(0, 0)
                .find(|(m, _)| *m == "speedOut")
                .unwrap()
                .1,
            42.0
        );
    }

    #[test]
    fn twists_honor_unbound_disable_and_reject_unsupported_bindings() {
        let t = Twist {
            enabled: false,
            axis: glam::Vec3::X,
            angle_degrees: 30.0,
            start_bone: 0,
            end_bone: 0,
            set_angle_method: 0,
            axis_coordinates: 0,
            additive: true,
        };
        for bound in [false, true] {
            let mut g = BehaviorGraph::new(
                "Twist",
                Some(0),
                vec![Generator::Wrap {
                    name: "Wrapped".into(),
                    class: "hkbModifierGenerator".into(),
                    child: None,
                    modifier: Some(0),
                }],
                vec![],
            );
            let mut t = t.clone();
            t.enabled = bound;
            g.modifiers = vec![Modifier::Twist(t)];
            let v = g.add_variable("Bone", VarType::Real, f32::NAN);
            g.modifier_bindings = vec![if bound {
                vec![Binding {
                    member: "startBoneIndex".into(),
                    variable: v,
                }]
            } else {
                vec![]
            }];
            assert!(instance(g).twists().is_empty());
        }
    }

    fn time(i: &Instance) -> f32 {
        (i.samples()[0].time * 100.0).round() / 100.0
    }

    #[test]
    fn state_change_event_reaches_the_destination_and_preserves_payload() {
        let mut g = graph();
        let changed = g.events.len() as i32;
        g.events.push("Changed".into());
        if let Generator::StateMachine {
            change_event,
            states,
            ..
        } = &mut g.generators[0]
        {
            *change_event = Some(EventProperty {
                event: changed,
                payload: Some("authored payload".into()),
            });
            // A listener in the destination immediately continues to the loop.
            states[1].transitions = vec![Transition::new(changed, 2, None)];
        }
        let mut i = instance(g);
        assert!(i.handle_event("Sit", &mut durations));
        assert_eq!(playing(&i), [("Loop".into(), 1.0)]);
        // The destination's listener takes the first; nothing is left for the second.
        assert_eq!(
            i.take_raised(),
            vec![
                Raised {
                    event: "Changed".into(),
                    payload: Some("authored payload".into()),
                    taken: true,
                },
                Raised {
                    event: "Changed".into(),
                    payload: Some("authored payload".into()),
                    taken: false,
                },
            ]
        );
    }

    #[test]
    fn state_change_event_waits_for_initiation_and_fires_at_blend_start() {
        let mut g = windowed(false);
        let changed = g.events.len() as i32;
        g.events.push("Changed".into());
        if let Generator::StateMachine {
            change_event,
            states,
            ..
        } = &mut g.generators[0]
        {
            *change_event = Some(EventProperty {
                event: changed,
                payload: None,
            });
            states[0].transitions[0].blend = Some(0.5);
        }
        let mut i = instance(g);
        i.take_raised();
        assert!(i.handle_event("Out", &mut durations));
        assert!(i.take_raised().is_empty());
        i.update(1.0, &mut durations);
        assert_eq!(
            i.take_raised()
                .iter()
                .filter(|e| e.event == "Changed")
                .count(),
            1
        );
        i.update(0.25, &mut durations);
        assert_eq!(playing(&i), [("Loop".into(), 0.5), ("Exit".into(), 0.5)]);
        assert!(i.take_raised().is_empty());
    }

    #[test]
    fn state_change_event_maps_from_a_referenced_graph() {
        let root = BehaviorGraph::new(
            "Root",
            Some(0),
            vec![Generator::Reference {
                name: "Ref".into(),
                behavior: "g".into(),
            }],
            vec!["Unrelated".into(), "Changed".into()],
        );
        let mut g = graph();
        let changed = g.events.len() as i32;
        g.events.push("Changed".into());
        if let Generator::StateMachine { change_event, .. } = &mut g.generators[0] {
            *change_event = Some(EventProperty {
                event: changed,
                payload: None,
            });
        }
        let shared = Shared::new(Arc::new(Project {
            graphs: vec![("root".into(), root), ("g".into(), g)],
            character: None,
        }));
        let mut i = Instance::new(shared, 1);
        i.update(0.0, &mut durations);
        assert!(i.handle_event("Sit", &mut durations));
        assert_eq!(
            i.take_raised(),
            vec![Raised {
                event: "Changed".into(),
                payload: None,
                taken: false,
            }]
        );
        i.update(1.1, &mut durations); // The clip-end trigger commits another transition.
        assert_eq!(playing(&i), [("Loop".into(), 1.0)]);
        assert_eq!(
            i.take_raised()
                .iter()
                .filter(|e| e.event == "Changed")
                .count(),
            1
        );
    }

    #[test]
    fn current_state_output_reaches_child_start_states() {
        let mut g = BehaviorGraph::new(
            "G",
            Some(0),
            vec![
                Generator::StateMachine {
                    name: "Parent".into(),
                    start: 42,
                    start_variable: None,
                    start_mode: StartMode::Default,
                    sync_variable: None,
                    change_event: None,
                    states: vec![
                        state(42, 1, vec![Transition::new(0, 7, None)]),
                        state(7, 1, vec![]),
                    ],
                    wildcards: vec![],
                },
                Generator::StateMachine {
                    name: "Child".into(),
                    start: 7,
                    start_variable: Some(0),
                    start_mode: StartMode::Default,
                    sync_variable: None,
                    change_event: None,
                    states: vec![state(7, 2, vec![]), state(42, 3, vec![])],
                    wildcards: vec![],
                },
                clip("Seven", ClipMode::Looping, vec![]),
                clip("FortyTwo", ClipMode::Looping, vec![]),
            ],
            vec!["Change".into()],
        );
        let v = g.add_variable("ParentState", VarType::Int, -1.0);
        g.bindings[0].push(Binding {
            member: "currentStateId".into(),
            variable: v,
        });
        let mut i = instance(g);
        assert_eq!(i.variable("ParentState"), Some(42.0));
        assert_eq!(playing(&i), [("FortyTwo".into(), 1.0)]);
        assert!(i.handle_event("Change", &mut durations));
        assert_eq!(i.variable("ParentState"), Some(7.0));
        assert_eq!(playing(&i), [("Seven".into(), 1.0)]);
    }

    #[test]
    fn current_state_output_waits_for_pending_transition_but_not_blend() {
        let mut g = windowed(false);
        let v = g.add_variable("State", VarType::Int, -1.0);
        g.bindings[0].push(Binding {
            member: "currentStateId".into(),
            variable: v,
        });
        if let Generator::StateMachine { states, .. } = &mut g.generators[0] {
            states[0].transitions[0].blend = Some(0.5);
        }
        let mut i = instance(g);
        assert_eq!(i.variable("State"), Some(0.0));
        assert!(i.handle_event("Out", &mut durations));
        assert_eq!(i.variable("State"), Some(0.0));
        i.update(1.0, &mut durations); // Open trigger starts the pending transition.
        assert_eq!(i.variable("State"), Some(1.0));
        i.update(0.25, &mut durations);
        assert_eq!(playing(&i), [("Loop".into(), 0.5), ("Exit".into(), 0.5)]);
        assert_eq!(i.variable("State"), Some(1.0));
    }

    #[test]
    fn current_state_output_maps_referenced_graph_variables() {
        let mut root = BehaviorGraph::new(
            "Root",
            Some(0),
            vec![Generator::Reference {
                name: "Ref".into(),
                behavior: "g".into(),
            }],
            vec![],
        );
        root.add_variable("Unrelated", VarType::Int, 123.0);
        let mut g = graph();
        let v = g.add_variable("State", VarType::Int, -1.0);
        g.bindings[0].push(Binding {
            member: "currentStateId".into(),
            variable: v,
        });
        // An invalid authored start falls back to the first state's actual ID.
        if let Generator::StateMachine { start, .. } = &mut g.generators[0] {
            *start = 999;
        }
        let shared = Shared::new(Arc::new(Project {
            graphs: vec![("root".into(), root), ("g".into(), g)],
            character: None,
        }));
        let mut i = Instance::new(shared, 1);
        i.update(0.0, &mut durations);
        assert_eq!(i.variable("State"), Some(0.0));
        assert!(i.handle_event("Sit", &mut durations));
        assert_eq!(i.variable("State"), Some(1.0));
        i.update(1.1, &mut durations); // Clip-end trigger advances to the loop.
        assert_eq!(i.variable("State"), Some(2.0));
        assert_eq!(i.variable("Unrelated"), Some(123.0));
    }

    #[test]
    fn user_controlled_clips_hold_their_fraction() {
        // A sarcophagus lid rests on its trigger clip's first frame.
        let mut i = one_clip(ClipMode::UserControlled, 0.0);
        i.update(0.7, &mut durations);
        i.update(3.0, &mut durations);
        assert_eq!(time(&i), 0.0);
        let mut i = one_clip(ClipMode::UserControlled, 0.25);
        i.update(0.7, &mut durations);
        assert_eq!(time(&i), 0.5);
    }

    #[test]
    fn ping_pong_clips_turn_round() {
        let mut i = one_clip(ClipMode::PingPong, 0.0);
        i.update(1.5, &mut durations);
        assert_eq!(time(&i), 1.5);
        // Past the end by 1 s: back 1 s from it.
        i.update(1.5, &mut durations);
        assert_eq!(time(&i), 1.0);
        i.update(0.5, &mut durations);
        assert_eq!(time(&i), 0.5);
    }

    /// A machine whose state 0 plays `first` and state 1 a single-play clip, and
    /// whose event `Again` leads back into state 0 over half a second.
    fn self_transition(first: ClipMode, mode: SelfTransitionMode) -> Instance {
        instance(self_transition_graph(first, mode))
    }

    fn self_transition_graph(first: ClipMode, mode: SelfTransitionMode) -> BehaviorGraph {
        let mut again = Transition::new(0, 0, None);
        again.blend = Some(0.5);
        again.self_mode = mode;
        let gens = vec![
            Generator::StateMachine {
                name: "Root".into(),
                start: 0,
                start_variable: None,
                start_mode: Default::default(),
                sync_variable: None,
                change_event: None,
                states: vec![state(0, 1, vec![again]), state(1, 2, vec![])],
                wildcards: vec![],
            },
            clip("Loop", first, vec![]),
            clip("Once", ClipMode::SinglePlay, vec![]),
        ];
        BehaviorGraph::new("G", Some(0), gens, vec!["Again".into()])
    }

    fn self_mode_property_graph(first: ClipMode) -> BehaviorGraph {
        let mut g = self_transition_graph(first, SelfTransitionMode::Blend);
        let Generator::StateMachine { states, .. } = &mut g.generators[0] else {
            unreachable!()
        };
        states[0].transitions[0].self_mode_property = Some("SELFMODE".into());
        g
    }

    #[test]
    fn transition_self_mode_properties_are_per_character_and_read_only() {
        for (mode, clip_mode, count, sample_time, changes) in [
            (0.0, ClipMode::Looping, 1, 1.25, 0),
            (0.0, ClipMode::SinglePlay, 2, 0.25, 1),
            (1.0, ClipMode::SinglePlay, 1, 1.25, 0),
            (2.0, ClipMode::Looping, 1, 0.25, 1),
            (3.0, ClipMode::Looping, 2, 0.25, 1),
        ] {
            let mut i =
                property_instance(self_mode_property_graph(clip_mode), &[("selfmode", mode)]);
            i.update(1.0, &mut durations);
            assert!(i.handle_event("Again", &mut durations));
            i.update(0.25, &mut durations);
            let samples = i.samples();
            assert_eq!(samples.len(), count);
            assert!(samples.iter().any(|s| (s.time - sample_time).abs() < 1e-5));
            assert_eq!(i.changes(), changes);
            assert!(!i.set_variable("SelfMode", 7.0));
            assert_eq!(i.variable("SelfMode"), None);
            assert_eq!(
                i.shared
                    .project
                    .character
                    .as_ref()
                    .unwrap()
                    .scalar_properties["selfmode"],
                mode
            );
        }
    }

    #[test]
    fn unavailable_or_invalid_transition_self_modes_keep_authored_mode() {
        let graph = || self_mode_property_graph(ClipMode::Looping);
        let mut non_scalar = property_instance(graph(), &[]);
        Arc::get_mut(&mut Arc::get_mut(&mut non_scalar.shared).unwrap().project)
            .unwrap()
            .character
            .as_mut()
            .unwrap()
            .bone_weights
            .insert("selfmode".into(), vec![2.0]);
        let mut instances = vec![
            instance(graph()),
            property_instance(graph(), &[]),
            non_scalar,
        ];
        // An unresolved variable index preserves the authored BLEND, without
        // reading either enum zero or the duplicate CONTINUE property.
        let mut invalid_variable = graph();
        let Generator::StateMachine { states, .. } = &mut invalid_variable.generators[0] else {
            unreachable!()
        };
        states[0].transitions[0].self_mode_variable = Some(99);
        instances.push(property_instance(invalid_variable, &[("selfmode", 1.0)]));
        for value in [
            -1.0,
            0.5,
            4.0,
            256.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            instances.push(property_instance(graph(), &[("selfmode", value)]));
        }
        for mut i in instances {
            i.update(1.0, &mut durations);
            assert!(i.handle_event("Again", &mut durations));
            i.update(0.25, &mut durations);
            assert_eq!(playing(&i), [("Loop".into(), 0.5), ("Loop".into(), 0.5)]);
        }
    }

    #[test]
    fn transition_self_mode_variables_win_at_pending_commit() {
        for value in [2.0, f32::NAN] {
            let mut g = self_mode_property_graph(ClipMode::Looping);
            let variable = g.add_variable("Mode", VarType::Real, 1.0);
            let Generator::StateMachine { states, .. } = &mut g.generators[0] else {
                unreachable!()
            };
            let t = &mut states[0].transitions[0];
            t.self_mode_variable = Some(variable);
            t.initiate = Some(Interval {
                enter_event: -1,
                exit_event: -1,
                enter_time: 1.0,
                exit_time: 0.0,
            });
            let mut i = property_instance(g, &[("selfmode", 1.0)]);
            i.update(0.5, &mut durations);
            assert!(i.handle_event("Again", &mut durations));
            assert_eq!(i.changes(), 0);
            assert!(i.set_variable("Mode", value));
            i.update(0.5, &mut durations);
            assert_eq!(i.changes(), 1);
            // After commit, changes to the input do not alter the chosen restart.
            assert!(i.set_variable("Mode", 1.0));
            i.update(0.25, &mut durations);
            if value.is_nan() {
                assert_eq!(playing(&i), [("Loop".into(), 0.5), ("Loop".into(), 0.5)]);
            } else {
                assert_eq!(playing(&i), [("Loop".into(), 1.0)]);
                assert_eq!(time(&i), 0.25);
            }
        }
    }

    #[test]
    fn self_transition_modes_continue_reset_or_blend() {
        use SelfTransitionMode::*;
        let again = |first, mode| {
            let mut i = self_transition(first, mode);
            i.update(1.0, &mut durations);
            assert!(i.handle_event("Again", &mut durations));
            i.update(0.25, &mut durations);
            playing(&i)
        };
        // Continue and a looping state: it plays on, 1.25 s in.
        let mut i = self_transition(ClipMode::Looping, Continue);
        i.update(1.0, &mut durations);
        i.handle_event("Again", &mut durations);
        i.update(0.25, &mut durations);
        assert_eq!(playing(&i), [("Loop".into(), 1.0)]);
        assert_eq!(time(&i), 1.25);
        assert_eq!(i.changes(), 0);
        // Reset restarts at once, with no blend.
        let mut i = self_transition(ClipMode::Looping, Reset);
        i.update(1.0, &mut durations);
        i.handle_event("Again", &mut durations);
        i.update(0.25, &mut durations);
        assert_eq!(playing(&i), [("Loop".into(), 1.0)]);
        assert_eq!(time(&i), 0.25);
        // Blend restarts, the old state fading out.
        assert_eq!(
            again(ClipMode::Looping, Blend),
            [("Loop".into(), 0.5), ("Loop".into(), 0.5)]
        );
        // Continue if cyclic: a loop carries on, a single play blends.
        assert_eq!(
            again(ClipMode::Looping, ContinueIfCyclicBlendIfAcyclic),
            [("Loop".into(), 1.0)]
        );
        assert_eq!(
            again(ClipMode::SinglePlay, ContinueIfCyclicBlendIfAcyclic).len(),
            2
        );
    }

    /// State 0 is a machine of its own (`I0` -> `I1` on `Go`); `Leave` blends
    /// out of it for a second into a clip.
    fn leaving(mode: EventMode) -> Instance {
        instance(leaving_graph(mode))
    }

    fn leaving_graph(mode: EventMode) -> BehaviorGraph {
        let mut leave = Transition::new(0, 1, None);
        leave.blend = Some(1.0);
        leave.event_mode = mode;
        let gens = vec![
            Generator::StateMachine {
                name: "Root".into(),
                start: 0,
                start_variable: None,
                start_mode: Default::default(),
                sync_variable: None,
                change_event: None,
                states: vec![state(0, 1, vec![leave]), state(1, 4, vec![])],
                wildcards: vec![],
            },
            Generator::StateMachine {
                name: "Inner".into(),
                start: 0,
                start_variable: None,
                start_mode: Default::default(),
                sync_variable: None,
                change_event: None,
                states: vec![
                    state(0, 2, vec![Transition::new(1, 1, None)]),
                    state(1, 3, vec![]),
                ],
                wildcards: vec![],
            },
            clip("I0", ClipMode::Looping, vec![]),
            clip("I1", ClipMode::Looping, vec![]),
            clip("B", ClipMode::Looping, vec![]),
        ];
        BehaviorGraph::new("G", Some(0), gens, vec!["Leave".into(), "Go".into()])
    }

    #[test]
    fn event_mode_lets_the_state_being_left_hear_events_when_asked() {
        for (mode, heard) in [
            (EventMode::Default, "I0"),
            (EventMode::IgnoreFromGenerator, "I0"),
            (EventMode::ProcessAll, "I1"),
        ] {
            let mut i = leaving(mode);
            assert!(i.handle_event("Leave", &mut durations));
            i.update(0.25, &mut durations);
            i.handle_event("Go", &mut durations);
            i.update(0.25, &mut durations);
            let names: Vec<String> = playing(&i).into_iter().map(|p| p.0).collect();
            assert_eq!(names, [heard, "B"], "{mode:?}");
            // The blend over, the old state is gone for good.
            i.update(1.0, &mut durations);
            assert_eq!(playing(&i), [("B".into(), 1.0)]);
        }
    }

    /// An outer machine leaves its first state on `Stop`; inside it, `Go`
    /// cross-fades for a second from clip `A`, which raises `Stop` half a
    /// second in, to `B` (a chained attack and its outgoing clip's
    /// `attackStop`).
    fn outgoing_raise_graph(mode: EventMode) -> BehaviorGraph {
        let mut go = Transition::new(0, 1, None);
        go.blend = Some(1.0);
        go.event_mode = mode;
        let stop = Trigger {
            time: 0.5,
            from_end: false,
            event: 1,
            payload: None,
        };
        let gens = vec![
            Generator::StateMachine {
                name: "Outer".into(),
                start: 0,
                start_variable: None,
                start_mode: Default::default(),
                sync_variable: None,
                change_event: None,
                states: vec![
                    state(0, 1, vec![Transition::new(1, 1, None)]),
                    state(1, 4, vec![]),
                ],
                wildcards: vec![],
            },
            Generator::StateMachine {
                name: "Inner".into(),
                start: 0,
                start_variable: None,
                start_mode: Default::default(),
                sync_variable: None,
                change_event: None,
                states: vec![state(0, 2, vec![go]), state(1, 3, vec![])],
                wildcards: vec![],
            },
            clip("A", ClipMode::SinglePlay, vec![stop]),
            clip("B", ClipMode::SinglePlay, vec![]),
            clip("Ready", ClipMode::Looping, vec![]),
        ];
        BehaviorGraph::new("G", Some(0), gens, vec!["Go".into(), "Stop".into()])
    }

    #[test]
    fn a_deaf_state_being_left_raises_events_to_the_engine_only() {
        for (mode, outer_left) in [
            (EventMode::Default, false),
            (EventMode::IgnoreFromGenerator, false),
            (EventMode::ProcessAll, true),
        ] {
            let mut i = instance(outgoing_raise_graph(mode));
            i.update(0.1, &mut durations);
            assert!(i.handle_event("Go", &mut durations));
            // A passes 0.5 s while it fades out.
            i.update(0.6, &mut durations);
            let raised: Vec<String> = i.take_raised().into_iter().map(|r| r.event).collect();
            assert!(raised.iter().any(|e| e == "Stop"), "{mode:?}: {raised:?}");
            let states = i.active_states();
            assert_eq!(
                states
                    .iter()
                    .any(|s| s == "s1" && !states.contains(&"s0".to_owned())),
                outer_left,
                "{mode:?}: {states:?}"
            );
        }
        // The state entered still drives the machines with what it raises.
        let mut g = outgoing_raise_graph(EventMode::Default);
        if let Generator::Clip { triggers, .. } = &mut g.generators[3] {
            triggers.push(Trigger {
                time: 0.2,
                from_end: false,
                event: 1,
                payload: None,
            });
        }
        let mut i = instance(g);
        i.update(0.1, &mut durations);
        assert!(i.handle_event("Go", &mut durations));
        i.update(0.3, &mut durations);
        assert!(playing(&i).iter().any(|p| p.0 == "Ready"));
    }

    fn event_mode_property_graph() -> BehaviorGraph {
        let mut g = leaving_graph(EventMode::ProcessAll);
        let Generator::StateMachine { states, .. } = &mut g.generators[0] else {
            unreachable!()
        };
        states[0].transitions[0].event_mode_property = Some("EVENTMODE".into());
        g
    }

    fn assert_leaving_hears(i: &mut Instance, heard: &str) {
        i.update(0.25, &mut durations);
        i.handle_event("Go", &mut durations);
        let names: Vec<String> = playing(i).into_iter().map(|p| p.0).collect();
        assert_eq!(names, [heard, "B"]);
        i.update(1.0, &mut durations);
        assert_eq!(playing(i), [("B".into(), 1.0)]);
    }

    #[test]
    fn transition_event_mode_properties_resolve_per_character_and_stay_read_only() {
        for (value, heard) in [(0.0, "I0"), (1.0, "I1"), (2.0, "I0"), (3.0, "I0")] {
            let mut i = property_instance(event_mode_property_graph(), &[("eventmode", value)]);
            assert!(i.handle_event("Leave", &mut durations));
            assert_leaving_hears(&mut i, heard);
            assert!(!i.set_variable("EventMode", 1.0));
            assert_eq!(i.variable("EventMode"), None);
            assert_eq!(
                i.shared
                    .project
                    .character
                    .as_ref()
                    .unwrap()
                    .scalar_properties["eventmode"],
                value
            );
        }
    }

    #[test]
    fn unavailable_or_invalid_transition_event_modes_keep_authored_mode() {
        let graph = event_mode_property_graph;
        let mut non_scalar = property_instance(graph(), &[]);
        Arc::get_mut(&mut Arc::get_mut(&mut non_scalar.shared).unwrap().project)
            .unwrap()
            .character
            .as_mut()
            .unwrap()
            .bone_weights
            .insert("eventmode".into(), vec![0.0]);
        let mut instances = vec![
            instance(graph()),
            property_instance(graph(), &[]),
            non_scalar,
        ];
        let mut invalid_variable = graph();
        let Generator::StateMachine { states, .. } = &mut invalid_variable.generators[0] else {
            unreachable!()
        };
        states[0].transitions[0].event_mode_variable = Some(99);
        instances.push(property_instance(invalid_variable, &[("eventmode", 0.0)]));
        for value in [
            -1.0,
            0.5,
            4.0,
            256.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            instances.push(property_instance(graph(), &[("eventmode", value)]));
        }
        for mut i in instances {
            assert!(i.handle_event("Leave", &mut durations));
            assert_leaving_hears(&mut i, "I1");
        }
    }

    #[test]
    fn transition_event_mode_variables_win_at_pending_commit_and_remain_fixed() {
        for (value, heard) in [(0.0, "I0"), (1.0, "I1"), (f32::NAN, "I1")] {
            let mut g = event_mode_property_graph();
            let variable = g.add_variable("Mode", VarType::Real, 0.0);
            let Generator::StateMachine { states, .. } = &mut g.generators[0] else {
                unreachable!()
            };
            let t = &mut states[0].transitions[0];
            t.event_mode_variable = Some(variable);
            t.initiate = Some(Interval {
                enter_event: -1,
                exit_event: -1,
                enter_time: 1.0,
                exit_time: 0.0,
            });
            let mut i = property_instance(g, &[("eventmode", 2.0)]);
            assert!(i.handle_event("Leave", &mut durations));
            assert_eq!(i.changes(), 0);
            assert!(i.set_variable("Mode", value));
            i.update(1.0, &mut durations);
            assert_eq!(i.changes(), 1);
            assert!(i.set_variable("Mode", if value == 0.0 { 1.0 } else { 0.0 }));
            assert_leaving_hears(&mut i, heard);
        }
    }

    #[test]
    fn sit_loop_and_stand_with_blend() {
        let mut i = instance(graph());
        assert_eq!(playing(&i), [("Idle".into(), 1.0)]);
        assert!(i.handle_event("Sit", &mut durations));
        assert_eq!(playing(&i), [("Enter".into(), 1.0)]);
        // Half way through the enter clip its draw trigger fires.
        i.update(0.6, &mut durations);
        assert_eq!(
            i.take_raised(),
            [Raised {
                event: "Draw".into(),
                payload: Some("Tankard".into()),
                taken: false,
            }]
        );
        // Its end trigger moves on to the loop.
        i.update(0.5, &mut durations);
        assert_eq!(playing(&i), [("Loop".into(), 1.0)]);
        assert!(
            !i.handle_event("Sit", &mut durations),
            "no transition on Sit from the loop"
        );
        // Stand blends over 0.5 s.
        i.update(1.0, &mut durations);
        assert!(i.handle_event("Stand", &mut durations));
        i.update(0.25, &mut durations);
        assert_eq!(playing(&i), [("Loop".into(), 0.5), ("Exit".into(), 0.5)]);
        i.update(0.3, &mut durations);
        // Exit ended (0.55 s > 0.5 s): back to idle.
        assert_eq!(playing(&i), [("Idle".into(), 1.0)]);
        assert_eq!(i.active_states(), ["s0"]);
    }

    #[test]
    fn condition_transitions_and_variables() {
        let mut g = graph();
        let speed = g.add_variable("Speed", VarType::Real, 0.0);
        let _ = speed;
        // Idle -> loop (state 2) when Speed > 1, no event.
        if let Generator::StateMachine { states, .. } = &mut g.generators[0] {
            let mut t = Transition::new(-1, 2, None);
            t.condition = Some("Speed > 1".into());
            states[0].transitions.push(t);
        }
        let mut i = instance(g);
        i.update(0.1, &mut durations);
        assert_eq!(i.active_states(), ["s0"]);
        assert!(i.set_variable("speed", 2.0));
        i.update(0.1, &mut durations);
        assert_eq!(i.active_states(), ["s2"]);
    }

    #[test]
    fn parametric_blend_and_reverse_clip() {
        // A parametric blend of three clips at 0, 1 and 2 driven by Direction.
        let child = |g, w| BlendChild {
            generator: Some(g),
            weight: w,
            weight_variable: None,
            weight_property: None,
            bone_weights: None,
            bone_weights_property: None,
        };
        let mut back = clip("Back", ClipMode::SinglePlay, vec![]);
        if let Generator::Clip { speed, .. } = &mut back {
            *speed = -1.0;
        }
        let gens = vec![
            Generator::Blender {
                name: "B".into(),
                parameter: 0.0,
                min_cyclic: 0.0,
                max_cyclic: 1.0,
                sync_master_child: -1,
                flags: BLEND_PARAMETRIC,
                children: vec![child(1, 0.0), child(2, 1.0), child(3, 2.0)],
            },
            clip("A", ClipMode::Looping, vec![]),
            back,
            clip("C", ClipMode::Looping, vec![]),
        ];
        let mut g = BehaviorGraph::new("G", Some(0), gens, vec![]);
        let v = g.add_variable("Direction", VarType::Real, 1.5);
        g.bindings[0].push(Binding {
            member: "blendParameter".into(),
            variable: v,
        });
        let mut i = instance(g);
        assert_eq!(playing(&i), [("Back".into(), 0.5), ("C".into(), 0.5)]);
        i.update(0.25, &mut durations);
        let back = i
            .samples()
            .into_iter()
            .find(|s| &*s.animation == "Back")
            .unwrap();
        assert!(
            (back.time - 0.75).abs() < 1e-5,
            "reversed clip runs from its end: {}",
            back.time
        );
    }

    #[test]
    fn global_wildcard_enters_nested_state() {
        // Root: idle (0) and a nested machine (1) whose global wildcard on Kneel
        // leads to its state 7.
        let mut kneel = Transition::new(0, 7, None);
        kneel.flags |= 0x400;
        let gens = vec![
            Generator::StateMachine {
                name: "Root".into(),
                start: 0,
                start_variable: None,
                start_mode: Default::default(),
                sync_variable: None,
                change_event: None,
                states: vec![state(0, 1, vec![]), state(1, 2, vec![])],
                wildcards: vec![],
            },
            clip("Idle", ClipMode::Looping, vec![]),
            Generator::StateMachine {
                name: "Nested".into(),
                start: 5,
                start_variable: None,
                start_mode: Default::default(),
                sync_variable: None,
                change_event: None,
                states: vec![state(5, 3, vec![]), state(7, 4, vec![])],
                wildcards: vec![kneel],
            },
            clip("Other", ClipMode::Looping, vec![]),
            clip("Kneel", ClipMode::Looping, vec![]),
        ];
        let mut i = instance(BehaviorGraph::new("G", Some(0), gens, vec!["Kneel".into()]));
        assert!(i.handle_event("kneel", &mut durations));
        assert_eq!(playing(&i), [("Kneel".into(), 1.0)]);
    }

    /// A loop (0) raising Open at 1 s and Close at 1.5 s of its 2 s cycle, left on
    /// Out for state 1 (an exit clip) within Open .. Close.
    fn windowed(trigger: bool) -> BehaviorGraph {
        let events = ["Out", "Open", "Close", "Kill"].map(String::from).to_vec();
        let at = |time, event| Trigger {
            time,
            from_end: false,
            event,
            payload: None,
        };
        let window = Interval {
            enter_event: 1,
            exit_event: 2,
            enter_time: 0.0,
            exit_time: 0.0,
        };
        let mut out = Transition::new(0, 1, None);
        if trigger {
            out.trigger = Some(window);
        } else {
            out.initiate = Some(window);
        }
        let mut kill = Transition::new(3, 2, None);
        kill.flags |= 0x4;
        kill.blend = Some(0.5);
        let gens = vec![
            Generator::StateMachine {
                name: "Root".into(),
                start: 0,
                start_variable: None,
                start_mode: Default::default(),
                sync_variable: None,
                change_event: None,
                states: vec![
                    state(0, 1, vec![out]),
                    state(1, 2, vec![]),
                    state(2, 3, vec![]),
                ],
                wildcards: vec![kill],
            },
            clip("Loop", ClipMode::Looping, vec![at(1.0, 1), at(1.5, 2)]),
            clip("Exit", ClipMode::Looping, vec![]),
            clip("Dying", ClipMode::Looping, vec![]),
        ];
        BehaviorGraph::new("G", Some(0), gens, events)
    }

    #[test]
    fn initiate_interval_delays_the_transition() {
        let mut i = instance(windowed(false));
        i.update(0.2, &mut durations);
        // Triggered before the window: accepted, but waits for Open.
        assert!(i.handle_event("Out", &mut durations));
        assert_eq!(i.active_states(), ["s0"]);
        i.update(0.5, &mut durations);
        assert_eq!(i.active_states(), ["s0"]);
        i.update(0.4, &mut durations);
        assert_eq!(i.active_states(), ["s1"], "taken when the window opens");
    }

    #[test]
    fn trigger_interval_ignores_events_outside_it() {
        let mut i = instance(windowed(true));
        i.update(0.2, &mut durations);
        assert!(!i.handle_event("Out", &mut durations));
        i.update(1.0, &mut durations);
        assert!(
            i.handle_event("Out", &mut durations),
            "inside Open .. Close"
        );
        assert_eq!(i.active_states(), ["s1"]);
        // After Close it's ignored again.
        let mut i = instance(windowed(true));
        i.update(1.7, &mut durations);
        assert!(!i.handle_event("Out", &mut durations));
    }

    #[test]
    fn uninterruptible_blend_holds_off_other_transitions() {
        let mut g = windowed(false);
        if let Generator::StateMachine { wildcards, .. } = &mut g.generators[0] {
            wildcards[0].flags |= 0x200;
        }
        let mut i = instance(g);
        assert!(i.handle_event("Kill", &mut durations));
        i.update(0.2, &mut durations);
        assert!(
            !i.handle_event("Kill", &mut durations),
            "locked while blending"
        );
        i.update(0.4, &mut durations);
        assert_eq!(playing(&i), [("Dying".into(), 1.0)]);
        assert!(
            i.handle_event("Kill", &mut durations),
            "free once the blend ends"
        );
    }

    /// What an update shows of an instance: its states, samples and the
    /// events it raised.
    fn observe(i: &mut Instance, dt: f32) -> (Vec<String>, Vec<(String, f32, f32)>, Vec<String>) {
        i.update(dt, &mut durations);
        (
            i.active_states(),
            i.samples()
                .iter()
                .map(|s| (s.animation.to_string(), s.time, s.weight))
                .collect(),
            i.take_raised().into_iter().map(|r| r.event).collect(),
        )
    }

    #[test]
    fn snapshots_resume_mid_clip_and_mid_blend() {
        for steps in [
            &[("Sit", 0.3)][..],
            &[("Sit", 0.0), ("Next", 0.0), ("Stand", 0.2)][..],
        ] {
            let mut a = instance(graph());
            for &(event, dt) in steps {
                a.send_event(event);
                a.update(dt, &mut durations);
            }
            a.take_raised();
            let mut b = instance(graph());
            b.restore(&a.snapshot()).unwrap();
            for _ in 0..8 {
                assert_eq!(observe(&mut a, 0.15), observe(&mut b, 0.15), "{steps:?}");
            }
            assert_eq!(a.snapshot(), b.snapshot());
        }
    }

    #[test]
    fn a_pending_transition_is_found_again() {
        let mut a = instance(graph());
        if let Kind::Machine(m) = &mut a.root.as_mut().unwrap().kind {
            let mut t = Transition::new(0, 1, None);
            t.priority = 3;
            m.pending = Some(t);
        }
        let mut g = graph();
        if let Generator::StateMachine { states, .. } = &mut g.generators[0] {
            states[0].transitions[0].priority = 3;
        }
        let mut b = instance(g);
        b.restore(&a.snapshot()).unwrap();
        let Kind::Machine(m) = &b.root.as_ref().unwrap().kind else {
            panic!("root isn't a machine");
        };
        assert_eq!(
            m.pending.as_ref().map(|t| (t.to_state, t.priority)),
            Some((1, 3))
        );
    }

    #[test]
    fn snapshots_that_dont_fit_change_nothing() {
        let mut a = instance(graph());
        a.send_event("Sit");
        a.update(0.3, &mut durations);
        let bytes = a.snapshot();
        let fresh = instance(graph()).snapshot();
        // Truncated, trailing data, another version.
        for bad in [
            bytes[..bytes.len() - 1].to_vec(),
            [bytes.clone(), vec![0]].concat(),
            [&bytes[..4], &[9], &bytes[5..]].concat(),
        ] {
            let mut b = instance(graph());
            assert!(b.restore(&bad).is_err());
            assert_eq!(b.snapshot(), fresh);
        }
        // A graph whose machine has other states.
        let mut g = graph();
        if let Generator::StateMachine { states, .. } = &mut g.generators[0] {
            states.retain(|s| s.id != 1);
        }
        let mut b = instance(g);
        let before = b.snapshot();
        assert!(b.restore(&bytes).is_err());
        assert_eq!(b.snapshot(), before);
    }
}
