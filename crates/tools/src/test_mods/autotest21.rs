//! `test-mod autotest21`: the strictly automatic items of
//! `plans/autotest-audit.md`, as many as one plugin runs: Papyrus natives,
//! conditions (each read through a probe ability), records' runtime
//! behaviour, magic, combat and detection. The tests are Papyrus source
//! (`autotest21/*.psc`) compiled by [`papyrus::compile`]; each
//! `String Function TestName()` is a test, run in the order the files give
//! them, its report kept in `ResultName` (with the seconds it took).
//!
//! Where: a test cell of ours (`VrmAt21Cell`: lit, floored, nothing living
//! in it) for everything that needs no navmesh, and the game's empty
//! developer cell `WarehouseFurniture` (navmeshed, furniture, no actors) for
//! fights, fleeing and packages: a cell of ours has no navmesh, and writing
//! one risks the whole run. The player is moved between them by script.
//!
//! The groups, in running order: `natives` (query, math and the remaining
//! natives, references, outfits, form lists, factions, protection),
//! `conditions` (status, comparison, geometry, death and variable
//! conditions through probes), `magic`, `items` (actor values, statistics,
//! loose objects, disarm), `detect`, `story` (Story Manager events, quest
//! aliases), `extra`, then in the warehouse `combat` and `combat2`, `leave`
//! (back to the cell), and `outdoors` (weather, fast travel, map markers,
//! from where the run began; skipped if that was indoors). Which audit
//! items each answers: `plans/autotest-audit.md`, "Covered by test-mod
//! autotest21".
//!
//! Run: load a save outdoors (the usual one), wait for the "running"
//! notification and leave the game alone until the "done" box (the reports
//! say how long each took; expect 40 to 60 minutes, mostly the probes'
//! waits). The player is moved to the cells and back, fast travels to
//! Whiterun and Solitude and visits a far map marker (with 100000 extra
//! health: run 1 fell to its death there and looped on the reloaded save).
//! Early on (the first `SetPlayerTeammate`) the game shows its follower
//! commands help, which waits to be dismissed by hand. The game saves every
//! 20 tests, so a crash keeps what ran; `vrm-tool test-results` reads the
//! newest save. The run changes that save for good (factions, crime gold,
//! a marker or two discovered, the player's skills and statistics), so use
//! a throwaway.
//!
//! A run in our own engine (`vibe_rm --plugin tests/assets/VrmAutoTest21.esp
//! --loose tests/assets --cell Riverwood --screenshot <png> --wait 220000`,
//! traces at `RUST_LOG=vibe_rm::script::natives=debug`) runs every test to
//! the end; its readings are ours, not the game's.
//!
//! Run in Skyrim SE on 2026-11-01: what each test showed, and which were
//! test faults, is in `research/autotest21.md`. Every probe was void: the
//! probe effect's actor value is still the potion's damage modifier (135;
//! autotest5 set it to `OneHanded`), and `HasMagicEffect` counts an effect
//! whose condition fails. Created aliases created nothing, and our caster
//! NPCs never cast.
//!
//! Since then the builder serves later batches too ([`Batch`]:
//! `autotest22` reruns the faults), and the created aliases' anchor is the
//! player and optional (it was our cell's marker in the run). Built as
//! `autotest21`, the probes still raise the damage modifier, as they did.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use esp::writer::{AttachedScript, Node, PropertyValue, RecordBuilder, vmad, write_plugin};
use esp::{FormId, LoadOrder, group_type, record_flags};

use super::pens;
use super::places::{self, Interior};
use super::records::{self, spell};
use super::script::{self, bytes};
use super::venv::{placement, xcll};
use super::{TestMod, own};

#[path = "../../../../src/condition/functions.rs"]
#[allow(dead_code)]
mod ctda_functions;

const SCRIPT: &str = "VrmAt21Script";
/// `OneHanded`'s actor value index.
const ONE_HANDED: u32 = 6;
const PLAYER_REF: FormId = FormId(0x14);

/// One batch built from these records: its name, the prefix of its
/// forms' editor ids and scripts, and its test sources in running order (base first:
/// the helpers). Later batches (`autotest22`) reuse the records and loggers.
pub(super) struct Batch {
    pub name: &'static str,
    /// Seven characters, as `VrmAt21`: the built plugin and scripts are
    /// renamed by replacing it in place, which keeps every length.
    pub prefix: &'static str,
    pub sources: &'static [(&'static str, &'static str)],
    /// The probe effects raise `OneHanded` (actor value 6) rather than the
    /// potion's damage modifier (135), as autotest5 found they must;
    /// autotest21 ran without it.
    pub probes_on_skill: bool,
    /// Our test cell's location (`XLCN`, a vanilla location's editor id);
    /// autotest21 and autotest22's cell had none.
    pub cell_location: Option<&'static str>,
    /// A notification naming each test as it starts, a save after each, and
    /// the global `SkipTest` (`set VrmAt23SkipTest to <n>` in the console)
    /// skipping test n: a crash then shows in the newest save, and a reload
    /// can step past it. autotest21 and autotest22 saved every 20 tests.
    pub checkpoints: bool,
    /// The test pens ([`pens`]), walled and navmeshed, in a cell of their
    /// own, with a closed booth above them for the player.
    pub pens: Pens,
}

/// Which battery of test pens a batch has.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pens {
    None,
    /// Nine (`VrmAt21Pens`): the markers `Pen0` to `Pen8` at their centres
    /// and `PenBooth` in the booth. autotest29 on.
    Three,
    /// 25 (`VrmAt21Pens25`), [`pens::WIDE_SPACING`] apart: the markers in
    /// the form list `PenList`, row-major from the south-west, and
    /// `PenListBooth` in the booth. `test-mod pens25` on.
    Five,
    /// 26 in a 3 × 3 × 3 cube (`VrmAt21Pens3D`), [`pens::WIDE_SPACING`]
    /// apart every way, the booth in the middle slot: the markers in
    /// `PenList` (layer by layer from the bottom, the booth's slot
    /// skipped), `PenListBooth` in the booth. `test-mod pens3d` on.
    Cube,
}

pub(super) const AUTOTEST21: Batch = Batch {
    name: "autotest21",
    prefix: "VrmAt21",
    sources: SOURCES,
    probes_on_skill: false,
    cell_location: None,
    checkpoints: false,
    pens: Pens::None,
};

/// autotest21's test sources, in running order (base first: the helpers).
const SOURCES: &[(&str, &str)] = &[
    ("base", include_str!("autotest21/base.psc")),
    ("natives", include_str!("autotest21/natives.psc")),
    ("conditions", include_str!("autotest21/conditions.psc")),
    ("magic", include_str!("autotest21/magic.psc")),
    ("items", include_str!("autotest21/items.psc")),
    ("detect", include_str!("autotest21/detect.psc")),
    ("story", include_str!("autotest21/story.psc")),
    ("extra", include_str!("autotest21/extra.psc")),
    ("combat", include_str!("autotest21/combat.psc")),
    ("combat2", include_str!("autotest21/combat2.psc")),
    ("leave", include_str!("autotest21/leave.psc")),
    ("outdoors", include_str!("autotest21/outdoors.psc")),
];

/// The other scripts: attached to our records.
const LOGGERS: &[&str] = &[
    include_str!("autotest21/reflog.psc"),
    include_str!("autotest21/actorlog.psc"),
    include_str!("autotest21/storylog.psc"),
];

/// Story Manager event types a quest node of ours listens to.
const STORY_EVENTS: &[&str] = &[
    "REMP", "AIPL", "KILL", "ASSU", "CAST", "ADCR", "SKIL", "CHRR",
];

// Object ids, by kind.
const QUEST: u32 = 0x800;
const SIDE_QUEST: u32 = 0x801;
const ALIAS_QUEST: u32 = 0x802;
const PROBE_VALUE: u32 = 0x803;

const RED: u32 = 0x810;
const GREEN: u32 = 0x811;
const TEAL: u32 = 0x812;
const GROUPED: u32 = 0x813;
const CRIME: u32 = 0x814;

const TWO_SWORDS: u32 = 0x820;
const CRIME_GROUP: u32 = 0x821;
const KILLER_BASES: u32 = 0x822;
const KILLER_REFS: u32 = 0x823;
const LINK_KEYWORD: u32 = 0x824;
const OUTFIT_A: u32 = 0x825;
const OUTFIT_B: u32 = 0x826;
const REMOTE_MARKERS: u32 = 0x827;
const MATCH_QUESTS: u32 = 0x828;
const LEVEL_QUESTS: u32 = 0x829;
const CREATE_QUEST: u32 = 0x82A;
const MATCH_QUEST: u32 = 0x82B; // three
const LEVEL_QUEST: u32 = 0x82E; // two
const MATCH_NPC: u32 = 0x8A1;
const MATCH_FAR: u32 = 0x87D;
const MATCH_WH: u32 = 0x882;
/// Story quests and nodes: a quest (`+ 2i`) and a node (`+ 2i + 1`) for
/// each of `STORY_EVENTS`.
const STORY: u32 = 0x8B0;

const NAKED: u32 = 0x830;
const LOGGED: u32 = 0x831;
const RED_NPC: u32 = 0x832;
const GREEN_NPC: u32 = 0x833;
const OUTFIT_NPC: u32 = 0x834;
const PROTECT_NPC: u32 = 0x835;
const INVULNERABLE_NPC: u32 = 0x836;
const DEAD_COUNT_NPC: u32 = 0x837;
const GUARD_CLASS_NPC: u32 = 0x838;
const GUARD_FACTION_NPC: u32 = 0x839;
const UNIQUE_NPC: u32 = 0x83A;
const TPL_UNIQUE_CHILD: u32 = 0x83B;
const TPL_PLAIN_UNIQUE_CHILD: u32 = 0x83C;
const LVL_STATS_CHILD: u32 = 0x83D;
const LVL_TRAITS_CHILD: u32 = 0x83E;
const ALPHA_NPC: u32 = 0x83F;
const BETA_NPC: u32 = 0x840;
const GAMMA_NPC: u32 = 0x841;
const VICTIM_NPC: u32 = 0x842;
const LOW_NPC: u32 = 0x843;
const LEVEL8_NPC: u32 = 0x844;
const TEAL_HELPER: u32 = 0x845;
const RED_FIGHTER: u32 = 0x846;
const HELPER: u32 = 0x847;
const AVERAGE: u32 = 0x848;
const COWARD: u32 = 0x849;
const BRUTE: u32 = 0x84A;
const GREEN_FIGHTER: u32 = 0x84B;
const MAGE: u32 = 0x84C;
const HEALER: u32 = 0x84D;
const STAFF_NPC: u32 = 0x84E;
const PC_MULT_DREMORA: u32 = 0x84F;
const CRIME_GUARD: u32 = 0x8A0;
// For autotest22: copies of vanilla casters with our logger, a staff user
// without spells, a unique NPC without a template.
const WARLOCK_LOG: u32 = 0xA00;
const VIGILANT_LOG: u32 = 0xA01;
const STAFF_WARLOCK: u32 = 0xA02;
const UNIQUE_PLAIN: u32 = 0xA03;
const LOW_LOGGED: u32 = 0xA04;
const LOW_FIGHTER: u32 = 0xA05;
const LEVEL20_FIGHTER: u32 = 0xA06;
// Added for autotest23.
const ESSENTIAL_LOGGED: u32 = 0xA10;
const LEVEL8_LOGGED: u32 = 0xA11;
const LOW_FIGHTER_LOGGED: u32 = 0xA12;
const VERY_AGGRESSIVE: u32 = 0xA13;
const FRENZIED: u32 = 0xA14;
const HELPER_ALLIES: u32 = 0xA15;
const AOS_GUARD: u32 = 0xA16;
const GUARD_COPY: u32 = 0xA17;
const GUARD_COPY_NO_CRIME: u32 = 0xA18;
const GUARD_CLASS_CRIME: u32 = 0xA19;
const GUARD_FACTION_CRIME: u32 = 0xA1A;
const AOS_CRIME: u32 = 0xA20;
const KILLER_ALPHA_BASES: u32 = 0xA21;
const KILLER_ALPHA_REFS: u32 = 0xA22;
const DISARM_EFFECT: u32 = 0xA23;
const DISARM_SPELL: u32 = 0xA24;
const DISARM_STRONG_SPELL: u32 = 0xA25;
const FAILING_FIRE_SPELL: u32 = 0xA26;
const SKIP_TEST: u32 = 0xA27;
// Added for autotest24.
const AOS_IS_GUARD: u32 = 0xA28;
// Added for autotest27.
const CALM_EFFECT: u32 = 0xA29;
const FEAR_EFFECT: u32 = 0xA2A;
const FURY_EFFECT: u32 = 0xA2B;
const CALM_SPELL: u32 = 0xA2C;
const FEAR_SPELL: u32 = 0xA2D;
const FURY_SPELL: u32 = 0xA2E;
const LEVEL15_FIGHTER: u32 = 0xA2F;
const HOLD_GUARD: u32 = 0xA30;
// Added for autotest29: the test pens (`pens`).
const PENS_CELL: u32 = 0xA31;
const PEN_MARKERS: u32 = 0xA32; // nine
const PEN_BOOTH: u32 = 0xA3B;
const PEN_STATICS: u32 = 0xA40; // pens::STATICS
const PEN_NAVMESHES: u32 = 0xA80; // nine
// Added for autotest31: archers with and without a sword, a fighter with
// healing potions, and fighters of a timid and a keen combat style.
const ARCHER_BLADE: u32 = 0xA89;
const ARCHER_ONLY: u32 = 0xA8A;
const POTION_FIGHTER: u32 = 0xA8B;
const STYLE_TIMID: u32 = 0xA8C;
const STYLE_KEEN: u32 = 0xA8D;
const SWING_TIMID: u32 = 0xA8E;
const SWING_KEEN: u32 = 0xA8F;
const PEN_IDS: pens::Ids = pens::Ids {
    side: 3,
    cube: false,
    spacing: pens::SPACING,
    cell: PENS_CELL,
    markers: PEN_MARKERS,
    booth: PEN_BOOTH,
    statics: PEN_STATICS,
    navmeshes: PEN_NAVMESHES,
};
// Added for test-mod pens25: a 5 × 5 battery.
const PENS25_CELL: u32 = 0xA90;
const PEN25_MARKERS: u32 = 0xA91; // 25
const PEN25_BOOTH: u32 = 0xAAA;
const PEN25_LIST: u32 = 0xAAB;
const PEN25_STATICS: u32 = 0xAB0; // PEN25_IDS.statics_count(): 131
const PEN25_NAVMESHES: u32 = 0xB40; // 25
const PEN25_IDS: pens::Ids = pens::Ids {
    side: 5,
    cube: false,
    spacing: pens::WIDE_SPACING,
    cell: PENS25_CELL,
    markers: PEN25_MARKERS,
    booth: PEN25_BOOTH,
    statics: PEN25_STATICS,
    navmeshes: PEN25_NAVMESHES,
};
const _: () = assert!(PEN25_STATICS + PEN25_IDS.statics_count() <= PEN25_NAVMESHES);
const _: () = assert!(PEN_STATICS + PEN_IDS.statics_count() <= PEN_NAVMESHES);
// Added for test-mod pens3d: a 3 × 3 × 3 cube, the booth in its middle.
const PENS3D_CELL: u32 = 0xB60;
const PEN3D_MARKERS: u32 = 0xB61; // 26
const PEN3D_BOOTH: u32 = 0xB7B;
const PEN3D_LIST: u32 = 0xB7C;
const PEN3D_STATICS: u32 = 0xB80; // PEN3D_IDS.statics_count(): 136
const PEN3D_NAVMESHES: u32 = 0xC10; // 26
const PEN3D_IDS: pens::Ids = pens::Ids {
    side: 3,
    cube: true,
    spacing: pens::WIDE_SPACING,
    cell: PENS3D_CELL,
    markers: PEN3D_MARKERS,
    booth: PEN3D_BOOTH,
    statics: PEN3D_STATICS,
    navmeshes: PEN3D_NAVMESHES,
};
const _: () = assert!(PEN3D_STATICS + PEN3D_IDS.statics_count() <= PEN3D_NAVMESHES);
const _: () = assert!(PEN3D_MARKERS + PEN3D_IDS.pens() as u32 <= PEN3D_BOOTH);
// Added for autotest33: fighters of Offensive Mult 0, 0.5 and 0.75, a
// level 1 healer, and a stagger cast by script.
const STYLE_OFF0: u32 = 0xC30;
const STYLE_OFF50: u32 = 0xC31;
const STYLE_OFF75: u32 = 0xC32;
const SWING_OFF0: u32 = 0xC33;
const SWING_OFF50: u32 = 0xC34;
const SWING_OFF75: u32 = 0xC35;
const HEALER_LOW: u32 = 0xC36;
const STAGGER_EFFECT: u32 = 0xC37;
const STAGGER_SPELL: u32 = 0xC38;
// Added for autotest34: a level 1 healer of the vanilla magic combat style,
// and a stronger stagger.
const HEALER_MAGIC: u32 = 0xC40;
const STAGGER_STRONG_SPELL: u32 = 0xC41;
// Added for autotest35: a Red fighter with the actor logger.
const RED_FIGHTER_LOGGED: u32 = 0xC42;
/// The next free object id.
const NEXT_OBJECT: u32 = 0xC43;

