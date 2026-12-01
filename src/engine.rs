//! Engine state: loaded data, the active location, cell streaming, and gameplay glue.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

#[cfg(test)]
#[path = "engine_carry_tests.rs"]
mod carry_tests;
#[cfg(test)]
#[path = "engine_dress_tests.rs"]
mod dress_tests;
#[cfg(test)]
#[path = "engine_follower_tests.rs"]
mod follower_tests;

use anyhow::{Context, Result};
use esp::{FormId, LoadOrder};
use glam::{Vec2, Vec3};
use rapier3d::prelude::ColliderHandle;

use crate::physics::Physics;
use crate::player::Player;
use crate::render::{
    Camera, CellKey, Environment, GpuLight, Instance, RenderCell, Renderer, Scene,
};
use crate::world::cell::{self, Door, PlacedObject, PointLight};
use crate::world::loader::{self, ModelCache};
use crate::world::records::{self, Lighting};
use crate::world::terrain::{self, CELL_SIZE, Land};

#[derive(Default)]
pub(crate) struct CellRuntime {
    /// References instantiated in this cell (for script detach / visibility).
    pub(crate) refs: Vec<FormId>,
    /// Looping ambient sounds started for this cell, by the reference playing them.
    sounds: Vec<(FormId, crate::audio::VoiceId)>,
    /// Runtime state for each actor in the matching RenderCell, by index.
    pub(crate) actors: Vec<crate::ai::ActorRuntime>,
    /// Navmeshes loaded for this cell.
    navmeshes: Vec<FormId>,
    pub(crate) colliders: Vec<ColliderHandle>,
    pub(crate) land: Option<Land>,
    pub(crate) lights: Vec<PointLight>,
    pub(crate) doors: Vec<Door>,
    /// Doors and other keyframe-animated objects.
    pub(crate) animated: Vec<crate::world::animated::AnimatedObject>,
    /// Water surfaces, retaining the resolved WATR form for gameplay.
    pub(crate) water: Vec<crate::water::WaterSurface>,
    /// Scripted trigger volumes.
    pub(crate) triggers: Vec<crate::triggers::Trigger>,
    /// Placed hazards (`PHZD`).
    pub(crate) hazards: Vec<crate::hazards::Hazard>,
    /// Loose objects (simulated bodies).
    pub(crate) loose: Vec<crate::loose::Loose>,
    /// References that block the navmesh under them (`Obstacle`).
    pub(crate) obstacles: Vec<crate::obstacles::Obstacle>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Location {
    Nowhere,
    Interior(FormId),
    Exterior { world: FormId, center: (i32, i32) },
}

/// The most time a frame spends installing models parsed in the background,
/// and again dressing actors whose models came in (one of each always).
const DRESS_BUDGET: std::time::Duration = std::time::Duration::from_millis(3);

/// Scripts' movement requests (`crate::ai::script_moves`).
#[derive(Default)]
pub(crate) struct ScriptMoves {
    pub paths: Vec<crate::ai::script_moves::PathWait>,
    pub keep_offsets: HashMap<FormId, crate::ai::script_moves::KeepOffset>,
    pub next_key: u64,
    /// Paths a loaded save restored, waiting for their actors to load, with
    /// the real time they give up at.
    pub pending: Vec<(crate::ai::script_moves::PathWait, f64)>,
}

/// `Game.ShowTitleSequenceMenu` / `StartTitleSequence` /
/// `HideTitleSequenceMenu`: whether the menu is up and the sequences started
/// since the UI last looked.
#[derive(Default)]
pub struct TitleSequence {
    pub shown: bool,
    pub started: Vec<String>,
}

pub struct Engine {
    pub(crate) player_knock: Option<crate::knock::Knock>,
    pub lo: LoadOrder,
    pub(crate) recipes: crate::world::crafting::Recipes,
    pub(crate) crafting: crate::crafting::CraftingState,
    pub vfs: std::sync::Arc<vfs::Vfs>,
    pub renderer: Renderer,
    pub models: ModelCache,
    /// The landscape textures' grasses, loaded as cells need them.
    pub grass: crate::world::grass::GrassTypes,
    /// Texture sets' decal data (none: not a decal), and their materials.
    pub decal_data: HashMap<FormId, Option<crate::world::decal::DecalData>>,
    pub decal_materials: HashMap<FormId, std::sync::Arc<crate::render::GpuMaterial>>,
    /// Cells' decal references waiting for a physics step to be placed.
    pub pending_decals: Vec<(CellKey, Vec<FormId>)>,
    /// Impacts loaded, their effects running and the decals they left.
    pub(crate) impacts: crate::impacts::ImpactState,
    pub(crate) explosions: crate::explosions::Explosions,
    pub(crate) spell_fx: crate::spell_fx::SpellFx,
    pub scene: Scene,
    pub camera: Camera,
    /// Game time of day in hours.
    pub hour: f32,
    pub weather: crate::weather::WeatherState,
    pub forced_weather: Option<String>,
    pub physics: Physics,
    pub player: Player,
    pub location: Location,
    /// Exterior cell load radius.
    pub radius: i32,
    pub(crate) cells: HashMap<CellKey, CellRuntime>,
    /// Persistent references of the current worldspace bucketed by grid cell.
    world_persistent: HashMap<(i32, i32), Vec<cell::CellReference>>,
    pub(crate) cell_references: cell::ReferenceCache,
    pub(crate) local_seen: crate::local_map::seen::Seen,
    pub(crate) local_seen_next: f32,
    pending_loads: Vec<(i32, i32)>,
    /// Queued exterior cells' object models, asked for in the background
    /// when queued: a cell loads once they are all in (`update_streaming`).
    pending_models: HashMap<(i32, i32), Vec<String>>,
    /// Name of what the crosshair points at, if activatable.
    pub look_target: Option<(FormId, String)>,
    skeletons: HashMap<String, Option<std::sync::Arc<crate::world::skeleton::Skeleton>>>,
    pub(crate) anims: crate::world::animation::AnimationLibrary,
    pub(crate) behaviors: crate::world::animation::BehaviorLibrary,
    pub(crate) graphs: crate::world::behavior::GraphLibrary,
    /// Movement types (`MOVT`) by name, read on first use.
    move_types: Option<HashMap<String, crate::world::movement::MoveSpeeds>>,
    pub(crate) breath: HashMap<FormId, crate::water::Breath>,
    /// Anim objects by lowercase editor id: model path and the bone it hangs from.
    anim_objects: HashMap<String, Option<(String, String)>>,
    /// Model path -> the bone a rigid model hangs from (its root's `Prn` string).
    parent_bones: HashMap<String, Option<String>>,
    /// Rigid models of actors' items (weapons, shields), by actor: (item, model).
    pub(crate) rigid_models: HashMap<FormId, Vec<(FormId, String)>>,
    /// Actors spawned while their models were parsed in the background, and
    /// those models: drawn with nothing until all are in, then dressed.
    pub(crate) undressed: HashMap<FormId, Vec<String>>,
    /// How many of `scene.lights` belong to the cells (carried lights follow).
    pub(crate) static_lights: usize,
    /// Sound descriptors (SNDR / SOUN) as resolved.
    sound_descs: HashMap<FormId, Option<crate::world::sound::SoundDesc>>,
    /// Footstep sets, impacts and ground materials; the player's stride.
    pub(crate) footsteps: crate::footsteps::Footsteps,
    /// Model path -> where a carried light shines from (its `AttachLight` node).
    pub(crate) light_attach: HashMap<String, Vec3>,
    /// What actors and containers carry, by reference (kept across cell loads).
    pub inventories: HashMap<FormId, crate::world::inventory::Inventory>,
    /// IDLE records by parent and keyword (built on first use).
    pub(crate) idles: Option<crate::ai::idles::IdleIndex>,
    pub scripts: crate::script::ScriptState,
    pub vm: papyrus::Vm,
    /// Whole game days elapsed before the current day.
    pub day: u32,
    pub(crate) rng: u64,
    /// Rolls for `GetRandomPercent` (conditions are evaluated through `&Engine`).
    pub(crate) cond_rng: std::cell::Cell<u64>,
    /// A script's move of the player: the reference moved to (its space), and
    /// the feet and yaw to place the player at (None: the reference's own).
    pending_moveto: Option<(FormId, Option<(Vec3, f32)>)>,
    pub audio: Option<crate::audio::Audio>,
    pub(crate) audio_settings: crate::audio::settings::Settings,
    pub(crate) audio_preferences: crate::audio::settings::Runtime,
    pub(crate) audio_settings_path: Option<std::path::PathBuf>,
    pub(crate) audio_spaces: crate::audio::spaces::Spaces,
    pub(crate) ambient_voices: HashMap<FormId, crate::audio::VoiceId>,
    pub(crate) audio_director: crate::audio::director::Director,
    pub(crate) audio_defaults: crate::world::sound::AudioDefaults,
    pub(crate) music: MusicState,
    pub(crate) audio_durations: crate::audio::durations::Cache,
    pub conversation: Option<crate::dialogue::Conversation>,
    /// The console is open (it pauses the game: `Engine::in_menu_mode`).
    pub console_open: bool,
    /// The reference the console acts on: clicked with the console open, or
    /// named with `prid` (`crate::console::pick`).
    pub console_ref: Option<FormId>,
    /// Image space modifiers, screen fades and camera shakes.
    pub imagespace: crate::imagespace::ImageSpace,
    /// Actors the player has had a conversation with (`GetTalkedToPC`).
    pub(crate) talked_to_pc: std::collections::HashSet<FormId>,
    /// The dialogue lines (`INFO`) said to the player: the topics leading
    /// to them show as heard.
    pub(crate) infos_said: std::collections::HashSet<FormId>,
    /// Quest alias packages: who fills which aliases, and their packages.
    pub(crate) alias_packs: crate::ai::alias::AliasPackages,
    /// Factions' relations to others (`XNAM`), as read.
    pub(crate) faction_relations: crate::ai::combat::FactionRelations,
    /// Factions' standing changed by scripts (`crate::factions`).
    pub(crate) factions: crate::factions::Factions,
    pub(crate) protection: crate::protection::Protection,
    pub(crate) formlists: crate::formlists::FormLists,
    pub(crate) outfits: crate::outfits::Outfits,
    pub(crate) ref_state: crate::ref_state::RefState,
    pub(crate) actor_flags: crate::actor_flags::ActorFlags,
    pub(crate) resets: crate::resets::Resets,
    pub(crate) game_flags: crate::game_queries::GameFlags,
    pub(crate) knowledge: crate::knowledge::Knowledge,
    /// Armor and block game settings, read on first use.
    pub(crate) combat_settings: std::cell::OnceCell<crate::ai::combat::CombatSettings>,
    /// Independently timed strength contributions of loaded combat members.
    pub(crate) combat_group_strengths: crate::ai::threat::GroupStrengths,
    /// What each fighter knows of its fight, gathered once a frame
    /// (`ai::combat::Blackboard`).
    pub(crate) combat_boards: crate::ai::combat::Blackboards,
    /// Who detects the player, and the player's stealth points.
    pub(crate) detection: crate::detection::Detection,
    /// The player's health, and when they died (if they have).
    pub player_health: f32,
    /// The player holds their guard up (right mouse button).
    pub player_blocking: bool,
    /// The player's body (built on the first update).
    pub(crate) player_body: Option<crate::player_body::PlayerBody>,
    /// The player's swing waiting for their body's graph to land it.
    pub(crate) player_swing: Option<crate::player_body::PlayerSwing>,
    /// Seconds before the player can attack again after a swing ended: the
    /// graph blends out of it and its clip raises `attackStop` again,
    /// ending an attack started meanwhile.
    pub(crate) player_attack_recovery: f32,
    /// The attacker and what it strikes with while a blow lands
    /// (`Engine::weapon_of`).
    pub(crate) striking: Option<(FormId, Option<FormId>)>,
    /// Saves scripts asked for (`Game.RequestSave`), written next update:
    /// name, and whether it is an autosave.
    pub save_directory: std::path::PathBuf,
    pub pending_save_load: Option<String>,
    /// The save the player said to load without the plugins it needs that
    /// aren't loaded (`Engine::load_listed_save`), for its load to go on.
    pub(crate) load_without_missing: Option<String>,
    /// A cell change or save load waiting for the next frame (`loading`).
    pub(crate) pending_load: Option<crate::loading::LoadRequest>,
    /// The loading state, while a load's screen is up.
    pub(crate) loading: Option<crate::loading::Loading>,
    pub(crate) alias_location_sources: crate::aliases::LocationSources,
    /// Load-door transition, including the destination's final world fade-in.
    pub(crate) door_transition: bool,
    /// The loading screen's scene, while its screen is up.
    pub loading_view: Option<crate::loading_view::LoadingView>,
    /// The load order's loading screens, read on first use.
    pub(crate) load_screen_cache: std::cell::OnceCell<Vec<crate::load_screens::LoadScreen>>,
    /// The loading screens' own random stream (never saved).
    pub(crate) load_screen_rng: u64,
    pub(crate) last_save: std::cell::Cell<std::time::Instant>,
    pub(crate) last_pause_menu: Option<crate::items::Menu>,
    pub subtitle_override: Option<bool>,
    pub input_map: crate::input_map::Shared,
    pub settings: crate::settings::Settings,
    pub autosave: crate::save::autosave::Preferences,
    pub save_thumbnail: Option<crate::save::metadata::Thumbnail>,
    pub(crate) save_requests: Vec<(String, bool)>,
    /// The skill whose use is passing through "Mod Skill Use"
    /// (`EPMagic_IsAdvanceSkill`).
    pub(crate) advancing_skill: std::cell::Cell<Option<u32>>,
    /// Actors whose latest blow taken was a critical strike
    /// (`GetLastHitCritical`).
    pub(crate) critically_hit: std::collections::HashSet<FormId>,
    /// Seen from behind the player rather than through their eyes.
    pub third_person: bool,
    /// Active FFFP furniture and the view to restore on leaving it.
    pub(crate) first_person_furniture: Option<(FormId, bool)>,
    /// How far behind the eye the third-person camera sits.
    pub third_person_distance: f32,
    /// How far the third-person camera has moved to its weapon-drawn place
    /// (0 sheathed, 1 drawn).
    pub(crate) third_person_combat: f32,
    /// Traps touching their targets.
    pub(crate) traps: crate::traps::Traps,
    /// Scripts registered for animation events, and the events to deliver.
    pub(crate) anim_events: crate::anim_events::AnimEvents,
    /// Instances of the sounds scripts started (`Sound.Play`).
    pub(crate) script_sounds: crate::script_sounds::ScriptSounds,
    /// Activate parents and the child activations waiting on their delay.
    pub(crate) activation: crate::activation::Activation,
    /// Activate held down, and what the player has grabbed.
    pub(crate) grab: crate::grab::Grab,
    /// Player controls scripts have disabled.
    pub disabled_controls: crate::player::DisabledControls,
    /// Script gate, independent of the current place and transient refusals.
    pub fast_travel_disabled: bool,
    /// Requested by Game.SetHudCartMode; movement disabling overrides it temporarily.
    pub hud_cart_mode: bool,
    /// The journal opens on the tab it was closed on (Esc), not on the
    /// quests (the journal key).
    pub journal_last_tab: bool,
    /// The journal's Quit to Desktop: the app exits.
    pub quit_requested: bool,
    /// `Game.SetSunGazeImageSpaceModifier`'s modifier, and whether the
    /// player was gazing at the sun last frame.
    pub sungaze_imod: Option<FormId>,
    pub sungazing: bool,
    /// `Game.SetSittingRotation`: the first-person sitting camera's turn
    /// from straight ahead (radians).
    pub sitting_rotation: f32,
    /// The heading of the seat the player rides in, last frame: the way
    /// the seated body faces.
    pub player_seat_heading: Option<f32>,
    /// How steeply that seat rose along the view's heading, last frame.
    pub player_seat_slope: Option<f32>,
    /// Riding, where the seated body's idle puts the eye and which way it
    /// turns the body (`update_player_body`).
    pub player_seat_view: Option<crate::ai::vehicles::SeatView>,
    /// Scripts' fog for interiors (`Cell.SetFogColor` and its kin; not
    /// saved).
    pub cell_fog: crate::cell_fog::CellFog,
    /// `PathToReference` waits and `KeepOffsetFromActor` settings (not saved).
    pub(crate) script_moves: ScriptMoves,
    /// `ShaderParticleGeometry.Apply`'s geometry and its fade (not saved).
    pub script_precip: Option<crate::script_precip::ScriptPrecip>,
    /// Joints scripts made (`AddHavokBallAndSocketConstraint`; not saved:
    /// the attach points' scripts make them again as their cells load).
    pub havok_constraints: Vec<crate::havok_constraints::ScriptConstraint>,
    /// `AddDependentAnimatedObjectReference` pairs (owner, dependent): kept,
    /// with no effect yet (no source says what the dependency does).
    pub dependent_animated: Vec<(FormId, FormId)>,
    /// `Game.ShowFirstPersonGeometry(false)`: the first-person body isn't
    /// drawn (saved in `FPGH`).
    pub first_person_hidden: bool,
    /// The title sequence menu (`ShowTitleSequenceMenu`) and the sequences
    /// started on it, for the UI to play.
    pub title_sequence: TitleSequence,
    /// `Debug.SetGodMode` (the console's `tgm`): the player takes no damage.
    pub god_mode: bool,
    /// `Debug.ToggleMenus` (the console's `tm`): the HUD and menus aren't
    /// drawn.
    pub menus_hidden: bool,
    /// Frame rates for `Utility.CaptureFrameRate` and its kin.
    pub frame_rates: crate::debug_natives::FrameRates,
    /// `Debug.TakeScreenshot`'s files, written by the app after the frame.
    pub screenshot_requests: Vec<String>,
    /// Quit to Main Menu was confirmed: the screen fades to black, then the
    /// app tears the session down (`Engine::main_menu_ready`).
    pub quit_to_main_menu: bool,
    /// A message the main menu shows when this session gives way to it.
    pub(crate) main_menu_notice: Option<String>,
    /// The main menu's title track while it plays.
    pub(crate) main_menu_music: Option<crate::audio::VoiceId>,
    /// No game is running: the main menu is up, or a load from it failed.
    pub no_game: bool,
    /// The player's stamina, seconds before it comes back after being spent,
    /// the attack buttons they hold and how long (a power attack when long
    /// enough), and their stats (race, NPC record), read on first use.
    pub player_stamina: f32,
    pub(crate) player_stamina_wait: f32,
    pub(crate) player_attack_held: Option<crate::ai::combat::AttackHold>,
    pub(crate) player_stats: std::cell::OnceCell<std::sync::Arc<crate::ai::combat::CombatStats>>,
    /// Arrows in flight or stuck where they struck.
    pub(crate) projectiles: Vec<crate::ai::archery::Projectile>,
    /// Where `--wait` runs hold the camera instead (console `tcam`): position,
    /// yaw, pitch.
    pub test_camera: Option<(Vec3, f32, f32)>,
    /// How far the third-person view is turned about the player, the body
    /// still facing the view's own way (console `tpcam`; radians).
    pub test_orbit: f32,
    /// The player's appearance once something changed it (the race menu,
    /// `SetRace`); their NPC record's until then (`crate::chargen`).
    pub player_appearance: Option<crate::chargen::Appearance>,
    /// The name the player gave in the race menu (`PNME`); their record's
    /// (`FULL`) until then.
    pub player_name: Option<String>,
    /// The camera before the race menu turned it to the player's face: third
    /// person, orbit, distance.
    pub race_menu_camera: Option<(bool, f32, f32)>,
    /// A jump asked for from the console, taken once the player is on the ground.
    pub test_jump: bool,
    /// Frames left of the player walking (console `pwalk`).
    pub test_walk: u32,
    /// How `pwalk` moves them (forward / right, run, sprint).
    pub test_walk_input: crate::player::MoveInput,
    pub player_died_at: Option<f64>,
    /// Lines NPCs say by themselves (greetings, idle chatter).
    pub barks: crate::dialogue::barks::Barks,
    /// Scenes playing.
    pub scenes: crate::scene::Scenes,
    /// The Story Manager's tree and what it remembers.
    pub(crate) story: crate::story::StoryManager,
    /// Relationship ranks between NPCs.
    pub(crate) relationships: crate::relationships::Relationships,
    /// The player's bounties and actors' crime factions set by scripts.
    pub(crate) crime: crate::crime::Crimes,
    /// Values scripts keep on locations by keyword (`Location.SetKeywordData`).
    pub(crate) location_keyword_data: HashMap<(FormId, FormId), f32>,
    /// Locations cleared (`crate::locations`).
    pub(crate) cleared_locations: std::collections::HashSet<FormId>,
    /// Real seconds the latest update covered (`GetSecondsPassed`).
    pub frame_seconds: f32,
    /// The inventory or container menu, while open.
    pub menu: Option<crate::items::Menu>,
    /// The player's favorite items (the inventory's Favorites).
    pub favorites: Vec<FormId>,
    /// The favorites on the hotkeys 1 to 8 (set in the favorites menu).
    pub hotkeys: [Option<FormId>; 8],
    /// Hours passing in the sleep / wait menu.
    pub waiting: Option<crate::sleep::Waiting>,
    /// The gift menu's state while it is open (`Actor.ShowGiftMenu`).
    pub gift: Option<crate::gift::Gift>,
    /// The player's spells held ready and their magicka (`crate::casting`).
    pub(crate) casting: crate::casting::Casting,
    /// Words of power, shouts and the player's voice (`crate::shouts`).
    pub(crate) shouts: crate::shouts::Shouts,
    pub lockpick: Option<crate::locks::Lockpick>,
    /// The player's skill XP and level (`crate::skills`).
    pub skills: crate::skills::Skills,
    /// Perks added and removed, and the perk records read (`crate::perks`).
    pub perks: crate::perks::Perks,
    /// Active magic effects and spells added and removed (`crate::magic`).
    pub magic: crate::magic::Magic,
    /// Message boxes, help messages and banners.
    pub messages: crate::messages::Messages,
    /// Map markers on the map and discovered (`crate::map_markers`).
    pub map_markers: crate::map_markers::MapMarkers,
    /// The world map, while it is open.
    pub map_view: Option<crate::map_view::MapView>,
    pub stats_view: Option<crate::stats_view::StatsView>,
    /// The item menus' and crafting's 3D item, while one of them is up.
    pub item_view: Option<crate::item_view::ItemView>,
    /// The player's custom destination ("Custom Destination"), if set.
    pub player_marker: Option<crate::map_markers::PlayerMarker>,
    /// The heading, degrees, the next opening of the map starts at: north
    /// (0) unless a save made with the map open restored one. Taken on opening.
    pub map_heading: f32,
    /// Show on Map's target for the next map update: (map worldspace, map
    /// position). Transient; it never becomes `map_start`.
    pub map_focus: Option<(FormId, glam::Vec2)>,
    /// The view the next opening of the map starts from (console `map`, or
    /// a save made with the map open): the position looked at, zoom and pitch.
    pub map_start: Option<(glam::Vec2, f32, f32)>,
    /// Where the tracked quests' objectives point (`crate::quest_targets`).
    pub quest_targets: crate::quest_targets::QuestTargets,
    /// Plants harvested (`crate::harvest`).
    pub harvests: crate::harvest::Harvests,
    /// Merchant chests stocked (`crate::barter`).
    pub restocks: crate::barter::Restocks,
    /// References by the enable parent they follow (`XESP`).
    enable_children: std::cell::OnceCell<HashMap<FormId, Vec<FormId>>>,
    /// Each NPC's first placed reference (unique actors' references).
    npc_refs: std::cell::OnceCell<HashMap<FormId, FormId>>,
    /// Locations' references and ref types, read on first use.
    pub(crate) location_index: std::cell::OnceCell<crate::locations::LocationIndex>,
    /// Persistent references, candidates for "find matching reference" aliases.
    pub(crate) persistent_refs: std::cell::OnceCell<Vec<FormId>>,
    /// `persistent_refs` positions by what static alias conditions test.
    pub(crate) persistent_index: std::cell::OnceCell<crate::aliases::PersistentIndex>,
    /// References by link target and ref type, read on first use.
    pub(crate) ref_links: std::cell::OnceCell<crate::ref_links::RefLinks>,
    /// Reference state kept across cell loads (dead actors...).
    pub(crate) world_state: crate::world_state::WorldState,
    /// References made while playing (`PlaceAtMe`, created alias references).
    pub(crate) created_refs: crate::created::CreatedRefs,
    /// Quests' aliases as parsed.
    pub(crate) alias_spec_cache:
        std::cell::RefCell<HashMap<FormId, std::sync::Arc<Vec<crate::aliases::AliasSpec>>>>,
    /// Worlds' persistent cells' references by the square they were placed in
    /// (`ai::targets::PersistentGrid`), by persistent cell; built when first
    /// searched.
    pub(crate) persistent_grids:
        std::cell::RefCell<HashMap<FormId, std::sync::Arc<crate::ai::targets::PersistentGrid>>>,
    /// Placed references' authored data as read for package searches
    /// (`ai::targets::Placed`; none: not in the load order), when first read.
    pub(crate) placed_refs: std::cell::RefCell<HashMap<FormId, Option<crate::ai::targets::Placed>>>,
    /// Whether each package locks doors (`Package::lock_doors`; none: no
    /// such package record), as its record says, when first asked.
    pub(crate) package_locks: std::cell::RefCell<HashMap<FormId, Option<bool>>>,
    /// Actors' factions while one alias is filled (`Some` only then: nothing
    /// they depend on can change while its conditions are evaluated).
    pub(crate) faction_memo: std::cell::RefCell<Option<HashMap<FormId, Vec<(FormId, i8)>>>>,
    /// Factions' reactions as their records give them (`XNAM`), by faction.
    pub(crate) authored_reactions:
        std::cell::RefCell<HashMap<FormId, std::sync::Arc<[(FormId, crate::factions::Reaction)]>>>,
    lod: Option<crate::world::lod::Lod>,
    tree_lod: Option<crate::world::tree_lod::Trees>,
    pub nav: crate::ai::nav::NavWorld,
    pub(crate) offscreen: std::cell::OnceCell<crate::ai::offscreen::Network>,
    pub(crate) offscreen_routes: HashMap<FormId, crate::ai::offscreen::Journey>,
    pub(crate) rides: HashMap<FormId, crate::ai::mounts::Ride>,
    /// Load-order `ACHR`s that are horses (`ActorTypeHorse`), found once:
    /// their keywords come from base records Papyrus can't change.
    pub(crate) placed_horses: std::cell::OnceCell<Vec<FormId>>,
    pub(crate) passengers: HashMap<FormId, crate::ai::vehicles::Passenger>,
    pub(crate) tethers: HashMap<FormId, crate::ai::vehicles::Tether>,
    pub(crate) hitches: HashMap<FormId, crate::ai::vehicles::Hitch>,
    pub(crate) flights: HashMap<FormId, crate::ai::flight::Flight>,
    pub furniture: crate::ai::furniture::FurnitureWorld,
    /// Patrol routes by start reference.
    pub(crate) patrol_paths: HashMap<FormId, std::sync::Arc<Vec<crate::ai::PatrolPoint>>>,
    /// Current positions of references that have moved from their editor location.
    pub moved_refs: HashMap<FormId, Vec3>,
    /// Actor AI processing (toggled with the `tai` console command).
    pub ai_enabled: bool,
    /// Actors whose AI scripts turned off (`Actor.EnableAI(false)`): they
    /// stand where they are (saved: `AIOF`).
    pub(crate) ai_off: std::collections::HashSet<FormId>,
    pub whereabouts: crate::ai::schedule::Whereabouts,
    /// Cell each spawned actor reference belongs to.
    pub actor_cells: HashMap<FormId, CellKey>,
    /// Living actors that unloaded: their executions, until they load again
    /// (`plans/ai-actor-execution.md`), and the stepper advancing them.
    pub away: HashMap<FormId, crate::ai::exec::ActorExec>,
    pub(crate) away_steps: crate::ai::away::Stepper,
}

#[derive(Default)]
pub(crate) struct MusicState {
    pub(crate) music_type: Option<FormId>,
    pub(crate) background: Vec<crate::music::Background>,
    pub(crate) order: crate::music::TrackOrder,
    /// Music types queued over the location's.
    pub(crate) queue: crate::music::Queue,
    /// The current type came from the queue.
    pub(crate) from_queue: bool,
    pub(crate) playback: crate::music::Playback,
    pub(crate) transition: Option<(Option<FormId>, f64)>,
    /// Real time at which to start the next track.
    pub(crate) next_at: f64,
}

/// The player character reference ("PlayerRef").
pub const PLAYER_REF: FormId = FormId(0x14);
/// Reference flag: drawn however far away (sky statics, dragon perches).
const FULL_LOD: u32 = 0x10000;
/// How far above the given feet `place_player` puts the capsule's bottom.
pub(crate) const PLACEMENT_CLEARANCE: f32 = 2.0;
/// The player's health (no leveling yet).
pub const PLAYER_HEALTH: f32 = 100.0;
/// Real seconds per game hour at the default timescale of 20.
const TIMESCALE: f64 = 20.0;

pub fn grid_of(p: Vec2) -> (i32, i32) {
    (
        (p.x / CELL_SIZE).floor() as i32,
        (p.y / CELL_SIZE).floor() as i32,
    )
}

/// How far apart Skyrim SE sets actors that came to rest on top of each
/// other as they load (38.25 in autotest6 and autotest7).
const ACTORS_APART: f32 = 38.25;

/// `spot`, stepped out of the way of actors standing at `taken` (on the same
/// floor), as Skyrim SE separates actors placed on top of each other
/// (autotest6, autotest7: which of them moves, and which way, isn't known).
fn clear_of(nav: &crate::ai::nav::NavWorld, spot: Vec3, taken: &[Vec3]) -> Vec3 {
    let mut s = spot;
    for _ in 0..4 {
        let Some(o) = taken.iter().find(|o| {
            (o.z - s.z).abs() < 100.0 && o.truncate().distance(s.truncate()) < ACTORS_APART
        }) else {
            break;
        };
        let away = (s - *o).truncate().try_normalize().unwrap_or(glam::Vec2::X);
        let to = o.truncate() + away * ACTORS_APART;
        let next = nav.floor_below(to.extend(s.z));
        // Not onto another floor.
        if (next.z - s.z).abs() > 50.0 {
            break;
        }
        s = next;
    }
    s
}

impl Engine {
    pub fn new(
        lo: LoadOrder,
        vfs: impl Into<std::sync::Arc<vfs::Vfs>>,
        renderer: Renderer,
        hour: f32,
        weather: Option<String>,
        radius: i32,
    ) -> Self {
        let vfs = vfs.into();
        let recipes = crate::world::crafting::Recipes::load(&lo);
        let mut models = ModelCache::default();
        if std::env::var_os("VRM_NO_ADDONS").is_none() {
            models.set_addons(loader::addon_models(&lo));
        }
        let audio_settings_path = crate::audio::settings::path();
        let audio_settings = audio_settings_path
            .as_ref()
            .and_then(|p| match crate::audio::settings::Settings::read(p) {
                Ok(s) => Some(s),
                Err(e) => {
                    log::warn!("audio settings: {e}");
                    None
                }
            })
            .unwrap_or_default();
        let input_map = crate::input_map::InputMap::load(&vfs);
        let audio_preferences = crate::audio::settings::Runtime::load(&lo);
        let audio_spaces = crate::audio::spaces::Spaces::load(&lo);
        let audio_defaults = crate::world::sound::AudioDefaults::load(&lo);
        let mut audio_director = crate::audio::director::Director::new(audio_defaults.clone());
        audio_director.menu_gains = audio_preferences.gains(&audio_settings);
        audio_director.underwater_reverb = lo
            .find_editor_id("Underwater")
            .filter(|id| lo.tag_of(*id).is_some_and(|t| t.0 == *b"REVB"));
        audio_director.submerged_categories = lo
            .ids_of_type(b"SNCT")
            .iter()
            .filter(|&&id| crate::world::sound::category(&lo, id).is_some_and(|c| c.mute_submerged))
            .map(|id| id.0)
            .collect();
        Engine {
            player_knock: None,
            lo,
            recipes,
            crafting: Default::default(),
            vfs,
            renderer,
            models,
            grass: Default::default(),
            decal_data: Default::default(),
            decal_materials: Default::default(),
            pending_decals: Vec::new(),
            impacts: Default::default(),
            explosions: Default::default(),
            spell_fx: Default::default(),
            scene: Scene::default(),
            camera: Camera {
                position: Vec3::ZERO,
                yaw: 0.0,
                pitch: 0.0,
                fov_y: 65f32.to_radians(),
                projection: crate::render::Projection::Perspective,
            },
            hour,
            weather: Default::default(),
            forced_weather: weather,
            physics: Physics::new(),
            player: Player::new(Vec3::ZERO),
            location: Location::Nowhere,
            radius,
            cells: HashMap::new(),
            world_persistent: HashMap::new(),
            cell_references: Default::default(),
            local_seen: Default::default(),
            local_seen_next: 0.0,
            pending_loads: Vec::new(),
            pending_models: HashMap::new(),
            look_target: None,
            skeletons: HashMap::new(),
            anims: Default::default(),
            behaviors: Default::default(),
            graphs: Default::default(),
            move_types: None,
            breath: HashMap::new(),
            anim_objects: Default::default(),
            parent_bones: Default::default(),
            inventories: Default::default(),
            rigid_models: Default::default(),
            undressed: Default::default(),
            static_lights: 0,
            light_attach: Default::default(),
            sound_descs: Default::default(),
            footsteps: Default::default(),
            idles: None,
            scripts: {
                let mut scripts = crate::script::ScriptState::default();
                scripts.character_id = crate::save::metadata::new_character_id();
                scripts
            },
            vm: papyrus::Vm::new(),
            day: 0,
            // VRM_SEED makes runs reproducible (for testing).
            rng: std::env::var("VRM_SEED")
                .ok()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or_else(|| {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos() as u64)
                        .unwrap_or(1)
                })
                | 1,
            cond_rng: std::cell::Cell::new(0x9E37_79B9_7F4A_7C15),
            pending_moveto: None,
            audio: None,
            audio_director,
            audio_spaces,
            audio_settings,
            audio_preferences,
            audio_settings_path,
            ambient_voices: HashMap::new(),
            audio_defaults,
            music: MusicState::default(),
            audio_durations: Default::default(),
            conversation: None,
            console_open: false,
            console_ref: None,
            imagespace: Default::default(),
            frame_seconds: 0.0,
            menu: None,
            favorites: Vec::new(),
            hotkeys: [None; 8],
            waiting: None,
            gift: None,
            casting: Default::default(),
            shouts: Default::default(),
            lockpick: None,
            skills: Default::default(),
            perks: Default::default(),
            magic: Default::default(),
            messages: Default::default(),
            map_markers: Default::default(),
            map_view: None,
            stats_view: None,
            item_view: None,
            player_marker: None,
            map_heading: 0.0,
            map_focus: None,
            map_start: None,
            quest_targets: Default::default(),
            harvests: Default::default(),
            restocks: Default::default(),
            barks: Default::default(),
            scenes: Default::default(),
            story: Default::default(),
            relationships: Default::default(),
            crime: Default::default(),
            location_keyword_data: Default::default(),
            cleared_locations: Default::default(),
            talked_to_pc: Default::default(),
            infos_said: Default::default(),
            alias_packs: Default::default(),
            faction_relations: Default::default(),
            factions: Default::default(),
            protection: Default::default(),
            formlists: Default::default(),
            outfits: Default::default(),
            ref_state: Default::default(),
            actor_flags: Default::default(),
            resets: Default::default(),
            game_flags: Default::default(),
            knowledge: Default::default(),
            combat_settings: Default::default(),
            combat_group_strengths: Default::default(),
            combat_boards: Default::default(),
            detection: Default::default(),
            player_blocking: false,
            player_body: None,
            player_swing: None,
            player_attack_recovery: 0.0,
            striking: None,
            save_requests: Vec::new(),
            last_save: std::cell::Cell::new(std::time::Instant::now()),
            last_pause_menu: None,
            subtitle_override: std::env::var("VRM_SUBTITLES").ok().map(|s| s != "0"),
            input_map,
            settings: crate::settings::Settings::load(),
            autosave: Default::default(),
            save_thumbnail: None,
            pending_save_load: None,
            load_without_missing: None,
            pending_load: None,
            loading: None,
            alias_location_sources: HashMap::new(),
            door_transition: false,
            loading_view: None,
            load_screen_cache: Default::default(),
            load_screen_rng: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64 | 1),
            save_directory: crate::save::save_dir(),
            advancing_skill: Default::default(),
            critically_hit: Default::default(),
            third_person: false,
            first_person_furniture: None,
            third_person_distance: crate::player_body::THIRD_PERSON_DEFAULT,
            third_person_combat: 0.0,
            grab: Default::default(),
            activation: Default::default(),
            traps: Default::default(),
            anim_events: Default::default(),
            script_sounds: Default::default(),
            disabled_controls: Default::default(),
            fast_travel_disabled: false,
            hud_cart_mode: false,
            journal_last_tab: false,
            quit_requested: false,
            sungaze_imod: None,
            sungazing: false,
            sitting_rotation: 0.0,
            player_seat_heading: None,
            player_seat_slope: None,
            player_seat_view: None,
            cell_fog: Default::default(),
            script_moves: Default::default(),
            script_precip: None,
            havok_constraints: Vec::new(),
            dependent_animated: Vec::new(),
            first_person_hidden: false,
            title_sequence: Default::default(),
            god_mode: false,
            menus_hidden: false,
            frame_rates: Default::default(),
            screenshot_requests: Vec::new(),
            quit_to_main_menu: false,
            main_menu_notice: None,
            main_menu_music: None,
            no_game: false,
            // Full: clamped to their most on the first update.
            player_stamina: f32::INFINITY,
            player_stamina_wait: 0.0,
            player_attack_held: None,
            player_stats: Default::default(),
            projectiles: Vec::new(),
            test_camera: None,
            test_orbit: 0.0,
            player_appearance: None,
            player_name: None,
            race_menu_camera: None,
            test_jump: false,
            test_walk: 0,
            test_walk_input: Default::default(),
            player_health: PLAYER_HEALTH,
            player_died_at: None,
            npc_refs: Default::default(),
            enable_children: Default::default(),
            location_index: Default::default(),
            persistent_refs: Default::default(),
            persistent_index: Default::default(),
            ref_links: Default::default(),
            alias_spec_cache: Default::default(),
            persistent_grids: Default::default(),
            placed_refs: Default::default(),
            package_locks: Default::default(),
            faction_memo: Default::default(),
            authored_reactions: Default::default(),
            created_refs: Default::default(),
            world_state: Default::default(),
            lod: None,
            tree_lod: None,
            nav: Default::default(),
            offscreen: Default::default(),
            offscreen_routes: Default::default(),
            placed_horses: Default::default(),
            rides: Default::default(),
            passengers: Default::default(),
            tethers: Default::default(),
            hitches: Default::default(),
            flights: Default::default(),
            furniture: Default::default(),
            patrol_paths: Default::default(),
            moved_refs: HashMap::new(),
            ai_enabled: true,
            ai_off: Default::default(),
            whereabouts: Default::default(),
            away: HashMap::new(),
            away_steps: Default::default(),
            actor_cells: HashMap::new(),
        }
    }

    pub fn resolve_form(&self, s: &str) -> Option<FormId> {
        if s.len() == 8
            && let Ok(v) = u32::from_str_radix(s, 16)
            && (self.lo.locate(FormId(v)).is_some()
                || self.created(FormId(v)).is_some()
                || FormId(v) == PLAYER_REF)
        {
            return Some(FormId(v));
        }
        // Editor ids first, then FormIDs written short (`f` for gold).
        self.lo.find_editor_id(s).or_else(|| {
            u32::from_str_radix(s, 16)
                .ok()
                .map(FormId)
                .filter(|&f| self.lo.locate(f).is_some())
        })
    }

    pub fn camera_copy(&self) -> Camera {
        Camera {
            position: self.camera.position,
            yaw: self.camera.yaw,
            pitch: self.camera.pitch,
            fov_y: self.camera.fov_y,
            projection: self.camera.projection,
        }
    }

    /// Play a sound descriptor (by editor id) once at a point: one of its files.
    pub fn play_sound_at(&mut self, edid: &str, at: Vec3) {
        match self.lo.find_editor_id(edid) {
            Some(f) => self.play_sound(f, at),
            None => log::debug!("no sound descriptor {edid}"),
        }
    }

    /// A sound descriptor (SNDR, or a SOUN naming one), cached.
    pub(crate) fn sound_desc(&mut self, sound: FormId) -> Option<crate::world::sound::SoundDesc> {
        self.sound_descs
            .entry(sound)
            .or_insert_with(|| {
                let d = crate::world::sound::descriptor(&self.lo, &self.vfs, sound);
                if d.is_none() {
                    log::debug!("no sound descriptor {sound}");
                }
                d
            })
            .clone()
    }

    /// Play a sound descriptor (SNDR, or a SOUN naming one) at a point.
    pub fn play_sound(&mut self, sound: FormId, at: Vec3) {
        let Some(desc) = self.sound_desc(sound) else {
            return;
        };
        let i = (self.rand() % desc.files.len() as u64) as usize;
        let v = self.roll_variation(&desc);
        let mut params = desc.params(v, Some(at), false);
        if desc.output_model.is_none() {
            let key = if self.in_menu_mode() {
                Some(b"IOPM")
            } else if at.distance_squared(self.player.position) < 1.0 {
                Some(if self.third_person { b"P3OM" } else { b"POPM" })
            } else {
                None
            };
            if let Some(model) = key
                .and_then(|k| self.audio_defaults.get(k))
                .and_then(|id| crate::world::sound::output_model(&self.lo, id))
            {
                model.apply(&mut params);
            }
        }
        self.audio
            .as_mut()
            .and_then(|a| a.play(&self.vfs, &desc.files[i], params));
    }

    /// How this playing of `desc` differs from its recording (frequency and
    /// dB variance).
    pub(crate) fn roll_variation(
        &mut self,
        desc: &crate::world::sound::SoundDesc,
    ) -> crate::world::sound::Variation {
        let (a, b) = (self.rand(), self.rand());
        desc.variation([crate::world::sound::unit(a), crate::world::sound::unit(b)])
    }

    /// Start looping sounds emitted by objects (sound markers, lights, activators, ...).
    fn start_cell_sounds(&mut self, key: CellKey, refs: &[FormId]) {
        let refs: Vec<FormId> = refs
            .iter()
            .copied()
            .filter(|&r| !self.is_disabled(r))
            .collect();
        let Some(audio) = self.audio.as_mut() else {
            return;
        };
        let mut voices = Vec::new();
        for &r in &refs {
            let Some(rec) = self.lo.get(r) else { continue };
            let rf = records::reference(&rec);
            if rf.deleted() {
                continue;
            }
            let Some(base) = self.lo.get(rf.base) else {
                continue;
            };
            let snd = match &base.tag().0 {
                b"SOUN" => Some(rf.base),
                b"LIGH" | b"ACTI" | b"MSTT" | b"FURN" => base
                    .get(b"SNAM")
                    .map(|d| base.fid(FormId(u32::from_le_bytes(d[0..4].try_into().unwrap())))),
                _ => None,
            };
            let Some(desc) =
                snd.and_then(|s| crate::world::sound::descriptor(&self.lo, &self.vfs, s))
            else {
                continue;
            };
            if !desc.looping {
                continue;
            }
            let file = &desc.files[r.0 as usize % desc.files.len()];
            // A reference's loop varies the same way each time it starts.
            let h = (r.0 as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let v = desc.variation([
                crate::world::sound::unit(h),
                crate::world::sound::unit(h.rotate_left(29).wrapping_mul(0xBF58_476D_1CE4_E5B9)),
            ]);
            if let Some(v) = audio.play(
                &self.vfs,
                file,
                desc.params(v, desc.positional.then_some(rf.position), true),
            ) {
                voices.push((r, v));
            }
        }
        if let Some(rt) = self.cells.get_mut(&key) {
            rt.sounds.extend(voices);
        }
    }

    /// Music type for the current location: cell XCMO, else the cell's regions.
    fn location_music(&self) -> Option<FormId> {
        let cell = match self.location {
            Location::Interior(c) => Some(c),
            Location::Exterior { world, center } => self
                .lo
                .world(world)
                .and_then(|w| w.cells.get(&center).copied()),
            Location::Nowhere => None,
        }?;
        let rec = self.lo.get(cell)?;
        if let Some(d) = rec.get(b"XCMO") {
            return Some(rec.fid(FormId(u32::from_le_bytes(d[0..4].try_into().ok()?))));
        }
        let regions: Vec<FormId> = rec
            .get(b"XCLR")
            .map(|d| {
                d.chunks_exact(4)
                    .map(|c| rec.fid(FormId(u32::from_le_bytes(c.try_into().unwrap()))))
                    .collect()
            })
            .unwrap_or_default();
        for r in regions {
            let Some(reg) = self.lo.get(r) else { continue };
            let mut in_music = false;
            for sr in reg.subrecords() {
                match &sr.tag.0 {
                    b"RDAT" => in_music = sr.u32(0) == 7,
                    b"RDMO" if in_music => return Some(reg.fid(sr.form_id(0))),
                    _ => {}
                }
            }
        }
        None
    }

    fn eligible_music_tracks(&self, tracks: Vec<FormId>) -> Vec<FormId> {
        let ctx = crate::condition::Context {
            subject: Some(PLAYER_REF),
            ..Default::default()
        };
        tracks
            .into_iter()
            .filter(|&id| {
                self.lo.get(id).is_some_and(|r| {
                    crate::condition::evaluate(self, &crate::condition::parse_all(&r), ctx)
                })
            })
            .collect()
    }
    fn pick_track(&mut self, music: FormId) -> Option<crate::music::Playback> {
        let r = self.lo.get(music)?;
        let tracks = r
            .get(b"TNAM")?
            .chunks_exact(4)
            .map(|d| r.fid(FormId(u32::from_le_bytes(d.try_into().unwrap()))))
            .collect();
        drop(r);
        let candidates = self.eligible_music_tracks(tracks);
        let roll = self.rand();
        let flags = self.music_flags(music);
        let id = self.music.order.pick(music, &candidates, flags, roll)?;
        self.start_music_track(id, 0)
    }
    pub(crate) fn start_music_track(
        &mut self,
        id: FormId,
        depth: usize,
    ) -> Option<crate::music::Playback> {
        if depth > 8 {
            return None;
        }
        let r = self.lo.get(id)?;
        if r.tag().0 != *b"MUST" {
            return None;
        }
        let number = |tag| {
            r.get(tag)
                .filter(|d| d.len() >= 4)
                .map(|d| f32::from_le_bytes(d[..4].try_into().unwrap()))
                .filter(|f| f.is_finite() && *f >= 0.0)
        };
        let kind = r
            .get(b"CNAM")
            .filter(|d| d.len() >= 4)
            .map_or(crate::world::sound::MUST_SINGLE, |d| {
                u32::from_le_bytes(d[..4].try_into().unwrap())
            });
        let duration = number(b"FLTV");
        let now = self.scripts.wall_time;
        let mut run = crate::music::Playback {
            started: now,
            fade_out: number(b"DNAM").unwrap_or(0.0),
            ..Default::default()
        };
        if kind == crate::world::sound::MUST_SILENT {
            run.until = Some(now + duration.unwrap_or(0.0) as f64);
            return Some(run);
        }
        if kind == crate::world::sound::MUST_PALETTE {
            run.until = Some(now + duration.unwrap_or(0.0) as f64);
            let ids: Vec<_> = r
                .get(b"SNAM")
                .unwrap_or_default()
                .chunks_exact(4)
                .map(|d| r.fid(FormId(u32::from_le_bytes(d.try_into().unwrap()))))
                .collect();
            drop(r);
            for layer in ids.split(|id| id.is_null()) {
                let candidates = self.eligible_music_tracks(layer.to_vec());
                if candidates.is_empty() {
                    continue;
                }
                let pick = candidates[self.rand() as usize % candidates.len()];
                if let Some(playing) = self.start_music_track(pick, depth + 1) {
                    run.layers.push(crate::music::Layer {
                        candidates,
                        playing: Box::new(playing),
                    });
                }
            }
            return Some(run);
        }
        let path =
            crate::world::sound::sound_path(&esp::decode_zstring(r.get(b"ANAM")?), &self.vfs);
        run.outro = r
            .get(b"BNAM")
            .map(|d| crate::world::sound::sound_path(&esp::decode_zstring(d), &self.vfs));
        run.cues = r
            .get(b"FNAM")
            .unwrap_or_default()
            .chunks_exact(4)
            .map(|d| f32::from_le_bytes(d.try_into().unwrap()))
            .filter(|f| f.is_finite() && *f >= 0.0)
            .collect();
        let loop_region =
            r.get(b"LNAM")
                .filter(|d| d.len() >= 12)
                .map(|d| crate::audio::LoopRegion {
                    begin: f32::from_le_bytes(d[..4].try_into().unwrap()),
                    end: f32::from_le_bytes(d[4..8].try_into().unwrap()),
                    count: u32::from_le_bytes(d[8..12].try_into().unwrap()),
                });
        let mut params = crate::world::sound::default_params(
            &self.lo,
            &self.audio_defaults,
            b"MDSC",
            b"----",
            None,
        );
        params.loop_region = loop_region;
        if self.audio.is_none() {
            let path = self.audio_durations.request(&self.vfs, &path);
            run.pending_duration = Some(crate::music::PendingDuration { path, loop_region });
        }
        if let Some(a) = &mut self.audio
            && let Some(v) = a.play(&self.vfs, &path, params)
        {
            run.voices.push(v);
        }
        Some(run)
    }
    fn music_track_active(&self, run: &crate::music::Playback) -> bool {
        run.active(self.scripts.wall_time, &|v| {
            self.audio.as_ref().is_some_and(|a| a.is_playing(v))
        })
    }
    fn stop_music_track(&self, run: &crate::music::Playback, seconds: f32) {
        let mut ids = Vec::new();
        run.voice_ids(&mut ids);
        if let Some(a) = &self.audio {
            for v in ids {
                a.stop_with_fade(v, seconds);
            }
        }
    }
    pub(crate) fn tick_music_track(&mut self, run: &mut crate::music::Playback, depth: usize) {
        if depth > 8 {
            return;
        }
        self.audio_durations.poll();
        if let Some(pending) = &run.pending_duration
            && let Some(duration) = self.audio_durations.get(&pending.path)
        {
            if let Some(duration) = duration {
                let extra = pending.loop_region.map_or(0.0, |l| {
                    (l.end.min(duration) - l.begin.max(0.0)).max(0.0) * l.count as f32
                });
                run.until = Some(run.started + duration as f64 + extra as f64);
            }
            run.pending_duration = None;
        }
        let now = self.scripts.wall_time;
        if run
            .until
            .is_some_and(|end| now >= end - run.fade_out as f64)
        {
            if !run.fading {
                self.stop_music_track(
                    run,
                    run.until.map_or(0.0, |end| (end - now).max(0.0) as f32),
                );
                run.fading = true;
            }
            return;
        }
        for layer in &mut run.layers {
            self.tick_music_track(&mut layer.playing, depth + 1);
            if !self.music_track_active(&layer.playing) {
                let candidates = self.eligible_music_tracks(layer.candidates.clone());
                if !candidates.is_empty() {
                    let id = candidates[self.rand() as usize % candidates.len()];
                    if let Some(next) = self.start_music_track(id, depth + 1) {
                        layer.playing = Box::new(next);
                    }
                }
            }
        }
    }
    pub(crate) fn update_music(&mut self) {
        // With no game (the main menu, and loading from it) only the title
        // track plays: no location, so no default music type behind it.
        if self.no_game {
            return;
        }
        let now = self.scripts.wall_time;
        let location = self
            .location_music()
            .or_else(|| self.audio_defaults.get(b"DFMS"));
        let mut background = std::mem::take(&mut self.music.background);
        background.retain(|b| {
            let keep = if b.from_queue {
                self.music.queue.contains(b.music)
            } else {
                Some(b.music) == location
            };
            if !keep {
                self.stop_music_track(&b.playback, 0.005);
            }
            keep
        });
        for b in &mut background {
            self.tick_music_track(&mut b.playback, 0);
        }
        self.music.background = background;
        self.apply_music_ducking(crate::audio::director::MUSIC_DUCK);
        let mut run = std::mem::take(&mut self.music.playback);
        self.tick_music_track(&mut run, 0);
        let playing = self.music_track_active(&run);
        let had_track = !run.voices.is_empty() || run.until.is_some() || !run.layers.is_empty();
        self.music.playback = run;

        let (mut want, mut queued) = self.choose_music(location);
        if queued
            && let Some(m) = want
            && Some(m) == self.music.music_type
            && !playing
            && self.music_flags(m) & crate::music::PLAYS_ONE_SELECTION != 0
            && self
                .music
                .queue
                .entries
                .iter()
                .any(|e| e.music == m && e.started)
        {
            self.music.queue.remove(m);
            (want, queued) = self.choose_music(location);
        }
        if want == self.music.music_type {
            self.music.transition = None;
        }
        if want != self.music.music_type {
            let flags = want.map_or(0, |m| self.music_flags(m));
            let fade = want
                .and_then(|m| self.lo.get(m))
                .and_then(|r| {
                    r.get(b"WNAM")
                        .filter(|d| d.len() >= 4)
                        .map(|d| f32::from_le_bytes(d[..4].try_into().unwrap()))
                })
                .unwrap_or(0.0);
            let fade = crate::audio::director::music_fade(flags, fade);
            if playing
                && flags & (crate::music::ABRUPT_TRANSITION | crate::music::DUCKS_CURRENT) == 0
            {
                let position = self
                    .music
                    .playback
                    .voices
                    .first()
                    .and_then(|v| self.audio.as_ref()?.voice_position(*v))
                    .unwrap_or((now - self.music.playback.started) as f32);
                if self.music.transition.is_none_or(|(m, _)| m != want) {
                    self.music.transition = self
                        .music
                        .playback
                        .next_cue(position)
                        .map(|cue| (want, now + (cue - position) as f64));
                }
                if self.music.transition.is_some_and(|(_, at)| now < at) {
                    return;
                }
            }
            self.music.transition = None;
            let outgoing = std::mem::take(&mut self.music.playback);
            if let Some(i) = self
                .music
                .background
                .iter()
                .position(|b| Some(b.music) == want)
            {
                self.stop_music_track(&outgoing, fade);
                while self.music.background.len() > i + 1 {
                    let b = self.music.background.pop().unwrap();
                    self.stop_music_track(&b.playback, fade);
                }
                let b = self.music.background.pop().unwrap();
                self.music.playback = b.playback;
                self.music.from_queue = b.from_queue;
                self.music.music_type = want;
                self.music.next_at = now;
                let mut ids = Vec::new();
                self.music.playback.voice_ids(&mut ids);
                let gain = self.audio_defaults.get(b"MDSC").map_or(1.0, |c| {
                    crate::world::sound::category_static_volume(&self.lo, c)
                });
                if let Some(a) = &mut self.audio {
                    for v in ids {
                        a.set_volume_with_fade(v, gain, crate::audio::director::MUSIC_UNDUCK);
                    }
                }
                self.apply_music_ducking(crate::audio::director::MUSIC_UNDUCK);
                return;
            }
            if flags & crate::music::DUCKS_CURRENT != 0
                && let Some(music) = self.music.music_type
            {
                self.music.background.push(crate::music::Background {
                    music,
                    from_queue: self.music.from_queue,
                    playback: outgoing,
                });
            } else {
                self.stop_music_track(&outgoing, fade);
                let background = std::mem::take(&mut self.music.background);
                for b in background {
                    self.stop_music_track(&b.playback, fade);
                }
                if flags & crate::music::ABRUPT_TRANSITION == 0
                    && let Some(path) = outgoing.outro
                {
                    let mut p = crate::world::sound::default_params(
                        &self.lo,
                        &self.audio_defaults,
                        b"MDSC",
                        b"----",
                        None,
                    );
                    p.fade_in = 0.005;
                    if let Some(a) = &mut self.audio {
                        a.play(&self.vfs, &path, p);
                    }
                }
            }
            self.music.music_type = want;
            self.music.from_queue = queued;
            self.music.next_at = now;
            self.apply_music_ducking(crate::audio::director::MUSIC_DUCK);
        } else if !playing && had_track {
            self.music.transition = None;
            self.music.playback = Default::default();
            self.music.next_at = now + 20.0 + (self.rand() % 40) as f64;
        }
        if !self.music_track_active(&self.music.playback) && now >= self.music.next_at {
            if let Some(m) = want
                && let Some(run) = self.pick_track(m)
            {
                self.music.playback = run;
                if queued
                    && let Some(e) = self.music.queue.entries.iter_mut().find(|e| e.music == m)
                {
                    e.started = true;
                }
            }
            self.music.next_at = now + 20.0 + (self.rand() % 40) as f64;
        }
    }

    /// The music type to play and whether it is a queued one.
    fn choose_music(&self, location: Option<FormId>) -> (Option<FormId>, bool) {
        if self.audio_director.inputs.stats
            && let Some(m) = self.audio_defaults.get(b"SSSC")
        {
            return (Some(m), true);
        }
        match self
            .music
            .queue
            .choose(location, |m| self.music_priority(m))
        {
            Some((m, queued)) => (Some(m), queued),
            None => (None, false),
        }
    }

    /// Keep the distant LOD quadtree in sync with the camera.
    fn update_lod(&mut self) {
        let _timing = crate::diagnostics::Span::new("lod.total");
        let Location::Exterior { center, .. } = self.location else {
            self.scene.lod.clear();
            return;
        };
        let r = self.radius as f32;
        self.scene.lod_clip = [
            (center.0 as f32 - r) * CELL_SIZE,
            (center.1 as f32 - r) * CELL_SIZE,
            (center.0 as f32 + r + 1.0) * CELL_SIZE,
            (center.1 as f32 + r + 1.0) * CELL_SIZE,
        ];
        if let Some(trees) = &mut self.tree_lod {
            if trees.stream(&self.vfs, self.camera.position, self.radius) {
                self.scene.tree_lod = trees
                    .instances()
                    .map(|i| {
                        let mut clone = Instance::new(i.model.clone(), i.transform);
                        clone.ref_id = i.ref_id;
                        clone.fade_class = i.fade_class;
                        clone
                    })
                    .collect();
            }
        }
        let visibility: Vec<_> = self
            .scene
            .tree_lod
            .iter()
            .map(|i| self.is_disabled(FormId(i.ref_id)))
            .collect();
        for (tree, hidden) in self.scene.tree_lod.iter_mut().zip(visibility) {
            tree.hidden = hidden;
        }
        let Some(lod) = self.lod.as_mut() else { return };
        let mut want = lod.desired(self.camera.position.truncate());
        if let Ok(only) = std::env::var("VRM_LOD_ONLY") {
            let v: Vec<i32> = only.split(',').filter_map(|x| x.parse().ok()).collect();
            if v.len() == 3 {
                want = vec![(v[0], v[1], v[2])];
            }
        }
        crate::world::lod::stream(&self.vfs, &mut self.renderer, lod, &want, 4);
        if lod.dirty {
            lod.dirty = false;
            self.scene.lod = lod
                .instances()
                .map(|i| crate::render::Instance::new(i.model.clone(), i.transform))
                .collect();
        }
    }

    /// A save is loading, and the old game's cells are gone: forget what the
    /// old game left running that saves neither hold nor replace
    /// (`plans/saves-remaining.md`, step 1). Settings, caches and console
    /// toggles stay.
    pub(crate) fn reset_session_for_load(&mut self) {
        // The save's player is alive (saves aren't made dead); a death
        // timer left over would hold the loaded player dead until the
        // loaded clock reached it, then reset their health.
        self.player_died_at = None;
        self.barks.reset_for_load();
        self.script_sounds.reset_for_load();
        self.pending_moveto = None;
        self.script_precip = None;
        self.dependent_animated.clear();
        self.title_sequence = Default::default();
        self.gift = None;
        self.lockpick = None;
        self.console_ref = None;
        // Their bodies went with the cells; the attach points' scripts make
        // them again as their cells load.
        self.release_all_havok_constraints();
    }

    pub(crate) fn unload_all(&mut self) {
        self.finish_player_knock();
        // Unloading stands knocked actors up; saved ones still waiting for
        // their cells do too.
        self.world_state.pending_knocks.clear();
        self.world_state.pending_fights.clear();
        self.world_state.pending_conversation = None;
        self.tree_lod = None;
        self.scene.tree_lod.clear();
        if let Some(a) = self.audio.as_mut() {
            a.stop_all();
        }
        self.music.playback = Default::default();
        self.music.music_type = None;
        self.music.next_at = 0.0;
        self.ambient_voices.clear();
        self.music.background.clear();
        self.music.transition = None;
        let keys: Vec<CellKey> = self.cells.keys().copied().collect();
        // The cells left behind keep their actors going for a while.
        self.away_steps.buffered = keys.iter().filter_map(|&k| self.place_of_key(k)).collect();
        for k in keys {
            self.remember_actors(k);
            self.unload_loose(k);
            self.park_object_graphs(k);
        }
        self.scene.cells.clear();
        self.scene.lights.clear();
        self.scene.dynamic.clear();
        self.scene.membranes.clear();
        self.scene.first_person = None;
        self.scene.first_person_effects.clear();
        self.scene.first_person_particles.clear();
        self.scene.first_person_membranes.clear();
        self.scene.far.clear();
        self.scene.particles.clear();
        self.projectiles.clear();
        self.cells.clear();
        self.breath.clear();
        self.physics.clear();
        self.pending_loads.clear();
        self.pending_models.clear();
        self.world_persistent.clear();
        self.nav.clear();
        self.furniture = Default::default();
        self.moved_refs.clear();
        self.actor_cells.clear();
    }

    /// The share of their speed the player keeps sneaking: the NPC sneaking
    /// movement type's forward speeds against the default's.
    fn player_sneak_speed(&mut self) -> f32 {
        let types = self
            .move_types
            .get_or_insert_with(|| crate::world::movement::movement_types(&self.lo));
        match (types.get("npcsneaking"), types.get("npcdefault")) {
            (Some(s), Some(d)) if d.walk > 0.0 && d.run > 0.0 => {
                (s.walk / d.walk + s.run / d.run) / 2.0
            }
            _ => 0.6,
        }
    }

    pub(crate) fn player_turn_rate(&mut self) -> f32 {
        self.move_types
            .get_or_insert_with(|| crate::world::movement::movement_types(&self.lo))
            .get("npcdefault")
            .map_or(10.0, |m| {
                if self.player.moving {
                    m.turn_moving
                } else {
                    m.turn_walk
                }
            })
    }

    /// Place the player with their feet at `feet`, facing `yaw` (radians).
    pub fn place_player(&mut self, feet: Vec3, yaw: f32) {
        let sneaking = self.player.sneaking;
        self.player = Player::new(Vec3::ZERO);
        self.player.sneaking = sneaking;
        self.player.crouch = sneaking as u8 as f32;
        // Settling onto the ground isn't a landing.
        self.footsteps.airborne = f32::NEG_INFINITY;
        self.player.position = feet
            + Vec3::Z
                * (self.physics.player_half_height
                    + self.physics.player_radius
                    + PLACEMENT_CLEARANCE);
        self.camera.yaw = yaw;
        self.camera.pitch = 0.0;
        self.camera.position = self.player.eye();
    }

    // ------------------------------------------------------------------ cells

    /// Instantiate objects into a render cell plus physics, returning runtime data.
    fn instantiate(
        &mut self,
        key: CellKey,
        objects: &[PlacedObject],
        lights: Vec<PointLight>,
        doors: Vec<Door>,
    ) {
        self.scene.cells.insert(key, RenderCell::default());
        self.cells.insert(
            key,
            CellRuntime {
                lights,
                doors,
                ..Default::default()
            },
        );
        self.add_objects(key, objects, false);
        if let Some(rt) = self.cells.get(&key) {
            let doors = rt.animated.iter().filter(|a| a.door).count();
            if !rt.animated.is_empty() {
                log::debug!(
                    "{key:?}: {} animated objects ({doors} doors)",
                    rt.animated.len()
                );
            }
            if !rt.loose.is_empty() {
                log::debug!("{key:?}: {} loose objects", rt.loose.len());
            }
        }
    }

    /// The model a placed object is drawn with: harvested plants' picked
    /// form, else (with no variant named) the placed form, which runs its
    /// standalone node controllers.
    fn placed_model(&self, o: &PlacedObject) -> String {
        if self.is_harvested(o.ref_id) {
            format!("{}#harvested", o.model)
        } else if !o.model.contains('#') {
            format!("{}#world", o.model)
        } else {
            o.model.clone()
        }
    }

    /// The models of an exterior cell's placed objects, as `add_objects`
    /// draws them. Moved and created objects are left out (few; loaded with
    /// the cell).
    fn exterior_cell_models(&mut self, world: FormId, x: i32, y: i32) -> Vec<String> {
        let (mut objects, mut lights, mut doors) = (Vec::new(), Vec::new(), Vec::new());
        if let Some(cid) = self
            .lo
            .world(world)
            .and_then(|w| w.cells.get(&(x, y)).copied())
        {
            let references = self.cell_references.get(&self.lo, cid);
            for placed in references.exterior_entries() {
                cell::add_cached_reference(&self.lo, placed, &mut objects, &mut lights, &mut doors);
            }
        }
        for placed in self.world_persistent.get(&(x, y)).into_iter().flatten() {
            cell::add_cached_reference(&self.lo, placed, &mut objects, &mut lights, &mut doors);
        }
        let mut paths: Vec<String> = objects.iter().map(|o| self.placed_model(o)).collect();
        paths.sort_unstable();
        paths.dedup();
        paths
    }

    /// Draw objects in a loaded cell, with their collision: loose objects as
    /// bodies of their own (falling at once when `fresh`ly made).
    pub(crate) fn add_objects(&mut self, key: CellKey, objects: &[PlacedObject], fresh: bool) {
        let mut timing = crate::diagnostics::Span::new("objects.models");
        crate::diagnostics::count("objects.requested", objects.len());
        // Placed objects run their standalone node controllers. Other model
        // users (attachments, far references) keep their existing static form.
        let placed: Vec<PlacedObject> = objects
            .iter()
            .map(|o| {
                let mut o = o.clone();
                o.model = self.placed_model(&o);
                o
            })
            .collect();
        let objects = &placed;
        let paths: Vec<String> = objects.iter().map(|o| o.model.clone()).collect();
        // Those asked for in the background (`update_streaming`) are in.
        self.models.load_all(&mut self.renderer, &self.vfs, &paths);
        timing.next("objects.instances_collision");
        // Both or neither: taking one alone would drop it.
        if !self.scene.cells.contains_key(&key) || !self.cells.contains_key(&key) {
            return;
        }
        let (Some(mut rc), Some(mut rt)) = (self.scene.cells.remove(&key), self.cells.remove(&key))
        else {
            return;
        };
        let mut loose = Vec::new();
        for o in objects {
            rt.refs.push(o.ref_id);
            let hidden = self.is_disabled(o.ref_id);
            if let Some(m) = self.models.get(&o.model) {
                let mut inst = Instance::new(m, o.transform);
                inst.ref_id = o.ref_id.0;
                inst.base = o.base.0;
                if self.lo.tag_of(o.base).is_some_and(|t| t.0 == *b"TREE") {
                    inst.fade_class = crate::render::distance::Class::Tree;
                }
                if self
                    .lo
                    .tag_of(o.base)
                    .is_some_and(|t| crate::render::distance::item_tag(&t.0))
                {
                    inst.fade_class = crate::render::distance::Class::Item;
                }
                inst.hidden = hidden;
                rc.instances.push(inst);
            }
            if self
                .models
                .collision(&o.model)
                .is_some_and(|c| c.is_loose())
            {
                // The root model's instance, and those of its bodies' nodes.
                let mut drawn: Vec<(Option<String>, usize)> = Vec::new();
                if self.models.get(&o.model).is_some() {
                    drawn.push((None, rc.instances.len() - 1));
                }
                for part in self.models.anim(&o.model).iter().flat_map(|a| &a.parts) {
                    let mut inst =
                        Instance::new(part.model.clone(), o.transform * part.parent * part.rest);
                    inst.ref_id = o.ref_id.0;
                    inst.base = o.base.0;
                    if self
                        .lo
                        .tag_of(o.base)
                        .is_some_and(|t| crate::render::distance::item_tag(&t.0))
                    {
                        inst.fade_class = crate::render::distance::Class::Item;
                    }
                    inst.hidden = hidden;
                    drawn.push((Some(part.node.clone()), rc.instances.len()));
                    rc.instances.push(inst);
                }
                loose.push((o.ref_id, o.model.clone(), o.transform, drawn));
                continue;
            }
            let tagged = match self.models.collision(&o.model) {
                Some(c) => {
                    if self.flora(o.base).is_some() {
                        self.physics.add_picks(&c, o.transform, o.ref_id);
                    }
                    self.physics.add_static_tagged(&c, o.transform, o.ref_id)
                }
                None => Vec::new(),
            };
            rt.colliders.extend(tagged.iter().map(|(h, _)| *h));
            rt.obstacles.extend(crate::obstacles::Obstacle::new(
                &self.lo, o.ref_id, o.base, &tagged,
            ));
            if !tagged.is_empty() && self.is_disabled(o.ref_id) {
                self.physics.set_owner_enabled(o.ref_id, false);
            }
            if let Some(mut obj) =
                self.animated_object(o.ref_id, &o.model, o.transform, &mut rc.instances, &tagged)
            {
                self.start_object_graph(&mut obj, &tagged);
                if obj.open {
                    self.physics.set_enabled(&obj.colliders, false);
                }
                rt.animated.push(obj);
            }
        }
        self.scene.cells.insert(key, rc);
        self.cells.insert(key, rt);
        for (r, model, transform, drawn) in loose {
            self.add_loose(key, r, &model, transform, fresh, drawn);
        }
    }

    /// Hand work to the VM ([`papyrus::HostOp`]): done now, or, while a
    /// native runs (the VM is out of the engine then), queued for the VM to
    /// do as the native returns. A reference a script makes or a cell a
    /// script's `MoveTo` loads gets its scripts so, and the script sees them.
    pub(crate) fn vm_ops(&mut self, ops: Vec<papyrus::HostOp>) {
        if ops.is_empty() {
            return;
        }
        if self.scripts.native_depth > 0 {
            self.scripts.vm_ops.extend(ops);
            return;
        }
        let mut vm = std::mem::take(&mut self.vm);
        {
            let mut host = crate::script::EngineHost { engine: self };
            for op in ops {
                vm.apply(&mut host, op);
            }
        }
        self.vm = vm;
    }

    /// A script's properties as the VM takes them.
    pub(crate) fn script_props(
        &self,
        s: &crate::script::vmad::ScriptRef,
    ) -> Vec<(String, papyrus::Value)> {
        s.properties
            .iter()
            .map(|(n, pv)| {
                (
                    n.clone(),
                    crate::script::vmad::to_value(pv, &|f| self.native_class(f)),
                )
            })
            .collect()
    }

    /// Attach scripts for references in a newly loaded cell and send load
    /// events, to them and to the aliases holding them. Returns the objects
    /// given scripts and those aliases.
    pub(crate) fn attach_cell_scripts(&mut self, refs: &[FormId]) -> Vec<papyrus::ObjectId> {
        use papyrus::HostOp;
        let event = |obj, name: &str| HostOp::Event {
            obj,
            name: name.into(),
            args: vec![],
        };
        let mut ops = Vec::new();
        let mut attached = Vec::new();
        for &r in refs {
            // The aliases holding it hear its load events as it does (MQ101's
            // horses' aliases count their cells loading).
            let aliases: Vec<papyrus::ObjectId> = self
                .objects_of_ref(r)
                .into_iter()
                .filter(|o| matches!(o, papyrus::ObjectId::Alias { .. }))
                .collect();
            for &obj in &aliases {
                ops.push(event(obj, "OnLoad"));
                ops.push(event(obj, "OnCellAttach"));
            }
            attached.extend(aliases);
            let (mut scripts, base) = match self.lo.get(r) {
                Some(rec) => {
                    let own = crate::script::vmad::parse(&rec)
                        .map(|v| v.scripts)
                        .unwrap_or_default();
                    // Actors take their base's scripts from its script part (templates).
                    let base = if rec.tag().0 == *b"ACHR" {
                        self.templates_of(r)
                            .map_or(FormId::NULL, |t| t.of(crate::world::template::SCRIPT))
                    } else {
                        records::reference(&rec).base
                    };
                    (own, base)
                }
                // Created objects have their base's; created actors their
                // base's script part, as placed ones.
                None => match self.created(r) {
                    Some(c) if !c.actor => (Vec::new(), c.base),
                    Some(_) => (
                        Vec::new(),
                        self.templates_of(r)
                            .map_or(FormId::NULL, |t| t.of(crate::world::template::SCRIPT)),
                    ),
                    None => continue,
                },
            };
            if let Some(b) = self.lo.get(base)
                && let Some(bv) = crate::script::vmad::parse(&b)
            {
                // A reference's own copy of a base script keeps the base's
                // properties it doesn't set (its VMAD holds only those it
                // overrides: a swinging blade's sets its `TrapLevel`, its base
                // the damage and sounds).
                for s in bv.scripts {
                    match scripts
                        .iter_mut()
                        .find(|x| x.name.eq_ignore_ascii_case(&s.name))
                    {
                        Some(own) => {
                            for (n, v) in s.properties {
                                if !own
                                    .properties
                                    .iter()
                                    .any(|(o, _)| o.eq_ignore_ascii_case(&n))
                                {
                                    own.properties.push((n, v));
                                }
                            }
                        }
                        None => scripts.push(s),
                    }
                }
            }
            if scripts.is_empty() {
                continue;
            }
            let obj = papyrus::ObjectId::Form(r.0);
            for s in &scripts {
                ops.push(HostOp::Attach {
                    obj,
                    script: s.name.clone(),
                    props: self.script_props(s),
                });
            }
            if self.scripts.initialized.insert(obj) {
                ops.push(event(obj, "OnInit"));
            }
            ops.push(event(obj, "OnLoad"));
            ops.push(event(obj, "OnCellAttach"));
            attached.push(obj);
        }
        self.vm_ops(ops);
        attached
    }

    /// `OnCellLoad` to a loaded cell's scripted objects, once all of them
    /// have their scripts (a puzzle pillar's sets up with its lever's).
    fn send_cell_load(&mut self, objs: &[papyrus::ObjectId]) {
        let ops = objs
            .iter()
            .map(|&obj| papyrus::HostOp::Event {
                obj,
                name: "OnCellLoad".into(),
                args: vec![],
            })
            .collect();
        self.vm_ops(ops);
    }

    pub(crate) fn skeleton(
        &mut self,
        path: &str,
    ) -> Option<std::sync::Arc<crate::world::skeleton::Skeleton>> {
        if let Some(s) = self.skeletons.get(path) {
            return s.clone();
        }
        let s = self
            .vfs
            .read(path)
            .and_then(|d| nif::Nif::parse(&d).ok())
            .map(|n| std::sync::Arc::new(crate::world::skeleton::Skeleton::from_nif(&n)));
        if s.is_none() {
            log::warn!("missing skeleton {path}");
        }
        self.skeletons.insert(path.to_owned(), s.clone());
        s
    }

    /// Bind an actor's models to its skeleton: skinned parts with their bones
    /// mapped, rigid models (weapons, shields) hung from the bone they name and
    /// which item each of those comes from.
    #[allow(clippy::type_complexity)]
    /// The graph a worn model poses the actor's own skeleton with
    /// (`BSBehaviorGraphExtraData` "controls base skeleton": a tail), if the
    /// skeleton has the bones it names.
    pub(crate) fn wearer_graph(
        &mut self,
        d: &crate::world::actor::ActorDesc,
        skel: &crate::world::skeleton::Skeleton,
    ) -> Option<crate::world::behavior::GraphAnim> {
        let path = d.models.iter().find_map(|(m, _)| {
            self.models
                .anim(m)?
                .graph
                .as_ref()
                .filter(|g| g.2)
                .map(|g| g.0.clone())
        })?;
        let project = self.graphs.project(&self.vfs, &path)?;
        let character = project.shared.project.character.as_ref()?;
        let rig = character.rig.to_ascii_lowercase().replace('\\', "/");
        let rig = format!("{}/{}.nif", project.dir, rig.strip_suffix(".hkx")?);
        log::debug!("{}: wearer graph {path}", d.ref_id);
        Some(crate::world::behavior::GraphAnim::new(
            project,
            &rig,
            d.female,
            skel,
            self.rng ^ d.ref_id.0 as u64 ^ 0x7a11,
        ))
    }

    pub(crate) fn actor_meshes(
        &mut self,
        d: &crate::world::actor::ActorDesc,
        skel: &crate::world::skeleton::Skeleton,
    ) -> (
        Vec<crate::render::ActorMesh>,
        Vec<(std::sync::Arc<crate::render::GpuModel>, usize, glam::Mat4)>,
        Vec<(FormId, String)>,
    ) {
        let mut meshes = Vec::new();
        let mut equipment = Vec::new();
        let mut rigid = Vec::new();
        for (m, item) in &d.models {
            let Some(model) = self.models.get(m) else {
                log::debug!("{}: missing model {m}", d.name);
                continue;
            };
            // Rigid models (weapons, shields) hang from the bone they name.
            if model.skinned.is_empty() && !model.parts.is_empty() {
                match self
                    .parent_bone(m)
                    .and_then(|b| skel.find(&b).map(|i| (b, i)))
                {
                    Some((_, bone)) => {
                        equipment.push((model.clone(), bone, glam::Mat4::IDENTITY));
                        rigid.push((*item, m.clone()));
                    }
                    None if self.lo.tag_of(*item).is_some_and(|t| t.0 == *b"WEAP") => {
                        // First-person weapon STATs need no sheath/Prn node;
                        // the drawn equipment path supplies WEAPON/SHIELD.
                        rigid.push((*item, m.clone()));
                    }
                    None => log::debug!(
                        "{}: rigid model {m} has no parent bone in {}",
                        d.name,
                        d.skeleton
                    ),
                }
                continue;
            }
            for (pi, part) in model.skinned.iter().enumerate() {
                let bone_map = part
                    .bone_names
                    .iter()
                    .map(|n| {
                        skel.find(n).unwrap_or_else(|| {
                            log::debug!(
                                "{}: bone {n:?} of {m} not in skeleton {}",
                                d.name,
                                d.skeleton
                            );
                            usize::MAX
                        })
                    })
                    .collect();
                meshes.push(crate::render::ActorMesh {
                    model: model.clone(),
                    part: pi,
                    bone_map,
                });
            }
        }
        (meshes, equipment, rigid)
    }

    /// Install models parsed in the background, and dress the actors whose
    /// models are now all in (their materials then fade in as their textures
    /// arrive). Actors that left meanwhile are forgotten.
    pub(crate) fn dress_waiting_actors(&mut self) {
        let _timing = crate::diagnostics::Span::new("sim.dress");
        if !self
            .models
            .poll(&mut self.renderer, &self.vfs, DRESS_BUDGET)
            && self.undressed.is_empty()
        {
            return;
        }
        let ready: Vec<FormId> = self
            .undressed
            .iter()
            .filter(|(_, paths)| paths.iter().all(|p| self.models.loaded(p)))
            .map(|(&a, _)| a)
            .collect();
        // A few each frame: at least one, then until the budget is spent.
        let start = std::time::Instant::now();
        for actor in ready {
            if start.elapsed() >= DRESS_BUDGET {
                break;
            }
            self.undressed.remove(&actor);
            if self.actor_cells.contains_key(&actor) {
                self.redress(actor);
            }
        }
        self.undressed
            .retain(|a, _| self.actor_cells.contains_key(a));
    }

    /// Spawn actors (ACHR references) into a loaded cell, optionally away from their
    /// editor location (NaN: anywhere on the cell's navmesh).
    pub(crate) fn spawn_actors(&mut self, key: CellKey, refs: &[(FormId, Option<Vec3>)]) {
        self.spawn_actors_with_headings(key, refs, &std::collections::HashMap::new(), false);
    }

    /// Spawn actors where their schedule has them, applying the package marker
    /// heading policy computed with the same package/location resolution.
    pub(crate) fn spawn_scheduled_actors(&mut self, key: CellKey, refs: &[(FormId, Option<Vec3>)]) {
        self.spawn_scheduled_actors_inner(key, refs, false);
    }

    fn spawn_scheduled_actors_inner(
        &mut self,
        key: CellKey,
        refs: &[(FormId, Option<Vec3>)],
        cell_load: bool,
    ) {
        let headings: std::collections::HashMap<_, _> = refs
            .iter()
            .filter_map(|(r, _)| {
                self.whereabouts
                    .placement_heading
                    .get(r)
                    .copied()
                    .map(|heading| (*r, heading))
            })
            .collect();
        self.spawn_actors_with_headings(key, refs, &headings, cell_load);
    }

    fn spawn_actors_with_headings(
        &mut self,
        key: CellKey,
        refs: &[(FormId, Option<Vec3>)],
        headings: &std::collections::HashMap<FormId, crate::ai::schedule::PlacementHeading>,
        cell_load: bool,
    ) {
        let mut descs = Vec::new();
        let cell_meshes = self
            .cells
            .get(&key)
            .map(|rt| rt.navmeshes.clone())
            .unwrap_or_default();
        // Where actors already stand, those placed here included.
        let mut taken: Vec<Vec3> = self
            .cells
            .get(&key)
            .map(|rt| rt.actors.iter().map(|a| a.exec.pos).collect())
            .unwrap_or_default();
        let here = self.place_of_key(key);
        for &(r, mut at) in refs {
            let is_actor = self.lo.tag_of(r).map_or_else(
                || self.created(r).is_some_and(|c| c.actor),
                |t| t.0 == *b"ACHR",
            );
            if !is_actor || self.actor_cells.contains_key(&r) || self.is_disabled(r) {
                continue;
            }
            let Some(rf) = self.reference_of(r) else {
                continue;
            };
            // Wearing what it was when last seen, if anything.
            if let Some(mut d) = crate::world::actor::describe_reference(
                &self.lo,
                &rf,
                &self.scripts.globals,
                self.inventories.get(&r),
            ) {
                let editor_pos = d.transform.w_axis.truncate();
                // Back where it left, as it left: standing where it stood,
                // turned as it was.
                let resume = self.away.get(&r).and_then(|x| {
                    let stage = x.resumes_in(here)?;
                    at = Some(x.pos);
                    let (scale, _, pos) = d.transform.to_scale_rotation_translation();
                    d.transform = glam::Mat4::from_scale_rotation_translation(
                        scale,
                        glam::Quat::from_rotation_z(-x.heading),
                        pos,
                    );
                    Some(stage)
                });
                // Explicitly moved references and bodies retain their own
                // transform. Ordinary (unscheduled) spawns never pass a policy.
                let placement_heading = crate::ai::schedule::heading_for_spawn(
                    headings.get(&r).copied(),
                    self.world_state.dead.contains_key(&r),
                    self.world_state.moved.contains_key(&r),
                )
                .filter(|_| resume.is_none());
                if let Some(heading) = placement_heading {
                    d.transform = heading.orient(d.transform);
                }
                if let Some(p) = at {
                    let mut rng = self.rand() | 1;
                    let mut rand = move || {
                        rng ^= rng << 13;
                        rng ^= rng >> 7;
                        rng ^= rng << 17;
                        rng
                    };
                    let spot = if self.world_state.dead.contains_key(&r)
                        || self.world_state.moved.get(&r).is_some_and(|m| m.pos == p)
                    {
                        // A body lies where it fell.
                        Some(p)
                    } else if p.is_nan() {
                        self.nav.random_point_in(&cell_meshes, &mut rand)
                    } else {
                        // Where its package had it, fallen onto the floor
                        // beneath (autotest6: not spread out), out of the way
                        // of any already there.
                        Some(clear_of(&self.nav, self.nav.floor_below(p), &taken))
                    };
                    let Some(spot) = spot else { continue };
                    taken.push(spot);
                    d.transform.w_axis = spot.extend(1.0);
                }
                descs.push((d, editor_pos, placement_heading, resume));
            }
        }
        if descs.is_empty() {
            return;
        }
        let paths: Vec<String> = descs
            .iter()
            .flat_map(|(d, ..)| d.models.iter().map(|(m, _)| m.clone()))
            .collect();
        // In the windowed game their models are parsed in the background:
        // an actor whose models aren't all in yet is drawn with nothing until
        // they are (`dress_waiting_actors`).
        let background = self.renderer.loads_in_background();
        if background {
            let vfs = self.vfs.clone();
            self.models.request(&vfs, &paths);
            self.models
                .poll(&mut self.renderer, &self.vfs, DRESS_BUDGET);
        } else {
            self.models.load_all(&mut self.renderer, &self.vfs, &paths);
        }
        let mut actors = Vec::new();
        let mut runtimes = Vec::new();
        for (ai, (d, editor_pos, placement_heading, resume)) in descs.iter().enumerate() {
            let Some(skel) = self.skeleton(&d.skeleton) else {
                continue;
            };
            let idle = crate::world::animation::idle_clip(&d.skeleton, d.female)
                .iter()
                .find_map(|c| self.anims.clip(&self.vfs, c, &d.skeleton, &skel));
            let project = d
                .behavior
                .as_deref()
                .and_then(|p| self.graphs.project(&self.vfs, p));
            // With root motion from the project's animation data: the AI walks at its speed.
            let motion_project = project
                .as_ref()
                .filter(|p| !p.humanoid())
                .map(|p| p.name.clone());
            let walk = crate::world::animation::locomotion_clip(&d.skeleton, d.female, false)
                .iter()
                .find_map(|c| match &motion_project {
                    Some(p) => {
                        self.anims
                            .clip_in_project(&self.vfs, c, &d.skeleton, &skel, Some(p))
                    }
                    None => self.anims.clip(&self.vfs, c, &d.skeleton, &skel),
                });
            // Desynchronise actors sharing a clip.
            let start = (ai as f32 * 1.618) % 7.0;
            let packages = self.actor_packages(d.ref_id, d.npc);
            let mut rt = crate::ai::ActorRuntime::new(
                d.ref_id,
                d.npc,
                skel.clone(),
                d.transform,
                packages,
                start * 0.3,
            );
            rt.exec.alias_gen = self.scripts.alias_gen;
            if let Some(&scale) = self.ref_state.scales.get(&d.ref_id) {
                // Scripts gave the reference its own scale; the NPC's and the
                // race's heights stay on top.
                let placed = self
                    .lo
                    .get(d.ref_id)
                    .map_or(1.0, |rec| crate::world::records::reference(&rec).scale);
                if placed > 0.0 {
                    rt.scale *= scale / placed;
                }
            }
            if let Some(crate::ai::schedule::PlacementHeading::Turn(heading)) = placement_heading {
                rt.turn_after_arrival = Some(*heading);
            }
            rt.editor_pos = *editor_pos;
            rt.skeleton_path = d.skeleton.clone();
            rt.female = d.female;
            rt.child = self.npc_race(d.npc).is_some_and(|r| self.race_is_child(r));
            let mut stats =
                crate::ai::combat::CombatStats::of(self, d.ref_id, &d.templates, d.race);
            self.apply_actor_values(d.ref_id, &mut stats);
            // Scripts' faction changes outlast the actor's loading, and its
            // aliases' factions (`ALFC`) count while they hold it.
            stats.factions = self.member_factions(d.ref_id);
            rt.exec.npc = d.npc;
            if let Some(x) = self.away.get(&d.ref_id) {
                rt.exec.take_back(x, resume.is_some());
            }
            // It carries on from where it was, walking or standing, or
            // starts out afresh (`Stage::starts_fresh`).
            let behaves = rt
                .exec
                .current
                .and_then(|i| rt.exec.packages.get(i))
                .map(|p| p.behaviour);
            rt.fresh &= crate::ai::exec::Stage::starts_fresh(*resume, behaves);
            if cell_load
                && resume.is_none()
                && !self.world_state.dead.contains_key(&d.ref_id)
                && !self.world_state.moved.contains_key(&d.ref_id)
                && matches!(key, CellKey::Interior(_))
            {
                rt.load_cell = Some(key);
            }
            log::debug!(
                "{} cell spawn {key:?}: pending={:?} resume={resume:?} fresh={} load_cell={:?}",
                d.ref_id,
                rt.exec.pos,
                rt.fresh,
                rt.load_cell
            );
            rt.exec.health = self.returning_health(d.ref_id, stats.max_health);
            rt.exec.stamina = stats.max_stamina;
            rt.power_cost = self.power_attack_cost(d.ref_id, d.inventory.weapon(&self.lo));
            if let Some(bow) = d
                .inventory
                .weapon(&self.lo)
                .filter(|&w| crate::ai::archery::is_bow(&self.lo, w))
            {
                rt.bow = true;
                rt.bow_speed = crate::ai::archery::bow_speed(&self.lo, bow);
                log::debug!("{} wields bow {bow} (speed {})", d.ref_id, rt.bow_speed);
            }
            rt.stats = std::sync::Arc::new(stats);
            rt.worn = self.worn_items(&d.inventory);
            rt.footstep_set = d.footsteps.and_then(|f| self.footstep_set(f));
            log::debug!(target: "footsteps", "{} ({}) walks with footstep set {:?}", d.ref_id, d.name, d.footsteps);
            rt.hands = crate::ai::combat::fighting_hands(&self.lo, &d.inventory);
            rt.weapon_reach = d
                .inventory
                .weapon(&self.lo)
                .and_then(|w| self.lo.get(w))
                .and_then(|r| {
                    r.get(b"DNAM")
                        .filter(|x| x.len() >= 12)
                        .map(|x| f32::from_le_bytes(x[8..12].try_into().unwrap()))
                })
                .unwrap_or(0.0);
            rt.anim = idle
                .clone()
                .map(|c| crate::world::animation::ActorAnim::new(c, &skel, start));
            let mut first_pose = None;
            // Actors run their race's behaviour graph, set up as the game does for NPCs.
            if let Some(project) = project {
                // Speeds and turn rates of the graph's default and sneaking movement types.
                let types = self
                    .move_types
                    .get_or_insert_with(|| crate::world::movement::movement_types(&self.lo));
                let character = project
                    .shared
                    .project
                    .character
                    .as_ref()
                    .map_or("", |c| c.name.as_str());
                let (default, sneak) = crate::world::movement::graph_movement_types(
                    project.shared.variables(),
                    character,
                );
                rt.moves = default.and_then(|(n, v)| Some((*types.get(&n)?, v)));
                rt.sneak_moves = sneak.and_then(|(n, v)| Some((*types.get(&n)?, v)));
                rt.sprint_moves = crate::world::movement::special_movement_type(
                    project.shared.variables(),
                    "sprint",
                )
                .and_then(|(n, v)| Some((*types.get(&n)?, v)));
                rt.swim_moves = if project.humanoid() {
                    // The humanoid graph has no NPC swim iState constant; the
                    // only swim constant in its subgraphs belongs to the mount.
                    types
                        .get("npcswimming")
                        .map(|m| (*m, rt.moves.map_or(0.0, |(_, v)| v)))
                } else {
                    crate::world::movement::special_movement_type(
                        project.shared.variables(),
                        "swim",
                    )
                    .and_then(|(n, v)| Some((*types.get(&n)?, v)))
                };
                let humanoid = project.humanoid();
                let mut g = crate::world::behavior::GraphAnim::new(
                    project,
                    &d.skeleton,
                    d.female,
                    &skel,
                    self.rng ^ d.ref_id.0 as u64,
                );
                g.label = d.ref_id.to_string();
                g.set_variable("IsNPC", 1.0);
                if let Some(tail) = self.wearer_graph(d, &skel) {
                    g.attach_aux(tail);
                }
                if humanoid {
                    for (var, value) in
                        [("IsNPC", 1.0), ("i1stPerson", 0.0), ("IsFirstPerson", 0.0)]
                    {
                        g.set_variable(var, value);
                    }
                    // NPC weight picks between skinny and muscular body poses.
                    g.set_variable("weapAdj", d.weight);
                    // What the hands hold (sheathed): the graph picks equip / unequip
                    // and weapon-drawn behaviours by it, and its attacks' speeds.
                    let speeds = self.weapon_speed_mults(d.ref_id);
                    for (var, value) in
                        crate::ai::combat::hand_graph_vars(&self.lo, &d.inventory, speeds)
                    {
                        g.set_variable(var, value);
                    }
                }
                // Desynchronise actors standing about.
                // Only a fallback for a movement type without a walking speed
                // (`ActorRuntime::walk_speed`): working it out decodes clips.
                if rt.moves.is_none_or(|(m, _)| m.walk <= 1.0) {
                    rt.graph_walk_speed = g.walk_speed(&self.vfs, &mut self.anims, &skel);
                }
                first_pose = Some(g.update(start, &self.vfs, &mut self.anims, &skel).pose);
                rt.graph = Some(g);
            }
            rt.idle = idle;
            rt.walk = walk;
            log::debug!(
                "{}: walks at {:.0} units/s; movement {:?}, sneaking {:?}",
                d.ref_id,
                rt.walk_speed(),
                rt.moves,
                rt.sneak_moves
            );
            let (scale, _, feet) = d.transform.to_scale_rotation_translation();
            rt.capsule = Some(self.physics.add_actor_capsule(feet, scale.x, d.ref_id));
            let pose = first_pose.unwrap_or_else(|| skel.model_space(&skel.bind_locals()));
            let waiting: Vec<String> = d
                .models
                .iter()
                .map(|(m, _)| m.clone())
                .filter(|m| !self.models.loaded(m))
                .collect();
            let (meshes, equipment, rigid) = if waiting.is_empty() {
                self.actor_meshes(d, &skel)
            } else {
                // Not half dressed: nothing until every part is in.
                self.undressed.insert(d.ref_id, waiting);
                Default::default()
            };
            log::debug!(
                "actor {} {:?} ({} {}) {} meshes, {} rigid ({:?}) at {:?}, {} packages",
                d.ref_id,
                d.name,
                d.npc,
                self.lo
                    .get(d.npc)
                    .and_then(|r| r.editor_id())
                    .unwrap_or_default(),
                meshes.len(),
                equipment.len(),
                d.inventory.weapon(&self.lo).and_then(|w| self
                    .lo
                    .get(w)?
                    .editor_id()
                    .map(|e| e.to_string())),
                d.transform.w_axis.truncate(),
                rt.exec.packages.len()
            );
            actors.push(crate::render::ActorInstance {
                meshes,
                attachments: Vec::new(),
                equipment,
                held_light: None,
                transform: d.transform,
                pose,
                lights: [0xFFFF; 8],
                radius: 120.0,
                shadow_only: false,
                skin_tone: d.skin_tone,
                weight: d.weight,
                alpha: 1.0,
            });
            self.rigid_models.insert(d.ref_id, rigid);
            runtimes.push(rt);
        }
        log::info!("spawned {} actors", actors.len());
        if let Some(rc) = self.scene.cells.get_mut(&key) {
            rc.actors.extend(actors);
        }
        for a in &runtimes {
            self.actor_cells.insert(a.ref_id, key);
        }
        for (d, ..) in descs {
            self.inventories.entry(d.ref_id).or_insert(d.inventory);
        }
        let runtimes_ids: Vec<FormId> = runtimes.iter().map(|a| a.ref_id).collect();
        // Placed as corpses ("Starts Dead"): they lie as ragdolls from the start.
        let corpses: Vec<FormId> = runtimes
            .iter()
            .map(|a| a.ref_id)
            .filter(|&r| {
                self.world_state.dead.contains_key(&r)
                    || self
                        .lo
                        .get(r)
                        .is_some_and(|rec| rec.flags() & esp::record_flags::STARTS_DEAD != 0)
            })
            .collect();
        if let Some(rt) = self.cells.get_mut(&key) {
            rt.colliders
                .extend(runtimes.iter().filter_map(|a| a.capsule));
            rt.actors.extend(runtimes);
        }
        let living: Vec<FormId> = runtimes_ids
            .iter()
            .copied()
            .filter(|r| !corpses.contains(r))
            .collect();
        for r in corpses {
            let lying = self.world_state.body_poses.get(&r).cloned();
            self.kill_actor_lying(r, lying);
        }
        // A saved knock waits only for its actor's cell: once that loads it is
        // used (living) or dropped (dead).
        let saved = runtimes_ids
            .iter()
            .filter_map(|r| self.world_state.pending_knocks.remove(r))
            .filter(|k| living.contains(&k.actor))
            .collect();
        self.restore_saved_knocks(saved);
        let fights = runtimes_ids
            .iter()
            .filter_map(|r| self.world_state.pending_fights.remove(r))
            .filter(|f| living.contains(&f.actor))
            .collect();
        self.restore_saved_fights(fights);
        if let Some(c) = self
            .world_state
            .pending_conversation
            .filter(|c| living.contains(&c.speaker))
        {
            self.world_state.pending_conversation = None;
            self.resume_conversation(&c);
        }
        self.carry_unloaded_damage(&living);
    }

    /// Pick the idle-tree events for getting on and off each furniture marker in
    /// `key` (not idle markers), from each side, for adults and children.
    fn find_furniture_ways(&mut self, key: CellKey) {
        use crate::ai::furniture::{Entry, Way};
        use crate::condition::{Context, IdleQuery};
        let Some(idles) = self.idles.as_ref() else {
            return;
        };
        let Some(root) = idles.find(&self.lo, "ActivateRootChar") else {
            return;
        };
        let mut found: Vec<(FormId, Way)> = Vec::new();
        for f in self.furniture.items.iter().filter(|f| f.cell == key) {
            for (mi, m) in f.markers.iter().enumerate() {
                if m.kind == crate::ai::furniture::Use::Idle {
                    continue;
                }
                let anim_type = m.anim_type;
                for (entry, bit) in Entry::of(m.entries) {
                    for child in [false, true] {
                        let ctx = |state: f32, holding: bool, instant: bool| Context {
                            target: Some(f.ref_id),
                            idle: Some(IdleQuery {
                                anim_type,
                                entry: u32::from(bit) << 16,
                                state,
                                child: Some(child),
                                holding,
                                instant,
                                ..Default::default()
                            }),
                            ..Default::default()
                        };
                        // The way on for users without what the subtree asks about,
                        // then for those holding it (a wood pile's put-down).
                        let empty = idles.select(self, root, ctx(2.0, false, false));
                        let laden = idles
                            .select(self, root, ctx(2.0, true, false))
                            .filter(|l| empty.as_ref().is_none_or(|e| e.0 != l.0));
                        let enters: Vec<String> =
                            empty.iter().chain(&laden).map(|e| e.1.clone()).collect();
                        let instant_exit = idles
                            .select(self, root, ctx(4.0, false, true))
                            .map(|(_, e)| e);
                        for (held, (idle, enter)) in [(false, empty), (true, laden)]
                            .into_iter()
                            .filter_map(|(h, w)| Some((h, w?)))
                        {
                            let holding = idles.counted_item(idle).map(|item| (item, held));
                            if held && holding.is_none() {
                                continue;
                            }
                            // A subtree without an exit idle offers its enter idle again.
                            let exit = idles
                                .select(self, root, ctx(4.0, held, false))
                                .map(|(_, e)| e)
                                .filter(|e| !enters.contains(e));
                            log::trace!(
                                "{} marker {mi} {entry:?}{}: {enter} / {exit:?} {holding:?}",
                                f.ref_id,
                                if child { " (child)" } else { "" }
                            );
                            found.push((
                                f.ref_id,
                                Way {
                                    marker: mi as u8,
                                    entry,
                                    child,
                                    enter,
                                    exit,
                                    graph: None,
                                    holding,
                                    instant_exit: instant_exit.clone(),
                                },
                            ));
                        }
                    }
                }
            }
        }
        let markers: Vec<(FormId, usize, crate::ai::furniture::Use)> = self
            .furniture
            .items
            .iter()
            .filter(|f| f.cell == key)
            .flat_map(|f| {
                f.markers
                    .iter()
                    .enumerate()
                    .map(move |(i, m)| (f.ref_id, i, m.kind))
            })
            .filter(|m| m.2 != crate::ai::furniture::Use::Idle)
            .collect();
        let missing: Vec<_> = markers
            .iter()
            .filter(|(r, i, _)| {
                !found
                    .iter()
                    .any(|(fr, w)| fr == r && w.marker as usize == *i && !w.child)
            })
            .collect();
        log::debug!(
            "{key:?}: {} of {} furniture markers have no way on: {missing:?}",
            missing.len(),
            markers.len()
        );
        for (r, way) in found {
            if let Some(f) = self.furniture.items.iter_mut().find(|f| f.ref_id == r) {
                f.ways.push(way);
            }
        }
    }

    /// The bone a rigid model (weapon, shield, quiver, anim object) hangs
    /// from: its root's `Prn` string (of the file, for a `path#variant`).
    pub(crate) fn parent_bone(&mut self, model: &str) -> Option<String> {
        if let Some(r) = self.parent_bones.get(model) {
            return r.clone();
        }
        let r = (|| {
            let file = model.split('#').next().unwrap_or(model);
            let nif = nif::Nif::parse(&self.vfs.read(file)?).ok()?;
            let root = nif
                .roots
                .first()
                .and_then(|&r| nif.get(nif::Ref(r as i32)))?
                .av()?;
            root.net.extra_data.iter().find_map(|&e| match nif.get(e) {
                Some(nif::Block::ExtraData(nif::ExtraData::String { name, value }))
                    if name == "Prn" =>
                {
                    Some(value.clone())
                }
                _ => None,
            })
        })();
        self.parent_bones.insert(model.to_owned(), r.clone());
        r
    }

    /// Model path and parent bone of anim object `edid`.
    fn anim_object(&mut self, edid: &str) -> Option<(String, String)> {
        let key = edid.to_ascii_lowercase();
        if let Some(r) = self.anim_objects.get(&key) {
            return r.clone();
        }
        let r = (|| {
            let rec = self.lo.get(self.lo.find_editor_id(edid)?)?;
            if rec.tag().0 != *b"ANIO" {
                return None;
            }
            let model = crate::world::records::mesh_path(&esp::decode_zstring(rec.get(b"MODL")?));
            let bone = self.parent_bone(&model)?;
            Some((model, bone))
        })();
        if r.is_none() {
            log::debug!("anim object {edid}: no model / parent bone");
        }
        self.anim_objects.insert(key, r.clone());
        r
    }

    /// Rebuild the rigid attachments of actor `index` in cell `key` from the anim
    /// objects it holds.
    pub(crate) fn attach_anim_objects(&mut self, key: CellKey, index: usize, objects: &[String]) {
        let found: Vec<(String, String)> =
            objects.iter().filter_map(|o| self.anim_object(o)).collect();
        let paths: Vec<String> = found.iter().map(|(m, _)| m.clone()).collect();
        self.models.load_all(&mut self.renderer, &self.vfs, &paths);
        let Some(skel) = self
            .cells
            .get(&key)
            .and_then(|rt| rt.actors.get(index))
            .map(|a| a.skeleton.clone())
        else {
            return;
        };
        let mut attachments = Vec::new();
        for (model, bone) in &found {
            let (Some(m), Some(b)) = (self.models.get(model), skel.find(bone)) else {
                log::debug!("anim object {model}: not loaded or no bone {bone:?}");
                continue;
            };
            attachments.push((m, b, glam::Mat4::IDENTITY));
        }
        if let Some(inst) = self
            .scene
            .cells
            .get_mut(&key)
            .and_then(|rc| rc.actors.get_mut(index))
        {
            inst.attachments = attachments;
        }
    }

    fn load_navmeshes(&mut self, key: CellKey, cell: FormId) {
        let _timing = crate::diagnostics::Span::new("navigation.load");
        let ids = self.nav.load_cell(&self.lo, cell);
        log::debug!("{cell}: {} navmeshes", ids.len());
        if let Some(rt) = self.cells.get_mut(&key) {
            rt.navmeshes.extend(ids);
        }
    }

    /// The behaviour event an IDLE record plays.
    pub fn idle_event(&mut self, idle: FormId) -> Option<String> {
        self.idles
            .get_or_insert_with(|| crate::ai::idles::IdleIndex::build(&self.lo))
            .humanoid_event(idle)
    }

    fn load_furniture(&mut self, key: CellKey, refs: &[FormId]) {
        let _timing = crate::diagnostics::Span::new("furniture.load");
        let off: Vec<FormId> = refs
            .iter()
            .copied()
            .filter(|&r| self.is_disabled(r))
            .collect();
        let idles = self
            .idles
            .get_or_insert_with(|| crate::ai::idles::IdleIndex::build(&self.lo));
        let (models, vfs) = (&mut self.models, &self.vfs);
        self.furniture.add_cell(&self.lo, idles, key, refs, |path| {
            models.furniture(vfs, path)
        });
        for r in off {
            self.furniture.set_disabled(r, true);
        }
        self.find_furniture_ways(key);
        let (n, m) = self.furniture.count(key);
        log::debug!("{key:?}: {n} furniture with {m} markers");
        for f in self.furniture.items.iter().filter(|f| f.cell == key) {
            log::trace!("furniture {} owner {:?} {:?}", f.ref_id, f.owner, f.markers);
        }
    }

    /// Take a placed object out of the loaded cell holding it (moved to
    /// another cell): its collision, bodies, lights, doors, sounds and
    /// navmesh blocking go; its drawn instances are hidden and disowned
    /// (other entries index the cell's instances, so they stay in place).
    pub(crate) fn take_out_of_cell(&mut self, key: CellKey, r: FormId) {
        let Some(rt) = self.cells.get_mut(&key) else {
            return;
        };
        rt.refs.retain(|&x| x != r);
        let lights = rt.lights.iter().any(|l| l.ref_id == r);
        rt.lights.retain(|l| l.ref_id != r);
        rt.doors.retain(|d| d.ref_id != r);
        rt.animated.retain(|a| a.ref_id != r);
        let owners = &self.physics.owners;
        let (owned, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut rt.colliders)
            .into_iter()
            .partition(|h| owners.get(h) == Some(&r));
        rt.colliders = kept;
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut rt.obstacles)
            .into_iter()
            .partition(|o| o.ref_id() == r);
        rt.obstacles = kept;
        let (loose, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut rt.loose)
            .into_iter()
            .partition(|l| l.ref_id == r);
        rt.loose = kept;
        let (sounds, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut rt.sounds)
            .into_iter()
            .partition(|(s, _)| *s == r);
        rt.sounds = kept;
        self.physics.remove_colliders(&owned);
        self.physics.remove_picks(&[r].into_iter().collect());
        for l in &loose {
            for b in &l.bodies {
                self.physics.remove_body(b.handle);
            }
        }
        self.remove_nav_obstacles(&gone);
        if let Some(a) = &self.audio {
            for (_, v) in sounds {
                a.stop(v);
            }
        }
        if let Some(rc) = self.scene.cells.get_mut(&key) {
            for inst in rc.instances.iter_mut().filter(|i| i.ref_id == r.0) {
                inst.hidden = true;
                inst.ref_id = 0;
            }
        }
        if lights {
            self.rebuild_lights();
        }
    }

    /// Put a placed object into a loaded cell as the cell's own load would
    /// (`apply_moves`, `created_objects`): drawn, with collision, lights,
    /// doors, sounds and its scripts' load events.
    pub(crate) fn put_in_cell(&mut self, key: CellKey, r: FormId) {
        let Some(place) = self.place_of_key(key) else {
            return;
        };
        let (mut objects, mut lights, mut doors) = (Vec::new(), Vec::new(), Vec::new());
        if self.created(r).is_some() {
            objects.extend(self.created_object(r));
        } else {
            self.moved_reference_parts(place, r, &mut objects, &mut lights, &mut doors);
        }
        self.apply_scales(&mut objects);
        self.add_objects(key, &objects, false);
        let Some(rt) = self.cells.get_mut(&key) else {
            return;
        };
        if !rt.refs.contains(&r) {
            rt.refs.push(r);
        }
        let any_lights = !lights.is_empty();
        rt.lights.extend(lights);
        rt.doors.extend(doors);
        if any_lights {
            self.rebuild_lights();
        }
        self.start_cell_sounds(key, &[r]);
        self.attach_cell_scripts(&[r]);
    }

    pub(crate) fn unload_cell(&mut self, key: CellKey) {
        let _timing = crate::diagnostics::Span::new("stream.unload");
        crate::diagnostics::count("cells.unloaded", 1);
        self.forget_impact_decals(key);
        self.remember_actors(key);
        self.hand_over_loose(key);
        self.scene.cells.remove(&key);
        self.unload_loose(key);
        self.park_object_graphs(key);
        // References' scripts stay attached, keeping their state (and `OnInit`
        // having run) for when the cell loads again.
        if let Some(rt) = self.cells.remove(&key) {
            self.physics.remove_colliders(&rt.colliders);
            self.physics
                .remove_picks(&rt.refs.iter().copied().collect());
            if let Some(a) = &self.audio {
                for (_, v) in &rt.sounds {
                    a.stop(*v);
                }
            }
            self.nav.unload(&rt.navmeshes);
            self.remove_nav_obstacles(&rt.obstacles);
            self.furniture.remove_cell(key);
            for a in &rt.actors {
                self.put_torch_away_for_now(a);
                self.furniture.release(a.ref_id);
                self.moved_refs.remove(&a.ref_id);
                self.actor_cells.remove(&a.ref_id);
                self.pickpocket_victim_unloaded(a.ref_id);
            }
        }
    }

    pub(crate) fn rebuild_lights(&mut self) {
        let _timing = crate::diagnostics::Span::new("lights.rebuild");
        let lights: Vec<PointLight> = self
            .cells
            .values()
            .flat_map(|c| c.lights.iter())
            .filter(|l| !self.is_disabled(l.ref_id))
            .copied()
            .collect();
        self.scene.lights = lights
            .iter()
            .map(|l| GpuLight {
                pos_radius: [l.position.x, l.position.y, l.position.z, l.radius],
                color: [l.color.x, l.color.y, l.color.z, 1.0],
            })
            .collect();
        self.static_lights = self.scene.lights.len();
        self.scene.assign_lights();
    }

    pub fn enter_interior(&mut self, cell_id: FormId, spawn: Option<(Vec3, f32)>) -> Result<()> {
        let t = Instant::now();
        let party = self.player_party();
        self.unload_all();
        self.apply_cell_reset(cell_id);
        let parsed = self.cell_references.get(&self.lo, cell_id);
        let contents = cell::load_cell(&self.lo, cell_id, &parsed).context("cell not found")?;
        self.audio_spaces.ingest_cell(cell_id, &parsed);
        log::info!(
            "entering {} '{}' ({}): {} objects, {} lights",
            contents.info.editor_id,
            contents.info.name,
            cell_id,
            contents.objects.len(),
            contents.lights.len()
        );
        self.weather_indoors();
        self.lod = None;
        self.scene.lod.clear();
        let mut env = interior_environment(&contents.lighting);
        self.apply_cell_fog(cell_id, &mut env);
        self.scene.env = env;
        self.set_interior_image_space(Some(contents.info.image_space));
        let key = CellKey::Interior(cell_id);
        let (mut objects, mut lights, mut doors) = (
            contents.objects.clone(),
            contents.lights.clone(),
            contents.doors.clone(),
        );
        self.apply_moves(
            crate::ai::schedule::Place::Interior(cell_id),
            &mut objects,
            &mut lights,
            &mut doors,
        );
        let made = self.created_objects(crate::ai::schedule::Place::Interior(cell_id));
        let mut made_ids: Vec<FormId> = made.iter().map(|o| o.ref_id).collect();
        objects.extend(made);
        self.apply_scales(&mut objects);
        self.instantiate(key, &objects, lights, doors);
        let refs: Vec<FormId> = self
            .lo
            .cell(cell_id)
            .map(|c| {
                c.persistent
                    .iter()
                    .chain(c.temporary.iter())
                    .copied()
                    .collect()
            })
            .unwrap_or_default();
        self.load_navmeshes(key, cell_id);
        self.load_furniture(key, &refs);
        let actors = self.actors_for_cell(key, &refs);
        self.spawn_scheduled_actors_inner(key, &actors, true);
        made_ids.extend(self.created_actors_among(&actors));
        self.load_triggers(key, &refs);
        self.load_hazards(key, &refs);
        self.load_decals(key, &refs);
        self.load_activate_parents(&refs);
        let mut attached = self.attach_cell_scripts(&refs);
        attached.extend(self.attach_cell_scripts(&made_ids));
        self.send_cell_load(&attached);
        self.start_cell_sounds(key, &refs);
        let placed = self.placed_water(&refs);
        if !placed.is_empty() {
            self.add_water(key, placed);
        }
        // No water from an interior's own water level (`XCLW`): SE made none
        // in autotest25's cell flagged as having water at level 0
        // (`known_ambiguities/water.md`). Interiors' water is placed.
        self.rebuild_lights();
        self.location = Location::Interior(cell_id);
        self.physics.step(1.0 / 60.0);
        self.place_decals();

        let (pos, yaw) =
            spawn.unwrap_or_else(|| self.default_interior_spawn(cell_id, &contents.objects));
        self.place_player(pos, yaw);
        self.party_arrives(party, yaw);
        log::info!("interior loaded in {:?}", t.elapsed());
        Ok(())
    }

    fn default_interior_spawn(&self, cell_id: FormId, objects: &[PlacedObject]) -> (Vec3, f32) {
        let coc = self.lo.find_editor_id("COCMarkerHeading");
        let index = self.lo.cell(cell_id).cloned().unwrap_or_default();
        for &r in index.persistent.iter().chain(index.temporary.iter()) {
            if let Some(rec) = self.lo.get(r) {
                let rf = records::reference(&rec);
                if Some(rf.base) == coc {
                    return (rf.position, rf.rotation.z);
                }
            }
        }
        let mut c = Vec3::ZERO;
        for o in objects {
            c += o.transform.w_axis.truncate();
        }
        (c / objects.len().max(1) as f32, 0.0)
    }

    pub fn enter_exterior(&mut self, world: FormId, feet: Vec3, yaw: f32) -> Result<()> {
        let t = Instant::now();
        let party = self.player_party();
        self.unload_all();
        let wi = self
            .lo
            .world(world)
            .context("worldspace not indexed")?
            .clone();
        // Bucket the worldspace's persistent references by grid cell; its
        // full LOD sky statics load now, wherever they are.
        let mut far = Vec::new();
        let sky_statics = self.sky_static_bases().clone();
        if let Some(pc) = wi.persistent_cell {
            let references = self.cell_references.get(&self.lo, pc);
            self.audio_spaces.ingest_cell(pc, &references);
            for placed in &references.entries {
                let rf = &placed.reference;
                if rf.flags & FULL_LOD != 0 && sky_statics.contains(&rf.base.0) {
                    far.push(placed.clone());
                    continue;
                }
                self.world_persistent
                    .entry(grid_of(rf.position.truncate()))
                    .or_default()
                    .push(placed.clone());
            }
        }
        self.load_far(&far);
        self.setup_weather(world, grid_of(feet.truncate()));
        self.set_interior_image_space(None);
        self.scene.env = self.sky_environment().unwrap_or_default();
        // Distant LOD (child worldspaces may use their parent's).
        let lod_world = self
            .world_field(world, b"EDID", 0x2)
            .map(|(d, _)| esp::decode_zstring(&d))
            .unwrap_or_default();
        self.tree_lod =
            crate::world::tree_lod::Trees::new(&self.vfs, &mut self.renderer, &lod_world);
        // Distant LOD around the loaded cells is opt-in (VRM_LOD=1); the map has its own.
        self.lod = if std::env::var_os("VRM_LOD").is_some() {
            Some(crate::world::lod::Lod::new(&self.vfs, &lod_world)).filter(|l| !l.is_empty())
        } else {
            None
        };
        let center = grid_of(feet.truncate());
        self.location = Location::Exterior { world, center };
        for y in center.1 - self.radius..=center.1 + self.radius {
            for x in center.0 - self.radius..=center.0 + self.radius {
                self.load_exterior_cell(world, x, y);
            }
        }
        self.rebuild_lights();
        self.physics.step(1.0 / 60.0);
        self.place_decals();
        let mut feet = feet;
        if let Some(h) = self.ground_height(feet.truncate())
            && feet.z < h
        {
            feet.z = h;
        }
        self.place_player(feet, yaw);
        self.party_arrives(party, yaw);
        log::info!("exterior loaded in {:?}", t.elapsed());
        Ok(())
    }

    /// Run the particle systems of the objects near the camera and hand their
    /// quads to the renderer. A system first seen is run ahead a few
    /// seconds, so fires are already burning.
    fn update_particles(&mut self, dt: f32) {
        use crate::render::particles::{ParticleBatch, ParticleState};
        const RANGE: f32 = 6000.0;
        const WARM_UP: f32 = 3.0;
        let cam = self.camera.position;
        let forward = self.camera.forward();
        let right = forward.cross(Vec3::Z).normalize_or(Vec3::X);
        let up = right.cross(forward);
        let mut batches = Vec::new();
        for inst in self
            .scene
            .cells
            .values_mut()
            .flat_map(|c| c.instances.iter_mut())
        {
            if inst.model.particles.is_empty() {
                continue;
            }
            let near = inst.world_center.distance(cam) < RANGE + inst.world_radius;
            if inst.hidden || inst.tint.w <= 0.0 || !near {
                inst.particles.clear();
                continue;
            }
            let model_from_world = glam::Mat3::from_mat4(inst.transform).inverse();
            let fresh = inst.particles.is_empty();
            if fresh {
                inst.particles = (0..inst.model.particles.len())
                    .map(|i| ParticleState::new(inst.ref_id.wrapping_mul(2654435761) ^ i as u32))
                    .collect();
            }
            for (state, sys) in inst.particles.iter_mut().zip(&inst.model.particles) {
                if fresh {
                    for _ in 0..(WARM_UP * 20.0) as usize {
                        state.step(&sys.desc, 0.05, model_from_world);
                    }
                }
                state.step(&sys.desc, dt, model_from_world);
                if state.count() == 0 {
                    continue;
                }
                let mut vertices = Vec::new();
                state.quads(&sys.desc, inst.transform, right, up, &mut vertices);
                if !vertices.is_empty() {
                    batches.push(ParticleBatch {
                        material: sys.material.clone(),
                        vertices,
                        center: inst.transform.transform_point3(sys.desc.bound_center),
                    });
                }
            }
        }
        self.update_impact_effects(dt, right, up, &mut batches);
        self.scene.particles = batches;
    }

    /// Draw the worldspace's far references (no collision, scripts or AI).
    fn load_far(&mut self, refs: &[cell::CellReference]) {
        let (mut objects, mut lights, mut doors) = (Vec::new(), Vec::new(), Vec::new());
        for placed in refs {
            cell::add_cached_reference(&self.lo, placed, &mut objects, &mut lights, &mut doors);
        }
        let paths: Vec<String> = objects.iter().map(|o| o.model.clone()).collect();
        self.models.load_all(&mut self.renderer, &self.vfs, &paths);
        self.scene.far = objects
            .iter()
            .filter_map(|o| {
                let mut inst = Instance::new(self.models.get(&o.model)?, o.transform);
                inst.ref_id = o.ref_id.0;
                inst.base = o.base.0;
                inst.hidden = self.is_disabled(o.ref_id);
                Some(inst)
            })
            .collect();
        log::info!("{} far references", self.scene.far.len());
    }

    fn load_exterior_cell(&mut self, world: FormId, x: i32, y: i32) {
        let key = CellKey::Exterior(x, y);
        if self.cells.contains_key(&key) {
            return;
        }
        let wi = match self.lo.world(world) {
            Some(w) => w,
            None => return,
        };
        let cell_id = wi.cells.get(&(x, y)).copied();
        let _cell_timing = crate::diagnostics::Span::cell(x, y);
        let mut timing = crate::diagnostics::Span::new("cell.references");
        crate::diagnostics::count("cells.loaded", 1);
        if let Some(cid) = cell_id {
            self.apply_cell_reset(cid);
        }
        let mut objects = Vec::new();
        let mut lights = Vec::new();
        let mut doors = Vec::new();
        if let Some(cid) = cell_id {
            let references = self.cell_references.get(&self.lo, cid);
            self.audio_spaces.ingest_cell(cid, &references);
            for placed in references.exterior_entries() {
                cell::add_cached_reference(&self.lo, placed, &mut objects, &mut lights, &mut doors);
            }
        }
        if let Some(references) = self.world_persistent.get(&(x, y)) {
            for placed in references {
                cell::add_cached_reference(&self.lo, placed, &mut objects, &mut lights, &mut doors);
            }
        }
        self.apply_moves(
            crate::ai::schedule::Place::Exterior(world, (x, y)),
            &mut objects,
            &mut lights,
            &mut doors,
        );
        let made = self.created_objects(crate::ai::schedule::Place::Exterior(world, (x, y)));
        let mut made_ids: Vec<FormId> = made.iter().map(|o| o.ref_id).collect();
        objects.extend(made);
        self.apply_scales(&mut objects);
        timing.next("cell.objects");
        self.instantiate(key, &objects, lights, doors);
        timing.next("cell.navigation_furniture");
        let mut refs: Vec<FormId> = cell_id
            .and_then(|c| self.lo.cell(c))
            .map(|c| {
                c.persistent
                    .iter()
                    .chain(c.temporary.iter())
                    .copied()
                    .collect()
            })
            .unwrap_or_default();
        refs.extend(
            self.world_persistent
                .get(&(x, y))
                .into_iter()
                .flatten()
                .map(|placed| placed.reference.id),
        );
        if let Some(cid) = cell_id {
            self.load_navmeshes(key, cid);
        }
        self.load_furniture(key, &refs);
        timing.next("cell.actors");
        let actors = self.actors_for_cell(key, &refs);
        self.spawn_scheduled_actors_inner(key, &actors, true);
        made_ids.extend(self.created_actors_among(&actors));
        timing.next("cell.triggers_scripts_audio");
        self.load_triggers(key, &refs);
        self.load_hazards(key, &refs);
        self.load_activate_parents(&refs);
        let mut attached = self.attach_cell_scripts(&refs);
        attached.extend(self.attach_cell_scripts(&made_ids));
        self.send_cell_load(&attached);
        self.start_cell_sounds(key, &refs);
        let placed = self.placed_water(&refs);
        if !placed.is_empty() {
            self.add_water(key, placed);
        }

        timing.next("cell.terrain");
        // Landscape
        let dnam = self.world_field(world, b"DNAM", 0x1).map(|d| d.0);
        let default_height = dnam
            .as_ref()
            .map(|d| f32::from_le_bytes(d[0..4].try_into().unwrap()))
            .unwrap_or(-2048.0);
        let default_water = dnam
            .as_ref()
            .map(|d| f32::from_le_bytes(d[4..8].try_into().unwrap()))
            .unwrap_or(0.0);
        let world_water = self.world_form(world, b"NAM2", 0x8);
        let land = cell_id
            .and_then(|c| self.lo.cell(c).and_then(|c| c.land))
            .and_then(|l| terrain::load_land(&self.lo, l, x, y, default_height));
        if let Some(l) = land {
            let mut tex = HashSet::new();
            for q in &l.quadrants {
                for layer in &q.layers {
                    if !self.renderer.textures.contains(&layer.diffuse) {
                        tex.insert(layer.diffuse.clone());
                    }
                    if let Some(n) = &layer.normal
                        && !self.renderer.textures.contains(n)
                    {
                        tex.insert(n.clone());
                    }
                }
            }
            loader::load_textures(&mut self.renderer, &self.vfs, tex.into_iter().collect());
            let chunks = self.renderer.build_terrain(&l);
            if let Some(rc) = self.scene.cells.get_mut(&key) {
                rc.terrain = chunks;
            }
            let h = self.physics.add_terrain(&l);
            let water = cell_id
                .and_then(|c| records::cell_info(&self.lo, c))
                .map_or(Some(default_water), |i| {
                    Some(i.water_height.unwrap_or(default_water))
                })
                .filter(|&h| h < 1.0e30);
            timing.next("cell.grass");
            self.load_grass(key, &l, water);
            if let Some(rt) = self.cells.get_mut(&key) {
                rt.colliders.extend(h);
                rt.land = Some(l);
            }
        }

        timing.next("cell.decals");
        // Decals project onto the landscape too.
        self.load_decals(key, &refs);

        timing.next("cell.water");
        // Water
        if let Some(cid) = cell_id
            && let Some(info) = records::cell_info(&self.lo, cid)
        {
            let h = info.water_height.unwrap_or(default_water);
            if h < 1.0e30 {
                let wt = if info.water_type.is_null() {
                    world_water.unwrap_or(FormId(0x18))
                } else {
                    info.water_type
                };
                let mut water = crate::water::WaterSurface::square(
                    glam::Vec2::new(x as f32 * CELL_SIZE, y as f32 * CELL_SIZE),
                    CELL_SIZE,
                    h,
                    wt,
                );
                water.current = self.cell_current(&refs);
                self.add_water(key, vec![water]);
            }
        }
    }

    /// Scatter the grass of a cell's landscape textures over it.
    fn load_grass(&mut self, key: CellKey, land: &terrain::Land, water: Option<f32>) {
        if std::env::var_os("VRM_NO_GRASS").is_some() {
            return;
        }
        let blades = crate::world::grass::scatter(&self.lo, &mut self.grass, land, water);
        let paths: Vec<String> = blades
            .keys()
            .map(|&g| format!("{}#grass", self.grass.grasses[g].model))
            .collect();
        self.models.load_all(&mut self.renderer, &self.vfs, &paths);
        log::debug!(
            "grass in {key:?}: {}",
            blades
                .iter()
                .map(|(&g, b)| format!("{} x{}", self.grass.grasses[g].model, b.len()))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let mut batches = Vec::new();
        for (g, b) in blades {
            let path = format!("{}#grass", self.grass.grasses[g].model);
            if let Some(m) = self.models.get(&path)
                && let Some(batch) = self.renderer.build_grass(m, &b)
            {
                batches.push(batch);
            }
        }
        if let Some(rc) = self.scene.cells.get_mut(&key) {
            rc.grass = batches;
        }
    }

    fn add_water(&mut self, key: CellKey, surfaces: Vec<crate::water::WaterSurface>) {
        let mut params = Vec::new();
        for w in &surfaces {
            if let Some(p) = records::water_params(&self.lo, w.water_type) {
                params.push((w.corners(), p));
            }
        }
        if let Some(rt) = self.cells.get_mut(&key) {
            rt.water.extend(surfaces);
        }
        let tex: Vec<String> = params
            .iter()
            .map(|p| p.1.noise_texture.clone())
            .filter(|t| !self.renderer.textures.contains(t))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        loader::load_textures(&mut self.renderer, &self.vfs, tex);
        for (corners, p) in params {
            let plane = self.renderer.build_water(corners, &p);
            if let Some(rc) = self.scene.cells.get_mut(&key) {
                rc.water.push(plane);
            }
        }
    }

    /// Exterior streaming: keep cells around the player loaded. Loads at most a
    /// couple of cells per call to bound frame hitches.
    pub fn update_streaming(&mut self) {
        let _timing = crate::diagnostics::Span::new("stream.total");
        let Location::Exterior { world, center } = self.location else {
            return;
        };
        let g = grid_of(self.player.position.truncate());
        if g != center {
            self.location = Location::Exterior { world, center: g };
            let r = self.radius;
            let keep = |k: &CellKey| match *k {
                CellKey::Exterior(x, y) => (x - g.0).abs() <= r + 1 && (y - g.1).abs() <= r + 1,
                _ => false,
            };
            let to_unload: Vec<CellKey> = self.cells.keys().filter(|k| !keep(k)).copied().collect();
            for k in &to_unload {
                self.unload_cell(*k);
            }
            self.pending_loads.clear();
            for y in g.1 - r..=g.1 + r {
                for x in g.0 - r..=g.0 + r {
                    if !self.cells.contains_key(&CellKey::Exterior(x, y)) {
                        self.pending_loads.push((x, y));
                    }
                }
            }
            // Nearest first.
            self.pending_loads
                .sort_by_key(|(x, y)| std::cmp::Reverse((x - g.0).abs() + (y - g.1).abs()));
            // In the windowed game the farther ones' models are parsed in the
            // background meanwhile, so a cell's loading frame only installs
            // what's left. The player's cell and its neighbours load at once.
            let near = |&(x, y): &(i32, i32)| (x - g.0).abs() <= 1 && (y - g.1).abs() <= 1;
            let pending = self.pending_loads.clone();
            self.pending_models.retain(|c, _| pending.contains(c));
            if self.renderer.loads_in_background() {
                let vfs = self.vfs.clone();
                for (x, y) in pending.into_iter().filter(|c| !near(c)) {
                    if !self.pending_models.contains_key(&(x, y)) {
                        let paths = self.exterior_cell_models(world, x, y);
                        self.models.request(&vfs, &paths);
                        self.pending_models.insert((x, y), paths);
                    }
                }
            }
            if !to_unload.is_empty() {
                self.rebuild_lights();
            }
        }
        let mut loaded = false;
        for _ in 0..2 {
            // The nearest whose models are all in; the player's own cell and
            // its neighbours at once, whatever is still parsing.
            let ready = self.pending_loads.iter().rposition(|&(x, y)| {
                ((x - g.0).abs() <= 1 && (y - g.1).abs() <= 1)
                    || self
                        .pending_models
                        .get(&(x, y))
                        .is_none_or(|paths| paths.iter().all(|p| self.models.loaded(p)))
            });
            let Some(i) = ready else {
                break;
            };
            let (x, y) = self.pending_loads.remove(i);
            self.pending_models.remove(&(x, y));
            self.load_exterior_cell(world, x, y);
            loaded = true;
        }
        if loaded {
            self.rebuild_lights();
        }
        crate::diagnostics::count("cells.pending", self.pending_loads.len());
    }

    /// Diagnostics (console `probe`): what collision lies along a vertical line at
    /// `p`, against the landscape height there, and each loaded cell's colliders.
    pub fn probe(&self, p: Vec2) -> Vec<String> {
        let top = 2000.0;
        let origin = Vec3::new(p.x, p.y, self.player.position.z + top);
        let mut out = vec![format!(
            "probe at {:.1} {:.1} (cell {:?}); player centre z {:.1}; land height {}; water {}",
            p.x,
            p.y,
            grid_of(p),
            self.player.position.z,
            self.ground_height(p)
                .map_or("none".into(), |h| format!("{h:.1}")),
            self.water_level(p.extend(0.0))
                .map_or("none".into(), |h| format!("{h:.1}"))
        )];
        let cell_of = |h: ColliderHandle| {
            self.cells
                .iter()
                .find(|(_, rt)| rt.colliders.contains(&h))
                .map(|(k, _)| *k)
        };
        for hit in self.physics.probe_ray(origin, -Vec3::Z, 2.0 * top) {
            let what = match hit.owner {
                Some(r) => {
                    let base = self.base_of(r);
                    let edid = base
                        .and_then(|b| self.lo.get(b))
                        .and_then(|b| b.editor_id())
                        .unwrap_or_default();
                    format!("{r} ({edid})")
                }
                None => "no owner (terrain?)".into(),
            };
            let at = origin - Vec3::Z * hit.toi;
            let material = self
                .physics
                .surface_below(at + Vec3::Z, 2.0)
                .map(|(_, s)| self.surface_material(s, at))
                .and_then(|m| self.lo.get(m))
                .and_then(|m| m.editor_id())
                .unwrap_or_default();
            out.push(format!(
                "  z {:.1}: {:?} {what} {material}, cell {:?}, bounds {:.0} .. {:.0}{}{}",
                at.z,
                hit.handle.0.into_raw_parts(),
                cell_of(hit.handle),
                hit.bounds.0,
                hit.bounds.1,
                if hit.in_broad_phase {
                    ""
                } else {
                    ", NOT IN BROAD PHASE"
                },
                if hit.enabled { "" } else { ", disabled" },
            ));
        }
        if let Some((n, z)) = self.nav.locate(p.extend(self.player.position.z)) {
            out.push(format!(
                "  navmesh {} triangle {} at z {z:.1}{}",
                n.mesh,
                n.tri,
                if self.nav.is_blocked(n) {
                    ", blocked by an obstacle"
                } else {
                    ""
                }
            ));
        }
        let mut keys: Vec<_> = self.cells.keys().copied().collect();
        keys.sort_by_key(|k| format!("{k:?}"));
        for k in keys {
            let rt = &self.cells[&k];
            let stale = rt
                .colliders
                .iter()
                .filter(|h| !self.physics.has_collider(**h))
                .count();
            out.push(format!(
                "  {k:?}: {} colliders ({stale} gone), land {}",
                rt.colliders.len(),
                if rt.land.is_some() { "yes" } else { "no" }
            ));
        }
        let listed: HashSet<ColliderHandle> = self
            .cells
            .values()
            .flat_map(|rt| rt.colliders.iter().copied())
            .collect();
        let total = self.physics.world.colliders.len();
        let orphans = self
            .physics
            .world
            .colliders
            .iter()
            .filter(|(h, _)| !listed.contains(h))
            .count();
        out.push(format!(
            "  {total} colliders in the world, {orphans} not listed by any loaded cell"
        ));
        out
    }

    pub fn ground_height(&self, p: Vec2) -> Option<f32> {
        let (x, y) = grid_of(p);
        self.cells
            .get(&CellKey::Exterior(x, y))
            .and_then(|c| c.land.as_ref())
            .map(|l| l.height_at(p))
    }

    /// Read a worldspace subrecord, following the parent worldspace when the
    /// matching "use parent" flag (PNAM) is set.
    pub fn world_field(
        &self,
        world: FormId,
        tag: &[u8; 4],
        parent_flag: u16,
    ) -> Option<(Vec<u8>, FormId)> {
        let mut w = world;
        for _ in 0..4 {
            let rec = self.lo.get(w)?;
            let parent = rec
                .get(b"WNAM")
                .map(|d| rec.fid(FormId(u32::from_le_bytes(d[0..4].try_into().unwrap()))));
            let flags = rec
                .get(b"PNAM")
                .map(|d| u16::from_le_bytes([d[0], d[1]]))
                .unwrap_or(0);
            match parent {
                Some(p) if flags & parent_flag != 0 => w = p,
                _ => {
                    // FormIDs inside the field must be globalised by the caller with this record.
                    return rec.get(tag).map(|d| (d.to_vec(), w));
                }
            }
        }
        None
    }

    pub(crate) fn world_form(
        &self,
        world: FormId,
        tag: &[u8; 4],
        parent_flag: u16,
    ) -> Option<FormId> {
        let (d, w) = self.world_field(world, tag, parent_flag)?;
        let rec = self.lo.get(w)?;
        Some(rec.fid(FormId(u32::from_le_bytes(d.get(0..4)?.try_into().ok()?))))
    }

    // ---------------------------------------------------------------- weather

    // --------------------------------------------------------------- gameplay

    pub fn hud_mode(&self) -> crate::player::HudMode {
        crate::player::HudMode::select(
            self.hud_cart_mode,
            self.disabled_controls.movement,
            self.conversation.is_some(),
        )
    }

    /// Advance the simulation by `dt` seconds.
    pub fn update(&mut self, mut input: crate::player::MoveInput, dt: f32, time_scale: f32) {
        let mut timing = crate::diagnostics::Span::new("sim.prepare");
        self.scripts.wall_time += dt as f64;
        self.frame_seconds = dt;
        self.apply_pending_load();
        self.update_furniture_view();
        if self.loading.is_some() {
            self.update_loading(dt);
            return;
        }
        self.dress_waiting_actors();
        self.check_pause_autosave();
        self.flush_save_requests();
        // The gift menu went: its script carries on.
        if let Some(g) = &self.gift
            && self.menu != Some(crate::items::Menu::Gift(g.actor))
        {
            self.close_gift_menu();
        }
        if self.in_menu_mode() {
            self.update_menu_mode(dt);
            return;
        }
        // If another path closed the sleep/wait menu, cancel the transient wait
        // and let its sleep-owned fade return to the world view.
        if self.waiting.is_some() {
            self.update_waiting(0.0);
        }
        if self.test_walk > 0 {
            self.test_walk -= 1;
            input = self.test_walk_input;
        }
        let off = self.disabled_controls;
        if off.movement || self.player_held() {
            input = crate::player::MoveInput::default();
        }
        if off.fighting {
            self.player_blocking = false;
            self.player_attack_held = None;
            self.player_cast_release(crate::spells::RIGHT);
            self.player_cast_release(crate::spells::LEFT);
        }
        if off.sneaking {
            self.player.sneaking = false;
        }
        self.renderer.time += dt;
        // The game clock runs at the world's speed: under Slow Time Skyrim SE
        // passed 54.1 game seconds in 7.7 real ones at timescale 20
        // (autotest21; `known_ambiguities/magic.md`).
        let h = self.hour + dt * self.world_speed() * time_scale / 3600.0;
        if h >= 24.0 {
            self.day += 1;
        }
        self.hour = h.rem_euclid(24.0);
        timing.next("sim.scripts_weather");
        self.update_scripts(dt);
        self.update_activations();
        self.update_scenes();
        self.update_weather(dt * time_scale / 3600.0);
        self.update_weather_sounds(dt);
        if let Some(env) = self.sky_environment() {
            self.scene.env = env;
        }
        self.update_script_precip(dt);
        self.update_script_moves(dt);
        let wind = self.wind_now();
        self.renderer.precip.blow(wind, dt);
        self.renderer.wind = wind;
        self.renderer.grass_clock += dt * crate::world::grass::wave_rate(wind);
        // Slow Time: the world (not the player) runs at a share of real time.
        let world_dt = dt * self.world_speed();
        timing.next("sim.particles_physics");
        self.update_particles(world_dt);
        self.update_grab(dt);
        self.update_tethers();
        {
            let _timing = crate::diagnostics::Span::new("physics.step");
            self.physics.step(world_dt);
        }
        self.place_decals();
        self.update_loose();
        self.update_knocks(world_dt);
        self.update_traps();
        timing.next("sim.ai");
        {
            let mut ai_timing = crate::diagnostics::Span::new("ai.whereabouts");
            self.update_whereabouts(world_dt);
            ai_timing.next("ai.away");
            self.update_away();
            ai_timing.next("ai.nav_obstacles");
            self.update_nav_obstacles();
            ai_timing.next("ai.loaded");
            self.update_actors(world_dt);
            ai_timing.next("ai.package_dialogue");
            self.update_package_dialogue();
            self.update_script_says();
            ai_timing.next("ai.npc_hellos");
            self.update_npc_hellos();
        }
        timing.next("sim.gameplay");
        self.update_triggers(world_dt);
        self.update_hazards(world_dt);
        self.update_story();
        self.update_local_seen(dt);
        self.update_map_markers(dt);
        self.update_quest_targets(dt);
        self.update_harvests();
        self.update_projectiles(world_dt);
        self.update_explosions(world_dt);
        self.update_skills(dt);
        self.update_magic(dt);
        self.update_breath(world_dt);
        self.draw_impact_effects();
        self.update_animated(world_dt);
        self.update_translations(world_dt);
        self.update_skin_decals();
        timing.next("sim.player");
        let cam = self.camera_copy();
        let mut input = input;
        if self.passengers.contains_key(&PLAYER_REF) {
            input = crate::player::MoveInput::default();
        }
        self.encumber_player(&mut input);
        self.update_player_attack(dt);
        self.update_casting(dt);
        self.update_shouts(dt);
        self.update_lockpick(dt);
        if (input.jump || self.test_jump)
            && self.player_knock.is_some()
            && self.jump_during_get_up()
        {
            input.jump = true;
            self.test_jump = false;
        }
        if self.test_jump && self.player.grounded {
            input.jump = true;
            self.test_jump = false;
        }
        if self.player_scroll_held() {
            input.forward = 0.0;
            input.right = 0.0;
        }
        if self.player_scroll_casting() {
            input.sprint = false;
            input.jump = false;
        }
        if input.sprint && (input.forward != 0.0 || input.right != 0.0) && !self.player.noclip {
            input.sprint = self.player_start_sprint(dt);
        }
        let (run, sprint, before) = (input.run, input.sprint, self.player.position);
        let sneak_speed = self.player_sneak_speed();
        let armor_speed = self.armor_speed_mult(PLAYER_REF);
        if self.player.swimming {
            let types = self
                .move_types
                .get_or_insert_with(|| crate::world::movement::movement_types(&self.lo));
            if let Some(speeds) = types.get("npcswimming") {
                self.player.swim_speed = if input.run { speeds.run } else { speeds.walk };
            }
            input.sprint = false;
        }
        // Riding in a cart, the cart carries them (`sync_passengers`): no
        // falling into its floor, pushing it about.
        // A translation carries the player (`translate_player`) as SE's
        // keyframed move does: no walking or falling of its own meanwhile.
        if !self.passengers.contains_key(&PLAYER_REF)
            && self.player_knock.is_none()
            && !self.world_state.translations.contains_key(&PLAYER_REF)
        {
            self.player
                .update(&mut self.physics, &cam, input, sneak_speed, armor_speed, dt);
        }
        if self.player_knock.is_none()
            && let Some(h) = self.player.landed_from
        {
            self.player_landed(h);
        }
        let stride = (self.player.position - before).truncate().length();
        self.player.moving = dt > 0.0 && stride / dt > 1.0;
        self.player.running = self.player.moving && (run || sprint);
        self.player.sprinting = self.player.moving && sprint;
        self.update_swimming_states();
        self.update_player_footsteps(dt, stride, run, sprint);
        self.camera.position = self
            .knock_camera_position()
            .unwrap_or_else(|| self.player.eye());
        self.update_player_body(self.player.position - before, dt);
        if self.passengers.contains_key(&PLAYER_REF) {
            self.sync_passengers();
        }
        self.update_third_person_camera(dt);
        timing.next("sim.streaming");
        self.update_streaming();
        timing.next("sim.effects");
        self.update_spell_fx(world_dt);
        self.update_held_lights();
        let forward = self.camera_copy().forward();
        let right = forward.cross(Vec3::Z).normalize_or(Vec3::X);
        let mut batches = std::mem::take(&mut self.scene.particles);
        self.step_spell_fx(world_dt, right, right.cross(forward), &mut batches);
        self.step_first_person_equipment(world_dt, right, right.cross(forward));
        self.scene.particles = batches;
        timing.next("sim.lod");
        self.update_lod();
        timing.next("sim.audio_ui");
        self.update_look_target();
        if let Some(a) = self.audio.as_mut() {
            a.set_listener(self.camera.position, self.camera.right());
            a.update();
        }
        self.update_script_sounds();
        self.update_audio_director();
        self.update_music();
        self.update_conversation();
        self.update_barks();
        self.update_imagespace(dt);
        // The player gets back up a few seconds after dying (until there are saves).
        if let Some(t) = self.player_died_at
            && self.scripts.real_time - t > 5.0
        {
            self.player_died_at = None;
            self.player_health = self.player_max_health();
            self.player_stamina = self.player_stats().max_stamina;
            self.scripts.notify("You come to.");
        }
    }

    /// A frame in menu mode: the world and its clocks stand still; scripts run
    /// (only `WaitMenuMode` counts time), the lock being picked turns, sound plays.
    fn update_menu_mode(&mut self, dt: f32) {
        self.update_scripts(0.0);
        self.update_lockpick(dt);
        if self.waiting.is_some()
            && !matches!(self.menu, Some(crate::items::Menu::SleepWait { .. }))
        {
            self.update_waiting(0.0);
        }
        let sleep_was_black = self.imagespace.sleep_fade_is_black();
        // Only this owned layer advances during menu time. Script IMAD and
        // Game.FadeOutGame clocks remain paused with the world.
        self.update_sleep_imagespace(dt);
        let wait_dt = if self.waiting.is_some_and(|w| w.sleeping) && !sleep_was_black {
            0.0
        } else {
            dt
        };
        self.update_waiting(wait_dt);
        if let Some(a) = self.audio.as_mut() {
            a.update();
        }
        self.update_script_sounds();
        self.update_audio_director();
        self.update_music();
    }

    fn update_look_target(&mut self) {
        let before = self.look_target.take().map(|t| t.0);
        // Holding something, the player has no prompt.
        if self.grab.held.is_none() {
            self.find_look_target();
        }
        if self.look_target.as_ref().map(|t| t.0) != before {
            log::debug!("looking at {:?}", self.look_target);
        }
    }

    fn find_look_target(&mut self) {
        let (from, dir) = self.player_aim();
        // What the ray hits, or a plant nearer.
        let hit = self.physics.raycast(from, dir, 220.0);
        let pick = self
            .physics
            .pick_ray(from, dir, 220.0)
            .filter(|p| !self.is_disabled(p.1) && !self.is_harvested(p.1));
        let owner = match (hit, pick) {
            (Some((d, _)), Some((pd, plant))) if pd < d => Some(plant),
            (None, Some((_, plant))) => Some(plant),
            (Some((_, owner)), _) => owner,
            (None, None) => None,
        };
        // A harvested plant offers nothing.
        let Some(owner) = owner.filter(|&o| !self.is_harvested(o)) else {
            return;
        };
        let Some(rf) = self.reference_of(owner) else {
            return;
        };
        if crate::activation::parent_activate_only(&self.lo, owner) {
            return;
        }
        let Some(base) = self.lo.get(rf.base) else {
            return;
        };
        let mut name = self.actor_name(owner).unwrap_or_else(|| {
            base.get(b"FULL")
                .map(|d| self.lo.lstring(&base, d))
                .unwrap_or_default()
        });
        if base.tag().0 == *b"DOOR"
            && let Some((dest, _, _)) = rf.teleport
        {
            let target = self
                .lo
                .cell_of_ref(dest)
                .and_then(|c| records::cell_info(&self.lo, c));
            let cname = target
                .map(|c| {
                    if c.name.is_empty() {
                        c.editor_id
                    } else {
                        c.name
                    }
                })
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "Skyrim".into());
            name = format!("Door to {cname}");
        }
        if !name.is_empty() {
            self.look_target = Some((owner, name));
        }
    }

    /// The verb shown in the activation prompt.
    pub fn look_verb(&self) -> std::borrow::Cow<'static, str> {
        let Some((id, _)) = &self.look_target else {
            return "".into();
        };
        if let Some(verb) = self.base_of(*id).and_then(|base| self.flora_verb(base)) {
            return verb;
        }
        let actor = self.created(*id).map_or_else(
            || self.lo.tag_of(*id).is_some_and(|t| t.0 == *b"ACHR"),
            |c| c.actor,
        );
        if actor {
            return if self.is_dead(*id) {
                "Search"
            } else if self.can_pickpocket(*id) {
                "Pickpocket"
            } else {
                "Talk"
            }
            .into();
        }
        let Some(base) = self.base_of(*id) else {
            return "Activate".into();
        };
        let owned = self.ref_owned_by_other(*id);
        match self.lo.tag_of(base).map(|t| t.0) {
            Some(t) if t == *b"DOOR" => "Open",
            Some(t) if t == *b"CONT" && owned => "Steal from",
            Some(t) if t == *b"CONT" => "Search",
            Some(t) if t == *b"FURN" => {
                if self
                    .lo
                    .get(base)
                    .as_ref()
                    .and_then(records::Workbench::parse)
                    .is_some_and(|w| w.frame().is_some())
                {
                    return self
                        .gmst_string("sCraft")
                        .unwrap_or_else(|| "Craft".into())
                        .into();
                }
                let sleep = self.furniture.get(*id).is_some_and(|f| {
                    f.markers
                        .iter()
                        .any(|m| m.kind == crate::ai::furniture::Use::Sleep)
                });
                if sleep { "Sleep" } else { "Sit" }
            }
            Some(t) if t == *b"BOOK" => "Read",
            Some(t) if t == *b"FLOR" => "Harvest",
            Some(t) if t == *b"ACTI" => "Activate",
            _ if self.is_item_ref(*id) && self.stolen_from(base, *id, false).is_some() => "Steal",
            _ => "Take",
        }
        .into()
    }

    /// Whether the activation prompt's verb is a crime (shown red: the game's
    /// `sSteal` / `sStealFrom` / `sPickpocket`).
    pub fn look_verb_is_crime(&self) -> bool {
        // Someone else's plant: harvesting it is stealing.
        if let Some((id, _)) = &self.look_target
            && self.base_of(*id).is_some_and(|b| self.flora(b).is_some())
        {
            return !self.is_harvested(*id) && self.ref_owned_by_other(*id);
        }
        matches!(&*self.look_verb(), "Steal" | "Steal from" | "Pickpocket")
    }

    pub fn location_name(&self) -> String {
        match self.location {
            Location::Interior(c) | Location::Exterior { world: c, .. } => self
                .lo
                .get(c)
                .map(|r| {
                    let n = r
                        .get(b"FULL")
                        .map(|d| self.lo.lstring(&r, d))
                        .unwrap_or_default();
                    if n.is_empty() {
                        r.editor_id().unwrap_or_default()
                    } else {
                        n
                    }
                })
                .unwrap_or_default(),
            Location::Nowhere => String::new(),
        }
    }

    /// Activate whatever the player is looking at.
    pub fn activate(&mut self) -> Result<()> {
        if self.player_knock.is_some() {
            return Ok(());
        }
        let Some((owner, name)) = self.look_target.clone() else {
            return Ok(());
        };
        if self.disabled_controls.activate {
            log::debug!("activation disabled: {owner} ({name})");
            return Ok(());
        }
        self.player_breaks_ethereal();
        let rf = self.reference_of(owner).context("reference vanished")?;
        let is_actor = self.created(owner).map_or_else(
            || self.lo.tag_of(owner).is_some_and(|t| t.0 == *b"ACHR"),
            |c| c.actor,
        );
        let base_tag = self.lo.tag_of(rf.base);
        log::info!("activate {owner} ({name})");
        // Actors in a scene that says so can't be talked to.
        if is_actor && !self.is_dead(owner) && self.scene_blocks_activation(owner) {
            let text = self
                .gmst_string("sSceneBlockingActorActivation")
                .unwrap_or_default();
            if !text.is_empty() {
                self.scripts.notify(text.replace("%s", &name));
            }
            return Ok(());
        }
        self.break_invisibility(PLAYER_REF);
        {
            let player = self.object_value(PLAYER_REF);
            self.vm_ops(vec![papyrus::HostOp::Event {
                obj: papyrus::ObjectId::Form(owner.0),
                name: "OnActivate".into(),
                args: vec![player.clone()],
            }]);
            // And to the aliases it fills.
            for obj in self.objects_of_ref(owner).into_iter().skip(1) {
                self.scripts
                    .pending_events
                    .push((obj, "OnActivate".into(), vec![player.clone()]));
            }
        }
        if self.scripts.blocked_activation.contains(&owner) {
            return Ok(());
        }
        self.activate_children(owner);
        // An ash pile: the body it was left by (`AttachAshPile`).
        if let Some(&body) = self.world_state.ash_piles.get(&owner) {
            self.menu = Some(crate::items::Menu::Container(body));
            return Ok(());
        }
        if is_actor && self.is_dead(owner) {
            // Searching the body.
            self.menu = Some(crate::items::Menu::Container(owner));
            return Ok(());
        }
        if is_actor && self.start_pickpocket(owner, &name) {
            return Ok(());
        }
        if is_actor {
            if self.can_talk_to(owner) {
                self.start_conversation(owner);
            }
            return Ok(());
        }
        if base_tag.map(|t| t.0) == Some(*b"CONT") {
            if !self.player_unlock(owner, owner) {
                return Ok(());
            }
            self.menu = Some(crate::items::Menu::Container(owner));
            return Ok(());
        }
        if self.serves_sentence_in(owner) {
            self.menu = Some(crate::items::Menu::ServeSentence);
            return Ok(());
        }
        if self.open_crafting_station(owner) {
            return Ok(());
        }
        // A bed: the sleep menu.
        let bed = base_tag.map(|t| t.0) == Some(*b"FURN")
            && self.furniture.get(owner).is_some_and(|f| {
                f.markers
                    .iter()
                    .any(|m| m.kind == crate::ai::furniture::Use::Sleep)
            });
        if bed {
            self.request_sleep_wait(Some(owner));
            return Ok(());
        }
        if base_tag.map(|t| t.0) == Some(*b"BOOK") {
            self.menu = Some(crate::items::Menu::Book {
                book: rf.base,
                reference: Some(owner),
            });
            self.read_book(rf.base);
            return Ok(());
        }
        if self.harvest(owner, rf.base) {
            return Ok(());
        }
        if self.is_item_ref(owner) {
            self.take_item(owner);
            return Ok(());
        }
        if base_tag.map(|t| t.0) == Some(*b"DOOR") {
            if let Some(lock) = self.door_lock_for_player(owner, rf.teleport.map(|t| t.0))
                && !self.player_unlock(lock, owner)
            {
                return Ok(());
            }
            match rf.teleport {
                Some((dest, pos, rot)) => {
                    let target = self.door_target(dest, pos, rot.z)?;
                    self.request_load(crate::loading::LoadRequest::new(
                        target,
                        crate::loading::LoadCause::Door,
                    ));
                }
                None => {
                    self.toggle_door_by(owner, false, Some(PLAYER_REF));
                }
            }
        }
        Ok(())
    }

    /// Move the player to a door destination (as stored in XTEL).
    pub fn teleport_through(&mut self, dest_door: FormId, pos: Vec3, yaw: f32) -> Result<()> {
        let target = self.door_target(dest_door, pos, yaw)?;
        self.enter(&target)
    }

    /// Doors with teleport destinations in the loaded cells.
    pub fn load_doors(&self) -> Vec<Door> {
        self.cells
            .values()
            .flat_map(|c| c.doors.iter())
            .filter(|d| d.destination.is_some() && !self.is_disabled(d.ref_id))
            .cloned()
            .collect()
    }

    /// `coc`-style entry: an interior cell, or an exterior cell by editor id.
    pub fn center_on_cell(&mut self, id: FormId) -> Result<()> {
        let idx = self.lo.cell(id).cloned().unwrap_or_default();
        match (idx.world, idx.grid) {
            (Some(w), Some((x, y))) => {
                let p = Vec3::new(
                    x as f32 * CELL_SIZE + CELL_SIZE * 0.5,
                    y as f32 * CELL_SIZE + CELL_SIZE * 0.5,
                    -100_000.0,
                );
                self.enter_exterior(w, p, 0.0)
            }
            _ => self.enter_interior(id, None),
        }
    }
}

