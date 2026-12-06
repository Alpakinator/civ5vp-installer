//! Parts of a mod (ADR-0029): which of a mod's database files can be left out, and what
//! leaving one out does to its `.modinfo`. Mods made up here, none of them a real one - the
//! rule is the same for every mod.
//!
//! ```bash
//! # What the rule says of the mods in a real MODS folder (reads, never writes):
//! CIV5VP_MODS_DIR="/path/to/MODS" \
//!   cargo test -p civ5vp-core --test parts real -- --ignored --nocapture
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::fs;
use std::path::{Path, PathBuf};

use civ5vp_core::{ModParts, mod_parts, set_mod_part};

fn modinfo(files: &[&str]) -> String {
    let actions: String = files
        .iter()
        .map(|file| format!("\t\t\t<UpdateDatabase>{file}</UpdateDatabase>\r\n"))
        .collect();
    format!(
        "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n\
         <Mod id=\"aaaaaaaa-0000-0000-0000-000000000001\" version=\"3\">\r\n\
         \t<Properties>\r\n\t\t<Name>A Mod</Name>\r\n\t</Properties>\r\n\
         \t<Actions>\r\n\t\t<OnModActivated>\r\n{actions}\t\t</OnModActivated>\r\n\t</Actions>\r\n\
         </Mod>\r\n"
    )
}

/// A mod of `files` in a folder of its own, its `.modinfo` running every `.sql` and `.xml`
/// of them that is not under `UI/`.
fn a_mod(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("A Mod (v 3)");
    let mut run = Vec::new();
    for (name, contents) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
        if !name.starts_with("UI/") && !name.ends_with(".lua") {
            run.push(*name);
        }
    }
    fs::write(root.join("A Mod.modinfo"), modinfo(&run)).unwrap();
    (dir, root)
}

fn on(parts: &ModParts) -> Vec<&str> {
    parts
        .parts
        .iter()
        .filter(|part| part.on)
        .map(|part| part.file.as_str())
        .collect()
}

fn part<'a>(parts: &'a ModParts, file: &str) -> &'a civ5vp_core::ModPart {
    parts.parts.iter().find(|part| part.file == file).unwrap()
}

const UNITS: &str = "INSERT INTO Units (Type, Class) VALUES ('UNIT_NEW', 'UNITCLASS_WARRIOR');";
const PROMOTIONS: &str = "INSERT INTO Unit_FreePromotions (UnitType, PromotionType) \
                          VALUES ('UNIT_NEW', 'PROMOTION_SHOCK_1');";
const COSTS: &str = "UPDATE Units SET Cost = 40 WHERE Type = 'UNIT_WARRIOR';";
const COMBAT: &str = "UPDATE Units SET Combat = 9 WHERE Type = 'UNIT_WARRIOR';";

/// Files that only change what is there are independent of each other, and of one that adds
/// something none of them names.
#[test]
fn parts_that_use_nothing_of_each_other_go_out_one_by_one() {
    let (_dir, root) = a_mod(&[("Costs.sql", COSTS), ("Combat.sql", COMBAT), ("Units.sql", UNITS)]);
    let before = fs::read(root.join("A Mod.modinfo")).unwrap();
    let parts = mod_parts(&root);
    assert!(parts.offers_a_choice());
    assert!(parts.parts.iter().all(|part| part.fixed.is_none() && part.used_by.is_empty()));
    assert_eq!(part(&parts, "Costs.sql").label(), "Costs");

    assert!(set_mod_part(&root, "Combat.sql", false).unwrap().is_empty());
    assert_eq!(on(&mod_parts(&root)), ["Costs.sql", "Units.sql"]);
    let text = fs::read_to_string(root.join("A Mod.modinfo")).unwrap();
    assert!(!text.contains("Combat.sql"), "the game is no longer told to run it");
    assert!(root.join("Combat.sql").is_file(), "the file itself stays");
    assert!(root.join("A Mod.modinfo.all-parts").is_file());

    // Every part back: the mod is byte for byte what it was, and the copy is gone.
    set_mod_part(&root, "Combat.sql", true).unwrap();
    assert_eq!(fs::read(root.join("A Mod.modinfo")).unwrap(), before);
    assert!(!root.join("A Mod.modinfo.all-parts").exists());
}

