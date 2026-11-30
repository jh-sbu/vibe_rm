//! The records the SE probes' fighters are made of (`crates/tools`'s
//! autotest21 builder: level 1 swordsmen with a commoner's looks, our
//! combat styles, the potion fighter, the archers), rebuilt for the fight
//! harness as a small plugin of our own, so the conformance suite
//! (`ai::conformance`) can set up what the SE batches set up. Written once
//! a test run into a temp directory and loaded after the masters by its
//! absolute path; never into the game's Data.
//!
//! Each record's editor id is `VrmFight<Name>`; [`npc`] and [`style`] give
//! the names. The spells, cast by script as the probes cast theirs:
//! `VrmFightDisarm` (a target-actor copy of `VoiceDisarmEffect01`, 12, as
//! `OurDisarm`), `VrmFightStagger50` and `VrmFightStagger90` (copies of
//! `StaggerAttackFFContact` at 0.5 and 0.9, as `OurStagger` and
//! `OurStaggerStrong`).

use esp::writer::{Node, RecordBuilder, write_plugin};
use esp::{FormId, LoadOrder};
use std::path::PathBuf;
use std::sync::OnceLock;

/// The plugin's file name.
pub(crate) const PLUGIN: &str = "VrmFightSetup.esp";

/// Our combat styles: name, Offensive Mult (Defensive 0.5, the rest the
/// defaults UESP's *Mod File Format/CSTY* gives, as autotest31 and 33's).
const STYLES: &[(&str, f32)] = &[
    ("Off0", 0.0),
    ("Off25", 0.25),
    ("Off50", 0.5),
    ("Off75", 0.75),
    ("Off100", 1.0),
];

/// Our fighters: name, items (editor id, count), combat style (ours by
/// name, or a vanilla editor id), aggression, confidence and level.
struct Fighter {
    name: &'static str,
    items: &'static [(&'static str, u32)],
    style: Option<&'static str>,
    aggression: u8,
    confidence: u8,
    level: u16,
    /// Our factions it is a member of (rank 0), by name.
    factions: &'static [&'static str],
    assistance: u8,
}

/// A level 1 swordsman of `style`, brave, aggressive.
const fn swordsman(name: &'static str, style: Option<&'static str>) -> Fighter {
    Fighter {
        name,
        items: &[("IronSword", 1)],
        style,
        aggression: 1,
        confidence: 3,
        level: 1,
        factions: &[],
        assistance: 0,
    }
}

/// Our factions (autotest4's, `combat-assistance.md`, and autotest21's Red
/// and Green): name, and its reactions to the others (1 enemy, 2 ally, 3
/// friend).
const FACTIONS: &[(&str, &[(&str, u32)])] = &[
    ("Victims", &[("Enemies", 1), ("Allies", 2), ("Friends", 3)]),
    ("Enemies", &[("Victims", 1)]),
    ("Allies", &[("Victims", 2)]),
    ("Friends", &[("Victims", 3)]),
    ("Group", &[("Group", 3)]),
    // autotest21's `RedFaction` and `GreenFaction` (autotest31's and
    // autotest35's SharedKnowledge): Red takes Green as an enemy; Green has
    // no regard. Both are friends of Watchers, which the harness's player
    // joins: in SE the player watched from a closed booth 3500 or more
    // away, and these aggressive fighters would otherwise go for it.
    ("Red", &[("Green", 1), ("Watchers", 3)]),
    ("Green", &[("Watchers", 3)]),
    ("Watchers", &[]),
];

/// Our faction's editor id.
pub(crate) fn faction(name: &str) -> String {
    format!("VrmFightFaction{name}")
}

/// autotest4's level 10 NPC of `faction`, aggression and confidence as
/// given, assistance `assistance`, unarmed.
const fn member(
    name: &'static str,
    factions: &'static [&'static str],
    (aggression, confidence): (u8, u8),
    assistance: u8,
) -> Fighter {
    Fighter {
        name,
        items: &[],
        style: None,
        aggression,
        confidence,
        level: 10,
        factions,
        assistance,
    }
}