impl Engine {
    // ----------------------------------------------------------- scripting

    pub fn rand(&mut self) -> u64 {
        // xorshift64*
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Game time in days (Papyrus GetCurrentGameTime).
    pub fn game_days(&self) -> f32 {
        self.day as f32 + self.hour / 24.0
    }

    pub fn game_hours_total(&self) -> f64 {
        self.day as f64 * 24.0 + self.hour as f64
    }

    pub fn native_class(&self, id: FormId) -> &'static str {
        if id == PLAYER_REF {
            return "Actor";
        }
        if let Some(c) = self.created(id) {
            return if c.actor { "Actor" } else { "ObjectReference" };
        }
        self.lo
            .tag_of(id)
            .map(|t| crate::script::types::class_for_tag(&t.0))
            .unwrap_or("Form")
    }

    pub fn object_value(&self, id: FormId) -> papyrus::Value {
        if id.is_null()
            || (self.lo.locate(id).is_none() && id != PLAYER_REF && self.created(id).is_none())
        {
            return papyrus::Value::None;
        }
        papyrus::Value::Object(papyrus::ObjectId::Form(id.0), self.native_class(id).into())
    }

    pub fn form_from_file(&self, local: u32, file: &str) -> Option<FormId> {
        let p = self
            .lo
            .plugins()
            .iter()
            .find(|p| p.plugin.name().eq_ignore_ascii_case(file))?;
        let id = match p.slot {
            esp::Slot::Full(i) => FormId(((i as u32) << 24) | (local & 0x00FF_FFFF)),
            esp::Slot::Light(j) => FormId(0xFE00_0000 | ((j as u32) << 12) | (local & 0xFFF)),
        };
        self.lo.locate(id).map(|_| id)
    }

