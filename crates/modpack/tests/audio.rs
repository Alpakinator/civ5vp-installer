//! The sounds of a pack (ADR-0041): the game's audio files of Gods and Kings, copied into the
//! pack's Override with every sound of the merged database added, through the assembler as
//! the Core runs it. In the real game (2026-12-06) a pack without them answered "Sound cannot
//! be found" for Vox Populi's Great Writer quote and for a mod's new sound, and played both
//! with them.

use std::fs;
use std::path::Path;

use civ5vp_core::{AudioOverrides, ModpackAssembler, ModpackDatabaseJob, ProgressReporter};
use civ5vp_modpack::SqliteModpackAssembler;
use rusqlite::Connection;

/// The game's audio tables, as its database declares them (the columns the files use).
const AUDIO_TABLES: &str = "
CREATE TABLE Audio_Sounds('SoundID' TEXT PRIMARY KEY, 'FileName' TEXT NOT NULL,
    'LoadType' TEXT DEFAULT 'DynamicResident', 'OnlyLoadOneVariationEachTime' INTEGER DEFAULT 0,
    'DontCache' INTEGER DEFAULT 0);
CREATE TABLE Audio_2DSounds('ScriptID' TEXT PRIMARY KEY, 'SoundID' TEXT NOT NULL,
    'SoundType' TEXT DEFAULT 'GAME_SFX', 'MaxVolume' INTEGER DEFAULT 100,
    'MinVolume' INTEGER DEFAULT 100, 'Looping' INTEGER DEFAULT 0, 'DryLevel' REAL DEFAULT 1.0,
    'DontPlayMoreThan' INTEGER DEFAULT -1, 'DontPlay' INTEGER DEFAULT 0,
    'DontTriggerDuplicates' INTEGER DEFAULT 0, 'IsMusic' INTEGER DEFAULT 0,
    'TaperSoundtrackVolume' REAL DEFAULT -1.0, 'Priority' INTEGER DEFAULT 1);
CREATE TABLE Audio_3DSounds('ScriptID' TEXT PRIMARY KEY, 'SoundID' TEXT NOT NULL,
    'SoundType' TEXT DEFAULT 'GAME_SFX', 'MaxVolume' INTEGER DEFAULT 100,
    'MinVolume' INTEGER DEFAULT 100, 'PitchChangeDown' INTEGER DEFAULT 0,
    'PitchChangeUp' INTEGER DEFAULT 0, 'MinDistance' REAL DEFAULT 64.0);
";

/// Gods and Kings' sound defines, as the game ships them: the Dromon's flame, declared nowhere
/// else, and a sound a mod gives another file.
const GAME_DEFINES: &str = "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>
<AudioDefinesFile>
  <SoundDatas>
    <SoundData>
      <SoundID>SND_UNIT_DROMON_FLAME</SoundID>
      <Filename>Dromon_Flame</Filename>
      <LoadType>DYNAMIC_RES</LoadType>
    </SoundData>
    <SoundData>
      <SoundID>SND_REPLACED</SoundID>
      <Filename>Old</Filename>
      <LoadType>DYNAMIC_RES</LoadType>
    </SoundData>
  </SoundDatas>
</AudioDefinesFile>
";

/// The mod's sounds, as the elephant of "Elephant Sound When Circus Built" adds its own -
/// with the other forms a row can take.
const MOD_SQL: &str = "
INSERT INTO Audio_Sounds (SoundID, FileName, LoadType, DontCache)
    VALUES ('SND_ELEPHANT_TRUMPETING', 'ELEPHANT_TRUMPETING', 'Streamed', 1);
INSERT INTO Audio_Sounds (SoundID, FileName) VALUES ('SND_EVENT_CHOICE', 'EventChoice');
INSERT INTO Audio_Sounds (SoundID, FileName) VALUES ('snd_replaced', 'New');
INSERT INTO Audio_2DSounds (ScriptID, SoundID, SoundType, TaperSoundtrackVolume)
    VALUES ('AS2D_ELEPHANT_TRUMPETING', 'SND_ELEPHANT_TRUMPETING', 'GAME_SFX', '0.0');