const FIGHTERS: &[Fighter] = &[
    // `LowFighterBase` (autotest22 on): a level 1 swordsman.
    swordsman("Swordsman", None),
    // `SwingTimid` and the rest (autotest31, 33): the same, of a style.
    swordsman("SwordsmanOff0", Some("Off0")),
    swordsman("SwordsmanOff25", Some("Off25")),
    swordsman("SwordsmanOff50", Some("Off50")),
    swordsman("SwordsmanOff75", Some("Off75")),
    swordsman("SwordsmanOff100", Some("Off100")),
    // `LowLoggedBase`: a level 1 NPC with nothing, unaggressive.
    Fighter {
        items: &[],
        aggression: 0,
        ..swordsman("Unarmed", None)
    },
    // `PotionFighterBase` (autotest31).
    Fighter {
        items: &[("IronSword", 1), ("RestoreHealth01", 3)],
        ..swordsman("PotionFighter", None)
    },
    // `ArcherBladeBase`, `ArcherOnlyBase` (autotest31).
    Fighter {
        items: &[("HuntingBow", 1), ("IronArrow", 60), ("IronSword", 1)],
        ..swordsman("ArcherBlade", Some("csHumanMissile"))
    },
    Fighter {
        items: &[("HuntingBow", 1), ("IronArrow", 60)],
        ..swordsman("ArcherOnly", Some("csHumanMissile"))
    },
    // `BruteBase` (autotest4): level 50, a greatsword, very aggressive,
    // foolhardy. `Level20FighterBase` (autotest22): level 20, a greatsword.
    Fighter {
        items: &[("IronGreatsword", 1)],
        aggression: 2,
        confidence: 4,
        level: 50,
        ..swordsman("Brute", None)
    },
    Fighter {
        items: &[("IronGreatsword", 1)],
        aggression: 2,
        confidence: 4,
        level: 20,
        ..swordsman("Level20Fighter", None)
    },
    // `AverageBase` and `CowardBase` (autotest4, 22, 23): level 10, a sword,
    // confidence 2 (Average) and 0 (Cowardly).
    Fighter {
        confidence: 2,
        level: 10,
        ..swordsman("Average", None)
    },
    Fighter {
        confidence: 0,
        level: 10,
        ..swordsman("Coward", None)
    },
    // `Level15FighterBase` (autotest27, 28): above Disarm's cap of 12.
    Fighter {
        level: 15,
        ..swordsman("Level15Swordsman", None)
    },
    // autotest4's assistance and friendly-hit NPCs.
    member("Victim", &["Victims"], (0, 2), 0),
    member("Enemy", &["Enemies"], (1, 3), 0),
    member("HelperAllyAllies", &["Allies"], (0, 3), 1),
    member("HelperAllyNobody", &["Allies"], (0, 3), 0),
    member("HelperFriendAllies", &["Friends"], (0, 3), 1),
    member("HelperFriendFriends", &["Friends"], (0, 3), 2),
    member("GroupMember", &["Group"], (0, 2), 0),
    // autotest21's `RedFighterBase` and `GreenFighterBase` (autotest31's
    // SharedKnowledge): level 10, a sword, aggressive, brave, assistance 0.
    Fighter {
        items: &[("IronSword", 1)],
        ..member("RedFighter", &["Red"], (1, 3), 0)
    },
    Fighter {
        items: &[("IronSword", 1)],
        ..member("GreenFighter", &["Green"], (1, 3), 0)
    },
    // autotest21's `HelperBase` and `HelperAlliesBase` (Teammate,
    // FollowerHelp): level 10, a sword, no faction, helping friends and
    // allies (2) or allies only (1).
    Fighter {
        items: &[("IronSword", 1)],
        ..member("Helper", &[], (1, 3), 2)
    },
    Fighter {
        items: &[("IronSword", 1)],
        ..member("HelperAllies", &[], (1, 3), 1)
    },
];

/// A fighter's editor id.
pub(crate) fn npc(name: &str) -> String {
    format!("VrmFight{name}")
}

/// Our style's editor id.
pub(crate) fn style(name: &str) -> String {
    format!("VrmFightStyle{name}")
}

/// The plugin's path, written on first use from Skyrim.esm in `data`.
pub(crate) fn plugin(data: &std::path::Path) -> PathBuf {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("vrm-fight-setup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(PLUGIN);
        let lo = LoadOrder::load(data, &["Skyrim.esm".to_owned()]).unwrap();
        std::fs::write(&path, build(&lo)).unwrap();
        path
    })
    .clone()
}