    pub fn form_name(&self, id: FormId) -> String {
        if let Some(name) = self.actor_name(id) {
            return name;
        }
        let Some(rec) = self.lo.get(id) else {
            return String::new();
        };
        let rec = if matches!(&rec.tag().0, b"REFR" | b"ACHR") {
            match self.lo.get(records::reference(&rec).base) {
                Some(b) => b,
                None => return String::new(),
            }
        } else {
            rec
        };
        rec.get(b"FULL")
            .map(|d| self.lo.lstring(&rec, d))
            .unwrap_or_default()
    }

    /// An actor's name: from the template that gives it its base data ("Use
    /// Base Data"), so leveled and templated actors (bandits) are named.
    /// `None` for anything but an actor reference (or the player).
    pub fn actor_name(&self, r: FormId) -> Option<String> {
        let is_actor = r == PLAYER_REF
            || self.created(r).is_some_and(|c| c.actor)
            || self.lo.tag_of(r).is_some_and(|t| t.0 == *b"ACHR");
        if !is_actor {
            return None;
        }
        if r == PLAYER_REF
            && let Some(name) = &self.player_name
        {
            return Some(name.clone());
        }
        let rec =
            self.templates_of(r)?
                .record(&self.lo, crate::world::template::BASE_DATA, b"FULL")?;
        rec.get(b"FULL").map(|d| self.lo.lstring(&rec, d))
    }