INSERT INTO Audio_2DSounds (ScriptID, SoundID, SoundType, DontPlayMoreThan, DontTriggerDuplicates)
    VALUES ('AS2D_EVENT_CHOICE', 'SND_EVENT_CHOICE', 'GAME_SFX', 1, 1);
INSERT INTO Audio_2DSounds (ScriptID, SoundID, DontPlay) VALUES ('AS2D_NEVER', 'SND_EVENT_CHOICE', 1);
INSERT INTO Audio_3DSounds (ScriptID, SoundID, MaxVolume, PitchChangeDown, PitchChangeUp)
    VALUES ('AS3D_UNIT_YAMATO_CANNON', 'SND_UNIT_MDRN_ARMR_CANNON', 110, -8, -4);
";

fn create_db(path: &Path, sql: &str) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(sql).unwrap();
    conn.pragma_update(None, "user_version", 1).unwrap();
}

/// Merge `updates` over a base with the audio tables, with the game's files in `game_files`,
/// and return the Override folder.
fn merge(dir: &Path, updates: &[&str], audio: bool) -> std::path::PathBuf {
    let game_files = dir.join("Expansion/Sounds/XML");
    fs::create_dir_all(&game_files).unwrap();
    fs::write(game_files.join("AudioDefinesExpansion1.xml"), GAME_DEFINES).unwrap();
    let out_dir = dir.join("Override");
    fs::create_dir_all(&out_dir).unwrap();
    let mut paths = Vec::new();
    for (index, sql) in updates.iter().enumerate() {
        let path = dir.join(format!("update{index}.sql"));
        fs::write(&path, sql).unwrap();
        paths.push(path);
    }
    let job = ModpackDatabaseJob {
        gameplay_base: dir.join("gameplay-base.db"),
        text_base: dir.join("text-base.db"),
        updates: paths,
        gameplay_dump: out_dir.join("CIV5Units.xml"),
        text_dump: out_dir.join("CIV5Units_Mongol.xml"),
        scratch_dir: dir.join("scratch"),
        kept: None,
        text_tags: Vec::new(),
        owners: Vec::new(),
        withdrawn: Vec::new(),
        post_processing: None,
        stage: civ5vp_core::Stage::Modpack,
        audio: audio.then(|| AudioOverrides {
            game_files: game_files.clone(),
            out_dir: out_dir.clone(),
        }),
    };
    create_db(&job.gameplay_base, AUDIO_TABLES);
    create_db(&job.text_base, "CREATE TABLE Language_en_US (Tag text, Text text);");
    SqliteModpackAssembler::new()
        .merge_and_dump(&job, &ProgressReporter::silent())
        .unwrap();
    out_dir
}

/// The text of the entry naming `id` in `xml`.
fn entry<'a>(xml: &'a str, element: &str, id: &str) -> &'a str {
    let at = xml.find(&format!(">{id}<")).unwrap_or_else(|| panic!("no {id} in\n{xml}"));
    let start = xml[..at].rfind(&format!("<{element}>")).unwrap();
    let end = at + xml[at..].find(&format!("</{element}>")).unwrap();
    &xml[start..end]
}