const DOOR: u32 = 0x850;
const WEB: u32 = 0x851;
const RESET_CHEST: u32 = 0x852;
const FIRE_EFFECT: u32 = 0x853;
const FIRE_SPELL: u32 = 0x854;
const ABSORB_EFFECT: u32 = 0x855;
const ABSORB_SPELL: u32 = 0x856;
const HEALTH_RING: u32 = 0x857;

const CELL: u32 = 0x860;
// References in our cell.
const CELL_CENTER: u32 = 0x861;
const CELL_ENTRY: u32 = 0x862;
const ALPHA: u32 = 0x863;
const BETA: u32 = 0x864;
const GAMMA: u32 = 0x865;
const VICTIM: u32 = 0x866;
const DOOR_REF: u32 = 0x867;
const WEB_REF: u32 = 0x868;
const WEB_REF2: u32 = 0x869;
const RESET_CHEST_REF: u32 = 0x86A;
const DELETE_ME: u32 = 0x86B;
const LINK_A: u32 = 0x86C;
const LINK_B: u32 = 0x86D;
const LINK_C: u32 = 0x86E;
const LINK_K: u32 = 0x86F;
const FLOATING_BOWL: u32 = 0x87B;
const REMEMBER_BOWL: u32 = 0x87C;
const FLOORS: u32 = 0x870; // 9 floor pieces
// In WarehouseFurniture.
const WH_CENTER: u32 = 0x880;
const WH_ENTRY: u32 = 0x881;

/// Probes: an effect (`PROBES + 2i`) and an ability (`+ 2i + 1`) each.
const PROBES: u32 = 0x900;

