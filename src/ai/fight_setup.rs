//! The records the SE probes' fighters are made of (`crates/tools`'s
//! autotest21 builder: level 1 swordsmen with a commoner's looks, our
//! combat styles, the potion fighter, the archers), rebuilt for the fight
//! harness as a small plugin of our own, so the conformance suite
//! (`ai::conformance`) can set up what the SE batches set up. Written once
//! a test run into a temp directory and loaded after the masters by its
//! absolute path; never into the game's Data.
//!
//! Each record's editor id is `VrmFight<Name>`; [`npc`] and [`style`] give
//! the names.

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
/// name, or a vanilla editor id), aggression.
struct Fighter {
    name: &'static str,
    items: &'static [(&'static str, u32)],
    style: Option<&'static str>,
    aggression: u8,
}

const FIGHTERS: &[Fighter] = &[
    // `LowFighterBase` (autotest22 on): a level 1 swordsman.
    Fighter {
        name: "Swordsman",
        items: &[("IronSword", 1)],
        style: None,
        aggression: 1,
    },
    // `SwingTimid` and the rest (autotest31, 33): the same, of a style.
    Fighter {
        name: "SwordsmanOff0",
        items: &[("IronSword", 1)],
        style: Some("Off0"),
        aggression: 1,
    },
    Fighter {
        name: "SwordsmanOff25",
        items: &[("IronSword", 1)],
        style: Some("Off25"),
        aggression: 1,
    },
    Fighter {
        name: "SwordsmanOff50",
        items: &[("IronSword", 1)],
        style: Some("Off50"),
        aggression: 1,
    },
    Fighter {
        name: "SwordsmanOff75",
        items: &[("IronSword", 1)],
        style: Some("Off75"),
        aggression: 1,
    },
    Fighter {
        name: "SwordsmanOff100",
        items: &[("IronSword", 1)],
        style: Some("Off100"),
        aggression: 1,
    },
    // `LowLoggedBase`: a level 1 NPC with nothing, unaggressive.
    Fighter {
        name: "Unarmed",
        items: &[],
        style: None,
        aggression: 0,
    },
    // `PotionFighterBase` (autotest31).
    Fighter {
        name: "PotionFighter",
        items: &[("IronSword", 1), ("RestoreHealth01", 3)],
        style: None,
        aggression: 1,
    },
    // `ArcherBladeBase`, `ArcherOnlyBase` (autotest31).
    Fighter {
        name: "ArcherBlade",
        items: &[("HuntingBow", 1), ("IronArrow", 60), ("IronSword", 1)],
        style: Some("csHumanMissile"),
        aggression: 1,
    },
    Fighter {
        name: "ArcherOnly",
        items: &[("HuntingBow", 1), ("IronArrow", 60)],
        style: Some("csHumanMissile"),
        aggression: 1,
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
            f.aggression,
            &items,
            style,
        ));
    }
    write_plugin(
        0,
        &["Skyrim.esm"],
        "vibe_rm",
        "the fight harness's setups",
        next,
        &[Node::top(b"NPC_", npcs), Node::top(b"CSTY", styles)],
    )
}

/// A level 1 NPC as the autotest builder writes one (`autotest21.rs`'s
/// `Npc::record`): traits from `template`, confidence 3 (brave),
/// assistance 0, every skill 15, 50 health, magicka and stamina.
#[allow(clippy::too_many_arguments)]
fn npc_record(
    form: FormId,
    edid: &str,
    template: FormId,
    race: FormId,
    class: FormId,
    aggression: u8,
    items: &[(FormId, u32)],
    style: Option<FormId>,
) -> RecordBuilder {
    let mut acbs = Vec::with_capacity(24);
    acbs.extend_from_slice(&0u32.to_le_bytes()); // flags
    acbs.extend_from_slice(&0i16.to_le_bytes()); // magicka offset
    acbs.extend_from_slice(&0i16.to_le_bytes()); // stamina offset
    acbs.extend_from_slice(&1u16.to_le_bytes()); // level
    acbs.extend_from_slice(&1u16.to_le_bytes()); // calc min
    acbs.extend_from_slice(&0u16.to_le_bytes()); // calc max
    acbs.extend_from_slice(&100u16.to_le_bytes()); // speed
    acbs.extend_from_slice(&35i16.to_le_bytes()); // disposition
    acbs.extend_from_slice(&1u16.to_le_bytes()); // template: traits
    acbs.extend_from_slice(&0i16.to_le_bytes()); // health offset
    acbs.extend_from_slice(&0u16.to_le_bytes()); // bleedout override
    let mut aidt = [0u8; 20];
    aidt[..6].copy_from_slice(&[aggression, 3, 50, 3, 0, 0]);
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
        .field(b"ACBS", &acbs)
        .form(b"TPLT", template)
        .form(b"RNAM", race);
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