#[test]
fn a_packs_sounds_are_added_to_the_games_audio_files() {
    let dir = tempfile::tempdir().unwrap();
    let out = merge(dir.path(), &[MOD_SQL], true);

    let defines = fs::read_to_string(out.join("AudioDefinesExpansion1.xml")).unwrap();
    // The game's own entries stay, the one a mod replaces goes, whatever its case.
    assert!(defines.contains("<SoundID>SND_UNIT_DROMON_FLAME</SoundID>"), "{defines}");
    assert!(!defines.contains("<Filename>Old</Filename>"), "{defines}");
    assert!(!defines.starts_with('\u{feff}'));
    let elephant = entry(&defines, "SoundData", "SND_ELEPHANT_TRUMPETING");
    assert!(elephant.contains("<Filename>ELEPHANT_TRUMPETING</Filename>"), "{elephant}");
    assert!(elephant.contains("<bDontCache>1</bDontCache>"), "{elephant}");
    // Every sound is streamed, a DynamicResident one too (it played so in the real game).
    let choice = entry(&defines, "SoundData", "SND_EVENT_CHOICE");
    assert!(choice.contains("<LoadType>STREAMED</LoadType>"), "{choice}");
    assert!(!choice.contains("bDontCache"), "{choice}");
    assert!(entry(&defines, "SoundData", "snd_replaced").contains("<Filename>New</Filename>"));
    // Added inside the list, before it closes.
    let list_end = defines.find("</SoundDatas>").unwrap();
    assert!(defines.find("SND_ELEPHANT_TRUMPETING").unwrap() < list_end);

    // No game file for the scripts here: the sounds alone, in the file's own frame.
    let scripts = fs::read_to_string(out.join("Audio2DScriptsExpansion1.xml")).unwrap();
    assert!(scripts.contains("<Script2DFile>") && scripts.contains("</Script2DSounds>"));
    let trumpet = entry(&scripts, "Script2DSound", "AS2D_ELEPHANT_TRUMPETING");
    assert!(trumpet.contains("<SoundID>SND_ELEPHANT_TRUMPETING</SoundID>"), "{trumpet}");
    assert!(trumpet.contains("<SoundType>GAME_SFX</SoundType>"), "{trumpet}");
    assert!(trumpet.contains("<iMaxVolume>100</iMaxVolume>"), "{trumpet}");
    assert!(trumpet.contains("<fTaperSoundtrackVolume>0</fTaperSoundtrackVolume>"), "{trumpet}");
    // A value at its default, and a column the game's files never use, are not written.
    assert!(!trumpet.contains("iPriority") && !trumpet.contains("DryLevel"), "{trumpet}");
    let choice = entry(&scripts, "Script2DSound", "AS2D_EVENT_CHOICE");
    assert!(choice.contains("<iDontPlayMoreThan>1</iDontPlayMoreThan>"), "{choice}");
    assert!(choice.contains("<bDontTriggerDuplicates>1</bDontTriggerDuplicates>"), "{choice}");
    // A script the mod says never to play is left out.
    assert!(!scripts.contains("AS2D_NEVER"), "{scripts}");

    let three_d = fs::read_to_string(out.join("Audio3DScriptsExpansion1.xml")).unwrap();
    let cannon = entry(&three_d, "Script3DSound", "AS3D_UNIT_YAMATO_CANNON");
    assert!(cannon.contains("<iMaxVolume>110</iMaxVolume>"), "{cannon}");
    assert!(cannon.contains("<iPitchChangeDown>-8</iPitchChangeDown>"), "{cannon}");
    assert!(!cannon.contains("fMinDistance"), "{cannon}");

    // The rows stay in the database dump as well, where the mods' Lua reads them.
    let dump = fs::read_to_string(out.join("CIV5Units.xml")).unwrap();
    assert!(dump.contains("SND_ELEPHANT_TRUMPETING"));
}

/// A pack whose mods add no sound keeps the game's audio files: none is written.
#[test]
fn a_pack_without_sounds_writes_no_audio_file() {
    let dir = tempfile::tempdir().unwrap();
    let out = merge(dir.path(), &[], true);
    for name in [
        "AudioDefinesExpansion1.xml",
        "Audio2DScriptsExpansion1.xml",
        "Audio3DScriptsExpansion1.xml",
    ] {
        assert!(!out.join(name).exists(), "{name}");
    }
}

/// A check of a Mods install writes nothing the game loads.
#[test]
fn a_check_writes_no_audio_file() {
    let dir = tempfile::tempdir().unwrap();
    let out = merge(dir.path(), &[MOD_SQL], false);
    assert!(!out.join("AudioDefinesExpansion1.xml").exists());
}