/// On Windows a modinfo spelling a file in another case than the disk still opens it, and the
/// part is still that file: read as two, every part was its own "other file that uses it",
/// and all of them stayed (found 2026-12-05). Only Windows' disks show it; the release
/// workflow runs this there.
#[test]
#[cfg(windows)]
fn a_part_spelled_in_another_case_is_still_its_file() {
    let (_dir, root) = a_mod(&[("SQL/Units.sql", UNITS), ("SQL/Combat.sql", COMBAT)]);
    let modinfo = fs::read_to_string(root.join("A Mod.modinfo")).unwrap();
    fs::write(root.join("A Mod.modinfo"), modinfo.replace("SQL/Units.sql", "sql/UNITS.SQL"))
        .unwrap();
    let parts = mod_parts(&root);
    assert!(parts.offers_a_choice());
    assert!(
        parts.parts.iter().all(|part| part.fixed.is_none()),
        "{:?}",
        parts.parts.iter().map(|part| &part.fixed).collect::<Vec<_>>()
    );
}

/// A file cut off at an opening bracket is read, not a panic: `mod_parts` panicked on it, on
/// the thread that lists a mod's parts, which started again every frame (found 2026-12-05).
#[test]
fn a_file_cut_off_at_a_bracket_is_read() {
    for cut in ["INSERT INTO Units (", "INSERT INTO Units (Type) VALUES ('A'), ("] {
        let (_dir, root) = a_mod(&[("Costs.sql", COSTS), ("Units.sql", cut)]);
        let parts = mod_parts(&root);
        assert_eq!(parts.parts.len(), 2, "{cut}");
    }
}

/// A part goes out with the parts that use what it adds, and comes back with the parts it
/// uses.
#[test]
fn a_part_takes_its_users_out_and_brings_what_it_uses_back() {
    let (_dir, root) =
        a_mod(&[("Units.sql", UNITS), ("Promotions.sql", PROMOTIONS), ("Costs.sql", COSTS)]);
    let parts = mod_parts(&root);
    assert_eq!(part(&parts, "Units.sql").used_by, ["Promotions.sql"]);
    assert_eq!(part(&parts, "Promotions.sql").uses, ["Units.sql"]);
    assert!(part(&parts, "Costs.sql").used_by.is_empty());

    assert_eq!(set_mod_part(&root, "Units.sql", false).unwrap(), ["Promotions.sql"]);
    assert_eq!(on(&mod_parts(&root)), ["Costs.sql"]);
    assert_eq!(set_mod_part(&root, "Promotions.sql", true).unwrap(), ["Units.sql"]);
    assert_eq!(on(&mod_parts(&root)), ["Units.sql", "Promotions.sql", "Costs.sql"]);

    // The user alone goes out without what it uses.
    assert!(set_mod_part(&root, "Promotions.sql", false).unwrap().is_empty());
    assert_eq!(on(&mod_parts(&root)), ["Units.sql", "Costs.sql"]);
}