    /// Where an actor takes each part of its definition from: a reference (picking
    /// its leveled base and templates as it was spawned), the player, or an NPC record.
    pub fn templates_of(&self, actor: FormId) -> Option<crate::world::template::Sources> {
        use crate::world::template::Sources;
        if actor == PLAYER_REF {
            return Some(Sources::of_npc(
                &self.lo,
                FormId(0x7),
                0,
                &self.scripts.globals,
            ));
        }
        if let Some(c) = self.created(actor).filter(|c| c.actor) {
            return Sources::for_ref(&self.lo, c.base, actor.0 as u64, &self.scripts.globals);
        }
        let rec = self.lo.get(actor)?;
        match &rec.tag().0 {
            b"ACHR" => Sources::for_ref(
                &self.lo,
                records::reference(&rec).base,
                actor.0 as u64,
                &self.scripts.globals,
            ),
            b"NPC_" => Some(Sources::of_npc(&self.lo, actor, 0, &self.scripts.globals)),
            _ => None,
        }
    }

    pub fn has_keyword(&self, form: FormId, kw: FormId) -> bool {
        if kw == FormId(0xDD631) && self.passengers.contains_key(&form) {
            return true;
        }
        if let Some(c) = self.created(form).filter(|c| !c.actor) {
            return self.has_keyword(c.base, kw);
        }
        if form == PLAYER_REF
            || self.created(form).is_some()
            || self.lo.get(form).is_some_and(|r| r.tag().0 == *b"ACHR")
        {
            // Actors: their keywords part's, and their race's.
            let Some(t) = self.templates_of(form) else {
                return false;
            };
            let race = self
                .lo
                .get(t.of(crate::world::template::TRAITS))
                .and_then(|r| {
                    r.get(b"RNAM")
                        .map(|d| r.fid(FormId(u32::from_le_bytes(d[0..4].try_into().unwrap()))))
                });
            return t.keywords(&self.lo).contains(&kw)
                || race.is_some_and(|r| self.has_keyword(r, kw));
        }
        let Some(rec) = self.lo.get(form) else {
            return false;
        };
        let rec = if matches!(&rec.tag().0, b"REFR" | b"ACHR") {
            match self.lo.get(records::reference(&rec).base) {
                Some(b) => b,
                None => return false,
            }
        } else {
            rec
        };
        rec.get(b"KWDA").is_some_and(|d| {
            d.chunks_exact(4)
                .any(|c| rec.fid(FormId(u32::from_le_bytes(c.try_into().unwrap()))) == kw)
        })
    }