/// A condition parameter.
#[derive(Clone, Copy)]
enum P {
    None,
    Own(u32),
    Vanilla(&'static str),
    Float(f32),
    Int(u32),
    /// An axis, as the game stores one (`'X'`).
    Axis(char),
    /// A variable name (`CIS2`).
    Var(&'static str),
}

/// Condition comparisons.
const EQ: u8 = 0;
const GE: u8 = 3;

/// What a probe's condition compares with.
#[derive(Clone, Copy)]
enum V {
    Value(f32),
    /// The global `ProbeValue`, which the scripts set.
    Probe,
}

/// A probe: its property suffix, the condition, and a reference it runs on
/// (else the probe's holder).
struct Probe {
    name: &'static str,
    func: &'static str,
    p1: P,
    p2: P,
    op: u8,
    value: V,
    on: Option<u32>,
}

const fn probe(name: &'static str, func: &'static str, p1: P, p2: P, op: u8, value: V) -> Probe {
    Probe {
        name,
        func,
        p1,
        p2,
        op,
        value,
        on: None,
    }
}

const ONE: V = V::Value(1.0);

const PROBE_LIST: &[Probe] = &[
    probe("Win32", "IsWin32", P::None, P::None, EQ, ONE),
    probe("Gore", "IsGoreDisabled", P::None, P::None, EQ, ONE),
    probe("FirstPerson", "IsPC1stPerson", P::None, P::None, EQ, ONE),
    probe(
        "XPNext",
        "GetXPForNextLevel",
        P::None,
        P::None,
        EQ,
        V::Probe,
    ),
    probe(
        "XPNextGE",
        "GetXPForNextLevel",
        P::None,
        P::None,
        GE,
        V::Probe,
    ),
    probe(
        "Controls00",
        "GetPlayerControlsDisabled",
        P::Int(0),
        P::Int(0),
        EQ,
        ONE,
    ),
    probe(
        "Controls10",
        "GetPlayerControlsDisabled",
        P::Int(1),
        P::Int(0),
        EQ,
        ONE,
    ),
    probe(
        "Controls01",
        "GetPlayerControlsDisabled",
        P::Int(0),
        P::Int(1),
        EQ,
        ONE,
    ),
    probe("CrimeGold", "GetCrimeGold", P::None, P::None, EQ, V::Probe),
    probe(
        "KwCount",
        "GetKeywordItemCount",
        P::Vanilla("WeapTypeSword"),
        P::None,
        EQ,
        V::Probe,
    ),
    probe(
        "AnimType",
        "GetWeaponAnimType",
        P::None,
        P::None,
        EQ,
        V::Probe,
    ),
    probe(
        "TwoHanded",
        "HasTwoHandedWeaponEquipped",
        P::None,
        P::None,
        EQ,
        ONE,
    ),
    probe("Torch", "IsActorUsingATorch", P::None, P::None, EQ, ONE),
    probe("TorchOut", "IsTorchOut", P::None, P::None, EQ, ONE),
    probe("ShieldOut", "IsShieldOut", P::None, P::None, EQ, ONE),
    probe(
        "ClothingGE",
        "GetClothingValue",
        P::None,
        P::None,
        GE,
        V::Probe,
    ),
    probe("Creature", "GetIsCreature", P::None, P::None, EQ, ONE),
    probe("ScaleGE", "GetScale", P::None, P::None, GE, V::Probe),
    probe("Disease", "GetDisease", P::None, P::None, EQ, ONE),
    probe("Unconscious", "GetUnconscious", P::None, P::None, EQ, ONE),
    probe(
        "Stamina50",
        "GetStaminaPercentage",
        P::None,
        P::None,
        GE,
        V::Value(50.0),
    ),
    probe(
        "Stamina03",
        "GetStaminaPercentage",
        P::None,
        P::None,
        GE,
        V::Value(0.3),
    ),
    probe(
        "Stamina05",
        "GetStaminaPercentage",
        P::None,
        P::None,
        GE,
        V::Value(0.5),
    ),
    probe("OverEnc", "IsOverEncumbered", P::None, P::None, EQ, ONE),
    probe("Protected", "IsProtected", P::None, P::None, EQ, ONE),
    probe("SameFaction", "SameFaction", P::Own(BETA), P::None, EQ, ONE),
    probe("SameRace", "SameRace", P::Own(GAMMA), P::None, EQ, ONE),
    probe(
        "ReactionRG",
        "GetFactionCombatReaction",
        P::Own(RED),
        P::Own(GREEN),
        EQ,
        V::Probe,
    ),
    probe(
        "ReactionGR",
        "GetFactionCombatReaction",
        P::Own(GREEN),
        P::Own(RED),
        EQ,
        V::Probe,
    ),
    probe(
        "ReactionTT",
        "GetFactionCombatReaction",
        P::Own(TEAL),
        P::Own(TEAL),
        EQ,
        V::Probe,
    ),
    probe(
        "FactionRelation",
        "GetFactionRelation",
        P::Own(BETA),
        P::None,
        EQ,
        V::Probe,
    ),
    probe(
        "RankDiff",
        "GetFactionRankDifference",
        P::Own(TEAL),
        P::Own(BETA),
        EQ,
        V::Probe,
    ),
    probe(
        "ShouldHelp",
        "GetShouldHelp",
        P::Own(BETA),
        P::None,
        EQ,
        ONE,
    ),
    probe(
        "InCellParam",
        "GetInCellParam",
        P::Own(CELL),
        P::Own(BETA),
        EQ,
        ONE,
    ),
    probe(
        "ScriptVar",
        "GetScriptVariable",
        P::Own(ALPHA),
        P::Var("Marker"),
        EQ,
        V::Value(7.0),
    ),
    probe(
        "ScriptVarMissing",
        "GetScriptVariable",
        P::Own(ALPHA),
        P::Var("VrmNoSuchVariable"),
        EQ,
        V::Value(0.0),
    ),
    probe(
        "Heading",
        "GetHeadingAngle",
        P::Own(BETA),
        P::None,
        GE,
        V::Probe,
    ),
    probe(
        "RelAngle",
        "GetRelativeAngle",
        P::Own(BETA),
        P::None,
        GE,
        V::Probe,
    ),
    probe(
        "Within300",
        "GetWithinDistance",
        P::Own(BETA),
        P::Float(300.0),
        EQ,
        ONE,
    ),
    probe(
        "Closer",
        "IsCloserToAThanB",
        P::Own(BETA),
        P::Own(GAMMA),
        EQ,
        ONE,
    ),
    probe("LOS", "GetLineOfSight", P::Own(BETA), P::None, EQ, ONE),
    probe(
        "StartX",
        "GetStartingPos",
        P::Axis('X'),
        P::None,
        EQ,
        V::Probe,
    ),
    probe("KillerOf", "IsKiller", P::Own(VICTIM), P::None, EQ, ONE),
    Probe {
        on: Some(VICTIM),
        ..probe("KillerRev", "IsKiller", P::Own(ALPHA), P::None, EQ, ONE)
    },
    probe(
        "KillerBase",
        "IsKillerObject",
        P::Own(KILLER_BASES),
        P::None,
        EQ,
        ONE,
    ),
    probe(
        "KillerRef",
        "IsKillerObject",
        P::Own(KILLER_REFS),
        P::None,
        EQ,
        ONE,
    ),
    Probe {
        on: Some(VICTIM),
        ..probe("Cause", "GetCauseofDeath", P::None, P::None, EQ, V::Probe)
    },
    Probe {
        on: Some(VICTIM),
        ..probe("TimeDead", "GetTimeDead", P::None, P::None, GE, V::Probe)
    },
    // Health is actor value 24.
    probe(
        "HealthHigh",
        "GetActorValuePercent",
        P::Int(24),
        P::None,
        GE,
        V::Value(0.9),
    ),
    probe("InCombat0", "IsInCombat", P::Int(0), P::None, EQ, ONE),
    probe("InCombat1", "IsInCombat", P::Int(1), P::None, EQ, ONE),
    probe("InCombat2", "IsInCombat", P::Int(2), P::None, EQ, ONE),
    // autotest23: GetRelativeAngle with its axis, IsKillerObject run on the
    // victim, IsFleeing.
    probe(
        "RelAngleZ",
        "GetRelativeAngle",
        P::Own(BETA),
        P::Axis('Z'),
        GE,
        V::Probe,
    ),
    Probe {
        on: Some(VICTIM),
        ..probe(
            "KillerObjBase",
            "IsKillerObject",
            P::Own(KILLER_ALPHA_BASES),
            P::None,
            EQ,
            ONE,
        )
    },
    Probe {
        on: Some(VICTIM),
        ..probe(
            "KillerObjRef",
            "IsKillerObject",
            P::Own(KILLER_ALPHA_REFS),
            P::None,
            EQ,
            ONE,
        )
    },
    probe("Fleeing", "IsFleeing", P::None, P::None, EQ, ONE),
    // Added for test-mod explosions: knocked down (or getting up).
    probe("Knocked", "GetKnockedStateEnum", P::None, P::None, GE, ONE),
    // Added for autotest28: a second victim's time dead.
    Probe {
        on: Some(GAMMA),
        ..probe(
            "TimeDeadGamma",
            "GetTimeDead",
            P::None,
            P::None,
            GE,
            V::Probe,
        )
    },
];

/// Vanilla forms the scripts name: property, type, editor id.
const VANILLA: &[(&str, &str, &str)] = &[
    // Added for test-mod explosions.
    ("ExplBallista", "Explosion", "TrapBallistaBoltExplosion01"),
    (
        "ExplThrall",
        "Explosion",
        "dunHighGateFlamingThrallFireBallExp01",
    ),
    ("ExplAlways", "Explosion", "fakeForceBallLite1024"),
    ("ExplByFormula", "Explosion", "fakeForceBall1024ByFormula"),
    ("XMarker", "Static", "XMarker"),
    ("IronSword", "Weapon", "IronSword"),
    ("SteelSword", "Weapon", "SteelSword"),
    ("IronGreatsword", "Weapon", "IronGreatsword"),
    ("IronCuirass", "Armor", "ArmorIronCuirass"),
    ("LeatherCuirass", "Armor", "ArmorLeatherCuirass"),
    ("IronShield", "Armor", "ArmorIronShield"),
    ("Torch", "Light", "Torch01"),
    ("Gold", "MiscObject", "Gold001"),
    ("IngotIron", "MiscObject", "IngotIron"),
    ("SweetRoll", "Potion", "FoodSweetroll"),
    ("PotionHealth", "Potion", "RestoreHealth01"),
    ("WeapTypeSword", "Keyword", "WeapTypeSword"),
    ("ArmorCuirassKw", "Keyword", "ArmorCuirass"),
    ("CitizenClass", "Class", "Citizen"),
    ("NordRace", "Race", "NordRace"),
    ("BossType", "LocationRefType", "Boss"),
    ("BleakFalls", "Location", "BleakFallsBarrowLocation"),
    ("WhiterunHold", "Location", "WhiterunHoldLocation"),
    ("WhiterunCity", "Location", "WhiterunLocation"),
    ("FlamesSpell", "Spell", "Flames"),
    ("Ataxia", "Spell", "DiseaseAtaxia"),
    ("UISound", "Sound", "UIMenuOK"),
    ("GameHour", "GlobalVariable", "GameHour"),
    ("WolfBase", "ActorBase", "EncWolf"),
    ("EmptyChest", "Container", "BarrelEmpty01"),
    ("Barrel", "Container", "BarrelEmpty01"),
    ("CalmSpell", "Spell", "Calm"),
    ("FurySpell", "Spell", "Fury"),
    ("FearSpell", "Spell", "Fear"),
    ("FlameCloakSpell", "Spell", "flameCloak"),
    ("EtherealSpell", "Spell", "VoiceBecomeEthereal1"),
    ("EtherealEffect", "MagicEffect", "VoiceMakeEthereal"),
    ("SlowTimeSpell", "Spell", "VoiceSlowTime1"),
    ("SlowTimeEffect", "MagicEffect", "VoiceSlowTimeEffect"),
    ("Bowl", "MiscObject", "BasicWoodenBowl01"),
    ("SoulGemPetty", "SoulGem", "SoulGemPetty"),
    ("SoulGemPettyFilled", "SoulGem", "SoulGemPettyFilled"),
    ("SoulGemGrand", "SoulGem", "SoulGemGrand"),
    ("SoulGemGrandFilled", "SoulGem", "SoulGemGrandFilled"),
    ("SoulGemBlack", "SoulGem", "SoulGemBlack"),
    ("SoulGemBlackFilled", "SoulGem", "SoulGemBlackFilled"),
    ("KhaylaBase", "ActorBase", "Khayla"),
    ("DerveninBase", "ActorBase", "Dervenin"),
    ("DeerBase", "ActorBase", "EncDeer"),
    ("ArnielSummonBase", "ActorBase", "MGArnielSummon"),
    ("HareBase", "ActorBase", "EncHare"),
    ("MudcrabBase", "ActorBase", "EncMudcrabMedium"),
    ("SkeletonBase", "ActorBase", "EncSkeleton01Melee1H"),
    ("AtronachBase", "ActorBase", "EncAtronachFlame"),
    ("SpiderBase", "ActorBase", "EncDwarvenSpider01"),
    ("VampireBase", "ActorBase", "EncVampire00BretonF"),
    ("Wheat", "Ingredient", "Wheat"),
    ("BoundSwordSpell", "Spell", "BoundSword"),
    ("BoundSword", "Weapon", "BoundWeaponSword"),
    ("DisarmSpell", "Spell", "VoiceDisarm1"),
    ("FireboltSpell", "Spell", "Firebolt"),
    ("VigilantBase", "ActorBase", "EncVigilantOfStendarr01NordF"),
    ("WarlockBase", "ActorBase", "EncWarlockFire03BretonM"),
    ("SparksStaff", "Weapon", "StaffSparks"),
    ("GerdurBase", "ActorBase", "Gerdur"),
    ("FrodnarBase", "ActorBase", "Frodnar"),
    ("HodBase", "ActorBase", "Hod"),
    ("AlvorBase", "ActorBase", "Alvor"),
    ("DortheBase", "ActorBase", "Dorthe"),
    ("ParentChildType", "AssociationType", "ParentChild"),
    ("SpouseType", "AssociationType", "Spouse"),
    ("ArmorHeavyKw", "Keyword", "ArmorHeavy"),
    ("ActorTypeNPC", "Keyword", "ActorTypeNPC"),
    ("MagicCloakKw", "Keyword", "MagicCloak"),
    ("InvisibilitySpell", "Spell", "Invisibility"),
    ("FireSword", "Weapon", "EnchIronSwordFire01"),
    ("Dagger", "Weapon", "IronDagger"),
    ("TimeScale", "GlobalVariable", "TimeScale"),
    ("WhiterunMarker", "ObjectReference", "WhiterunMapMarkerREF"),
    ("SolitudeMarker", "ObjectReference", "SolitudeMapmarkerRef"),
    ("SlowTime2Spell", "Spell", "VoiceSlowTime2"),
    ("SlowTime3Spell", "Spell", "VoiceSlowTime3"),
    ("FireboltStaff", "Weapon", "StaffFirebolt"),
    ("FollowerFaction", "Faction", "CurrentFollowerFaction"),
    ("CrimeWhiterun", "Faction", "CrimeFactionWhiterun"),
    ("CrimeRift", "Faction", "CrimeFactionRift"),
    (
        "GuardWhiterunBase",
        "ActorBase",
        "GuardWhiterunImperialExterior",
    ),
    ("GameDaysPassed", "GlobalVariable", "GameDaysPassed"),
    ("TrapAtaxia", "Spell", "TrapDiseaseAtaxia"),
    ("Sanguinare", "Spell", "DiseaseSanguinareVampiris"),
    // Added for autotest27.
    ("SkeeverBase", "ActorBase", "EncSkeever"),
    // Added for autotest28.
    ("BearBase", "ActorBase", "EncBear"),
    ("Rockjoint", "Spell", "DiseaseRockjoint"),
    ("BoneBreak", "Spell", "DiseaseBoneBreakFever"),
    // Added for autotest29.
    ("BoneBreakEffect", "MagicEffect", "DisDamageStamina"),
    // Added for autotest31.
    ("HuntingBow", "Weapon", "HuntingBow"),
    ("IronArrow", "Ammo", "IronArrow"),
];

/// The pens' markers, given to the script only with [`Batch::pens`].
const PEN_OWN: &[(&str, &str, u32)] = &[
    ("Pen0", "ObjectReference", PEN_MARKERS),
    ("Pen1", "ObjectReference", PEN_MARKERS + 1),
    ("Pen2", "ObjectReference", PEN_MARKERS + 2),
    ("Pen3", "ObjectReference", PEN_MARKERS + 3),
    ("Pen4", "ObjectReference", PEN_MARKERS + 4),
    ("Pen5", "ObjectReference", PEN_MARKERS + 5),
    ("Pen6", "ObjectReference", PEN_MARKERS + 6),
    ("Pen7", "ObjectReference", PEN_MARKERS + 7),
    ("Pen8", "ObjectReference", PEN_MARKERS + 8),
    ("PenBooth", "ObjectReference", PEN_BOOTH),
];

/// The list batteries' markers and booth ([`Pens::Five`], [`Pens::Cube`]):
/// the properties, and each battery's ids for them.
const LIST_PENS: &[(&str, &str)] = &[("PenList", "FormList"), ("PenListBooth", "ObjectReference")];
const PEN25_OWN: &[u32] = &[PEN25_LIST, PEN25_BOOTH];
const PEN3D_OWN: &[u32] = &[PEN3D_LIST, PEN3D_BOOTH];

/// The weathers whose transitions are timed, with their trans deltas: the
/// game's are 125 but for a few (DA02's 82, the Blue Palace fogs' 61).
fn weathers(lo: &LoadOrder) -> Result<Vec<(FormId, u8)>> {
    [
        "SkyrimClear",
        "SkyrimDA02Weather",
        "SolitudeBluePalaceFogNMARE",
    ]
    .iter()
    .map(|e| {
        let w = lo
            .find_editor_id(e)
            .with_context(|| format!("{e} not found"))?;
        let d = lo
            .get(w)
            .and_then(|r| r.get(b"DATA").and_then(|d| d.get(3).copied()))
            .context("a weather's delta")?;
        Ok((w, d))
    })
    .collect()
}

/// Map markers far from Riverwood, the first not yet on the map tried.
const REMOTE: &[&str] = &[
    "AlftandMapMarker",
    "LoreiusMapMarker",
    "SaarthalMapMarker",
    "EboncrestMapMarker",
    "MerryFairMapMarker",
    "AngasMillMapMarker",
];

/// Our forms the scripts name: property, type, object id.
const OWN: &[(&str, &str, u32)] = &[
    ("SideQuest", "Quest", SIDE_QUEST),
    ("AliasQuest", "Quest", ALIAS_QUEST),
    ("ProbeValue", "GlobalVariable", PROBE_VALUE),
    ("SkipTest", "GlobalVariable", SKIP_TEST),
    ("AosIsGuardBase", "ActorBase", AOS_IS_GUARD),
    ("RedFaction", "Faction", RED),
    ("GreenFaction", "Faction", GREEN),
    ("TealFaction", "Faction", TEAL),
    ("GroupedFaction", "Faction", GROUPED),
    ("CrimeFaction", "Faction", CRIME),
    ("TwoSwords", "FormList", TWO_SWORDS),
    ("LinkKeyword", "Keyword", LINK_KEYWORD),
    ("OutfitA", "Outfit", OUTFIT_A),
    ("OutfitB", "Outfit", OUTFIT_B),
    ("NakedBase", "ActorBase", NAKED),
    ("LoggedBase", "ActorBase", LOGGED),
    ("RedBase", "ActorBase", RED_NPC),
    ("GreenBase", "ActorBase", GREEN_NPC),
    ("OutfitBase", "ActorBase", OUTFIT_NPC),
    ("ProtectBase", "ActorBase", PROTECT_NPC),
    ("InvulnerableBase", "ActorBase", INVULNERABLE_NPC),
    ("DeadCountBase", "ActorBase", DEAD_COUNT_NPC),
    ("GuardClassBase", "ActorBase", GUARD_CLASS_NPC),
    ("GuardFactionBase", "ActorBase", GUARD_FACTION_NPC),
    ("UniqueBase", "ActorBase", UNIQUE_NPC),
    ("TplUniqueChild", "ActorBase", TPL_UNIQUE_CHILD),
    ("TplPlainUniqueChild", "ActorBase", TPL_PLAIN_UNIQUE_CHILD),
    ("LvlStatsChild", "ActorBase", LVL_STATS_CHILD),
    ("LvlTraitsChild", "ActorBase", LVL_TRAITS_CHILD),
    ("WhFireSpell", "Spell", FIRE_SPELL),
    ("CellCenter", "ObjectReference", CELL_CENTER),
    ("CellEntry", "ObjectReference", CELL_ENTRY),
    ("WhCenter", "ObjectReference", WH_CENTER),
    ("WhEntry", "ObjectReference", WH_ENTRY),
    ("Alpha", "Actor", ALPHA),
    ("Beta", "Actor", BETA),
    ("Gamma", "Actor", GAMMA),
    ("Victim", "Actor", VICTIM),
    ("DoorRef", "ObjectReference", DOOR_REF),
    ("WebRef", "ObjectReference", WEB_REF),
    ("WebRef2", "ObjectReference", WEB_REF2),
    ("ResetChest", "ObjectReference", RESET_CHEST_REF),
    ("DeleteMe", "ObjectReference", DELETE_ME),
    ("LinkA", "ObjectReference", LINK_A),
    ("LinkB", "ObjectReference", LINK_B),
    ("LinkC", "ObjectReference", LINK_C),
    ("LinkK", "ObjectReference", LINK_K),
    ("AbsorbMagickaSpell", "Spell", ABSORB_SPELL),
    ("HealthRing", "Armor", HEALTH_RING),
    ("LowBase", "ActorBase", LOW_NPC),
    ("Level8Base", "ActorBase", LEVEL8_NPC),
    ("PCMultDremora", "ActorBase", PC_MULT_DREMORA),
    ("FloatingBowl", "ObjectReference", FLOATING_BOWL),
    ("TealHelperBase", "ActorBase", TEAL_HELPER),
    ("RedFighterBase", "ActorBase", RED_FIGHTER),
    ("HelperBase", "ActorBase", HELPER),
    ("AverageBase", "ActorBase", AVERAGE),
    ("CowardBase", "ActorBase", COWARD),
    ("BruteBase", "ActorBase", BRUTE),
    ("GreenFighterBase", "ActorBase", GREEN_FIGHTER),
    ("MageBase", "ActorBase", MAGE),
    ("HealerBase", "ActorBase", HEALER),
    ("StaffBase", "ActorBase", STAFF_NPC),
    ("RememberBowl", "ObjectReference", REMEMBER_BOWL),
    ("CrimeGuardBase", "ActorBase", CRIME_GUARD),
    ("RemoteMarkers", "FormList", REMOTE_MARKERS),
    ("CreateQuest", "Quest", CREATE_QUEST),
    ("MatchQuests", "FormList", MATCH_QUESTS),
    ("LevelQuests", "FormList", LEVEL_QUESTS),
    ("MatchBase", "ActorBase", MATCH_NPC),
    ("MatchFar", "Actor", MATCH_FAR),
    ("MatchWh", "Actor", MATCH_WH),
    ("WarlockLogBase", "ActorBase", WARLOCK_LOG),
    ("VigilantLogBase", "ActorBase", VIGILANT_LOG),
    ("StaffWarlockBase", "ActorBase", STAFF_WARLOCK),
    ("UniquePlainBase", "ActorBase", UNIQUE_PLAIN),
    ("LowLoggedBase", "ActorBase", LOW_LOGGED),
    ("LowFighterBase", "ActorBase", LOW_FIGHTER),
    ("Level20FighterBase", "ActorBase", LEVEL20_FIGHTER),
    ("EssentialLoggedBase", "ActorBase", ESSENTIAL_LOGGED),
    ("Level8LoggedBase", "ActorBase", LEVEL8_LOGGED),
    ("LowFighterLoggedBase", "ActorBase", LOW_FIGHTER_LOGGED),
    ("VeryAggressiveBase", "ActorBase", VERY_AGGRESSIVE),
    ("FrenziedBase", "ActorBase", FRENZIED),
    ("HelperAlliesBase", "ActorBase", HELPER_ALLIES),
    ("AosGuardBase", "ActorBase", AOS_GUARD),
    ("GuardCopyBase", "ActorBase", GUARD_COPY),
    ("GuardCopyNoCrimeBase", "ActorBase", GUARD_COPY_NO_CRIME),
    ("GuardClassCrimeBase", "ActorBase", GUARD_CLASS_CRIME),
    ("GuardFactionCrimeBase", "ActorBase", GUARD_FACTION_CRIME),
    ("AosFaction", "Faction", AOS_CRIME),
    ("OurDisarm", "Spell", DISARM_SPELL),
    ("OurDisarmStrong", "Spell", DISARM_STRONG_SPELL),
    ("FailingFireSpell", "Spell", FAILING_FIRE_SPELL),
    ("OurCalm", "Spell", CALM_SPELL),
    ("OurFear", "Spell", FEAR_SPELL),
    ("OurFury", "Spell", FURY_SPELL),
    ("Level15FighterBase", "ActorBase", LEVEL15_FIGHTER),
    ("HoldGuardBase", "ActorBase", HOLD_GUARD),
    ("ArcherBladeBase", "ActorBase", ARCHER_BLADE),
    ("ArcherOnlyBase", "ActorBase", ARCHER_ONLY),
    ("PotionFighterBase", "ActorBase", POTION_FIGHTER),
    ("SwingTimidBase", "ActorBase", SWING_TIMID),
    ("SwingKeenBase", "ActorBase", SWING_KEEN),
    ("SwingOff0Base", "ActorBase", SWING_OFF0),
    ("SwingOff50Base", "ActorBase", SWING_OFF50),
    ("SwingOff75Base", "ActorBase", SWING_OFF75),
    ("HealerLowBase", "ActorBase", HEALER_LOW),
    ("OurStagger", "Spell", STAGGER_SPELL),
    // Added for autotest34.
    ("HealerMagicBase", "ActorBase", HEALER_MAGIC),
    ("OurStaggerStrong", "Spell", STAGGER_STRONG_SPELL),
    // Added for autotest35.
    ("RedFighterLoggedBase", "ActorBase", RED_FIGHTER_LOGGED),
];

/// The tests, in running order: every `String Function TestName()` of the
/// sources.
fn tests(batch: &Batch) -> Vec<String> {
    let mut out = Vec::new();
    for (_, src) in batch.sources {
        for line in src.lines() {
            let l = line.trim();
            if let Some(rest) = l.strip_prefix("String Function Test")
                && let Some(name) = rest.strip_suffix("()")
            {
                out.push(name.to_owned());
            }
        }
    }
    out
}

/// The main script's header: properties, variables and the runner.
fn header(batch: &Batch) -> String {
    let name = batch.name;
    let mut s = format!("Scriptname {SCRIPT} extends Quest\n");
    s += "Actor Property Player Auto\n";
    for (name, ty, _) in VANILLA {
        s += &format!("{ty} Property {name} Auto\n");
    }
    for (name, ty, _) in OWN.iter().chain(PEN_OWN) {
        s += &format!("{ty} Property {name} Auto\n");
    }
    for (name, ty) in LIST_PENS {
        s += &format!("{ty} Property {name} Auto\n");
    }
    for p in PROBE_LIST {
        s += &format!("Spell Property PS_{} Auto\n", p.name);
        s += &format!("MagicEffect Property PE_{} Auto\n", p.name);
    }
    for name in ["DeltaA", "DeltaB", "DeltaC"] {
        s += &format!("Float Property {name} Auto\n");
    }
    for name in ["WeatherA", "WeatherB", "WeatherC"] {
        s += &format!("Weather Property {name} Auto\n");
    }
    s += "Bool Ran = false\n";
    s += "ObjectReference StartMarker\nWeather CellWeather\nInt CellSkyMode\n";
    let tests = tests(batch);
    for t in &tests {
        s += &format!("String Result{t}\n");
    }
    s += "\nEvent OnInit()\n    RegisterForSingleUpdate(10.0)\nEndEvent\n\n";
    s += "Event OnUpdate()\n    If Ran\n        return\n    EndIf\n    Ran = true\n";
    s += &format!(
        "    Debug.Notification(\"vibe_rm {name} running: {} tests. Leave the game be.\")\n",
        tests.len()
    );
    s += "    StartMarker = Player.PlaceAtMe(XMarker, 1, true, false)\n";
    s += "    GoCell()\n    Float t = 0.0\n";
    s += "    CellWeather = Weather.GetCurrentWeather()\n    CellSkyMode = Weather.GetSkyMode()\n";
    let count = tests.len();
    for (i, t) in tests.iter().enumerate() {
        let n = i + 1;
        if batch.checkpoints {
            s += &format!("    Debug.Notification(\"vibe_rm {name} {n}/{count}: {t}\")\n");
            s += &format!("    If SkipTest.GetValue() as Int == {n}\n");
            s += &format!("        Result{t} = \"skipped by SkipTest\\n\"\n    Else\n");
        }
        s += &format!("    t = Now()\n    Result{t} = Test{t}()\n");
        s += &format!("    Result{t} += \"(took \" + Num(Now() - t) + \" s)\"\n");
        if batch.checkpoints {
            s += "    EndIf\n";
        }
        s += &format!("    Debug.Trace(\"vibe_rm {name} {t}: \" + Result{t})\n");
        if batch.checkpoints || i % 20 == 19 {
            s += "    Game.RequestSave()\n    Utility.Wait(3.0)\n";
        }
    }
    s += "    Game.EnablePlayerControls(true, true, true, true, true, true, true, true, 0)\n";
    s += "    Game.RequestSave()\n    Utility.Wait(3.0)\n";
    s += &format!(
        "    Debug.MessageBox(\"vibe_rm {name} done: read the reports with vrm-tool test-results.\")\n"
    );
    s += "EndEvent\n";
    s
}

/// The main script's source: header, then the test files.
fn main_source(batch: &Batch) -> String {
    let mut s = header(batch);
    for (_, src) in batch.sources {
        s += "\n";
        s += src;
    }
    s
}

fn scripts(batch: &Batch) -> Result<Vec<(String, Vec<u8>)>> {
    let main = main_source(batch);
    let mut sources: Vec<&str> = vec![&main];
    sources.extend(LOGGERS.iter().copied());
    script::compile(&sources)
}

fn func_index(name: &str) -> u16 {
    ctda_functions::FUNCTIONS
        .iter()
        .find(|f| f.1.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| panic!("no condition function {name}"))
        .0
}

/// A plain condition on the subject: `func(p1, p2) <op> value`.
fn ctda(func: u16, p1: u32, p2: u32, op: u8, value: f32) -> [u8; 32] {
    bytes(&[
        &[op << 5, 0, 0, 0],
        &value.to_le_bytes(),
        &func.to_le_bytes(),
        &[0, 0],
        &p1.to_le_bytes(),
        &p2.to_le_bytes(),
        &0u32.to_le_bytes(),
        &0u32.to_le_bytes(),
        &u32::MAX.to_le_bytes(),
    ])
}

/// The game's event node for Story Manager event `code`, and its last
/// child, after which a node of ours goes.
fn event_root(lo: &LoadOrder, code: &str) -> Option<(FormId, FormId)> {
    let code: [u8; 4] = code.as_bytes().try_into().ok()?;
    let mut root = None;
    let mut nodes: Vec<esp::story::Node> = Vec::new();
    for tag in [b"SMEN", b"SMBN", b"SMQN"] {
        for &id in lo.ids_of_type(tag) {
            let Some(rec) = lo.get(id) else { continue };
            let Some(node) = esp::story::parse(&rec, id) else {
                continue;
            };
            if node.event() == Some(code) && id.0 >> 24 == 0 && tag == b"SMEN" {
                root = Some(id);
            }
            nodes.push(node);
        }
    }
    let root = root?;
    let kids: Vec<&esp::story::Node> = nodes.iter().filter(|n| n.parent == root).collect();
    let last = kids
        .iter()
        .find(|k| !kids.iter().any(|o| o.previous == k.id))
        .map_or(FormId::NULL, |k| k.id);
    Some((root, last))
}

struct Vanilla<'a> {
    lo: &'a LoadOrder,
}

impl Vanilla<'_> {
    fn id(&self, edid: &str) -> Result<FormId> {
        // References aren't indexed by editor id: those are looked for.
        let id = self
            .lo
            .find_editor_id(edid)
            .or_else(|| {
                self.lo.ids_of_type(b"REFR").iter().copied().find(|&r| {
                    self.lo
                        .get(r)
                        .and_then(|rec| rec.editor_id().map(|e| e.eq_ignore_ascii_case(edid)))
                        .unwrap_or(false)
                })
            })
            .with_context(|| format!("{edid} not found"))?;
        anyhow::ensure!(id.0 >> 24 == 0, "{edid} ({id}) isn't from Skyrim.esm");
        Ok(id)
    }
}