/// What the mod's Lua or interface uses stays, and so does what a part that stays uses, and
/// a part whose additions cannot be read off its text.
#[test]
fn a_part_something_else_needs_stays() {
    let (_dir, root) = a_mod(&[
        ("Text.xml", "<GameData><Language_en_US><Row Tag=\"TXT_KEY_NEW\"><Text>New</Text></Row></Language_en_US></GameData>"),
        ("Units.sql", "INSERT INTO Units (Type, Description) VALUES ('UNIT_NEW', 'TXT_KEY_NEW');"),
        ("Copies.sql", "INSERT INTO Units (Type, Class) SELECT 'UNIT_' || Class, Class FROM Units;"),
        ("Costs.sql", COSTS),
        ("Lua/New.lua", "local unit = GameInfoTypes.UNIT_NEW"),
    ]);
    let parts = mod_parts(&root);
    let fixed = |file: &str| part(&parts, file).fixed.clone().unwrap_or_default();
    assert!(fixed("Units.sql").contains("Lua/New.lua uses UNIT_NEW, which this part adds"), "{}", fixed("Units.sql"));
    assert!(fixed("Text.xml").contains("Units.sql uses TXT_KEY_NEW, which this part adds, and Units.sql cannot be left out either"), "{}", fixed("Text.xml"));
    assert!(fixed("Copies.sql").contains("works out the names"), "{}", fixed("Copies.sql"));
    assert_eq!(fixed("Costs.sql"), "");
    assert!(parts.offers_a_choice());

    let error = set_mod_part(&root, "Units.sql", false).unwrap_err();
    assert!(error.user_message().contains("cannot be left out"), "{}", error.user_message());
    assert_eq!(on(&mod_parts(&root)).len(), 4);
}

/// A mod replaced under the kept copy - a new version unpacked over it - is what it is now:
/// the copy of the old one says nothing about it.
#[test]
fn a_mod_replaced_by_hand_is_read_as_it_is_now() {
    let (_dir, root) = a_mod(&[("Costs.sql", COSTS), ("Combat.sql", COMBAT)]);
    set_mod_part(&root, "Combat.sql", false).unwrap();
    fs::write(root.join("Other.sql"), COSTS).unwrap();
    fs::write(root.join("A Mod.modinfo"), modinfo(&["Costs.sql", "Other.sql"])).unwrap();

    let parts = mod_parts(&root);
    assert_eq!(on(&parts), ["Costs.sql", "Other.sql"]);
    assert_eq!(parts.parts.len(), 2, "Combat.sql is no part of this version");
    // And the next change writes a copy of this one.
    set_mod_part(&root, "Other.sql", false).unwrap();
    set_mod_part(&root, "Other.sql", true).unwrap();
    assert_eq!(
        fs::read_to_string(root.join("A Mod.modinfo")).unwrap(),
        modinfo(&["Costs.sql", "Other.sql"])
    );
}

/// A mod with one database file, or none, has no parts to choose.
#[test]
fn a_mod_of_one_file_offers_nothing() {
    let (_dir, root) = a_mod(&[("Costs.sql", COSTS), ("Lua/New.lua", "print('x')")]);
    assert!(!mod_parts(&root).offers_a_choice());
    assert!(!mod_parts(Path::new("/nowhere/at/all")).offers_a_choice());
}

#[test]
#[ignore = "reads the mods of CIV5VP_MODS_DIR and says what the rule makes of each"]
fn what_the_rule_says_of_real_mods() {
    let mods = PathBuf::from(std::env::var("CIV5VP_MODS_DIR").expect("set CIV5VP_MODS_DIR"));
    let mut roots = Vec::new();
    let mut stack = vec![mods];
    while let Some(dir) = stack.pop() {
        let entries: Vec<PathBuf> =
            fs::read_dir(&dir).unwrap().flatten().map(|entry| entry.path()).collect();
        if entries.iter().any(|path| path.extension().is_some_and(|e| e == "modinfo")) {
            roots.push(dir);
        } else {
            stack.extend(entries.into_iter().filter(|path| path.is_dir()));
        }
    }
    roots.sort();
    for root in roots {
        let started = std::time::Instant::now();
        let parts = mod_parts(&root);
        let free = parts.parts.iter().filter(|part| part.fixed.is_none()).count();
        println!(
            "\n{}: {} parts, {free} can be left out ({:.0?})",
            root.file_name().unwrap().to_string_lossy(),
            parts.parts.len(),
            started.elapsed()
        );
        for part in &parts.parts {
            let mut said = String::new();
            if let Some(fixed) = &part.fixed {
                said.push_str(fixed);
            }
            if !part.used_by.is_empty() {
                said.push_str(&format!(" used by {}", part.used_by.join(", ")));
            }
            if !said.is_empty() {
                println!("  {}: {}", part.label(), said.chars().take(200).collect::<String>());
            }
        }
    }
}