    pub fn base_of(&self, r: FormId) -> Option<FormId> {
        if r == PLAYER_REF {
            return Some(FormId(0x7));
        }
        if let Some(c) = self.created(r) {
            return Some(c.base);
        }
        let rec = self.lo.get(r)?;
        Some(records::reference(&rec).base)
    }

    pub fn ref_position(&self, r: FormId) -> Option<Vec3> {
        if r == PLAYER_REF {
            return Some(
                self.player.position
                    - Vec3::Z * (self.physics.player_half_height + self.physics.player_radius),
            );
        }
        if let Some(p) = self.moved_refs.get(&r) {
            return Some(*p);
        }
        // Loaded actors spawned away from their editor place (schedules) before
        // they move.
        if let Some(a) = self.actor_ref(r) {
            return Some(a.exec.pos);
        }
        if let Some(m) = self.world_state.moved.get(&r) {
            return Some(m.pos);
        }
        if let Some(c) = self.created(r) {
            return match c.container {
                Some(holder) => self.ref_position(holder),
                None => Some(c.position),
            };
        }
        let rec = self.lo.get(r)?;
        Some(records::reference(&rec).position)
    }

    pub fn linked_ref(&self, r: FormId, keyword: Option<FormId>) -> Option<FormId> {
        let rec = self.lo.get(r)?;
        for sr in rec.subrecords() {
            if sr.tag.0 == *b"XLKR" {
                let (kw, target) = if sr.data.len() >= 8 {
                    (rec.fid(sr.form_id(0)), rec.fid(sr.form_id(4)))
                } else {
                    (FormId::NULL, rec.fid(sr.form_id(0)))
                };
                if keyword.is_none_or(|k| k == kw) {
                    return Some(target);
                }
            }
        }
        None
    }