/// A probe's condition: `CTDA`, and `CIS2` for a variable name.
fn probe_condition(p: &Probe, v: &Vanilla) -> Result<Vec<([u8; 4], Vec<u8>)>> {
    let param = |p: P| -> Result<u32> {
        Ok(match p {
            P::None | P::Var(_) => 0,
            P::Own(o) => own(o).0,
            P::Vanilla(e) => v.id(e)?.0,
            P::Float(f) => f.to_bits(),
            P::Int(i) => i,
            P::Axis(c) => c as u32,
        })
    };
    let (flags, value) = match p.value {
        V::Value(f) => (0u8, f.to_bits()),
        // Flag 0x4: the value is a global's.
        V::Probe => (0x4, own(PROBE_VALUE).0),
    };
    let (run_on, reference) = match p.on {
        None => (0u32, 0u32),
        Some(r) => (2, own(r).0),
    };
    let ctda: [u8; 32] = bytes(&[
        &[p.op << 5 | flags, 0, 0, 0],
        &value.to_le_bytes(),
        &func_index(p.func).to_le_bytes(),
        &[0, 0],
        &param(p.p1)?.to_le_bytes(),
        &param(p.p2)?.to_le_bytes(),
        &run_on.to_le_bytes(),
        &reference.to_le_bytes(),
        &u32::MAX.to_le_bytes(),
    ]);
    let mut out = vec![(*b"CTDA", ctda.to_vec())];
    if let P::Var(name) = p.p2 {
        let mut s = name.as_bytes().to_vec();
        s.push(0);
        out.push((*b"CIS2", s));
    }
    Ok(out)
}

/// An NPC record of ours.
struct Npc {
    object_id: u32,
    edid: &'static str,
    /// `ACBS` flags (0x20 unique, 0x80 PC level mult, 0x2 essential, 0x800
    /// protected, 0x80000000 invulnerable).
    flags: u32,
    level: u16,
    /// Template and its flags (0x1 traits, 0x2 stats, 0x4 factions).
    template: Option<(FormId, u16)>,
    race: FormId,
    class: FormId,
    factions: Vec<(FormId, i8)>,
    /// Aggression, confidence, assistance.
    temper: (u8, u8, u8),
    script: Option<&'static str>,
    outfit: Option<FormId>,
    /// Inventory (`CNTO`): item, count.
    items: Vec<(FormId, u32)>,
    spells: Vec<FormId>,
    combat_style: Option<FormId>,
    crime_faction: Option<FormId>,
}