fn floats(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

/// Our own forms are this plugin's (master index 1, after Skyrim.esm).
fn own(object_id: u32) -> FormId {
    FormId(0x0100_0000 | object_id)
}

fn build(lo: &LoadOrder) -> Vec<u8> {
    let id = |edid: &str| {
        lo.find_editor_id(edid)
            .unwrap_or_else(|| panic!("Skyrim.esm {edid}"))
    };
    let mut next = 0x800u32;
    let mut take = || {
        next += 1;
        next - 1
    };
    let mut styles = Vec::new();
    let mut style_ids = std::collections::HashMap::new();
    for &(name, offensive) in STYLES {
        let object_id = take();
        style_ids.insert(name, own(object_id));
        styles.push(
            RecordBuilder::new(b"CSTY", own(object_id))
                .zstring(b"EDID", &style(name))
                .field(
                    b"CSGD",
                    &floats(&[offensive, 0.5, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.2]),
                )
                .field(b"CSME", &floats(&[1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.1]))
                .field(b"CSCR", &floats(&[0.2, 0.2, 0.2, 0.2]))
                .field(b"CSLR", &floats(&[0.2]))
                .field(b"CSFL", &floats(&[0.5, 1.0, 0.5, 0.5, 0.5, 0.5, 0.5, 0.75]))
                .u32(b"DATA", 1),
        );
    }
    // A commoner's looks (traits template), as the autotest NPCs have.
    let commoner = id("WEMerchantMiscMaleCommoner");
    let race = lo
        .get(commoner)
        .and_then(|r| {
            r.get(b"RNAM")
                .map(|d| FormId(u32::from_le_bytes(d[..4].try_into().unwrap())))
        })
        .expect("the commoner's race");
    let citizen = id("Citizen");
    let mut faction_ids = std::collections::HashMap::new();
    for &(name, _) in FACTIONS {
        faction_ids.insert(name, own(take()));
    }
    let factions: Vec<RecordBuilder> = FACTIONS
        .iter()
        .map(|&(name, reactions)| {
            let mut rec = RecordBuilder::new(b"FACT", faction_ids[name])
                .zstring(b"EDID", &faction(name))
                .zstring(b"FULL", &faction(name));
            for &(other, reaction) in reactions {
                let mut xnam = faction_ids[other].0.to_le_bytes().to_vec();
                xnam.extend_from_slice(&0i32.to_le_bytes());
                xnam.extend_from_slice(&reaction.to_le_bytes());
                rec = rec.field(b"XNAM", &xnam);
            }
            rec.u32(b"DATA", 0).field(b"CRVA", &[0; 20])
        })
        .collect();
    let mut npcs = Vec::new();
    for f in FIGHTERS {
        let style = f
            .style
            .map(|s| style_ids.get(s).copied().unwrap_or_else(|| id(s)));
        let items: Vec<(FormId, u32)> = f.items.iter().map(|&(e, n)| (id(e), n)).collect();
        npcs.push(npc_record(
            own(take()),
            &npc(f.name),
            commoner,
            race,
            citizen,
            (f.aggression, f.confidence, f.assistance),
            f.level,
            &f.factions
                .iter()
                .map(|n| faction_ids[n])
                .collect::<Vec<_>>(),
            &items,
            style,
        ));
    }
    // Target-actor copies of the disarm and stagger effects, and spells.
    let mut effects = Vec::new();
    let mut spells = Vec::new();
    for (from, effect, casts) in [
        (
            "VoiceDisarmEffect01",
            "VrmFightDisarmEffect",
            &[("VrmFightDisarm", 12.0f32)][..],
        ),
        (
            "StaggerAttackFFContact",
            "VrmFightStaggerEffect",
            &[("VrmFightStagger50", 0.5), ("VrmFightStagger90", 0.9)][..],
        ),
    ] {
        let mgef = own(take());
        effects.push(target_actor_copy(lo, from, mgef, effect));
        for &(edid, magnitude) in casts {
            spells.push(spell(own(take()), edid, mgef, magnitude));
        }
    }
    write_plugin(
        0,
        &["Skyrim.esm"],
        "vibe_rm",
        "the fight harness's setups",
        next,
        &[
            Node::top(b"FACT", factions),
            Node::top(b"MGEF", effects),
            Node::top(b"SPEL", spells),
            Node::top(b"NPC_", npcs),
            Node::top(b"CSTY", styles),
        ],
    )
}

/// A copy of Skyrim.esm's magic effect `from`, cast fire-and-forget at a
/// target actor (`DATA` casting type and delivery), as the test batches'
/// copies are (`autotest21.rs`).
fn target_actor_copy(lo: &LoadOrder, from: &str, form: FormId, edid: &str) -> RecordBuilder {
    let id = lo.find_editor_id(from).unwrap_or_else(|| panic!("{from}"));
    let rec = lo.get(id).unwrap();
    let mut out = RecordBuilder::new(&rec.tag().0, form)
        .flags(rec.flags() & !esp::record_flags::COMPRESSED)
        .version(rec.version())
        .zstring(b"EDID", edid);
    for sub in rec.subrecords() {
        let tag = sub.tag.0;
        if matches!(&tag, b"EDID" | b"VMAD" | b"FULL" | b"DESC") {
            continue;
        }
        let mut data = sub.data.to_vec();
        if &tag == b"DATA" && data.len() >= 0x58 {
            data[0x50..0x54].copy_from_slice(&1u32.to_le_bytes()); // fire and forget
            data[0x54..0x58].copy_from_slice(&3u32.to_le_bytes()); // target actor
        }
        out = out.field(&tag, &data);
    }
    out
}

/// A fire-and-forget target-actor spell of one effect, no cost.
fn spell(form: FormId, edid: &str, effect: FormId, magnitude: f32) -> RecordBuilder {
    let mut spit = Vec::with_capacity(36);
    spit.extend_from_slice(&0u32.to_le_bytes()); // cost
    spit.extend_from_slice(&1u32.to_le_bytes()); // manual cost
    spit.extend_from_slice(&0u32.to_le_bytes()); // a spell
    spit.extend_from_slice(&0f32.to_le_bytes()); // charge time
    spit.extend_from_slice(&1u32.to_le_bytes()); // fire and forget
    spit.extend_from_slice(&3u32.to_le_bytes()); // target actor
    spit.extend_from_slice(&0f32.to_le_bytes()); // cast duration
    spit.extend_from_slice(&0f32.to_le_bytes()); // range
    spit.extend_from_slice(&0u32.to_le_bytes()); // half cost perk
    let mut efit = magnitude.to_le_bytes().to_vec();
    efit.extend_from_slice(&0u32.to_le_bytes()); // area
    efit.extend_from_slice(&0u32.to_le_bytes()); // duration
    RecordBuilder::new(b"SPEL", form)
        .zstring(b"EDID", edid)
        .field(b"OBND", &[0; 12])
        .zstring(b"FULL", edid)
        .zstring(b"DESC", "")
        .field(b"SPIT", &spit)
        .form(b"EFID", effect)
        .field(b"EFIT", &efit)
}

/// An NPC as the autotest builder writes one (`autotest21.rs`'s
/// `Npc::record`): traits from `template`, every skill 15, 50 health,
/// magicka and stamina.
#[allow(clippy::too_many_arguments)]
fn npc_record(
    form: FormId,
    edid: &str,
    template: FormId,
    race: FormId,
    class: FormId,
    (aggression, confidence, assistance): (u8, u8, u8),
    level: u16,
    factions: &[FormId],
    items: &[(FormId, u32)],
    style: Option<FormId>,
) -> RecordBuilder {
    let mut acbs = Vec::with_capacity(24);
    acbs.extend_from_slice(&0u32.to_le_bytes()); // flags
    acbs.extend_from_slice(&0i16.to_le_bytes()); // magicka offset
    acbs.extend_from_slice(&0i16.to_le_bytes()); // stamina offset
    acbs.extend_from_slice(&level.to_le_bytes());
    acbs.extend_from_slice(&1u16.to_le_bytes()); // calc min
    acbs.extend_from_slice(&0u16.to_le_bytes()); // calc max
    acbs.extend_from_slice(&100u16.to_le_bytes()); // speed
    acbs.extend_from_slice(&35i16.to_le_bytes()); // disposition
    acbs.extend_from_slice(&1u16.to_le_bytes()); // template: traits
    acbs.extend_from_slice(&0i16.to_le_bytes()); // health offset
    acbs.extend_from_slice(&0u16.to_le_bytes()); // bleedout override
    let mut aidt = [0u8; 20];
    aidt[..6].copy_from_slice(&[aggression, confidence, 50, 3, 0, assistance]);
    let mut dnam = vec![15u8; 18];
    dnam.extend_from_slice(&[0; 18]);
    for _ in 0..3 {
        dnam.extend_from_slice(&50u16.to_le_bytes());
    }
    dnam.extend_from_slice(&[0; 10]);
    let bounds: Vec<u8> = [-41i16, -25, 0, 41, 72, 86]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let mut rec = RecordBuilder::new(b"NPC_", form)
        .zstring(b"EDID", edid)
        .field(b"OBND", &bounds)
        .field(b"ACBS", &acbs);
    for f in factions {
        let mut snam = f.0.to_le_bytes().to_vec();
        snam.extend_from_slice(&[0, 0, 0, 0]);
        rec = rec.field(b"SNAM", &snam);
    }
    rec = rec.form(b"TPLT", template).form(b"RNAM", race);
    if !items.is_empty() {
        rec = rec.u32(b"COCT", items.len() as u32);
        for (item, count) in items {
            let mut cnto = item.0.to_le_bytes().to_vec();
            cnto.extend_from_slice(&count.to_le_bytes());
            rec = rec.field(b"CNTO", &cnto);
        }
    }
    rec = rec
        .field(b"AIDT", &aidt)
        .form(b"CNAM", class)
        .zstring(b"FULL", "vibe_rm Fight NPC")
        .field(b"DATA", &[])
        .field(b"DNAM", &dnam);
    if let Some(s) = style {
        rec = rec.form(b"ZNAM", s);
    }
    rec.field(b"NAM5", &[0xFF, 0])
        .f32(b"NAM6", 1.0)
        .f32(b"NAM7", 50.0)
        .u32(b"NAM8", 1)
}