    pub fn npc_is_female(&self, npc: FormId) -> bool {
        // The player's base takes the appearance chosen in play.
        if npc == crate::player_body::PLAYER_NPC
            && let Some(a) = &self.player_appearance
        {
            return a.face.female;
        }
        self.lo
            .get(npc)
            .and_then(|r| r.get(b"ACBS").map(|d| d[0] & 1 != 0))
            .unwrap_or(false)
    }

    pub fn global_value(&self, g: FormId) -> f32 {
        let rec = self.lo.get(g);
        // The clock's globals read the clock (a value saved for them is old).
        match rec.as_ref().and_then(|r| r.editor_id()).as_deref() {
            Some("GameHour") => return self.hour,
            Some("GameDaysPassed") => return self.game_days(),
            _ => {}
        }
        if let Some(v) = self.scripts.globals.get(&g) {
            return *v;
        }
        if let Some(rec) = rec {
            if let Some(d) = rec.get(b"FLTV") {
                return f32::from_le_bytes(d[0..4].try_into().unwrap());
            }
        }
        0.0
    }

    /// Set a global. The clock's globals set the clock: `GameHour` the time
    /// of today (an hour past 24 runs into the next days, before 0 into the
    /// last), `GameDaysPassed` the days and time.
    pub fn set_global_value(&mut self, g: FormId, value: f32) {
        let clock = self.lo.get(g).and_then(|r| r.editor_id());
        let hours = match clock.as_deref() {
            Some("GameHour") => self.day as f64 * 24.0 + value as f64,
            Some("GameDaysPassed") => value as f64 * 24.0,
            _ => {
                self.scripts.globals.insert(g, value);
                return;
            }
        };
        let hours = hours.max(0.0);
        self.day = (hours / 24.0).floor() as u32;
        self.hour = (hours - self.day as f64 * 24.0) as f32;
    }