impl Npc {
    fn record(self) -> RecordBuilder {
        let (tpl, tpl_flags) = self.template.unwrap_or((FormId(0), 0));
        let acbs: [u8; 24] = bytes(&[
            &self.flags.to_le_bytes(),
            &0i16.to_le_bytes(),
            &0i16.to_le_bytes(),
            &self.level.to_le_bytes(),
            &1u16.to_le_bytes(),
            &0u16.to_le_bytes(),
            &100u16.to_le_bytes(),
            &35i16.to_le_bytes(),
            &tpl_flags.to_le_bytes(),
            &0i16.to_le_bytes(),
            &0u16.to_le_bytes(),
        ]);
        let mut aidt = [0u8; 20];
        aidt[..6].copy_from_slice(&[self.temper.0, self.temper.1, 50, 3, 0, self.temper.2]);
        let dnam: [u8; 52] = bytes(&[
            &[15; 18],
            &[0; 18],
            &50u16.to_le_bytes(),
            &50u16.to_le_bytes(),
            &50u16.to_le_bytes(),
            &[0; 10],
        ]);
        let bounds: Vec<u8> = [-41i16, -25, 0, 41, 72, 86]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let mut rec = RecordBuilder::new(b"NPC_", own(self.object_id)).zstring(b"EDID", self.edid);
        if let Some(name) = self.script {
            rec = rec.field(
                b"VMAD",
                &vmad(&[AttachedScript {
                    name: name.into(),
                    properties: Vec::new(),
                }]),
            );
        }
        rec = rec.field(b"OBND", &bounds).field(b"ACBS", &acbs);
        for &(faction, rank) in &self.factions {
            let snam: [u8; 8] = bytes(&[&faction.0.to_le_bytes(), &[rank as u8, 0, 0, 0]]);
            rec = rec.field(b"SNAM", &snam);
        }
        if self.template.is_some() {
            rec = rec.form(b"TPLT", tpl);
        }
        rec = rec.form(b"RNAM", self.race);
        // The spell list is counted, like inventory, and follows the race.
        if !self.spells.is_empty() {
            rec = rec.u32(b"SPCT", self.spells.len() as u32);
            for sp in &self.spells {
                rec = rec.form(b"SPLO", *sp);
            }
        }
        if !self.items.is_empty() {
            rec = rec.u32(b"COCT", self.items.len() as u32);
            for (item, count) in &self.items {
                let cnto: [u8; 8] = bytes(&[&item.0.to_le_bytes(), &count.to_le_bytes()]);
                rec = rec.field(b"CNTO", &cnto);
            }
        }
        rec = rec
            .field(b"AIDT", &aidt)
            .form(b"CNAM", self.class)
            .zstring(b"FULL", "vibe_rm Test NPC")
            .field(b"DATA", &[])
            .field(b"DNAM", &dnam);
        if let Some(style) = self.combat_style {
            rec = rec.form(b"ZNAM", style);
        }
        rec = rec
            .field(b"NAM5", &[0xFF, 0])
            .f32(b"NAM6", 1.0)
            .f32(b"NAM7", 50.0)
            .u32(b"NAM8", 1);
        if let Some(o) = self.outfit {
            rec = rec.form(b"DOFT", o);
        }
        if let Some(cf) = self.crime_faction {
            rec = rec.form(b"CRIF", cf);
        }
        rec
    }
}

/// A copy of a vanilla NPC with our actor logger, its script no longer
/// taken from its template (`ACBS` template flag 0x200); without its spells
/// (its own and the template's, flag 0x8) if `no_spells`.
fn logged_copy(
    lo: &LoadOrder,
    from: &str,
    object_id: u32,
    edid: &str,
    no_spells: bool,
) -> Result<RecordBuilder> {
    records::copy(
        lo,
        from,
        object_id,
        edid,
        Some(attached("VrmAt21ActorLog")),
        |tag, d| match tag {
            b"ACBS" if d.len() >= 20 => {
                let mut flags = u16::from_le_bytes([d[18], d[19]]) & !0x200;
                if no_spells {
                    flags &= !0x8;
                }
                d[18..20].copy_from_slice(&flags.to_le_bytes());
            }
            b"SPLO" | b"SPCT" if no_spells => d.clear(),
            _ => {}
        },
    )
}

/// A dueling combat style with the given Offensive Mult, Defensive Mult
/// 0.5 and every other field at the default UESP's *Mod File Format/CSTY*
/// gives (https://en.uesp.net/w/index.php?oldid=3089071).
fn combat_style(object_id: u32, edid: &str, offensive: f32) -> RecordBuilder {
    let floats = |v: &[f32]| -> Vec<u8> { v.iter().flat_map(|f| f.to_le_bytes()).collect() };
    RecordBuilder::new(b"CSTY", own(object_id))
        .zstring(b"EDID", edid)
        .field(
            b"CSGD",
            &floats(&[offensive, 0.5, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.2]),
        )
        .field(b"CSME", &floats(&[1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.1]))
        .field(b"CSCR", &floats(&[0.2, 0.2, 0.2, 0.2]))
        .field(b"CSLR", &floats(&[0.2]))
        .field(b"CSFL", &floats(&[0.5, 1.0, 0.5, 0.5, 0.5, 0.5, 0.5, 0.75]))
        .u32(b"DATA", 1)
}

fn form_list(object_id: u32, edid: &str, forms: &[FormId]) -> RecordBuilder {
    let mut rec = RecordBuilder::new(b"FLST", own(object_id)).zstring(b"EDID", edid);
    for f in forms {
        rec = rec.form(b"LNAM", *f);
    }
    rec
}

fn outfit(object_id: u32, edid: &str, items: &[FormId]) -> RecordBuilder {
    let inam: Vec<u8> = items.iter().flat_map(|f| f.0.to_le_bytes()).collect();
    RecordBuilder::new(b"OTFT", own(object_id))
        .zstring(b"EDID", edid)
        .field(b"INAM", &inam)
}

/// A faction: `DATA` flags (0x40 tracks crime), reactions (faction,
/// reaction: 1 enemy, 2 ally, 3 friend), a crime group list and whether its
/// guards attack on sight (`CRVA`'s second byte; Arrest, the first, is
/// always set).
fn faction(
    object_id: u32,
    edid: &str,
    flags: u32,
    reactions: &[(u32, u32)],
    group: Option<u32>,
    attack_on_sight: bool,
) -> RecordBuilder {
    let mut rec = RecordBuilder::new(b"FACT", own(object_id))
        .zstring(b"EDID", edid)
        .zstring(b"FULL", edid);
    for &(other, reaction) in reactions {
        let xnam: [u8; 12] = bytes(&[
            &own(other).0.to_le_bytes(),
            &0i32.to_le_bytes(),
            &reaction.to_le_bytes(),
        ]);
        rec = rec.field(b"XNAM", &xnam);
    }
    rec = rec.u32(b"DATA", flags);
    if let Some(g) = group {
        rec = rec.form(b"CRGR", own(g));
    }
    let crva: [u8; 20] = bytes(&[
        &[1, attack_on_sight as u8],
        &1000u16.to_le_bytes(),
        &40u16.to_le_bytes(),
        &5u16.to_le_bytes(),
        &25u16.to_le_bytes(),
        &0u16.to_le_bytes(),
        &0.5f32.to_le_bytes(),
        &100u16.to_le_bytes(),
        &1000u16.to_le_bytes(),
    ]);
    rec.field(b"CRVA", &crva)
}

fn attached(name: &str) -> AttachedScript {
    AttachedScript {
        name: name.into(),
        properties: Vec::new(),
    }
}

/// A persistent reference of `base` in our cell.
fn reference(object_id: u32, base: FormId, pos: [f32; 3], rot_z: f32) -> RecordBuilder {
    let tag = if base.0 >> 24 == 1
        && (matches!(base.0 & 0xFFF, NAKED..=PC_MULT_DREMORA)
            || matches!(base.0 & 0xFFF, CRIME_GUARD | MATCH_NPC))
    {
        b"ACHR"
    } else {
        b"REFR"
    };
    RecordBuilder::new(tag, own(object_id))
        .flags(record_flags::PERSISTENT)
        .form(b"NAME", base)
        .field(b"DATA", &placement(pos, rot_z))
}

/// `XLKR`: a linked reference, under `keyword` (none: 0).
fn linked(rec: RecordBuilder, keyword: FormId, to: FormId) -> RecordBuilder {
    let xlkr: [u8; 8] = bytes(&[&keyword.0.to_le_bytes(), &to.0.to_le_bytes()]);
    rec.field(b"XLKR", &xlkr)
}

pub fn build(lo: &LoadOrder) -> Result<TestMod> {
    build_batch(lo, &AUTOTEST21)
}

/// `name` with this batch's prefix for `VrmAt21`.
fn renamed(name: &str, batch: &Batch) -> String {
    name.replace(AUTOTEST21.prefix, batch.prefix)
}

/// Every `from` in `bytes` replaced by `to`, of the same length.
fn replace_bytes(bytes: &mut [u8], from: &[u8], to: &[u8]) {
    assert_eq!(from.len(), to.len());
    let mut i = 0;
    while i + from.len() <= bytes.len() {
        if &bytes[i..i + from.len()] == from {
            bytes[i..i + from.len()].copy_from_slice(to);
            i += from.len();
        } else {
            i += 1;
        }
    }
}

/// A batch's plugin and scripts.
pub(super) fn build_batch(lo: &LoadOrder, batch: &Batch) -> Result<TestMod> {
    anyhow::ensure!(batch.prefix.len() == AUTOTEST21.prefix.len());
    let mut m = build_records(lo, batch)?;
    if batch.prefix != AUTOTEST21.prefix {
        let (from, to) = (AUTOTEST21.prefix.as_bytes(), batch.prefix.as_bytes());
        replace_bytes(&mut m.plugin, from, to);
        for (name, bytes) in &mut m.scripts {
            *name = renamed(name, batch);
            replace_bytes(bytes, from, to);
        }
    }
    Ok(m)
}