    /// The inventory of a reference; a container's starts out with its
    /// contents, an actor's with its items and outfit.
    pub fn inventory_mut(&mut self, r: FormId) -> &mut crate::world::inventory::Inventory {
        if !self.inventories.contains_key(&r) {
            let inv = self.starting_inventory(r).unwrap_or_default();
            self.inventories.insert(r, inv);
        }
        self.inventories.get_mut(&r).unwrap()
    }

    /// What a reference holds before anything changed it: a container's
    /// contents, an actor's items and outfit.
    pub(crate) fn starting_inventory(
        &self,
        r: FormId,
    ) -> Option<crate::world::inventory::Inventory> {
        let actor = r != PLAYER_REF
            && self.lo.tag_of(r).map_or_else(
                || self.created(r).is_some_and(|c| c.actor),
                |t| t.0 == *b"ACHR",
            );
        if actor {
            let rf = self.reference_of(r)?;
            return crate::world::actor::starting_inventory(&self.lo, &rf, &self.scripts.globals);
        }
        self.base_of(r).map(|b| {
            crate::world::inventory::container_inventory(
                &self.lo,
                b,
                r.0 as u64,
                &self.scripts.globals,
            )
        })
    }

    /// How many of `item` (or of the forms in a form list) a reference holds.
    pub fn item_count(&self, r: FormId, item: FormId) -> i32 {
        let base = || self.starting_inventory(r);
        let held = self
            .inventories
            .get(&r)
            .cloned()
            .or_else(base)
            .unwrap_or_default();
        if self.lo.tag_of(item).map(|t| t.0) == Some(*b"FLST") {
            self.formlist(item).into_iter().map(|f| held.count(f)).sum()
        } else {
            held.count(item)
        }
    }

    /// Give `count` of `item` to a reference: a form list gives one of each, a
    /// leveled list what it rolls.
    pub fn add_item(&mut self, r: FormId, item: FormId, count: i32) {
        let items: Vec<(FormId, i32)> = match self.lo.tag_of(item).map(|t| t.0) {
            Some(t) if &t == b"FLST" => self
                .formlist(item)
                .into_iter()
                .map(|f| (f, count))
                .collect(),
            Some(t) if &t == b"LVLI" => {
                let seed = self.rand();
                crate::world::actor::resolve_items(
                    &self.lo,
                    item,
                    count,
                    seed,
                    &self.scripts.globals,
                    0,
                )
            }
            _ => vec![(item, count)],
        };
        for (f, n) in items {
            self.inventory_mut(r).add(f, n);
            self.inventory_event(r, true, f, n, None);
        }
    }

    /// Take up to `count` of `item` (or of a form list's forms) from a reference,
    /// handing them to `to` if given. Returns how many were taken.
    pub fn remove_item(&mut self, r: FormId, item: FormId, count: i32, to: Option<FormId>) -> i32 {
        let forms = if self.lo.tag_of(item).map(|t| t.0) == Some(*b"FLST") {
            self.formlist(item)
        } else {
            vec![item]
        };
        let mut total = 0;
        for f in forms {
            total += self
                .remove_stack(r, f, count, None, to, None)
                .iter()
                .map(|(_, n)| n)
                .sum::<i32>();
        }
        total
    }

    /// Take up to `count` of `item` from a reference (only those `only` names
    /// the owner of, if given: see `Inventory::remove_split`), handing them to
    /// `to` if given. Owned (stolen) items stay owned there unless `to` is their
    /// owner; the rest become `mark`'s (stolen from them). Returns what moved,
    /// by owner.
    pub(crate) fn remove_stack(
        &mut self,
        r: FormId,
        item: FormId,
        count: i32,
        only: Option<Option<FormId>>,
        to: Option<FormId>,
        mark: Option<FormId>,
    ) -> Vec<(Option<FormId>, i32)> {
        self.remove_stack_with_extras(r, item, count, only, to, mark)
            .parts
    }

    /// As `remove_stack`, retaining removed per-copy state for callers that
    /// put the items into a world reference instead of another inventory.
    pub(crate) fn remove_stack_with_extras(
        &mut self,
        r: FormId,
        item: FormId,
        count: i32,
        only: Option<Option<FormId>>,
        to: Option<FormId>,
        mark: Option<FormId>,
    ) -> crate::world::inventory::RemovedItems {
        self.remove_stack_with_copy(r, item, count, only, to, mark, None)
    }