fn build_records(lo: &LoadOrder, batch: &Batch) -> Result<TestMod> {
    let v = Vanilla { lo };
    let object = PropertyValue::Object;

    // The main script's properties.
    let mut properties = vec![("Player".to_owned(), object(PLAYER_REF))];
    for (name, _, edid) in VANILLA {
        properties.push((name.to_string(), object(v.id(edid)?)));
    }
    for (name, _, id) in OWN {
        properties.push((name.to_string(), object(own(*id))));
    }
    let listed = match batch.pens {
        Pens::None => &[][..],
        Pens::Three => {
            for (name, _, id) in PEN_OWN {
                properties.push((name.to_string(), object(own(*id))));
            }
            &[][..]
        }
        Pens::Five => PEN25_OWN,
        Pens::Cube => PEN3D_OWN,
    };
    for ((name, _), id) in LIST_PENS.iter().zip(listed) {
        properties.push((name.to_string(), object(own(*id))));
    }
    for (k, (w, delta)) in weathers(lo)?.into_iter().enumerate() {
        let letter = ["A", "B", "C"][k];
        properties.push((format!("Weather{letter}"), object(w)));
        properties.push((format!("Delta{letter}"), PropertyValue::Float(delta as f32)));
    }
    for (i, p) in PROBE_LIST.iter().enumerate() {
        let i = i as u32;
        properties.push((format!("PS_{}", p.name), object(own(PROBES + 2 * i + 1))));
        properties.push((format!("PE_{}", p.name), object(own(PROBES + 2 * i))));
    }

    let quests = vec![
        records::Quest {
            object_id: QUEST,
            edid: "VrmAt21Quest",
            flags: 0x11,
            priority: 0,
            kind: 0,
            script: Some(AttachedScript {
                name: SCRIPT.into(),
                properties,
            }),
            stages: &[],
            aliases: Vec::new(),
        }
        .record(),
        records::Quest {
            object_id: SIDE_QUEST,
            edid: "VrmAt21SideQuest",
            flags: 0,
            priority: 0,
            kind: 0,
            script: None,
            stages: &[10],
            aliases: Vec::new(),
        }
        .record(),
        records::Quest {
            object_id: ALIAS_QUEST,
            edid: "VrmAt21AliasQuest",
            flags: 0,
            priority: 0,
            kind: 0,
            script: None,
            stages: &[],
            aliases: vec![records::Alias {
                id: 0,
                name: "Guarded",
                // Optional, essential (0x40).
                flags: records::alias_flags::OPTIONAL | 0x40,
                fill: records::Fill::Empty,
                packages: Vec::new(),
            }],
        }
        .record(),
    ];

    let mut quests = quests;
    // The anchor was our cell's marker in autotest21's run, and the aliases
    // weren't optional: nothing was created. autotest4's created aliases,
    // which worked, were optional and made at the player.
    let anchor = || records::Alias {
        id: 0,
        name: "Anchor",
        flags: records::alias_flags::OPTIONAL,
        fill: records::Fill::Forced(PLAYER_REF),
        packages: Vec::new(),
    };
    let create = |object: FormId, level: u32, id: u32, name: &'static str| records::Alias {
        id,
        name,
        flags: records::alias_flags::OPTIONAL,
        fill: records::Fill::Create {
            object,
            at: 0,
            level,
        },
        packages: Vec::new(),
    };
    let quest = |object_id, edid, aliases| {
        records::Quest {
            object_id,
            edid,
            flags: 0,
            priority: 0,
            kind: 0,
            script: None,
            stages: &[],
            aliases,
        }
        .record()
    };
    quests.push(quest(
        CREATE_QUEST,
        "VrmAt21CreateQuest",
        vec![
            anchor(),
            create(own(NAKED), 4, 1, "Made"),
            create(v.id("IronSword")?, 4, 2, "Item"),
        ],
    ));
    let is_match = ctda(func_index("GetIsID"), own(MATCH_NPC).0, 0, EQ, 1.0);
    for (i, (edid, flags)) in [
        ("VrmAt21MatchQuest", 0),
        (
            "VrmAt21MatchLoadedQuest",
            records::alias_flags::IN_LOADED_AREA,
        ),
        (
            "VrmAt21MatchClosestQuest",
            records::alias_flags::IN_LOADED_AREA | records::alias_flags::CLOSEST,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        quests.push(quest(
            MATCH_QUEST + i as u32,
            edid,
            vec![records::Alias {
                id: 0,
                name: "Match",
                flags: flags | records::alias_flags::OPTIONAL,
                fill: records::Fill::Matching(vec![is_match]),
                packages: Vec::new(),
            }],
        ));
    }
    let bandit = v.id("LCharBanditMelee1H")?;
    for (i, (edid, level)) in [("VrmAt21LevelEasyQuest", 0), ("VrmAt21LevelHardQuest", 3)]
        .into_iter()
        .enumerate()
    {
        quests.push(quest(
            LEVEL_QUEST + i as u32,
            edid,
            vec![anchor(), create(bandit, level, 1, "Made")],
        ));
    }
    // Story quests: each the handler script, its main quest the runner's.
    let mut story_nodes = Vec::new();
    for (i, code) in STORY_EVENTS.iter().enumerate() {
        let i = i as u32;
        let edid = format!("VrmAt21Story{code}");
        quests.push(
            records::Quest {
                object_id: STORY + 2 * i,
                edid: &edid,
                flags: 0,
                priority: 0,
                kind: 0,
                script: Some(AttachedScript {
                    name: "VrmAt21StoryLog".into(),
                    properties: vec![("Main".to_owned(), PropertyValue::Object(own(QUEST)))],
                }),
                stages: &[],
                aliases: Vec::new(),
            }
            .record(),
        );
        match event_root(lo, code) {
            Some((root, last)) => story_nodes.push(records::story_node(
                STORY + 2 * i + 1,
                &format!("VrmAt21StoryNode{code}"),
                root,
                last,
                &[],
                0,
                Some(&[(own(STORY + 2 * i), 0, 0.0)]),
            )),
            None => eprintln!("autotest21: no {code} event node; its events go unheard"),
        }
    }

    let factions = vec![
        faction(RED, "VrmAt21Red", 0, &[(GREEN, 1)], None, false),
        faction(GREEN, "VrmAt21Green", 0, &[], None, false),
        faction(TEAL, "VrmAt21Teal", 0, &[], None, false),
        faction(
            GROUPED,
            "VrmAt21Grouped",
            0x40,
            &[],
            Some(CRIME_GROUP),
            false,
        ),
        faction(CRIME, "VrmAt21Crime", 0x40, &[], None, false),
        faction(AOS_CRIME, "VrmAt21AosCrime", 0x40, &[], None, true),
    ];

    let iron = v.id("ArmorIronCuirass")?;
    let leather = v.id("ArmorLeatherCuirass")?;
    let mut lists = vec![
        form_list(
            TWO_SWORDS,
            "VrmAt21TwoSwords",
            &[v.id("IronSword")?, v.id("SteelSword")?],
        ),
        form_list(CRIME_GROUP, "VrmAt21CrimeGroup", &[own(RED)]),
        form_list(KILLER_BASES, "VrmAt21KillerBases", &[own(VICTIM_NPC)]),
        form_list(KILLER_REFS, "VrmAt21KillerRefs", &[own(VICTIM)]),
        form_list(
            KILLER_ALPHA_BASES,
            "VrmAt21KillerAlphaBases",
            &[own(ALPHA_NPC)],
        ),
        form_list(KILLER_ALPHA_REFS, "VrmAt21KillerAlphaRefs", &[own(ALPHA)]),
        form_list(
            MATCH_QUESTS,
            "VrmAt21MatchQuests",
            &[own(MATCH_QUEST), own(MATCH_QUEST + 1), own(MATCH_QUEST + 2)],
        ),
        form_list(
            LEVEL_QUESTS,
            "VrmAt21LevelQuests",
            &[own(LEVEL_QUEST), own(LEVEL_QUEST + 1)],
        ),
        form_list(
            REMOTE_MARKERS,
            "VrmAt21RemoteMarkers",
            &REMOTE.iter().map(|e| v.id(e)).collect::<Result<Vec<_>>>()?,
        ),
    ];
    let listed = match batch.pens {
        Pens::Five => Some((&PEN25_IDS, PEN25_LIST, "VrmAt21Pens25")),
        Pens::Cube => Some((&PEN3D_IDS, PEN3D_LIST, "VrmAt21Pens3D")),
        _ => None,
    };
    if let Some((ids, list, edid)) = listed {
        let markers: Vec<FormId> = (0..ids.pens() as u32)
            .map(|k| own(ids.markers + k))
            .collect();
        lists.push(form_list(list, edid, &markers));
    }
    let keywords = vec![records::keyword(LINK_KEYWORD, "VrmAt21LinkKeyword")];
    let outfits = vec![
        outfit(OUTFIT_A, "VrmAt21OutfitA", &[iron]),
        outfit(OUTFIT_B, "VrmAt21OutfitB", &[leather]),
    ];

    // NPCs: a commoner's looks (traits template), naked, unaggressive.
    let commoner = v.id("WEMerchantMiscMaleCommoner")?;
    let commoner_race = lo
        .get(commoner)
        .and_then(|r| {
            r.get(b"RNAM")
                .map(|d| FormId(u32::from_le_bytes(d[..4].try_into().unwrap())))
        })
        .context("the commoner's race")?;
    let citizen = v.id("Citizen")?;
    let npc = |object_id, edid| Npc {
        object_id,
        edid,
        flags: 0,
        level: 10,
        template: Some((commoner, 0x1)),
        race: commoner_race,
        class: citizen,
        factions: Vec::new(),
        temper: (0, 3, 0),
        script: None,
        outfit: None,
        items: Vec::new(),
        spells: Vec::new(),
        combat_style: None,
        crime_faction: None,
    };
    let teal = own(TEAL);
    let sword = v.id("IronSword")?;
    let npcs: Vec<RecordBuilder> = vec![
        npc(NAKED, "VrmAt21Naked").record(),
        Npc {
            script: Some("VrmAt21ActorLog"),
            ..npc(LOGGED, "VrmAt21Logged")
        }
        .record(),
        Npc {
            factions: vec![(own(RED), 0)],
            ..npc(RED_NPC, "VrmAt21RedNpc")
        }
        .record(),
        Npc {
            factions: vec![(own(GREEN), 0)],
            ..npc(GREEN_NPC, "VrmAt21GreenNpc")
        }
        .record(),
        Npc {
            outfit: Some(own(OUTFIT_A)),
            ..npc(OUTFIT_NPC, "VrmAt21OutfitNpc")
        }
        .record(),
        npc(PROTECT_NPC, "VrmAt21ProtectNpc").record(),
        Npc {
            flags: 0x8000_0000,
            ..npc(INVULNERABLE_NPC, "VrmAt21InvulnerableNpc")
        }
        .record(),
        npc(DEAD_COUNT_NPC, "VrmAt21DeadCountNpc").record(),
        Npc {
            class: v.id("GuardImperial")?,
            ..npc(GUARD_CLASS_NPC, "VrmAt21GuardClassNpc")
        }
        .record(),
        Npc {
            factions: vec![(v.id("IsGuardFaction")?, 0)],
            ..npc(GUARD_FACTION_NPC, "VrmAt21GuardFactionNpc")
        }
        .record(),
        Npc {
            flags: 0x20,
            ..npc(UNIQUE_NPC, "VrmAt21UniqueNpc")
        }
        .record(),
        Npc {
            template: Some((v.id("Gerdur")?, 0x1)),
            ..npc(TPL_UNIQUE_CHILD, "VrmAt21TplUniqueChild")
        }
        .record(),
        Npc {
            flags: 0x20,
            template: Some((own(NAKED), 0x1)),
            ..npc(TPL_PLAIN_UNIQUE_CHILD, "VrmAt21TplPlainUniqueChild")
        }
        .record(),
        Npc {
            template: Some((v.id("LCharBanditMelee1H")?, 0x2)),
            ..npc(LVL_STATS_CHILD, "VrmAt21LvlStatsChild")
        }
        .record(),
        Npc {
            template: Some((v.id("LCharBanditMelee1H")?, 0x1)),
            race: v.id("NordRace")?,
            ..npc(LVL_TRAITS_CHILD, "VrmAt21LvlTraitsChild")
        }
        .record(),
        Npc {
            script: Some("VrmAt21ActorLog"),
            factions: vec![(teal, 0)],
            ..npc(ALPHA_NPC, "VrmAt21AlphaNpc")
        }
        .record(),
        Npc {
            factions: vec![(teal, -1)],
            ..npc(BETA_NPC, "VrmAt21BetaNpc")
        }
        .record(),
        Npc {
            template: Some((v.id("EncBandit01Melee1HOrcM")?, 0x1)),
            ..npc(GAMMA_NPC, "VrmAt21GammaNpc")
        }
        .record(),
        npc(VICTIM_NPC, "VrmAt21VictimNpc").record(),
        Npc {
            level: 1,
            ..npc(LOW_NPC, "VrmAt21LowNpc")
        }
        .record(),
        Npc {
            level: 8,
            ..npc(LEVEL8_NPC, "VrmAt21Level8Npc")
        }
        .record(),
        Npc {
            factions: vec![(teal, 0)],
            temper: (1, 3, 1),
            items: vec![(sword, 1)],
            ..npc(TEAL_HELPER, "VrmAt21TealHelper")
        }
        .record(),
        Npc {
            factions: vec![(own(RED), 0)],
            temper: (1, 3, 0),
            items: vec![(sword, 1)],
            ..npc(RED_FIGHTER, "VrmAt21RedFighter")
        }
        .record(),
        Npc {
            temper: (1, 3, 2),
            items: vec![(sword, 1)],
            ..npc(HELPER, "VrmAt21Helper")
        }
        .record(),
        Npc {
            temper: (1, 2, 0),
            items: vec![(sword, 1)],
            ..npc(AVERAGE, "VrmAt21Average")
        }
        .record(),
        Npc {
            temper: (1, 0, 0),
            items: vec![(sword, 1)],
            ..npc(COWARD, "VrmAt21Coward")
        }
        .record(),
        Npc {
            level: 50,
            temper: (2, 4, 0),
            items: vec![(v.id("IronGreatsword")?, 1)],
            ..npc(BRUTE, "VrmAt21Brute")
        }
        .record(),
        Npc {
            factions: vec![(own(GREEN), 0)],
            temper: (1, 3, 0),
            items: vec![(sword, 1)],
            ..npc(GREEN_FIGHTER, "VrmAt21GreenFighter")
        }
        .record(),
        Npc {
            temper: (1, 3, 0),
            script: Some("VrmAt21ActorLog"),
            spells: vec![v.id("Firebolt")?],
            combat_style: Some(v.id("csHumanMagic")?),
            ..npc(MAGE, "VrmAt21Mage")
        }
        .record(),
        Npc {
            temper: (1, 3, 0),
            script: Some("VrmAt21ActorLog"),
            spells: vec![v.id("Healing")?],
            items: vec![(sword, 1)],
            ..npc(HEALER, "VrmAt21Healer")
        }
        .record(),
        Npc {
            temper: (1, 3, 0),
            combat_style: Some(v.id("csDragonPriest")?),
            ..npc(STAFF_NPC, "VrmAt21StaffNpc")
        }
        .record(),
        npc(MATCH_NPC, "VrmAt21MatchNpc").record(),
        Npc {
            factions: vec![(own(CRIME), 0)],
            crime_faction: Some(own(CRIME)),
            class: v.id("GuardImperial")?,
            temper: (1, 3, 0),
            items: vec![(sword, 1)],
            ..npc(CRIME_GUARD, "VrmAt21CrimeGuard")
        }
        .record(),
        records::copy(
            lo,
            "EncDremoraMelee06",
            PC_MULT_DREMORA,
            "VrmAt21PCMultDremora",
            None,
            |tag, d| {
                // ACBS: the PC level mult flag (0x80), level 1000 (x1.0), calc
                // min 46, max 0.
                if tag == b"ACBS" && d.len() >= 14 {
                    let flags = u32::from_le_bytes(d[0..4].try_into().unwrap()) | 0x80;
                    d[0..4].copy_from_slice(&flags.to_le_bytes());
                    d[8..10].copy_from_slice(&1000u16.to_le_bytes());
                    d[10..12].copy_from_slice(&46u16.to_le_bytes());
                    d[12..14].copy_from_slice(&0u16.to_le_bytes());
                }
            },
        )?,
        logged_copy(
            lo,
            "EncWarlockFire03BretonM",
            WARLOCK_LOG,
            "VrmAt21WarlockLog",
            false,
        )?,
        logged_copy(
            lo,
            "EncVigilantOfStendarr01NordF",
            VIGILANT_LOG,
            "VrmAt21VigilantLog",
            false,
        )?,
        logged_copy(
            lo,
            "EncWarlockFire03BretonM",
            STAFF_WARLOCK,
            "VrmAt21StaffWarlock",
            true,
        )?,
        Npc {
            flags: 0x20,
            template: None,
            ..npc(UNIQUE_PLAIN, "VrmAt21UniquePlain")
        }
        .record(),
        Npc {
            level: 1,
            script: Some("VrmAt21ActorLog"),
            ..npc(LOW_LOGGED, "VrmAt21LowLogged")
        }
        .record(),
        Npc {
            level: 1,
            temper: (1, 3, 0),
            items: vec![(sword, 1)],
            ..npc(LOW_FIGHTER, "VrmAt21LowFighter")
        }
        .record(),
        Npc {
            level: 20,
            temper: (2, 4, 0),
            items: vec![(v.id("IronGreatsword")?, 1)],
            ..npc(LEVEL20_FIGHTER, "VrmAt21Level20Fighter")
        }
        .record(),
        Npc {
            flags: 0x2,
            script: Some("VrmAt21ActorLog"),
            ..npc(ESSENTIAL_LOGGED, "VrmAt21EssentialLogged")
        }
        .record(),
        Npc {
            level: 8,
            script: Some("VrmAt21ActorLog"),
            ..npc(LEVEL8_LOGGED, "VrmAt21Level8Logged")
        }
        .record(),
        Npc {
            level: 1,
            temper: (1, 3, 0),
            script: Some("VrmAt21ActorLog"),
            items: vec![(sword, 1)],
            ..npc(LOW_FIGHTER_LOGGED, "VrmAt21LowFighterLogged")
        }
        .record(),
        Npc {
            temper: (2, 3, 0),
            items: vec![(sword, 1)],
            ..npc(VERY_AGGRESSIVE, "VrmAt21VeryAggressive")
        }
        .record(),
        Npc {
            temper: (3, 3, 0),
            items: vec![(sword, 1)],
            ..npc(FRENZIED, "VrmAt21Frenzied")
        }
        .record(),
        Npc {
            temper: (1, 3, 1),
            items: vec![(sword, 1)],
            ..npc(HELPER_ALLIES, "VrmAt21HelperAllies")
        }
        .record(),
        Npc {
            factions: vec![(own(AOS_CRIME), 0)],
            crime_faction: Some(own(AOS_CRIME)),
            class: v.id("GuardImperial")?,
            temper: (1, 3, 0),
            items: vec![(sword, 1)],
            ..npc(AOS_GUARD, "VrmAt21AosGuard")
        }
        .record(),
        records::copy(
            lo,
            "GuardWhiterunImperialExterior",
            GUARD_COPY,
            "VrmAt21GuardCopy",
            None,
            |_, _| {},
        )?,
        records::copy(
            lo,
            "GuardWhiterunImperialExterior",
            GUARD_COPY_NO_CRIME,
            "VrmAt21GuardCopyNoCrime",
            None,
            |tag, d| {
                if tag == b"CRIF" {
                    d.clear();
                }
            },
        )?,
        Npc {
            class: v.id("GuardImperial")?,
            crime_faction: Some(v.id("CrimeFactionWhiterun")?),
            ..npc(GUARD_CLASS_CRIME, "VrmAt21GuardClassCrime")
        }
        .record(),
        Npc {
            factions: vec![(v.id("IsGuardFaction")?, 0)],
            crime_faction: Some(v.id("CrimeFactionWhiterun")?),
            ..npc(GUARD_FACTION_CRIME, "VrmAt21GuardFactionCrime")
        }
        .record(),
        // A guard by IsGuard (autotest23: IsGuardFaction and a crime
        // faction), of the Attack on Sight faction.
        Npc {
            factions: vec![(own(AOS_CRIME), 0), (v.id("IsGuardFaction")?, 0)],
            crime_faction: Some(own(AOS_CRIME)),
            class: v.id("GuardImperial")?,
            temper: (1, 3, 0),
            items: vec![(sword, 1)],
            ..npc(AOS_IS_GUARD, "VrmAt21AosIsGuard")
        }
        .record(),
        // Above Disarm's level cap of 12 (autotest27).
        Npc {
            level: 15,
            temper: (1, 3, 0),
            script: Some("VrmAt21ActorLog"),
            items: vec![(sword, 1)],
            ..npc(LEVEL15_FIGHTER, "VrmAt21Level15Fighter")
        }
        .record(),
        // A guard by IsGuard of Whiterun's crime faction (Arrest and Attack
        // on Sight), for Whiterun Hold (autotest27). Voiceless as ours are,
        // so it can't open arrest dialogue.
        Npc {
            factions: vec![
                (v.id("CrimeFactionWhiterun")?, 0),
                (v.id("IsGuardFaction")?, 0),
            ],
            crime_faction: Some(v.id("CrimeFactionWhiterun")?),
            class: v.id("GuardImperial")?,
            temper: (1, 3, 0),
            items: vec![(sword, 1)],
            ..npc(HOLD_GUARD, "VrmAt21HoldGuard")
        }
        .record(),
        // For autotest31: archers of the vanilla missile style, one also
        // carrying a sword; a fighter with three healing potions; fighters of
        // our timid and keen styles.
        Npc {
            level: 1,
            temper: (1, 3, 0),
            script: Some("VrmAt21ActorLog"),
            items: vec![
                (v.id("HuntingBow")?, 1),
                (v.id("IronArrow")?, 60),
                (sword, 1),
            ],
            combat_style: Some(v.id("csHumanMissile")?),
            ..npc(ARCHER_BLADE, "VrmAt21ArcherBlade")
        }
        .record(),
        Npc {
            level: 1,
            temper: (1, 3, 0),
            script: Some("VrmAt21ActorLog"),
            items: vec![(v.id("HuntingBow")?, 1), (v.id("IronArrow")?, 60)],
            combat_style: Some(v.id("csHumanMissile")?),
            ..npc(ARCHER_ONLY, "VrmAt21ArcherOnly")
        }
        .record(),
        Npc {
            level: 1,
            temper: (1, 3, 0),
            script: Some("VrmAt21ActorLog"),
            items: vec![(sword, 1), (v.id("RestoreHealth01")?, 3)],
            ..npc(POTION_FIGHTER, "VrmAt21PotionFighter")
        }
        .record(),
        Npc {
            level: 1,
            temper: (1, 3, 0),
            script: Some("VrmAt21ActorLog"),
            items: vec![(sword, 1)],
            combat_style: Some(own(STYLE_TIMID)),
            ..npc(SWING_TIMID, "VrmAt21SwingTimid")
        }
        .record(),
        Npc {
            level: 1,
            temper: (1, 3, 0),
            script: Some("VrmAt21ActorLog"),
            items: vec![(sword, 1)],
            combat_style: Some(own(STYLE_KEEN)),
            ..npc(SWING_KEEN, "VrmAt21SwingKeen")
        }
        .record(),
        // For autotest33: swordsmen of Offensive Mult 0, 0.5 and 0.75, and a
        // level 1 swordsman with the Healing spell (beside the potion
        // fighter, which differs only in carrying potions instead).
        Npc {
            level: 1,
            temper: (1, 3, 0),
            script: Some("VrmAt21ActorLog"),
            items: vec![(sword, 1)],
            combat_style: Some(own(STYLE_OFF0)),
            ..npc(SWING_OFF0, "VrmAt21SwingOff0")
        }
        .record(),
        Npc {
            level: 1,
            temper: (1, 3, 0),
            script: Some("VrmAt21ActorLog"),
            items: vec![(sword, 1)],
            combat_style: Some(own(STYLE_OFF50)),
            ..npc(SWING_OFF50, "VrmAt21SwingOff50")
        }
        .record(),
        Npc {
            level: 1,
            temper: (1, 3, 0),
            script: Some("VrmAt21ActorLog"),
            items: vec![(sword, 1)],
            combat_style: Some(own(STYLE_OFF75)),
            ..npc(SWING_OFF75, "VrmAt21SwingOff75")
        }
        .record(),
        Npc {
            level: 1,
            temper: (1, 3, 0),
            script: Some("VrmAt21ActorLog"),
            items: vec![(sword, 1)],
            spells: vec![v.id("Healing")?],
            ..npc(HEALER_LOW, "VrmAt21HealerLow")
        }
        .record(),
        // Added for autotest34: HealerLow with the vanilla magic combat style
        // (HealerLow, with none of its own, never cast in autotest33).
        Npc {
            level: 1,
            temper: (1, 3, 0),
            script: Some("VrmAt21ActorLog"),
            items: vec![(sword, 1)],
            spells: vec![v.id("Healing")?],
            combat_style: Some(v.id("csHumanMagic")?),
            ..npc(HEALER_MAGIC, "VrmAt21HealerMagic")
        }
        .record(),
        // Added for autotest35: RedFighter with the actor logger.
        Npc {
            factions: vec![(own(RED), 0)],
            temper: (1, 3, 0),
            script: Some("VrmAt21ActorLog"),
            items: vec![(sword, 1)],
            ..npc(RED_FIGHTER_LOGGED, "VrmAt21RedFighterLogged")
        }
        .record(),
    ];
    let styles = vec![
        combat_style(STYLE_TIMID, "VrmAt21StyleTimid", 0.25),
        combat_style(STYLE_KEEN, "VrmAt21StyleKeen", 1.0),
        combat_style(STYLE_OFF0, "VrmAt21StyleOff0", 0.0),
        combat_style(STYLE_OFF50, "VrmAt21StyleOff50", 0.5),
        combat_style(STYLE_OFF75, "VrmAt21StyleOff75", 0.75),
    ];

    // Objects with a logger.
    let doors = vec![records::copy(
        lo,
        "WRDoor02",
        DOOR,
        "VrmAt21Door",
        Some(attached("VrmAt21RefLog")),
        |_, _| {},
    )?];
    let activators = vec![records::copy(
        lo,
        "FXspiderWebKitDestructible",
        WEB,
        "VrmAt21Web",
        Some(attached("VrmAt21RefLog")),
        |_, _| {},
    )?];
    // CNTO: three iron ingots.
    let ingot = v.id("IngotIron")?;
    let containers = vec![records::copy_inserting(
        lo,
        "BarrelEmpty01",
        RESET_CHEST,
        "VrmAt21ResetChest",
        None,
        |_, _| {},
        |tag| {
            if tag == b"OBND" {
                let cnto: Vec<u8> =
                    bytes::<8>(&[&ingot.0.to_le_bytes(), &3u32.to_le_bytes()]).to_vec();
                vec![(*b"COCT", 1u32.to_le_bytes().to_vec()), (*b"CNTO", cnto)]
            } else {
                Vec::new()
            }
        },
    )?];

    // A fire damage effect and spell for script casts (target actor).
    let mut effects = vec![records::copy(
        lo,
        "FireDamageFFAimed",
        FIRE_EFFECT,
        "VrmAt21FireEffect",
        None,
        |tag, d| {
            if tag == b"DATA" && d.len() >= 0x58 {
                d[0x50..0x54].copy_from_slice(&spell::FIRE_AND_FORGET.to_le_bytes());
                d[0x54..0x58].copy_from_slice(&spell::TARGET_ACTOR.to_le_bytes());
            }
        },
    )?];
    effects.push(records::copy(
        lo,
        "AbsorbMagickaConcAimed",
        ABSORB_EFFECT,
        "VrmAt21AbsorbMagickaEffect",
        None,
        |tag, d| {
            if tag == b"DATA" && d.len() >= 0x58 {
                d[0x50..0x54].copy_from_slice(&spell::FIRE_AND_FORGET.to_le_bytes());
                d[0x54..0x58].copy_from_slice(&spell::TARGET_ACTOR.to_le_bytes());
            }
        },
    )?);
    let mut spells = vec![
        records::spell(
            ABSORB_SPELL,
            "VrmAt21AbsorbMagicka",
            spell::SPELL,
            spell::FIRE_AND_FORGET,
            spell::TARGET_ACTOR,
            0,
            None,
            &[records::Effect::new(own(ABSORB_EFFECT), 20.0, 0)],
        ),
        records::spell(
            FIRE_SPELL,
            "VrmAt21FireSpell",
            spell::SPELL,
            spell::FIRE_AND_FORGET,
            spell::TARGET_ACTOR,
            0,
            None,
            &[records::Effect::new(own(FIRE_EFFECT), 10.0, 0)],
        ),
    ];

    // Disarm as a target-actor spell (the shout's own, cast by script, did
    // nothing in autotest21 and autotest22), at magnitude 12 and 30; and the
    // fire spell with a condition that fails (IsWin32 == 0).
    effects.push(records::copy(
        lo,
        "VoiceDisarmEffect01",
        DISARM_EFFECT,
        "VrmAt21DisarmEffect",
        None,
        |tag, d| {
            if tag == b"DATA" && d.len() >= 0x58 {
                d[0x50..0x54].copy_from_slice(&spell::FIRE_AND_FORGET.to_le_bytes());
                d[0x54..0x58].copy_from_slice(&spell::TARGET_ACTOR.to_le_bytes());
            }
        },
    )?);
    // A stagger as a target-actor spell (autotest33), at 0.5 (from 1, a
    // stagger effect may knock down: known_ambiguities/ragdolls.md).
    effects.push(records::copy(
        lo,
        "StaggerAttackFFContact",
        STAGGER_EFFECT,
        "VrmAt21StaggerEffect",
        None,
        |tag, d| {
            if tag == b"DATA" && d.len() >= 0x58 {
                d[0x50..0x54].copy_from_slice(&spell::FIRE_AND_FORGET.to_le_bytes());
                d[0x54..0x58].copy_from_slice(&spell::TARGET_ACTOR.to_le_bytes());
            }
        },
    )?);
    spells.push(records::spell(
        STAGGER_SPELL,
        "VrmAt21Stagger",
        spell::SPELL,
        spell::FIRE_AND_FORGET,
        spell::TARGET_ACTOR,
        0,
        None,
        &[records::Effect::new(own(STAGGER_EFFECT), 0.5, 0)],
    ));
    // Added for autotest34: the same stagger at 0.9, still below 1.
    spells.push(records::spell(
        STAGGER_STRONG_SPELL,
        "VrmAt21StaggerStrong",
        spell::SPELL,
        spell::FIRE_AND_FORGET,
        spell::TARGET_ACTOR,
        0,
        None,
        &[records::Effect::new(own(STAGGER_EFFECT), 0.9, 0)],
    ));
    for (id, edid, magnitude) in [
        (DISARM_SPELL, "VrmAt21Disarm", 12.0),
        (DISARM_STRONG_SPELL, "VrmAt21DisarmStrong", 30.0),
    ] {
        spells.push(records::spell(
            id,
            edid,
            spell::SPELL,
            spell::FIRE_AND_FORGET,
            spell::TARGET_ACTOR,
            0,
            None,
            &[records::Effect::new(own(DISARM_EFFECT), magnitude, 0)],
        ));
    }
    spells.push(records::spell(
        FAILING_FIRE_SPELL,
        "VrmAt21FailingFire",
        spell::SPELL,
        spell::FIRE_AND_FORGET,
        spell::TARGET_ACTOR,
        0,
        None,
        &[records::Effect::new(own(FIRE_EFFECT), 10.0, 0).when(ctda(
            func_index("IsWin32"),
            0,
            0,
            EQ,
            0.0,
        ))],
    ));

    // Calm, Fear and Fury as target-actor spells (autotest24: the vanilla
    // spells cast by script didn't land or did nothing), each the vanilla
    // spell's main effect at its magnitude, 30 s.
    for (effect, from, spell_id, edid, magnitude) in [
        (
            CALM_EFFECT,
            "InfluenceAggDownFFAimed",
            CALM_SPELL,
            "VrmAt21Calm",
            9.0,
        ),
        (
            FEAR_EFFECT,
            "InfluenceConfDownFFAimed",
            FEAR_SPELL,
            "VrmAt21Fear",
            9.0,
        ),
        (
            FURY_EFFECT,
            "InfluenceAggUpFFAimed",
            FURY_SPELL,
            "VrmAt21Fury",
            6.0,
        ),
    ] {
        effects.push(records::copy(
            lo,
            from,
            effect,
            &format!("{edid}Effect"),
            None,
            |tag, d| {
                if tag == b"DATA" && d.len() >= 0x58 {
                    d[0x50..0x54].copy_from_slice(&spell::FIRE_AND_FORGET.to_le_bytes());
                    d[0x54..0x58].copy_from_slice(&spell::TARGET_ACTOR.to_le_bytes());
                }
            },
        )?);
        spells.push(records::spell(
            spell_id,
            edid,
            spell::SPELL,
            spell::FIRE_AND_FORGET,
            spell::TARGET_ACTOR,
            0,
            None,
            &[records::Effect::new(own(effect), magnitude, 30)],
        ));
    }

    // Probes: a harmless constant +3 OneHanded on self, its condition the
    // probe's (autotest5 found this copy works as an ability's effect).
    for (i, p) in PROBE_LIST.iter().enumerate() {
        let i = i as u32;
        let effect_id = PROBES + 2 * i;
        effects.push(records::copy(
            lo,
            "AlchFortifyOneHanded",
            effect_id,
            &format!("VrmAt21Probe{}Effect", p.name),
            None,
            |tag, d| {
                if tag == b"DATA" && d.len() >= 0x58 {
                    if batch.probes_on_skill {
                        d[0x44..0x48].copy_from_slice(&ONE_HANDED.to_le_bytes());
                    }
                    d[0x50..0x54].copy_from_slice(&spell::CONSTANT.to_le_bytes());
                    d[0x54..0x58].copy_from_slice(&spell::SELF.to_le_bytes());
                }
                if tag == b"CTDA" {
                    d.clear();
                }
            },
        )?);
        let condition = probe_condition(p, &v)?;
        let spit: [u8; 36] = bytes(&[
            &0u32.to_le_bytes(),
            &spell::MANUAL_COST.to_le_bytes(),
            &spell::ABILITY.to_le_bytes(),
            &0f32.to_le_bytes(),
            &spell::CONSTANT.to_le_bytes(),
            &spell::SELF.to_le_bytes(),
            &0f32.to_le_bytes(),
            &0f32.to_le_bytes(),
            &0u32.to_le_bytes(),
        ]);
        let efit: [u8; 12] = bytes(&[
            &3f32.to_le_bytes(),
            &0u32.to_le_bytes(),
            &0u32.to_le_bytes(),
        ]);
        let mut rec = RecordBuilder::new(b"SPEL", own(effect_id + 1))
            .zstring(b"EDID", &format!("VrmAt21Probe{}", p.name))
            .field(b"OBND", &[0; 12])
            .zstring(b"FULL", &format!("VrmAt21Probe{}", p.name))
            .zstring(b"DESC", "")
            .field(b"SPIT", &spit)
            .form(b"EFID", own(effect_id))
            .field(b"EFIT", &efit);
        for (tag, d) in condition {
            rec = rec.field(&tag, &d);
        }
        spells.push(rec);
    }

    let enchantment = v.id("EnchArmorFortifyHealth01")?;
    let armor = vec![records::copy_inserting(
        lo,
        "JewelryRingGold",
        HEALTH_RING,
        "VrmAt21HealthRing",
        None,
        |_, _| {},
        |tag| {
            if tag == b"OBND" {
                vec![(*b"EITM", enchantment.0.to_le_bytes().to_vec())]
            } else {
                Vec::new()
            }
        },
    )?];
    let globals = vec![
        records::global(PROBE_VALUE, "VrmAt21ProbeValue", 0.0),
        records::global(SKIP_TEST, "VrmAt21SkipTest", 0.0),
    ];

    // Our cell: nine floor pieces round the origin, lit.
    let floor = v.id("WRIntFloorSTMid01Large")?;
    let x_marker = v.id("XMarker")?;
    let heading = v.id("XMarkerHeading")?;
    let cell = RecordBuilder::new(b"CELL", own(CELL))
        .zstring(b"EDID", "VrmAt21Cell")
        .zstring(b"FULL", "vibe_rm Autotest 21")
        .field(b"DATA", &1u16.to_le_bytes())
        .field(b"XCLL", &xcll())
        .u32(b"LTMP", 0);
    let cell = match batch.cell_location {
        Some(location) => cell.form(b"XLCN", v.id(location)?),
        None => cell,
    };
    let mut temporary = Vec::new();
    let mut k = 0;
    for gx in [-1.0f32, 0.0, 1.0] {
        for gy in [-1.0f32, 0.0, 1.0] {
            temporary.push(
                RecordBuilder::new(b"REFR", own(FLOORS + k))
                    .form(b"NAME", floor)
                    .field(b"DATA", &placement([gx * 1024.0, gy * 1024.0, 0.0], 0.0)),
            );
            k += 1;
        }
    }
    let link_keyword = own(LINK_KEYWORD);
    let persistent = vec![
        reference(CELL_CENTER, heading, [0.0, 0.0, 0.0], 0.0),
        reference(
            CELL_ENTRY,
            heading,
            [-900.0, 0.0, 0.0],
            std::f32::consts::FRAC_PI_2,
        ),
        reference(ALPHA, own(ALPHA_NPC), [-600.0, -600.0, 0.0], 0.0),
        reference(BETA, own(BETA_NPC), [-300.0, -600.0, 0.0], 0.0),
        reference(GAMMA, own(GAMMA_NPC), [0.0, -600.0, 0.0], 0.0),
        reference(VICTIM, own(VICTIM_NPC), [300.0, -600.0, 0.0], 0.0),
        reference(DOOR_REF, own(DOOR), [800.0, 800.0, 0.0], 0.0),
        reference(WEB_REF, own(WEB), [-800.0, 800.0, 100.0], 0.0),
        reference(WEB_REF2, own(WEB), [-500.0, 800.0, 100.0], 0.0),
        reference(RESET_CHEST_REF, own(RESET_CHEST), [600.0, -900.0, 0.0], 0.0).field(b"XLOC", &{
            // XLOC: level 25, no key, flags 0, unused.
            let mut x = vec![25u8, 0, 0, 0];
            x.extend_from_slice(&[0; 4]);
            x.extend_from_slice(&[0; 4]);
            x.extend_from_slice(&[0; 8]);
            x
        }),
        reference(DELETE_ME, v.id("BarrelEmpty01")?, [900.0, -900.0, 0.0], 0.0),
        linked(
            reference(LINK_A, x_marker, [-900.0, -900.0, 0.0], 0.0),
            FormId(0),
            own(LINK_B),
        ),
        linked(
            reference(LINK_B, x_marker, [-800.0, -900.0, 0.0], 0.0),
            FormId(0),
            own(LINK_C),
        ),
        reference(LINK_C, x_marker, [-700.0, -900.0, 0.0], 0.0),
        reference(MATCH_FAR, own(MATCH_NPC), [900.0, 900.0, 0.0], 0.0),
        reference(
            REMEMBER_BOWL,
            v.id("BasicWoodenBowl01")?,
            [400.0, 400.0, 0.0],
            0.0,
        ),
        reference(
            FLOATING_BOWL,
            v.id("BasicWoodenBowl01")?,
            [-200.0, -300.0, 150.0],
            0.0,
        ),
        linked(
            reference(LINK_K, x_marker, [-600.0, -900.0, 0.0], 0.0),
            link_keyword,
            own(LINK_B),
        ),
    ];
    let cell_label = own(CELL).0.to_le_bytes();
    let children = Node::Group {
        label: cell_label,
        group_type: group_type::CELL_CHILDREN,
        children: vec![
            Node::Group {
                label: cell_label,
                group_type: group_type::CELL_PERSISTENT,
                children: persistent.into_iter().map(Node::Record).collect(),
            },
            Node::Group {
                label: cell_label,
                group_type: group_type::CELL_TEMPORARY,
                children: temporary.into_iter().map(Node::Record).collect(),
            },
        ],
    };
    let mut cells: BTreeMap<i32, BTreeMap<i32, Vec<Node>>> = BTreeMap::new();
    cells
        .entry((CELL % 10) as i32)
        .or_default()
        .entry((CELL / 10 % 10) as i32)
        .or_default()
        .extend([Node::Record(cell), children]);
    // The test pens, and the navmesh info map's entries for them.
    let mut navi = Vec::new();
    let battery = match batch.pens {
        Pens::None => None,
        Pens::Three => Some((&PEN_IDS, "VrmAt21Pens")),
        Pens::Five => Some((&PEN25_IDS, "VrmAt21Pens25")),
        Pens::Cube => Some((&PEN3D_IDS, "VrmAt21Pens3D")),
    };
    if let Some((ids, edid)) = battery {
        let battery = pens::build(lo, ids, edid, "vibe_rm Test Pens")?;
        cells
            .entry((ids.cell % 10) as i32)
            .or_default()
            .entry((ids.cell / 10 % 10) as i32)
            .or_default()
            .extend([Node::Record(battery.cell), battery.children]);
        navi.push(battery.navi);
    }

    // The warehouse: markers on its floor's middle.
    let warehouse = v.id("WarehouseFurniture")?;
    let floors = places::floors(lo, warehouse)?;
    let mid = {
        let n = floors.len() as f32;
        let c = floors.iter().fold([0.0f32; 3], |a, p| {
            [a[0] + p[0] / n, a[1] + p[1] / n, a[2] + p[2] / n]
        });
        *floors
            .iter()
            .min_by(|a, b| {
                let d = |p: &[f32; 3]| (p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2);
                d(a).total_cmp(&d(b))
            })
            .context("the warehouse floor")?
    };
    let entry = *floors
        .iter()
        .min_by(|a, b| {
            let d = |p: &[f32; 3]| (p[0] - mid[0] + 500.0).powi(2) + (p[1] - mid[1]).powi(2);
            d(a).total_cmp(&d(b))
        })
        .context("the warehouse entry")?;
    let warehouse_cell = places::interiors(
        lo,
        vec![Interior {
            cell: warehouse,
            name: "Warehouse Furniture",
            persistent: vec![
                reference(WH_CENTER, heading, mid, 0.0),
                reference(WH_ENTRY, heading, entry, std::f32::consts::FRAC_PI_2),
                reference(MATCH_WH, own(MATCH_NPC), mid, 0.0),
            ],
            temporary: Vec::new(),
        }],
    )?;
    // Ours and the warehouse in one CELL group.
    let Node::Group {
        children: wh_blocks,
        ..
    } = warehouse_cell
    else {
        unreachable!()
    };
    let mut blocks: Vec<Node> = Vec::new();
    for (block, subs) in cells {
        blocks.push(Node::Group {
            label: block.to_le_bytes(),
            group_type: group_type::INTERIOR_BLOCK,
            children: subs
                .into_iter()
                .map(|(sub, children)| Node::Group {
                    label: sub.to_le_bytes(),
                    group_type: group_type::INTERIOR_SUB_BLOCK,
                    children,
                })
                .collect(),
        });
    }
    blocks.extend(wh_blocks);
    let cells = Node::Group {
        label: *b"CELL",
        group_type: group_type::TOP,
        children: blocks,
    };

    let mut tops = vec![
        Node::top(b"KYWD", keywords),
        Node::top(b"FACT", factions),
        Node::top(b"MGEF", effects),
        Node::top(b"SPEL", spells),
        Node::top(b"ACTI", activators),
        Node::top(b"ARMO", armor),
        Node::top(b"CONT", containers),
        Node::top(b"DOOR", doors),
        Node::top(b"NPC_", npcs),
        Node::top(b"FLST", lists),
        Node::top(b"OTFT", outfits),
        Node::top(b"GLOB", globals),
        Node::top(b"QUST", quests),
        Node::top(b"CSTY", styles),
    ];
    // The navmesh info map goes before the cells, as Survival Mode's does.
    if !navi.is_empty() {
        tops.push(Node::top(b"NAVI", navi));
    }
    tops.extend([cells, Node::top(b"SMQN", story_nodes)]);
    let plugin = write_plugin(
        0,
        &["Skyrim.esm"],
        "vibe_rm",
        "plans/autotest-audit.md's automatic items: tests run by script, reports saved.",
        NEXT_OBJECT,
        &tops,
    );
    Ok(TestMod {
        plugin,
        scripts: scripts(batch)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scripts_compile() {
        let built = scripts(&AUTOTEST21).unwrap();
        assert_eq!(built.len(), 1 + LOGGERS.len());
        assert!(tests(&AUTOTEST21).len() > 20);
    }

    #[test]
    fn the_tests_run_and_report() {
        check_batch(&AUTOTEST21);
    }

    #[test]
    fn renaming_keeps_lengths() {
        let mut b = b"xVrmAt21Script VrmAt21".to_vec();
        replace_bytes(&mut b, b"VrmAt21", b"VrmAt22");
        assert_eq!(&b, b"xVrmAt22Script VrmAt22");
    }
}

/// A batch's scripts compile, run in the dry-run VM to the closing box, and
/// save before it.
#[cfg(test)]
pub(super) fn check_batch(batch: &Batch) {
    use crate::test_mods::script::dry_run::{form, run};
    {
        let mut properties = vec![("Player".to_owned(), form(0x14, "Actor"))];
        for (i, (name, ty, _)) in VANILLA.iter().enumerate() {
            properties.push((name.to_string(), form(0x1000 + i as u32, ty)));
        }
        for (name, ty, object_id) in OWN.iter().chain(PEN_OWN) {
            properties.push((name.to_string(), form(own(*object_id).0, ty)));
        }
        for ((name, ty), object_id) in LIST_PENS.iter().zip(PEN3D_OWN) {
            properties.push((name.to_string(), form(own(*object_id).0, ty)));
        }
        for name in ["DeltaA", "DeltaB", "DeltaC"] {
            properties.push((name.to_owned(), papyrus::Value::Float(125.0)));
        }
        for (i, name) in ["WeatherA", "WeatherB", "WeatherC"].iter().enumerate() {
            properties.push((name.to_string(), form(0x81A + i as u32, "Weather")));
        }
        for (i, p) in PROBE_LIST.iter().enumerate() {
            let i = i as u32;
            properties.push((
                format!("PS_{}", p.name),
                form(own(PROBES + 2 * i + 1).0, "Spell"),
            ));
            properties.push((
                format!("PE_{}", p.name),
                form(own(PROBES + 2 * i).0, "MagicEffect"),
            ));
        }
        let shown = run(
            scripts(batch).unwrap(),
            &[(own(QUEST).0, SCRIPT, properties)],
            1,
        );
        assert_eq!(shown.boxes.len(), 1, "the closing box");
        assert!(shown.saved_at_box == Some(0), "saved before it");
    }
}