    pub(crate) fn remove_stack_with_copy(
        &mut self,
        r: FormId,
        item: FormId,
        count: i32,
        only: Option<Option<FormId>>,
        to: Option<FormId>,
        mark: Option<FormId>,
        copy: Option<&crate::item_copies::CopyState>,
    ) -> crate::world::inventory::RemovedItems {
        let removed = match copy {
            Some(state) => self
                .inventory_mut(r)
                .remove_copy(item, count, only.flatten(), state),
            None => self.inventory_mut(r).remove_with_extras(item, count, only),
        };
        let n: i32 = removed.parts.iter().map(|(_, n)| n).sum();
        self.inventory_event(r, false, item, n, to);
        if let Some(to) = to.filter(|_| n > 0) {
            let to_base = self.base_of(to);
            for &(owner, k) in &removed.parts {
                let owner = owner.or(mark).filter(|&o| Some(o) != to_base);
                self.inventory_mut(to).add_owned(item, owner, k);
            }
            for mut copy in removed.copies.clone() {
                copy.owner = copy.owner.or(mark).filter(|&o| Some(o) != to_base);
                self.inventory_mut(to).add_copy_state(copy);
            }
            for &(soul, k) in &removed.souls {
                for _ in 0..k {
                    self.inventory_mut(to).put_soul(item, soul);
                }
            }
            let full = self.weapon_capacity(item);
            for &left in &removed.charges {
                self.inventory_mut(to).add_charge(item, left, full);
            }
            self.inventory_event(to, true, item, n, Some(r));
        }
        removed
    }

    pub fn objective_text(&self, q: FormId, objective: i32) -> String {
        let Some(rec) = self.lo.get(q) else {
            return String::new();
        };
        let mut current = None;
        for sr in rec.subrecords() {
            match &sr.tag.0 {
                b"QOBJ" => current = Some(sr.u16(0) as i32),
                b"NNAM" if current == Some(objective) => return self.lo.lstring(&rec, sr.data),
                _ => {}
            }
        }
        String::new()
    }

    /// Whether a reference is disabled: as scripts left it, else as its enable
    /// parent is (`XESP`; or the opposite, with that flag), else as it starts
    /// (initially disabled).
    pub fn is_disabled(&self, r: FormId) -> bool {
        let mut r = r;
        let mut opposite = false;
        for _ in 0..16 {
            if let Some(d) = self.scripts.disabled.get(&r) {
                return *d != opposite;
            }
            let Some(rec) = self.lo.get(r) else {
                return opposite;
            };
            let parent = rec.get(b"XESP").filter(|d| d.len() >= 5).map(|d| {
                (
                    rec.fid(FormId(u32::from_le_bytes(d[0..4].try_into().unwrap()))),
                    d[4] & 1 != 0,
                )
            });
            match parent {
                Some((p, opp)) if !p.is_null() => {
                    opposite ^= opp;
                    r = p;
                }
                _ => return (rec.flags() & esp::record_flags::INITIALLY_DISABLED != 0) != opposite,
            }
        }
        false
    }

    /// References whose enable parent (`XESP`) each reference is, read on first use.
    pub(crate) fn enable_children(&self) -> &HashMap<FormId, Vec<FormId>> {
        self.enable_children.get_or_init(|| {
            use rayon::prelude::*;
            // Read in parallel (878,000 vanilla references), then gathered in
            // load order so each parent's children keep their order.
            let lo = &self.lo;
            let pairs: Vec<(FormId, FormId)> = [b"REFR", b"ACHR"]
                .into_iter()
                .flat_map(|tag| lo.ids_of_type(tag))
                .collect::<Vec<_>>()
                .par_iter()
                .filter_map(|&&r| {
                    let rec = lo.get(r)?;
                    let d = rec.get(b"XESP").filter(|d| d.len() >= 4)?;
                    Some((
                        rec.fid(FormId(u32::from_le_bytes(d[0..4].try_into().unwrap()))),
                        r,
                    ))
                })
                .collect();
            let mut out: HashMap<FormId, Vec<FormId>> = HashMap::new();
            for (parent, r) in pairs {
                out.entry(parent).or_default().push(r);
            }
            out
        })
    }

    pub fn set_disabled(&mut self, r: FormId, disabled: bool) {
        self.scripts.disabled.insert(r, disabled);
        // It and the references enabled with it, however deep.
        let mut affected = vec![r];
        let mut i = 0;
        while i < affected.len() && affected.len() < 100_000 {
            let kids = self
                .enable_children()
                .get(&affected[i])
                .cloned()
                .unwrap_or_default();
            affected.extend(
                kids.into_iter()
                    .filter(|k| !self.scripts.disabled.contains_key(k)),
            );
            i += 1;
        }
        let mut lights_changed = false;
        let mut arrivals = Vec::new();
        let mut sounds = Vec::new();
        for r in affected {
            let off = self.is_disabled(r);
            sounds.push((r, off));
            lights_changed |= self
                .cells
                .values()
                .any(|c| c.lights.iter().any(|l| l.ref_id == r));
            self.furniture.set_disabled(r, off);
            // Enabled actors whose place is loaded appear, created ones too.
            if !off
                && !self.actor_cells.contains_key(&r)
                && (self.lo.tag_of(r).is_some_and(|t| t.0 == *b"ACHR")
                    || self.created(r).is_some_and(|c| c.actor))
            {
                let at = self
                    .whereabouts
                    .of
                    .get(&r)
                    .copied()
                    .or_else(|| self.body_of(r))
                    .or_else(|| {
                        let pos = self.reference_of(r)?.position;
                        Some((self.place_of_ref(r, pos)?, pos))
                    });
                if let Some((place, pos)) = at
                    && let Some(key) = self.key_of_place(place)
                {
                    arrivals.push((key, r, pos));
                }
            }
            for rc in self.scene.cells.values_mut() {
                for inst in rc.instances.iter_mut().filter(|inst| inst.ref_id == r.0) {
                    inst.hidden = off;
                }
                for d in rc.decals.iter_mut().filter(|d| d.ref_id == r.0) {
                    d.hidden = off;
                }
            }
            self.physics.set_owner_enabled(r, !off);
            if off && self.actor_cells.contains_key(&r) {
                self.despawn_actor(r);
            }
        }
        for (key, r, pos) in arrivals {
            self.spawn_actors(key, &[(r, Some(pos))]);
        }
        // Looping sounds of what is now enabled start, of what is disabled stop.
        let loaded: HashMap<FormId, CellKey> = self
            .cells
            .iter()
            .flat_map(|(k, rt)| rt.refs.iter().map(move |r| (*r, *k)))
            .collect();
        for (r, off) in sounds {
            let Some(&key) = loaded.get(&r) else { continue };
            let playing: Vec<crate::audio::VoiceId> = self.cells[&key]
                .sounds
                .iter()
                .filter(|(s, _)| *s == r)
                .map(|(_, v)| *v)
                .collect();
            if off {
                if let Some(a) = &self.audio {
                    playing.iter().for_each(|v| a.stop(*v));
                }
                if let Some(rt) = self.cells.get_mut(&key) {
                    rt.sounds.retain(|(s, _)| *s != r);
                }
            } else if playing.is_empty() {
                log::debug!("{r} enabled: starting its looping sounds");
                self.start_cell_sounds(key, &[r]);
            }
        }
        if lights_changed {
            self.rebuild_lights();
        }
    }

    pub fn queue_player_moveto(&mut self, target: FormId) {
        self.pending_moveto = Some((target, None));
    }

    /// A script's move of the player to `feet` facing `yaw`, in the space of
    /// `target` (`MoveTo` with offsets, `SetPosition`, `SetAngle`).
    pub fn queue_player_move(&mut self, target: FormId, feet: Vec3, yaw: f32) {
        self.pending_moveto = Some((target, Some((feet, yaw))));
    }

    /// The load a script move of the player to `target` needs: none in the
    /// space the player is in, else that interior or worldspace. The player
    /// goes to `at` (feet, yaw) if given, else onto the target.
    pub(crate) fn player_move_load(
        &self,
        target: FormId,
        at: Option<(Vec3, f32)>,
    ) -> Option<crate::loading::LoadTarget> {
        let (place, feet) = self.current_place_of(target)?;
        let (feet, yaw) = at.unwrap_or((feet, self.ref_rotation(target).z));
        match (place, self.location) {
            (crate::ai::schedule::Place::Interior(c), Location::Interior(here)) if c == here => {
                None
            }
            (crate::ai::schedule::Place::Interior(cell), _) => {
                Some(crate::loading::LoadTarget::Interior {
                    cell,
                    spawn: Some((feet, if at.is_some() { yaw } else { 0.0 })),
                })
            }
            (crate::ai::schedule::Place::Exterior(w, _), Location::Exterior { world, .. })
                if w == world =>
            {
                None
            }
            (crate::ai::schedule::Place::Exterior(world, _), _) => {
                Some(crate::loading::LoadTarget::Exterior { world, feet, yaw })
            }
        }
    }

    /// A script's move of the player to `target`: placed there in the same
    /// space, else loaded into the target's interior or worldspace.
    fn move_player_to(&mut self, target: FormId, at: Option<(Vec3, f32)>) {
        match self.player_move_load(target, at) {
            Some(load) => self.request_load(crate::loading::LoadRequest::new(
                load,
                crate::loading::LoadCause::Script,
            )),
            None => match at {
                Some((feet, yaw)) => self.place_player(feet, yaw),
                None => {
                    if let Some(p) = self.ref_position(target) {
                        self.place_player(p, self.camera.yaw);
                    }
                }
            },
        }
    }

    /// Start a quest: fill its aliases and mark it running; its scripts are
    /// attached, sent OnInit and its startup stage run once the VM is free
    /// (`init_quest`), so scripts can start quests. False when it is running
    /// already or a required alias can't be filled.
    pub fn start_quest(&mut self, q: FormId) -> bool {
        self.start_quest_with(q, None)
    }

    /// Start a quest for a Story Manager event: its "from event" aliases and
    /// event data conditions read the event.
    pub fn start_quest_with(&mut self, q: FormId, event: Option<crate::story::StoryEvent>) -> bool {
        if self.scripts.quests.get(&q).is_some_and(|st| st.running) || self.lo.get(q).is_none() {
            return false;
        }
        // Started for an event: the quest's own event conditions, on its data.
        if event.is_some() {
            let conds = self.quest_event_conditions(q);
            if !conds.is_empty() {
                let outer = std::mem::replace(&mut self.story.active, event.clone());
                let ctx = crate::condition::Context {
                    subject: Some(PLAYER_REF),
                    quest: Some(q),
                    ..Default::default()
                };
                let pass = crate::condition::evaluate(self, &conds, ctx);
                if !pass {
                    log::debug!(
                        "{q}: event conditions fail: {}",
                        crate::condition::explain(self, &conds, ctx)
                    );
                }
                self.story.active = outer;
                if !pass {
                    return false;
                }
            }
        }
        self.scripts.quests.entry(q).or_default().event = event;
        if !self.fill_quest_aliases(q) {
            self.scripts.quests.entry(q).or_default().event = None;
            return false;
        }
        self.scripts.quests.entry(q).or_default().running = true;
        self.scripts.alias_gen += 1;
        self.scripts.pending_quest_inits.push(q);
        true
    }

    /// Attach a started quest's scripts (its own and its aliases'), send OnInit
    /// if it never had it, queue its startup stage and start its scenes.
    fn init_quest(&mut self, q: FormId) {
        if !self.scripts.quests.get(&q).is_some_and(|st| st.running) {
            return;
        }
        let Some(rec) = self.lo.get(q) else { return };
        let vmad = crate::script::vmad::parse(&rec).unwrap_or_default();
        // Startup stage: INDX flags (third byte) 0x2 marks "start up stage".
        let startup = rec
            .subrecords()
            .find(|sr| sr.tag.0 == *b"INDX" && sr.u8(2) & 0x2 != 0)
            .map(|sr| sr.u16(0));
        drop(rec);
        {
            use papyrus::HostOp;
            let obj = papyrus::ObjectId::Form(q.0);
            let mut ops = Vec::new();
            // Alias scripts run on the alias objects.
            for (alias, scripts) in &vmad.alias_scripts {
                let aobj = papyrus::ObjectId::Alias {
                    quest: q.0,
                    alias: *alias,
                };
                for s in scripts {
                    let props: Vec<(String, papyrus::Value)> = s
                        .properties
                        .iter()
                        .map(|(n, pv)| {
                            (
                                n.clone(),
                                crate::script::vmad::to_value(pv, &|f| host_class(&self.lo, f)),
                            )
                        })
                        .collect();
                    ops.push(HostOp::Attach {
                        obj: aobj,
                        script: s.name.clone(),
                        props,
                    });
                }
            }
            for s in &vmad.scripts {
                ops.push(HostOp::Attach {
                    obj,
                    script: s.name.clone(),
                    props: self.script_props(s),
                });
            }
            // OnInit once ever (at game start for every quest): not again
            // when it starts or starts again, and its variables kept
            // (`test-mod autotest2`).
            if self.scripts.initialized.insert(obj) {
                ops.push(HostOp::Event {
                    obj,
                    name: "OnInit".into(),
                    args: vec![],
                });
            }
            // Started by the Story Manager: the event, with its data.
            let event = self
                .scripts
                .quests
                .get(&q)
                .and_then(|st| st.event.as_ref())
                .and_then(|e| self.story_papyrus_event(e));
            if let Some((name, args)) = event {
                ops.push(HostOp::Event {
                    obj,
                    name: name.into(),
                    args,
                });
            }
            self.vm_ops(ops);
        }
        if let Some(s) = startup {
            self.scripts.pending_stages.push((q, s));
        }
        self.start_quest_scenes(q);
    }

    /// Initialise the quests started since the last time (outside VM runs).
    pub(crate) fn init_started_quests(&mut self) {
        for q in std::mem::take(&mut self.scripts.pending_quest_inits) {
            self.init_quest(q);
        }
    }

    /// Stop a quest: what its aliases created in containers is taken out, they
    /// empty and its scenes stop.
    pub fn stop_quest(&mut self, q: FormId) {
        self.clean_up_alias_creations(q, true);
        self.drop_quest_globals(q);
        let st = self.scripts.quests.entry(q).or_default();
        st.running = false;
        st.aliases.clear();
        st.event = None;
        self.scripts.alias_gen += 1;
        self.stop_quest_scenes(q);
    }

    /// Set a quest stage: record it, add its log entries and run the fragments
    /// of those whose conditions pass (all the stage's when it has no entries).
    /// A quest never started is started first (its properties bound), as the
    /// CK wiki has `Quest.SetStage` do; one stopped stays stopped (stages set
    /// before a `Stop` in the same fragment run after it here). A stage below
    /// the current one leaves the current stage as it is, but runs (log
    /// entries, fragments) if it isn't done yet: the CK wiki's
    /// `SetCurrentStageID` notes (only `Reset` lets the stage go lower).
    fn run_stage(&mut self, q: FormId, stage: u16) {
        let fresh = self
            .scripts
            .quests
            .get(&q)
            .is_none_or(|st| !st.running && st.done.is_empty());
        if fresh && self.start_quest(q) {
            self.init_started_quests();
        }
        {
            let st = self.scripts.quests.entry(q).or_default();
            if stage < st.stage {
                if !st.done.insert(stage) {
                    log::debug!("quest {q} stage {stage}: below {} and done", st.stage);
                    return;
                }
            } else {
                st.stage = stage;
                st.done.insert(stage);
            }
        }
        let entries = self.add_log_entries(q, stage);
        let Some(rec) = self.lo.get(q) else { return };
        let Some(vmad) = crate::script::vmad::parse(&rec) else {
            return;
        };
        let edid = rec.editor_id().unwrap_or_default();
        drop(rec);
        log::info!("quest {edid} stage {stage}");
        let ops = vmad
            .fragments
            .iter()
            .filter(|f| {
                f.stage == stage
                    && entries
                        .as_ref()
                        .is_none_or(|e| e.contains(&(f.log_entry as usize)))
            })
            .map(|f| papyrus::HostOp::Call {
                obj: papyrus::ObjectId::Form(q.0),
                script: f.script.clone(),
                func: f.function.clone(),
                args: vec![],
            })
            .collect();
        self.vm_ops(ops);
    }

    /// Each NPC's first placed reference.
    pub fn npc_refs_index(&self) -> &HashMap<FormId, FormId> {
        self.npc_refs.get_or_init(|| {
            let mut out = HashMap::new();
            for &a in self.lo.ids_of_type(b"ACHR") {
                if let Some(r) = self.lo.get(a)
                    && let Some(d) = r.get(b"NAME")
                {
                    let base = r.fid(FormId(u32::from_le_bytes(d[0..4].try_into().unwrap())));
                    out.entry(base).or_insert(a);
                }
            }
            out
        })
    }

    pub(crate) fn update_scripts(&mut self, dt: f32) {
        self.scripts.real_time += dt as f64;
        self.frame_rates.observe(dt);
        let now = self.scripts.real_time;
        let game_now = self.game_hours_total();
        self.update_los();
        self.update_sungaze();
        // Timers
        let mut fired = Vec::new();
        self.scripts.timers.retain_mut(|t| {
            let due = if t.game_time {
                game_now >= t.at
            } else {
                now >= t.at
            };
            if due {
                fired.push((t.obj, t.script.clone(), t.event));
                if let Some(r) = t.repeat {
                    t.at += r.max(0.01);
                    return true;
                }
                return false;
            }
            true
        });
        let mut vm = std::mem::take(&mut self.vm);
        vm.menu_time = self.scripts.wall_time;
        for pass in 0..4 {
            {
                let mut host = crate::script::EngineHost { engine: self };
                for (obj, script, ev) in fired.drain(..) {
                    if !vm.send_event_to(&mut host, obj, &script, ev, vec![]) {
                        vm.send_event(&mut host, obj, ev, vec![]);
                    }
                }
                let anim = std::mem::take(&mut host.engine.anim_events.pending);
                for (obj, script, args) in anim {
                    vm.send_event_to(&mut host, obj, &script, "OnAnimationEvent", args);
                }
                let events = std::mem::take(&mut host.engine.scripts.pending_events);
                for (obj, ev, args) in events {
                    crate::script::attach_form_event_scripts(&mut vm, &mut host, obj);
                    vm.send_event(&mut host, obj, &ev, args);
                }
                // Later passes take what scripts raised in the earlier ones;
                // a thread that used its whole budget waits for the next frame.
                if pass == 0 {
                    vm.run(&mut host, now, 20_000);
                } else {
                    vm.run_more(&mut host, now, 20_000);
                }
            }
            let stages = std::mem::take(&mut self.scripts.pending_stages);
            if stages.is_empty()
                && self.scripts.pending_events.is_empty()
                && self.scripts.pending_quest_inits.is_empty()
            {
                break;
            }
            self.vm = vm;
            self.init_started_quests();
            for (q, s) in stages {
                self.run_stage(q, s);
            }
            vm = std::mem::take(&mut self.vm);
        }
        self.vm = vm;
        // `GetOpenState` callers resume next frame with the state now.
        for r in std::mem::take(&mut self.scripts.open_state_queries) {
            let state = papyrus::Value::Int(self.open_state(r) as i32);
            self.vm
                .signal_with(crate::world::animated::open_state_key(r), state);
        }
        if let Some((t, at)) = self.pending_moveto.take() {
            self.move_player_to(t, at);
        }
        // MESG notifications keep their authored display time.
        self.scripts.notifications.retain(|n| n.is_active(now));
        self.update_messages();
    }

    /// Every quest's own scripts attached and sent OnInit, running or not: the
    /// game sends a quest's scripts OnInit before it starts, and not again
    /// when it does (`test-mod autotest2`).
    fn init_quest_scripts(&mut self) {
        let quests: Vec<(FormId, crate::script::vmad::Vmad)> = self
            .lo
            .ids_of_type(b"QUST")
            .iter()
            .filter_map(|&q| Some((q, crate::script::vmad::parse(&self.lo.get(q)?)?)))
            .filter(|(_, v)| !v.scripts.is_empty())
            .collect();
        log::info!("{} quests' scripts initialised", quests.len());
        let mut vm = std::mem::take(&mut self.vm);
        {
            let mut host = crate::script::EngineHost { engine: self };
            for (q, vmad) in &quests {
                let obj = papyrus::ObjectId::Form(q.0);
                for s in &vmad.scripts {
                    let props: Vec<(String, papyrus::Value)> = s
                        .properties
                        .iter()
                        .map(|(n, pv)| {
                            (
                                n.clone(),
                                crate::script::vmad::to_value(pv, &|f| host.engine.native_class(f)),
                            )
                        })
                        .collect();
                    vm.attach(&mut host, obj, &s.name, &props);
                }
                if host.engine.scripts.initialized.insert(obj) {
                    vm.send_event(&mut host, obj, "OnInit", vec![]);
                }
            }
        }
        self.vm = vm;
    }

    /// Start every quest flagged "start game enabled".
    pub fn start_game_enabled_quests(&mut self) {
        let quests: Vec<FormId> = self
            .lo
            .ids_of_type(b"QUST")
            .iter()
            .copied()
            .filter(|&q| {
                self.lo
                    .get(q)
                    .and_then(|r| {
                        r.get(b"DNAM")
                            .map(|d| u16::from_le_bytes([d[0], d[1]]) & 0x1 != 0)
                    })
                    .unwrap_or(false)
            })
            .collect();
        self.init_quest_scripts();
        log::info!("starting {} start-game-enabled quests", quests.len());
        for q in quests {
            self.start_quest(q);
        }
        self.init_started_quests();
    }
}

fn host_class(lo: &LoadOrder, f: FormId) -> &'static str {
    if f == PLAYER_REF {
        return "Actor";
    }
    lo.tag_of(f)
        .map(|t| crate::script::types::class_for_tag(&t.0))
        .unwrap_or("Form")
}

pub fn interior_environment(l: &Lighting) -> Environment {
    Environment {
        dalc: l.dalc,
        sky: false,
        sun_dir: -l.directional_dir(),
        sun_color: l.directional,
        ambient: l.ambient,
        fog_near_color: l.fog_near_color,
        fog_far_color: l.fog_far_color,
        fog_near: l.fog_near,
        fog_far: if l.fog_far > l.fog_near {
            l.fog_far
        } else {
            l.fog_near + 1.0
        },
        fog_power: if l.fog_power > 0.0 { l.fog_power } else { 1.0 },
        fog_max: if l.fog_max > 0.0 { l.fog_max } else { 1.0 },
        clear_color: l.fog_far_color,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs a headless GPU adapter; synthetic records only"]
    fn a_lower_stage_runs_once_without_lowering_the_current_stage_until_a_reset() {
        let (_f, mut e) = crate::ai::exec::tests::fixture();
        let q = FormId(0x870);
        e.scripts.quests.entry(q).or_default().running = true;
        let state = |e: &Engine| {
            let st = &e.scripts.quests[&q];
            let mut done: Vec<_> = st.done.iter().copied().collect();
            done.sort();
            (st.stage, done)
        };
        e.run_stage(q, 15);
        e.run_stage(q, 14);
        // MQ101's opening sets 15, then 14: its horses' packages want 15 to 19.
        assert_eq!(state(&e), (15, vec![14, 15]));
        e.run_stage(q, 14);
        assert_eq!(state(&e), (15, vec![14, 15]));
        e.run_stage(q, 20);
        assert_eq!(state(&e), (20, vec![14, 15, 20]));
        e.scripts.quests.insert(q, Default::default());
        e.scripts.quests.get_mut(&q).unwrap().running = true;
        e.run_stage(q, 10);
        assert_eq!(state(&e), (10, vec![10]));
    }

    #[test]
    fn actors_placed_on_top_of_others_step_out_of_their_way() {
        // No navmesh: spots stay at their height.
        let nav = crate::ai::nav::NavWorld::default();
        let a = Vec3::new(0.0, 0.0, 0.0);
        let b = clear_of(&nav, Vec3::new(5.0, 0.0, 0.0), &[a]);
        assert!((b.distance(a) - ACTORS_APART).abs() < 0.01, "{b}");
        // Clear of both: out of one, then the other.
        let c = clear_of(&nav, a, &[a, b]);
        assert!(
            c.distance(a) >= ACTORS_APART - 0.01 && c.distance(b) >= ACTORS_APART - 0.01,
            "{c}"
        );
        // Others upstairs are no obstacle.
        let up = clear_of(&nav, a, &[Vec3::new(0.0, 0.0, 240.0)]);
        assert_eq!(up, a);
    }
}
