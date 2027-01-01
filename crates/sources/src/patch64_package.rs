//! `vp64-package.json`, the file a release of the 64-bit patch describes itself in
//! (ADR-0050): read into the Core's [`Patch64Package`], and the zip of one variant unpacked as
//! it says.
//!
//! The format is the patch's (`format` 1). Every path in it is relative and stays in its
//! folder, every file has its SHA-256, and there is nothing in it to run or to fetch from
//! elsewhere: a zip is named by its file name on the same release. A field this does not know
//! is ignored, and an option of a kind it does not know is shown as a plain value. A file that
//! says it needs a newer reader is not read at all.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use civ5vp_core::{
    KnownExeBuild, Patch64DllBuild, Patch64FileChange, Patch64FileRoot, Patch64GraphicsCaps,
    Patch64Option, Patch64OptionGroup, Patch64OptionKind, Patch64Package, Patch64PackageZip,
    Patch64Preset, Patch64PresetValue, Patch64SwitchKeys, Patch64ValueChoice,
};
use serde_json::Value;

use crate::patch64::{is_sha256, sha256_of_file};
use crate::zip;

/// The file's name on a release.
pub(crate) const PACKAGE_FILE_NAME: &str = "vp64-package.json";

/// Whether `name` is that of such a file: the plain name, or `vp64-package-<text>.json` where a
/// release has one for each Vox Populi version it is made for.
pub(crate) fn is_package_file(name: &str) -> bool {
    let between = name
        .strip_prefix("vp64-package-")
        .and_then(|rest| rest.strip_suffix(".json"));
    name == PACKAGE_FILE_NAME
        || between.is_some_and(|between| {
            !between.is_empty()
                && between
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        })
}

/// The format this reads, and the reader it is by the format's own count: a file can ask for a
/// higher one.
const FORMAT: u64 = 1;
const READER: u64 = 1;

/// In a zip, the files for the DLL's folder and the changed files of Vox Populi.
pub(crate) const PAYLOAD_FOLDER: &str = "payload";
pub(crate) const CHANGES_FOLDER: &str = "vpfix";

/// The files without which there is nothing to place: the Core places the pack by them.
const PROXY: &str = "CvGameCore_Expansion2.dll";
const REQUIRED: [&str; 3] = [
    PROXY,
    civ5vp_core::PROXY_INI_FILE_NAME,
    "VP64/manifest.json",
];

/// The most presets read, and the longest title, help and option text of one.
const PRESETS: usize = 12;
const TITLE: usize = 60;
const HELP: usize = 1000;
const OPTION_TEXT: usize = 200;

/// The most headers, and defines for one, a release's DLL is compiled by.
const MARKERS: usize = 200;

/// The longest text on the 64-bit choice.
const ABOUT: usize = 600;

/// The longest address of a page.
const PAGE: usize = 200;

/// The most lines a new options file begins with, and their longest.
const HEAD_LINES: usize = 12;
const HEAD_LINE: usize = 200;

/// The most graphics settings a release holds down.
const GRAPHICS_CAPS: usize = 8;

/// The widest range an option without one is given.
const WIDEST: i32 = 999_999_999;

/// Which release the file is of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReleaseName {
    pub(crate) label: String,
    /// As a tag: `Release-5.5.1`.
    pub(crate) vp_release: String,
}

/// A file read.
#[derive(Debug, Clone)]
pub(crate) struct Described {
    pub(crate) name: ReleaseName,
    pub(crate) package: Arc<Patch64Package>,
    /// The optimisation profile's file name and SHA-256, where it names one.
    pub(crate) profile: Option<(String, String)>,
    /// Why its options could not be read, where they could not: it installs without a list.
    pub(crate) options_problem: Option<String>,
    /// What else of it is left out, and why, one line each: the release installs without it.
    pub(crate) left_out: Vec<String>,
}

/// Why a file was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unread {
    /// It asks for a newer reader; which release it is of, as far as it says, and whether that
    /// release says an older reader can take its installer instead.
    NeedsNewerLauncher {
        name: Option<ReleaseName>,
        installer_serves: bool,
    },
    /// It is not what the format says, for this reason.
    Unusable(String),
}

impl From<String> for Unread {
    fn from(why: String) -> Self {
        Self::Unusable(why)
    }
}

/// The address of a file on the release, by its name.
pub(crate) type AssetUrl<'a> = &'a dyn Fn(&str) -> Option<String>;

/// Read `text`. `asset_url` gives the address of a file on the same release by its name, and
/// is not asked for a pack already in the game (`None`).
pub(crate) fn read(text: &str, asset_url: Option<AssetUrl<'_>>) -> Result<Described, Unread> {
    let json: Value = serde_json::from_str(text).map_err(|error| format!("not JSON: {error}"))?;
    let format = json["format"]
        .as_u64()
        .ok_or_else(|| format!("format {}", json["format"]))?;
    // Said for every later format too, so a release can ask for a newer reader without taking
    // itself away from the older ones.
    let installer_serves = json["older_readers"].as_str() == Some("installer");
    let needs = json["needs_reader"]
        .as_u64()
        .filter(|needs| *needs > 0)
        .ok_or_else(|| format!("needs_reader {}", json["needs_reader"]));
    if format > FORMAT || needs.as_ref().is_ok_and(|needs| *needs > READER) {
        return Err(Unread::NeedsNewerLauncher {
            name: release_name(&json).ok(),
            installer_serves,
        });
    }
    needs?;
    if format != FORMAT {
        return Err(format!("format {format}").into());
    }
    let name = release_name(&json)?;
    // A switch this does not know how to set is a newer launcher's too.
    let Some(switch) = switch_keys(&json["switch"])? else {
        return Err(Unread::NeedsNewerLauncher {
            name: Some(name),
            installer_serves,
        });
    };

    let mut left_out = Vec::new();
    let mut zips = Vec::new();
    let mut profile = None;
    for package in list(&json, "packages")? {
        let Some((zip, its_profile)) = package_zip(package, asset_url)? else {
            left_out.push(format!("a package of variant {}", package["variant"]));
            continue;
        };
        if zips
            .iter()
            .any(|other: &Patch64PackageZip| other.forty_three_civs == zip.forty_three_civs)
        {
            return Err("two packages of one variant".to_owned().into());
        }
        zips.push(zip);
        profile = profile.or(its_profile);
    }
    if zips.is_empty() {
        return Err("no packages".to_owned().into());
    }

    let mut file_changes = Vec::new();
    if !json["file_changes"].is_null() {
        for change in list(&json, "file_changes")? {
            file_changes.push(file_change(change)?);
        }
    }
    let file_changes_dlls = if json["file_changes_dlls"].is_null() {
        zips.iter()
            .flat_map(|zip| zip.accepted_dlls.clone())
            .collect()
    } else {
        hashes(&json["file_changes_dlls"], "file_changes_dlls")?
    };

    let (options, options_problem) = match option_groups(&json, &mut left_out) {
        Ok(options) => (options, None),
        Err(why) => (Vec::new(), Some(why)),
    };
    let presets = presets(&json["presets"], &options, &mut left_out);
    let dll_build = dll_build(&json["dll_build"]);
    let package = Patch64Package {
        label: name.label.clone(),
        vp_release: name.vp_release.clone(),
        text: text.to_owned(),
        zips,
        options,
        presets,
        dll_build_unread: dll_build.is_err(),
        dll_build: field("dll_build", dll_build, &mut left_out),
        about: field("about", about(&json["about"]), &mut left_out),
        issues_page: field(
            "links: issues",
            issues_page(&json["links"]["issues"]),
            &mut left_out,
        ),
        options_file_head: field(
            "options_file_head",
            comment_lines(&json["options_file_head"]),
            &mut left_out,
        ),
        graphics_caps: field(
            "switch: graphics_ini",
            graphics_caps(&json["switch"]["graphics_ini"]),
            &mut left_out,
        ),
        options_live: json["options_live"].as_bool().unwrap_or(false),
        exe_builds: exe_builds(&json["requires"]["exe_builds"])?,
        runtime_minimum: json["requires"]["min_vc_runtime"]
            .as_str()
            .map(str::to_owned),
        switch,
        file_changes,
        file_changes_dlls,
    };
    Ok(Described {
        name,
        package: Arc::new(package),
        profile,
        options_problem,
        left_out,
    })
}

/// A field the release installs without: what it says, or, where it says nothing or something this
/// does not take, what stands for a release without it.
fn field<T: Default>(name: &str, read: Result<T, String>, left_out: &mut Vec<String>) -> T {
    read.unwrap_or_else(|why| {
        left_out.push(format!("{name}: {why}"));
        T::default()
    })
}

fn list<'a>(value: &'a Value, key: &str) -> Result<&'a Vec<Value>, String> {
    value[key]
        .as_array()
        .ok_or_else(|| format!("{key} is not a list"))
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value[key]
        .as_str()
        .filter(|text| !text.is_empty())
        .ok_or_else(|| format!("{key} is {}", value[key]))
}

fn sha256(value: &Value, what: &str) -> Result<String, String> {
    value
        .as_str()
        .filter(|text| is_sha256(text))
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| format!("{what}: {value} is not a SHA-256"))
}

fn hashes(value: &Value, what: &str) -> Result<Vec<String>, String> {
    value
        .as_array()
        .ok_or_else(|| format!("{what} is not a list"))?
        .iter()
        .map(|entry| sha256(entry, what))
        .collect()
}

fn release_name(json: &Value) -> Result<ReleaseName, String> {
    let release = &json["release"];
    let plain = |key: &str| {
        text(release, key).and_then(|name| {
            name.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
                .then(|| name.to_owned())
                .ok_or_else(|| format!("{key} is {name:?}"))
        })
    };
    Ok(ReleaseName {
        label: plain("label")?,
        vp_release: plain("vp_release")?,
    })
}

// ---- paths ---------------------------------------------------------------------------------

/// Whether `path`, written with `/`, is relative, stays in its folder and names nothing
/// Windows would read as something else: a device, a drive, a stream, or another file for a
/// dot or a space at its end.
fn stays_in_its_folder(path: &str) -> bool {
    !path.is_empty() && path.split('/').all(is_plain_name)
}

fn is_plain_name(part: &str) -> bool {
    const DEVICES: [&str; 6] = ["con", "prn", "aux", "nul", "conin$", "conout$"];
    if part.is_empty()
        || part.ends_with(['.', ' '])
        || part
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        return false;
    }
    let stem = part
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_lowercase();
    let numbered = ["com", "lpt"].iter().any(|device| {
        // Windows takes the superscript digits for the plain ones here.
        stem.strip_prefix(device).is_some_and(|rest| {
            let mut number = rest.chars();
            matches!(number.next(), Some('1'..='9' | '¹' | '²' | '³')) && number.next().is_none()
        })
    });
    !DEVICES.contains(&stem.as_str()) && !numbered
}

/// The file's own `path`, written there with `\`, as this installer writes paths.
fn path_of(value: &Value) -> Result<String, String> {
    let path = text(value, "path")?;
    let forward = path.replace('\\', "/");
    if path.contains('/') || !stays_in_its_folder(&forward) {
        return Err(format!("{path:?} is not a path inside its folder"));
    }
    Ok(forward)
}

// ---- the packages --------------------------------------------------------------------------

type NamedHash = (String, String);

/// `None` for a package of a variant this installer has no choice for: it is another player's.
fn package_zip(
    package: &Value,
    asset_url: Option<AssetUrl<'_>>,
) -> Result<Option<(Patch64PackageZip, Option<NamedHash>)>, String> {
    let forty_three_civs = match text(package, "variant")? {
        "std" => false,
        "m43" => true,
        _ => return Ok(None),
    };
    // The Core places a pack by these two names; another would be another way to place it.
    if text(package, "replaces")? != PROXY
        || text(package, "x86_dll_kept_as")? != civ5vp_core::KEPT_DLL_FILE_NAME
    {
        return Err("a package that takes the place of another file".to_owned());
    }
    let asset_name = text(package, "asset")?.to_owned();
    if !is_plain_name(&asset_name) {
        return Err(format!("asset {asset_name:?} is not a file name"));
    }
    let url = match asset_url {
        Some(asset_url) => {
            asset_url(&asset_name).ok_or_else(|| format!("{asset_name} is not on the release"))?
        }
        None => String::new(),
    };
    let accepted_dlls = hashes(&package["x86_dlls"], "x86_dlls")?;
    if accepted_dlls.is_empty() {
        return Err("a package for no DLL".to_owned());
    }
    let mut files: Vec<(String, String)> = Vec::new();
    for file in list(package, "files")? {
        let path = path_of(file)?;
        if text(file, "root")? != "cpdir"
            || text(file, "zip")? != format!("{PAYLOAD_FOLDER}/{path}")
        {
            return Err(format!("{path} is for another place than the DLL's folder"));
        }
        if files
            .iter()
            .any(|(other, _)| other.eq_ignore_ascii_case(&path))
        {
            return Err(format!("{path} is named twice"));
        }
        files.push((path, sha256(&file["sha256"], "a file")?));
    }
    let holds = |name: &str| {
        files
            .iter()
            .any(|(path, _)| path.eq_ignore_ascii_case(name))
    };
    if let Some(missing) = REQUIRED.iter().find(|name| !holds(name)) {
        return Err(format!("a package without {missing}"));
    }
    if holds(civ5vp_core::KEPT_DLL_FILE_NAME) || holds("VP64/vp64-package.json") {
        return Err("a package with a file this installer writes itself".to_owned());
    }
    let profile = &package["profdata"];
    let profile = match (profile["asset"].as_str(), &profile["sha256"]) {
        (Some(asset), sha) => Some((asset.to_owned(), sha256(sha, "profdata")?)),
        (None, _) => None,
    };
    Ok(Some((
        Patch64PackageZip {
            forty_three_civs,
            asset_name,
            asset_url: url,
            size: package["size"]
                .as_u64()
                // The download is held to this length, and to none at 0.
                .filter(|size| *size > 0)
                .ok_or_else(|| format!("size {}", package["size"]))?,
            sha256: sha256(&package["sha256"], "a package")?,
            accepted_dlls,
            files,
        },
        profile,
    )))
}

// ---- the changed files of Vox Populi -------------------------------------------------------

fn file_change(change: &Value) -> Result<Patch64FileChange, String> {
    let path = path_of(change)?;
    let root = match text(change, "root")? {
        "mods" => Patch64FileRoot::Mods,
        "game_dlc" => Patch64FileRoot::Dlc,
        "mygames_text" => Patch64FileRoot::Text,
        other => return Err(format!("{path} is for {other:?}")),
    };
    let from = text(change, "zip")?
        .strip_prefix(CHANGES_FOLDER)
        .and_then(|rest| rest.strip_prefix('/'))
        .filter(|from| stays_in_its_folder(from))
        .ok_or_else(|| format!("{path} is not in {CHANGES_FOLDER}"))?
        .to_owned();
    let before = match &change["sha256_before"] {
        Value::Null => None,
        before => Some(sha256(before, &path)?),
    };
    let modpack_ui_copy = match &change["modpack_ui_copy"] {
        Value::Null => None,
        copy => Some(
            copy.as_str()
                .filter(|name| is_plain_name(name))
                .ok_or_else(|| format!("{path}: modpack_ui_copy {copy}"))?
                .to_owned(),
        ),
    };
    let why = change["why"].as_str().unwrap_or_default().trim();
    // Numbers only: they go into a comment line of the proxy's settings.
    let pull_requests = if why.to_ascii_lowercase().starts_with("own") {
        Vec::new()
    } else {
        why.split(',')
            .map(|request| request.trim().trim_start_matches('#').trim().to_owned())
            .filter(|request| (1..=9).contains(&request.len()))
            .filter(|request| request.bytes().all(|byte| byte.is_ascii_digit()))
            .collect()
    };
    Ok(Patch64FileChange {
        root,
        after: sha256(&change["sha256_after"], &path)?,
        path,
        before,
        modpack_ui_copy,
        from,
        pull_requests,
    })
}

// ---- the switch and the game builds --------------------------------------------------------

/// The keys the switch sets; `None` for a switch that does something this installer's does not.
fn switch_keys(switch: &Value) -> Result<Option<Patch64SwitchKeys>, String> {
    let config = &switch["config_ini"];
    let names = |value: &Value, what: &str| -> Result<Vec<String>, String> {
        value
            .as_array()
            .ok_or_else(|| format!("switch: {what} is not a list"))?
            .iter()
            .map(|key| {
                key.as_str()
                    .filter(|key| is_key(key))
                    .map(str::to_owned)
                    .ok_or_else(|| format!("switch: {what} names {key}"))
            })
            .collect()
    };
    let section = text(config, "section")?;
    let on = config["on"]
        .as_object()
        .filter(|on| !on.is_empty() && on.keys().all(|key| is_key(key)))
        .ok_or("switch: no keys of config.ini")?;
    if !is_key(section) {
        return Err(format!("switch: section {section:?}"));
    }
    let options = &switch["vp64options_ini"];
    let renderer_only = options["on"].as_object().is_some_and(|on| {
        on.len() == 1 && on.get("ServerRenderer").and_then(Value::as_i64) == Some(1)
    });
    let known = on.values().all(|value| value.as_str() == Some("1"))
        && options["section"].as_str() == Some("Renderer")
        && renderer_only
        && switch["vpproxy_ini"]["on"] == serde_json::json!(["mode=on"])
        && switch["vpproxy_ini"]["off"] == serde_json::json!(["mode=off"]);
    if !known {
        return Ok(None);
    }
    // The file's object has no order of its own: the keys known here go in the order the
    // patch's helper writes them, any other after them.
    let usual = Patch64SwitchKeys::default().ours;
    let mut ours: Vec<String> = on.keys().cloned().collect();
    ours.sort_by_key(|key| {
        usual
            .iter()
            .position(|other| other == key)
            .unwrap_or(usual.len())
    });
    let former = names(&config["former"], "former")?;
    if former.iter().any(|key| ours.contains(key)) {
        return Err("switch: a key both set and put back".to_owned());
    }
    Ok(Some(Patch64SwitchKeys {
        section: section.to_owned(),
        former,
        stock_on: names(&config["stock_off"], "stock_off")?,
        ours,
    }))
}

fn is_key(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.len() <= 64
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The settings of `GraphicsSettingsDX11.ini` the release holds down: keys of that file, each with
/// the highest value it may have.
fn graphics_caps(value: &Value) -> Result<Patch64GraphicsCaps, String> {
    if value.is_null() {
        return Ok(Patch64GraphicsCaps::default());
    }
    let section = text(value, "section")?;
    let highest = value["max"]
        .as_object()
        .filter(|highest| highest.len() <= GRAPHICS_CAPS)
        .ok_or("no list of keys")?;
    if !is_key(section) {
        return Err(format!("section {section:?}"));
    }
    let highest = highest
        .iter()
        .map(|(key, cap)| {
            cap.as_u64()
                .and_then(|cap| u32::try_from(cap).ok())
                .filter(|cap| is_key(key) && (1..=WIDEST.unsigned_abs()).contains(cap))
                .map(|cap| (key.clone(), cap))
                .ok_or_else(|| format!("{key} = {cap}"))
        })
        .collect::<Result<_, _>>()?;
    Ok(Patch64GraphicsCaps {
        section: section.to_owned(),
        highest,
    })
}

/// Every build the file names runs the patch: it lists no other.
fn exe_builds(builds: &Value) -> Result<Vec<KnownExeBuild>, String> {
    let number = |build: &Value, key: &str| {
        build[key]
            .as_u64()
            .and_then(|number| u32::try_from(number).ok())
            .ok_or_else(|| format!("a game build with {key} {}", build[key]))
    };
    builds
        .as_array()
        .filter(|builds| !builds.is_empty())
        .ok_or("no game builds")?
        .iter()
        .map(|build| {
            Ok(KnownExeBuild {
                steam_build: text(build, "steam_build")?.to_owned(),
                time_date_stamp: number(build, "time_date_stamp")?,
                size_of_image: number(build, "size_of_image")?,
                ready: true,
            })
        })
        .collect()
}

// ---- the options ---------------------------------------------------------------------------

/// The options by section, in the file's order, each under the one it needs. One that cannot be
/// shown as the file says is left out, its reason in `left_out`, and the rest stay.
fn option_groups(
    json: &Value,
    left_out: &mut Vec<String>,
) -> Result<Vec<Patch64OptionGroup>, String> {
    if json["options"].is_null() {
        return Ok(Vec::new());
    }
    let locked = &json["switch"]["vp64options_ini"];
    let mut sections: Vec<String> = Vec::new();
    let mut options: BTreeMap<String, (usize, Patch64Option)> = BTreeMap::new();
    for (at, entry) in list(json, "options")?.iter().enumerate() {
        let mut option = match option(entry) {
            Ok(option) => option,
            Err(why) => {
                left_out.push(why);
                continue;
            }
        };
        option.locked = locked["section"].as_str() == Some(option.section.as_str())
            && !locked["on"][option.key.as_str()].is_null();
        if options.contains_key(&option.key) {
            left_out.push(format!("option {}: named twice", option.key));
            continue;
        }
        if !sections.contains(&option.section) {
            sections.push(option.section.clone());
        }
        options.insert(option.key.clone(), (at, option));
    }
    // Depth-first from the options that need none; one left over needs an option that is not
    // there, is in another section, or needs itself.
    let mut order: Vec<(usize, Patch64Option)> = options.into_values().collect();
    order.sort_by_key(|(at, _)| *at);
    let mut left: Vec<Patch64Option> = order.into_iter().map(|(_, option)| option).collect();
    let mut groups = Vec::new();
    for section in sections {
        let mut placed: Vec<Patch64Option> = Vec::new();
        let mut parents: Vec<Option<String>> = vec![None];
        while let Some(parent) = parents.last().cloned() {
            let next = left
                .iter()
                .position(|option| option.section == section && option.needs == parent);
            match next {
                Some(at) => {
                    let mut option = left.remove(at);
                    option.depth = u8::try_from(parents.len()).unwrap_or(u8::MAX);
                    parents.push(Some(option.key.clone()));
                    placed.push(option);
                }
                None => {
                    parents.pop();
                }
            }
        }
        if !placed.is_empty() {
            groups.push(Patch64OptionGroup {
                section,
                options: placed,
            });
        }
    }
    left_out.extend(left.iter().map(|stray| {
        format!(
            "option {}: it needs {}, which is not in its section",
            stray.key,
            stray.needs.as_deref().unwrap_or_default()
        )
    }));
    Ok(groups)
}

fn option(entry: &Value) -> Result<Patch64Option, String> {
    let key = text(entry, "key")?.to_owned();
    let section = text(entry, "section")?.to_owned();
    if !is_key(&key) || !is_key(&section) {
        return Err(format!("option [{section:?}] {key:?}"));
    }
    let bad = |what: &str| format!("option {key}: {what}");
    let whole = |value: &Value| value.as_i64().and_then(|number| i32::try_from(number).ok());
    // One that says no limit has none; one this cannot read is not the same.
    let limit = |field: &str, none: i32| match &entry[field] {
        Value::Null => Ok(none),
        value => whole(value).ok_or_else(|| bad(&format!("{field} is {value}"))),
    };
    let min = limit("min", -WIDEST)?;
    let max = limit("max", WIDEST)?;
    let (default, shipped) = (&entry["default"], &entry["shipped"]);
    let mut option = Patch64Option {
        title: text(entry, "title").map_or_else(|_| key.clone(), str::to_owned),
        help: entry["help"]
            .as_str()
            .unwrap_or_default()
            .replace("\r\n", "\n"),
        default: 0,
        installs_as: None,
        min,
        max,
        offer: whole(&entry["offer"]).filter(|offer| (min..=max).contains(offer)),
        kind: Patch64OptionKind::Switch,
        depth: 1,
        needs: ["needs", "parent"]
            .iter()
            .find_map(|field| entry[*field].as_str())
            .map(str::to_owned),
        locked: false,
        main_switch: entry["main_switch"].as_bool().unwrap_or(false),
        section,
        key: key.clone(),
    };
    // A text is on or off here: on is the text it has by default.
    if let Some(text) = default.as_str() {
        if text.contains(['"', '\r', '\n']) {
            return Err(bad("its text cannot be written"));
        }
        option.default = i32::from(!text.is_empty());
        option.installs_as = shipped
            .as_str()
            .map(|value| i32::from(!value.is_empty()))
            .filter(|value| *value != option.default);
        (option.min, option.max) = (0, 1);
        option.kind = Patch64OptionKind::Text {
            on_text: text.to_owned(),
        };
        return Ok(option);
    }
    option.default = whole(default).ok_or_else(|| bad("no default"))?;
    if min > max || !(min..=max).contains(&option.default) {
        return Err(bad("its default is outside its range"));
    }
    option.installs_as = whole(shipped).filter(|value| *value != option.default);
    if option
        .installs_as
        .is_some_and(|value| !(min..=max).contains(&value))
    {
        return Err(bad("it ships with a value outside its range"));
    }
    if entry["kind"].as_str() == Some("bool") && (min, max) == (0, 1) {
        return Ok(option);
    }
    let mut choices = Vec::new();
    for value in entry["values"].as_array().into_iter().flatten() {
        let (Some(low), Some(high), Some(caption)) =
            (whole(&value[0]), whole(&value[1]), value[2].as_str())
        else {
            return Err(bad("a value line it cannot read"));
        };
        if low > high || low < min || high > max {
            return Err(bad("a value line outside its range"));
        }
        choices.push(Patch64ValueChoice {
            low,
            high,
            caption: caption.to_owned(),
        });
    }
    if choices.is_empty() {
        choices.push(Patch64ValueChoice {
            low: min,
            high: max,
            caption: format!("{min} to {max}"),
        });
    }
    option.kind = Patch64OptionKind::Choice(choices);
    Ok(option)
}

/// How the release's x64 DLL was compiled: a version, and names. A header is a file name and a
/// define a plain name of the patch's own, so nothing here can be another switch of the compiler.
fn dll_build(value: &Value) -> Result<Option<Patch64DllBuild>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let llvm = text(value, "llvm")?;
    if llvm.len() > 20 || !llvm.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return Err(format!("llvm {llvm:?}"));
    }
    let is_header = |name: &str| {
        name.strip_suffix(".h").is_some_and(|stem| {
            (1..=64).contains(&stem.len())
                && stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    };
    let is_define = |name: &str| {
        name.strip_prefix("VP64_").is_some_and(|rest| {
            (1..=60).contains(&rest.len())
                && rest
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        })
    };
    let rows = list(value, "marker_defines")?;
    if rows.len() > MARKERS {
        return Err(format!("more than {MARKERS} rows of marker_defines"));
    }
    let marker_defines = rows
        .iter()
        .map(|row| {
            let header = row[0].as_str().filter(|header| is_header(header))?;
            let defines = row[1]
                .as_array()
                .filter(|defines| (1..=MARKERS).contains(&defines.len()))?
                .iter()
                .map(|define| define.as_str().filter(|define| is_define(define)))
                .map(|define| define.map(str::to_owned))
                .collect::<Option<Vec<String>>>()?;
            Some((header.to_owned(), defines))
        })
        .zip(rows)
        .map(|(read, row)| read.ok_or_else(|| format!("marker_defines names {row}")))
        .collect::<Result<_, _>>()?;
    Ok(Some(Patch64DllBuild {
        llvm: llvm.to_owned(),
        marker_defines,
    }))
}

/// The release's words about itself.
fn about(value: &Value) -> Result<Option<String>, String> {
    match value {
        Value::Null => Ok(None),
        _ => plain_line(value, ABOUT)
            .map(Some)
            .ok_or_else(|| "not a plain line of text".to_owned()),
    }
}

/// The issues of a repository on GitHub, or a page under them, for the player to open: nothing
/// here goes there. No other page of a repository, as a file can be downloaded from those.
fn issues_page(value: &Value) -> Result<Option<String>, String> {
    if value.is_null() {
        return Ok(None);
    }
    value
        .as_str()
        .filter(|page| page.len() <= PAGE)
        // Behind the address's own two parts and the repository's two.
        .filter(|page| page.split('/').nth(5) == Some("issues"))
        .filter(|page| {
            page.strip_prefix("https://github.com/")
                .is_some_and(|path| {
                    path.split('/').all(|part| {
                        !part.is_empty()
                            && !part.starts_with('.')
                            && part
                                .chars()
                                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
                    })
                })
        })
        .map(|page| Some(page.to_owned()))
        .ok_or_else(|| format!("{value} is not the issues of a repository on GitHub"))
}

/// The lines a new options file begins with: comments, so that nothing in them can be a setting.
fn comment_lines(value: &Value) -> Result<Vec<String>, String> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    let lines = value.as_array().ok_or("not a list")?;
    if lines.len() > HEAD_LINES {
        return Err(format!("more than {HEAD_LINES} lines"));
    }
    lines
        .iter()
        .map(|line| {
            line.as_str()
                .filter(|line| line.starts_with(';') && line.len() <= HEAD_LINE)
                .filter(|line| line.bytes().all(|byte| (b' '..=b'~').contains(&byte)))
                .map(str::to_owned)
                .ok_or_else(|| format!("{line} is not a comment line"))
        })
        .collect()
}

// ---- the presets ---------------------------------------------------------------------------

/// Every preset that can be set as it says, in the file's order. One that cannot is left out
/// whole, its reason in `left_out`: a part of a preset would be another preset.
fn presets(
    value: &Value,
    options: &[Patch64OptionGroup],
    left_out: &mut Vec<String>,
) -> Vec<Patch64Preset> {
    let entries = match value {
        Value::Null => return Vec::new(),
        Value::Array(entries) => entries,
        _ => {
            left_out.push("the presets: not a list".to_owned());
            return Vec::new();
        }
    };
    let mut presets: Vec<Patch64Preset> = Vec::new();
    for (at, entry) in entries.iter().enumerate() {
        let read = preset(entry, options).and_then(|preset| {
            if presets.len() == PRESETS {
                Err(format!("more than {PRESETS} presets"))
            } else if presets.iter().any(|other| other.id == preset.id) {
                Err("another has the same id".to_owned())
            } else {
                Ok(preset)
            }
        });
        match read {
            Ok(preset) => presets.push(preset),
            Err(why) => left_out.push(format!("preset {}: {why}", at + 1)),
        }
    }
    presets
}

fn preset(entry: &Value, options: &[Patch64OptionGroup]) -> Result<Patch64Preset, String> {
    let id = text(entry, "id")?;
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    if id.len() > 64 || !id.chars().all(plain) {
        return Err(format!("id {id:?}"));
    }
    let mut values = Vec::new();
    for (key, value) in entry["values"].as_object().ok_or("no values")? {
        // `null`: the preset leaves this option as the player has it, also one this launcher does not know.
        if value.is_null() {
            continue;
        }
        let option = options
            .iter()
            .flat_map(|group| &group.options)
            .find(|option| option.key == *key)
            .ok_or_else(|| format!("{key:?} is not an option of the release"))?;
        if option.locked {
            return Err(format!("{key} is set by the switch"));
        }
        values.push((key.clone(), preset_value(value, option)?));
    }
    if values.is_empty() {
        return Err("it sets nothing".to_owned());
    }
    Ok(Patch64Preset {
        id: id.to_owned(),
        title: plain_line(&entry["title"], TITLE).ok_or("no plain title")?,
        help: plain_line(&entry["help"], HELP).ok_or("no plain help")?,
        values,
    })
}

/// The value a preset gives `option`.
fn preset_value(value: &Value, option: &Patch64Option) -> Result<Patch64PresetValue, String> {
    let refused = || format!("{} = {value}", option.key);
    match (value, &option.kind) {
        (Value::String(text), Patch64OptionKind::Text { .. }) => {
            let writes = text.chars().count() <= OPTION_TEXT
                && !text.chars().any(|c| c.is_control() || c == '"');
            writes
                .then(|| Patch64PresetValue::Text(text.clone()))
                .ok_or_else(refused)
        }
        (_, Patch64OptionKind::Text { .. }) => Err(refused()),
        _ => value
            .as_i64()
            .and_then(|number| i32::try_from(number).ok())
            .filter(|number| (option.min..=option.max).contains(number))
            .map(Patch64PresetValue::Number)
            .ok_or_else(refused),
    }
}

/// One line of the release's words to show as they are: not empty, not too long, and with
/// nothing in it that looks like an address to go to.
fn plain_line(value: &Value, longest: usize) -> Option<String> {
    let line = value.as_str()?.trim();
    let lower = line.to_ascii_lowercase();
    let plain = !line.is_empty()
        && line.chars().count() <= longest
        && !line.chars().any(char::is_control)
        && !lower.contains("://")
        && !lower.contains("www.");
    plain.then(|| line.to_owned())
}

// ---- the zip -------------------------------------------------------------------------------

/// The files a zip of `package` holds, by their names in it, and the SHA-256 of each.
fn expected(package: &Patch64Package, zip: &Patch64PackageZip) -> BTreeMap<String, String> {
    let payload = zip
        .files
        .iter()
        .map(|(path, sha)| (format!("{PAYLOAD_FOLDER}/{path}"), sha.clone()));
    let changes = package.file_changes.iter().map(|change| {
        (
            format!("{CHANGES_FOLDER}/{}", change.from),
            change.after.clone(),
        )
    });
    payload.chain(changes).collect()
}

/// Whether every file of the zip lies under `folder`, whole.
pub(crate) fn verify(
    folder: &Path,
    package: &Patch64Package,
    zip: &Patch64PackageZip,
) -> Result<(), String> {
    for (name, sha) in expected(package, zip) {
        let path = folder.join(&name);
        let found =
            sha256_of_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        if found != sha {
            return Err(format!("{}: SHA-256 {found}, listed {sha}", path.display()));
        }
    }
    Ok(())
}

/// Unpack `archive` into `folder`, a new one: the files `package` names, all of them and no
/// other, each checked.
pub(crate) fn unpack(
    archive: &Path,
    folder: &Path,
    package: &Patch64Package,
    zip: &Patch64PackageZip,
) -> Result<(), String> {
    let mut file =
        fs::File::open(archive).map_err(|error| format!("{}: {error}", archive.display()))?;
    let mut wanted = expected(package, zip);
    let members = zip::members(&mut file)?;
    for member in members.iter().filter(|member| !member.is_directory()) {
        // Only a name the release lists is written, and those were checked to stay inside.
        if wanted.remove(&member.name).is_none() {
            return Err(format!(
                "{} is not listed, or twice in the zip",
                member.name
            ));
        }
        let to = folder.join(&member.name);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("create {}: {error}", parent.display()))?;
        }
        zip::write_member(&mut file, member, &to)?;
    }
    if let Some(missing) = wanted.keys().next() {
        return Err(format!("{missing} is not in the zip"));
    }
    verify(folder, package, zip)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
pub(crate) mod tests {
    use serde_json::json;
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::zip::tests::zip_of;

    fn sha(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    pub(crate) const DLL: &str = "68737006f15cc86f8a5f322f6ca0bbee999162a87837379d2d60d59228645d62";

    /// The files of the sample's zip: a manifest the pack's reader takes, and stand-ins.
    fn zip_files() -> Vec<(&'static str, Vec<u8>)> {
        let manifest = json!({"format": 1, "x86_dlls": [{"sha256": DLL}]}).to_string();
        vec![
            ("payload/CvGameCore_Expansion2.dll", b"proxy".to_vec()),
            ("payload/VP64/manifest.json", manifest.into_bytes()),
            ("payload/vp64helper.exe", b"helper".to_vec()),
            ("payload/vpproxy.ini", b"mode=on\r\n".to_vec()),
            ("vpfix/UI_bc1/Options/OptionsMenu.lua", b"changed".to_vec()),
        ]
    }

    pub(crate) fn sample_zip() -> Vec<u8> {
        let files = zip_files();
        let files: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(name, bytes)| (*name, bytes.as_slice()))
            .collect();
        zip_of(&files, true)
    }

    /// A file as a release has it, small.
    pub(crate) fn sample() -> Value {
        let zip = sample_zip();
        let files: Vec<Value> = zip_files()
            .iter()
            .filter_map(|(name, bytes)| {
                let path = name.strip_prefix("payload/")?.replace('/', "\\");
                Some(json!({"zip": name, "root": "cpdir", "path": path,
                    "sha256": sha(bytes), "size": bytes.len()}))
            })
            .collect();
        json!({
            "format": 1,
            "needs_reader": 1,
            "a field of a later format": {"ignored": true},
            "release": {"label": "0.1b10", "vp_release": "Release-5.5.1"},
            "requires": {
                "exe_builds": [{"steam_build": "26577625", "time_date_stamp": 1_794_343_805,
                    "size_of_image": 104_472_576}],
                "min_vc_runtime": "14.43.34808"
            },
            "packages": [{
                "variant": "std", "asset": "VP64-Package-std.zip",
                "size": zip.len(), "sha256": sha(&zip), "x86_dlls": [DLL],
                "x86_dll_kept_as": "CvGameCore_Expansion2_x86.dll",
                "replaces": "CvGameCore_Expansion2.dll",
                "profdata": {"asset": "vp64-cd49e5a20.profdata", "sha256": DLL},
                "files": files
            }],
            "file_changes": [{
                "root": "game_dlc", "path": "UI_bc1\\Options\\OptionsMenu.lua",
                "sha256_before": sha(b"before"), "sha256_after": sha(b"changed"),
                "modpack_ui_copy": null, "zip": "vpfix/UI_bc1/Options/OptionsMenu.lua",
                "why": "#13840, #13841"
            }],
            "switch": {
                "config_ini": {"section": "DisableSystems", "former": ["Waves"],
                    "stock_off": ["OverlayDebug"],
                    "on": {"Decal": "1", "Haze": "1", "OverlayDebug": "1"}},
                "vp64options_ini": {"section": "Renderer", "on": {"ServerRenderer": 1}},
                "vpproxy_ini": {"on": ["mode=on"], "off": ["mode=off"]}
            },
            "options": [
                option("Renderer", "ServerUnits", "ServerRenderer", 0, 1),
                option("Renderer", "ServerRenderer", "", 0, 0),
                {"section": "Renderer", "key": "Radius", "title": "Radius", "help": "h",
                 "kind": "int", "default": -1, "shipped": -1, "min": -1, "max": 128,
                 "values": [[-1, -1, "-1 = all"], [0, 128, "0 to 128 = rings"]]},
                {"section": "Shell", "key": "Prefix", "title": "Prefix", "help": "h",
                 "kind": "text", "default": "[VP64] ", "shipped": "[VP64] ",
                 "min": null, "max": null, "values": []},
                {"section": "Shell", "key": "Later", "title": "Later", "help": "h",
                 "kind": "slider", "default": 5, "shipped": 6, "min": 0, "max": 9, "offer": 7}
            ],
            "options_live": true,
            "presets": [
                {"id": "quiet", "title": "Quiet", "help": "Few of the extras.",
                 "values": {"ServerUnits": 0, "Radius": 0, "Prefix": "", "Later": null,
                            "ServerRenderer": null, "NotInThisLauncher": null}},
                {"id": "full", "title": "Full", "help": "All of the extras.",
                 "values": {"ServerUnits": 1, "Radius": -1, "Prefix": "[64] "}}
            ]
        })
    }

    fn option(section: &str, key: &str, parent: &str, default: i32, shipped: i32) -> Value {
        json!({"section": section, "key": key, "title": key, "help": "a\r\nb", "kind": "bool",
            "default": default, "shipped": shipped, "min": 0, "max": 1, "needs": null,
            "parent": if parent.is_empty() { Value::Null } else { json!(parent) },
            "main_switch": key == "ServerUnits", "values": []})
    }

    fn read_sample(json: &Value) -> Result<Described, Unread> {
        read(
            &json.to_string(),
            Some(&|name| Some(format!("https://x/{name}"))),
        )
    }

    #[test]
    fn a_releases_file_is_read() {
        let described = read_sample(&sample()).unwrap();
        assert_eq!(described.name.label, "0.1b10");
        assert_eq!(
            described.profile.unwrap().0,
            "vp64-cd49e5a20.profdata".to_owned()
        );
        assert_eq!(described.options_problem, None);
        let package = described.package;
        assert!(package.options_live);
        assert!(package.zip(true).is_none());
        let zip = package.zip(false).unwrap();
        assert_eq!(zip.asset_url, "https://x/VP64-Package-std.zip");
        assert!(
            zip.files
                .iter()
                .any(|(path, _)| path == "VP64/manifest.json")
        );
        assert!(package.exe_builds[0].ready);
        // The keys known here in the helper's order, whatever the file's.
        assert_eq!(package.switch.ours, ["OverlayDebug", "Decal", "Haze"]);
        assert_eq!(package.switch.former, ["Waves"]);
        let change = &package.file_changes[0];
        assert_eq!(change.path, "UI_bc1/Options/OptionsMenu.lua");
        assert_eq!(change.pull_requests, ["13840", "13841"]);
        let mut lines = sample();
        lines["file_changes"][0]["why"] = json!("#1, 2\r\nmode=off");
        let lines = read_sample(&lines).unwrap().package;
        assert_eq!(lines.file_changes[0].pull_requests, ["1"]);
        // Without a list of its own, the changes are for the DLLs the packages are.
        assert_eq!(package.file_changes_dlls, [DLL]);
    }

    #[test]
    fn the_options_are_a_tree_and_an_unknown_kind_is_a_plain_value() {
        let package = read_sample(&sample()).unwrap().package;
        let keys: Vec<(&str, u8)> = package.options[0]
            .options
            .iter()
            .map(|option| (option.key.as_str(), option.depth))
            .collect();
        assert_eq!(
            keys,
            [("ServerRenderer", 1), ("ServerUnits", 2), ("Radius", 1)]
        );
        let renderer = &package.options[0].options;
        assert!(renderer[0].locked && !renderer[1].locked);
        assert_eq!(renderer[1].installs_as, Some(1));
        assert_eq!(renderer[1].help, "a\nb");
        assert!(renderer[1].main_switch);
        assert!(matches!(&renderer[2].kind, Patch64OptionKind::Choice(lines) if lines.len() == 2));
        let shell = &package.options[1].options;
        assert_eq!(
            shell[0].kind,
            Patch64OptionKind::Text {
                on_text: "[VP64] ".to_owned()
            }
        );
        let Patch64OptionKind::Choice(range) = &shell[1].kind else {
            panic!("{:?}", shell[1].kind)
        };
        assert_eq!((range[0].low, range[0].high), (0, 9));
        assert_eq!(shell[1].installs_as, Some(6));
        assert_eq!((shell[1].offer, shell[0].offer), (Some(7), None));
        let mut json = sample();
        json["options"][4]["offer"] = json!(10);
        let package = read_sample(&json).unwrap().package;
        assert_eq!(
            package.options[1].options[1].offer, None,
            "outside its range"
        );
    }

    #[test]
    fn an_option_that_does_not_hang_together_is_left_out_alone() {
        for (at, field, value) in [
            (0, "parent", json!("NotThere")),
            (0, "parent", json!("ServerUnits")),
            (0, "parent", json!("Prefix")),
            (4, "key", json!("Prefix")),
            (0, "key", json!("two words")),
            (2, "min", json!("-1")),
            (2, "max", json!(128.5)),
            (2, "max", json!(4_000_000_000_u32)),
            (2, "default", json!(400)),
            (2, "shipped", json!(400)),
            (2, "values", json!([[0, 400, "too far"]])),
            (3, "default", json!("a \"quote\"")),
        ] {
            let mut json = sample();
            json.as_object_mut().unwrap().remove("presets");
            json["options"][at][field] = value.clone();
            let described = read_sample(&json).unwrap();
            assert_eq!(described.options_problem, None);
            assert_eq!(described.left_out.len(), 1, "{field} {value}");
            let keys: Vec<&str> = described
                .package
                .options
                .iter()
                .flat_map(|group| &group.options)
                .map(|option| option.key.as_str())
                .collect();
            assert_eq!(keys.len(), 4, "{field} {value}: {keys:?}");
            let left_out = sample()["options"][at]["key"].as_str().unwrap().to_owned();
            assert!(
                !keys.contains(&left_out.as_str()),
                "{field} {value}: {keys:?}"
            );
        }
        // No limit said is none, and words of the file stay on the log's own line.
        let mut json = sample();
        json.as_object_mut().unwrap().remove("presets");
        json["options"][2]["max"] = Value::Null;
        json["options"][2].as_object_mut().unwrap().remove("min");
        json["options"][0]["key"] = json!("two\nlines");
        let described = read_sample(&json).unwrap();
        let radius = &described.package.options[0].options[1];
        assert_eq!((radius.min, radius.max), (-WIDEST, WIDEST));
        assert_eq!(described.left_out, [r#"option ["Renderer"] "two\nlines""#]);

        // What needs an option that is left out goes with it, and so does a preset that sets it.
        let mut json = sample();
        json["options"][1]["default"] = json!("on or off");
        json["options"][1]["kind"] = json!("bool");
        json["options"][1]["section"] = json!("Else");
        let described = read_sample(&json).unwrap();
        assert!(described.package.presets.is_empty());
        assert_eq!(described.left_out.len(), 3, "{:?}", described.left_out);

        let mut json = sample();
        json["options"] = json!("none");
        let described = read_sample(&json).unwrap();
        assert!(described.options_problem.is_some() && described.package.options.is_empty());
    }

    /// How many presets there are and what they are called is the file's: another one in it is
    /// another one here.
    #[test]
    fn the_presets_are_the_files_whatever_they_are() {
        let mut json = sample();
        let described = read_sample(&json).unwrap();
        assert!(described.left_out.is_empty(), "{:?}", described.left_out);
        let presets = &described.package.presets;
        assert_eq!(presets.len(), 2);
        assert_eq!(
            (presets[0].id.as_str(), presets[0].title.as_str()),
            ("quiet", "Quiet")
        );
        let mut values = presets[0].values.clone();
        values.sort_by(|one, other| one.0.cmp(&other.0));
        // One the preset leaves to the player is not among them.
        assert_eq!(
            values,
            [
                ("Prefix".to_owned(), Patch64PresetValue::Text(String::new())),
                ("Radius".to_owned(), Patch64PresetValue::Number(0)),
                ("ServerUnits".to_owned(), Patch64PresetValue::Number(0)),
            ]
        );
        json["presets"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "third", "title": "A third", "help": "h", "values": {"Later": 3}}));
        let presets = &read_sample(&json).unwrap().package.presets;
        assert_eq!(presets[2].title, "A third");

        json.as_object_mut().unwrap().remove("presets");
        let described = read_sample(&json).unwrap();
        assert!(described.package.presets.is_empty() && described.left_out.is_empty());
    }

    #[test]
    fn a_presets_id_can_hold_a_hyphen_and_begin_with_a_digit() {
        for (id, read) in [
            ("low-spec".to_owned(), true),
            ("2026".to_owned(), true),
            ("_a".to_owned(), true),
            ("x".repeat(64), true),
            ("x".repeat(65), false),
            ("low.spec".to_owned(), false),
            ("ü".to_owned(), false),
        ] {
            let mut json = sample();
            json["presets"][1]["id"] = json!(id);
            let presets = read_sample(&json).unwrap().package.presets.clone();
            assert_eq!(presets.iter().any(|preset| preset.id == id), read, "{id}");
        }
    }

    /// A preset that is not what the format says is left out whole, and nothing else is.
    #[test]
    fn a_preset_that_cannot_be_set_is_left_out() {
        for (pointer, value) in [
            ("/id", json!("two words")),
            ("/id", json!("full")),
            ("/title", json!("")),
            ("/title", json!("two\nlines")),
            ("/title", json!("x".repeat(TITLE + 1))),
            ("/title", json!("see https://x.example")),
            ("/help", json!(5)),
            ("/help", json!("go to www.x.example")),
            ("/values", json!([])),
            ("/values", json!({})),
            ("/values", json!({"Later": null})),
            ("/values", json!({"NotThere": 1})),
            ("/values", json!({"ServerRenderer": 0})),
            ("/values", json!({"ServerUnits": 2})),
            ("/values", json!({"ServerUnits": "1"})),
            ("/values", json!({"ServerUnits": 0.5})),
            ("/values", json!({"Radius": 129})),
            ("/values", json!({"Prefix": 1})),
            ("/values", json!({"Prefix": "a \"quote\""})),
            ("/values", json!({"Prefix": "a\r\nServerUnits = 0"})),
        ] {
            let mut json = sample();
            *json["presets"][1].pointer_mut(pointer).unwrap() = value.clone();
            if value == json!("full") {
                json["presets"][0]["id"] = value.clone();
            }
            let described = read_sample(&json).unwrap();
            assert_eq!(described.package.presets.len(), 1, "{pointer} = {value}");
            assert_eq!(described.left_out.len(), 1, "{pointer} = {value}");
            assert_eq!(described.options_problem, None);
            assert_eq!(described.package.options.len(), 2);
        }
        let mut many = sample();
        many["presets"] = (0..=PRESETS)
            .map(|at| json!({"id": format!("p{at}"), "title": "t", "help": "h", "values": {"Later": 1}}))
            .collect();
        assert_eq!(read_sample(&many).unwrap().package.presets.len(), PRESETS);
        let mut no_list = sample();
        no_list["presets"] = json!("none");
        assert!(read_sample(&no_list).unwrap().package.presets.is_empty());
    }

    #[test]
    fn a_file_for_a_newer_reader_is_not_read() {
        let newer = |change: &dyn Fn(&mut Value)| {
            let mut json = sample();
            change(&mut json);
            matches!(read_sample(&json),
                Err(Unread::NeedsNewerLauncher { name: Some(name), installer_serves: false })
                if name.label == "0.1b10")
        };
        assert!(newer(&|json| json["format"] = json!(2)));
        assert!(newer(&|json| json["needs_reader"] = json!(2)));
        assert!(newer(&|json| {
            json["format"] = json!(2);
            json["packages"] = json!("another shape");
        }));
        // A switch that does more than this one can.
        assert!(newer(&|json| {
            json["switch"]["vpproxy_ini"]["on"] = json!(["mode=on", "other=1"]);
        }));
        assert!(newer(&|json| {
            json["switch"]["config_ini"]["on"]["Decal"] = json!("2");
        }));
    }

    #[test]
    fn a_file_that_is_not_what_the_format_says_is_refused() {
        let cases: Vec<(&str, Value)> = vec![
            ("/format", json!("1")),
            ("/format", json!(0)),
            ("/needs_reader", json!(0)),
            ("/release/label", json!("a/b")),
            ("/packages", json!([])),
            ("/packages/0/variant", json!("other")),
            ("/packages/0/sha256", json!("123")),
            ("/packages/0/size", json!("big")),
            ("/packages/0/size", json!(0)),
            ("/packages/0/asset", json!("../x.zip")),
            ("/packages/0/replaces", json!("d3d11.dll")),
            ("/packages/0/x86_dll_kept_as", json!("other.dll")),
            ("/packages/0/x86_dlls", json!([])),
            ("/packages/0/files/0/root", json!("game")),
            ("/packages/0/files/0/path", json!("..\\evil.dll")),
            ("/packages/0/files/0/path", json!("C:\\evil.dll")),
            ("/packages/0/files/0/path", json!("\\evil.dll")),
            ("/packages/0/files/0/path", json!("nul.txt")),
            ("/packages/0/files/0/path", json!("VP64/manifest.json")),
            ("/packages/0/files/0/path", json!("VP64\\manifest.json")),
            ("/packages/0/files/0/zip", json!("payload/other.dll")),
            ("/packages/0/files/3/path", json!("another.ini")),
            ("/file_changes/0/root", json!("game")),
            ("/file_changes/0/path", json!("UI_bc1\\..\\x.lua")),
            ("/file_changes/0/zip", json!("payload/x.lua")),
            ("/file_changes/0/zip", json!("vpfix/../x.lua")),
            ("/file_changes/0/sha256_before", json!("")),
            ("/file_changes/0/sha256_after", Value::Null),
            ("/file_changes/0/modpack_ui_copy", json!("..\\x.lua")),
            ("/file_changes/0/modpack_ui_copy", json!("CONIN$")),
            ("/file_changes/0/modpack_ui_copy", json!("conout$.lua")),
            ("/file_changes/0/modpack_ui_copy", json!("com9.lua")),
            ("/file_changes/0/modpack_ui_copy", json!("COM¹.lua")),
            ("/file_changes/0/modpack_ui_copy", json!("lpt²")),
            ("/file_changes/0/modpack_ui_copy", json!("lpt³.lua")),
            ("/file_changes_dlls", json!("all")),
            ("/requires/exe_builds", json!([])),
            ("/switch/config_ini/on", json!({})),
            ("/switch/config_ini/section", json!("A]\r\n[B")),
            ("/switch/config_ini/former", json!(["Decal"])),
        ];
        for (pointer, value) in cases {
            let mut json = sample();
            if pointer == "/file_changes_dlls" {
                json["file_changes_dlls"] = value.clone();
            } else {
                *json.pointer_mut(pointer).unwrap() = value.clone();
            }
            assert!(
                matches!(read_sample(&json), Err(Unread::Unusable(_))),
                "{pointer} = {value}"
            );
        }
        for name in ["com10.lua", "COM¹0.lua", "coming.lua", "con$.lua"] {
            let mut json = sample();
            json["file_changes"][0]["modpack_ui_copy"] = json!(name);
            assert!(read_sample(&json).is_ok(), "{name}");
        }
        let mut twice = sample();
        let package = twice["packages"][0].clone();
        twice["packages"].as_array_mut().unwrap().push(package);
        assert!(read_sample(&twice).is_err(), "two of one variant");
        assert!(
            read(&sample().to_string(), Some(&|_| None)).is_err(),
            "a zip that is not on the release"
        );
        assert!(read("not json", None).is_err());
    }

    /// What a change is from goes into a comment line of the proxy's settings: numbers only.
    #[test]
    fn a_change_names_pull_requests_by_number_only() {
        for (why, requests) in [
            ("#1\r\nmode=off", vec![]),
            ("#13840, 7, #1\r\nmode=off", vec!["13840", "7"]),
            ("#1234567890, #, 1a, ١", vec![]),
            ("own change", vec![]),
            ("", vec![]),
        ] {
            let mut json = sample();
            json["file_changes"][0]["why"] = json!(why);
            let package = read_sample(&json).unwrap().package;
            assert_eq!(package.file_changes[0].pull_requests, requests, "{why:?}");
        }
    }

    /// A release can add a package for a choice this installer does not have, and leave out the
    /// helper, which this installer never runs.
    #[test]
    fn a_package_of_another_variant_is_passed_over_and_the_helper_is_not_needed() {
        let mut json = sample();
        let mut other = json["packages"][0].clone();
        other["variant"] = json!("later");
        other["replaces"] = json!("something else");
        json["packages"].as_array_mut().unwrap().push(other);
        let described = read_sample(&json).unwrap();
        assert_eq!(described.package.zips.len(), 1);
        assert_eq!(described.left_out, ["a package of variant \"later\""]);

        let files = json["packages"][0]["files"].as_array_mut().unwrap();
        files.retain(|file| file["path"] != "vp64helper.exe");
        assert!(read_sample(&json).is_ok());
    }

    #[test]
    fn the_graphics_caps_are_the_files_or_the_usual_one() {
        let caps_of = |value: Value| {
            let mut json = sample();
            json["switch"]["graphics_ini"] = value;
            let described = read_sample(&json).unwrap();
            (
                described.package.graphics_caps.clone(),
                described.left_out.len(),
            )
        };
        let usual = Patch64GraphicsCaps::default();
        assert_eq!(caps_of(Value::Null), (usual.clone(), 0));
        let (caps, _) = caps_of(json!({"section": "Detail", "max": {"Trees": 40, "Rocks": 1}}));
        assert_eq!(caps.section, "Detail");
        assert_eq!(caps.highest.len(), 2);
        assert!(caps.highest.contains(&("Trees".to_owned(), 40)));
        let (none, left_out) = caps_of(json!({"section": "Detail", "max": {}}));
        assert!(
            none.highest.is_empty() && left_out == 0,
            "a release can need none"
        );
        for wrong in [
            json!("Terrain64Chunks"),
            json!({"max": {"Trees": 40}}),
            json!({"section": "a]\r\n[b", "max": {"Trees": 40}}),
            json!({"section": "Detail", "max": ["Trees"]}),
            json!({"section": "Detail", "max": {"..\\config.ini": 1}}),
            json!({"section": "Detail", "max": {"Trees\r\nRocks": 1}}),
            json!({"section": "Detail", "max": {"Trees": "40"}}),
            json!({"section": "Detail", "max": {"Trees": 0}}),
            json!({"section": "Detail", "max": {"Trees": -1}}),
            json!({"section": "Detail", "max": {"Trees": 1.5}}),
            json!({"section": "Detail", "max": {"Trees": 1_000_000_000}}),
            json!({"section": "Detail", "max": {"A": 1, "B": 1, "C": 1, "D": 1, "E": 1, "F": 1,
                "G": 1, "H": 1, "I": 1}}),
        ] {
            assert_eq!(caps_of(wrong.clone()), (usual.clone(), 1), "{wrong}");
        }
    }

    #[test]
    fn a_problem_is_reported_on_a_page_of_github_or_the_one_known_here() {
        let page_of = |value: Value| {
            let mut json = sample();
            json["links"] = json!({"issues": value});
            let described = read_sample(&json).unwrap();
            (
                described.package.issues_page.clone(),
                described.left_out.len(),
            )
        };
        assert_eq!(page_of(Value::Null), (None, 0));
        let page = "https://github.com/someone/some-patch/issues";
        assert_eq!(page_of(json!(page)), (Some(page.to_owned()), 0));
        let form = format!("{page}/new/choose");
        assert_eq!(page_of(json!(form)), (Some(form.clone()), 0));
        for wrong in [
            json!(5),
            json!("https://github.com/"),
            json!("http://github.com/someone/patch"),
            json!("https://github.com.example/someone"),
            json!("https://github.com/../x"),
            json!("https://github.com/someone/patch"),
            json!("https://github.com/someone/patch/releases/download/v1/setup.exe"),
            json!("https://github.com/someone/patch/raw/main/setup.exe"),
            json!("https://github.com/someone/patch/raw/issues/setup.exe"),
            json!("https://github.com/someone/patch/issues/../raw/main/setup.exe"),
            json!("https://github.com/someone/patch/issues?go=elsewhere"),
            json!("https://github.com/a@example.com/b/issues"),
            json!("https://example.com/issues"),
            json!("https://github.com/someone/patch/releases/download/v1/a.exe"),
            json!("file:///C:/x.exe"),
            json!("steam://run/1"),
            json!(format!("https://github.com/a/{}/issues", "x".repeat(PAGE))),
        ] {
            assert_eq!(page_of(wrong.clone()), (None, 1), "{wrong}");
        }
    }

    #[test]
    fn how_the_dll_is_compiled_is_names_only() {
        let build_of = |value: Value| {
            let mut json = sample();
            json["dll_build"] = value;
            let described = read_sample(&json).unwrap();
            // Said and not read is not the same as not said.
            let unread = !described.left_out.is_empty();
            assert_eq!(described.package.dll_build_unread, unread);
            (
                described.package.dll_build.clone(),
                described.left_out.len(),
            )
        };
        assert_eq!(build_of(Value::Null), (None, 0));
        let (build, _) = build_of(json!({"llvm": "19.1.7", "marker_defines": [
            ["VP64Lamps.h", ["VP64_LAMPS", "VP64_LAMPS_2"]], ["VP64Rings.h", ["VP64_RINGS"]]]}));
        let build = build.unwrap();
        assert_eq!(build.llvm, "19.1.7");
        assert_eq!(build.marker_defines.len(), 2);
        assert_eq!(build.marker_defines[0].0, "VP64Lamps.h");
        assert_eq!(build.marker_defines[0].1, ["VP64_LAMPS", "VP64_LAMPS_2"]);
        let row = |header: &str, define: &str| json!({"llvm": "19.1.7", "marker_defines": [[header, [define]]]});
        for wrong in [
            json!("19.1.7"),
            json!({"llvm": "19.1.7"}),
            json!({"llvm": "19 /link", "marker_defines": []}),
            json!({"llvm": "19.1.7", "marker_defines": [["VP64Lamps.h", []]]}),
            json!({"llvm": "19.1.7", "marker_defines": [["VP64Lamps.h", "VP64_LAMPS"]]}),
            json!({"llvm": "19.1.7", "marker_defines": ["VP64Lamps.h"]}),
            row("../VP64Lamps.h", "VP64_LAMPS"),
            row("C:\\VP64Lamps.h", "VP64_LAMPS"),
            row("VP64Lamps.cpp", "VP64_LAMPS"),
            row("VP64Lamps.h", "NDEBUG"),
            row("VP64Lamps.h", "VP64_"),
            row("VP64Lamps.h", "VP64_LAMPS=1"),
            row("VP64Lamps.h", "VP64_LAMPS /link"),
            row("VP64Lamps.h", "VP64_LAMPS\n/FIx.h"),
        ] {
            assert_eq!(build_of(wrong.clone()), (None, 1), "{wrong}");
        }
    }

    #[test]
    fn what_the_release_says_about_itself_is_plain_text() {
        let about_of = |value: Value| {
            let mut json = sample();
            json["about"] = value;
            let described = read_sample(&json).unwrap();
            (described.package.about.clone(), described.left_out.len())
        };
        assert_eq!(about_of(Value::Null), (None, 0));
        assert_eq!(
            about_of(json!("Made of tin.")),
            (Some("Made of tin.".to_owned()), 0)
        );
        for wrong in [
            json!(""),
            json!(["Made of tin."]),
            json!("Made of tin.\r\nAnd more."),
            json!("See https://x.example"),
            json!("See www.x.example"),
            json!("x".repeat(ABOUT + 1)),
        ] {
            assert_eq!(about_of(wrong.clone()), (None, 1), "{wrong}");
        }
    }

    #[test]
    fn a_new_options_file_begins_with_comments_only() {
        let head_of = |value: Value| {
            let mut json = sample();
            json["options_file_head"] = value;
            let described = read_sample(&json).unwrap();
            (
                described.package.options_file_head.clone(),
                described.left_out.len(),
            )
        };
        assert_eq!(head_of(Value::Null), (Vec::new(), 0));
        assert_eq!(
            head_of(json!(["; one", ";"])),
            (vec!["; one".to_owned(), ";".to_owned()], 0)
        );
        for wrong in [
            json!("; one"),
            json!(["; one", "ServerUnits = 0"]),
            json!(["; one\r\nServerUnits = 0"]),
            json!(["; one\u{85}two"]),
            json!([5]),
            json!([format!("; {}", "x".repeat(HEAD_LINE))]),
            json!(vec!["; one"; HEAD_LINES + 1]),
        ] {
            assert_eq!(head_of(wrong.clone()), (Vec::new(), 1), "{wrong}");
        }
    }

    #[test]
    fn a_release_can_have_one_file_for_each_version() {
        for name in ["vp64-package.json", "vp64-package-5.4.8.json"] {
            assert!(is_package_file(name), "{name}");
        }
        for name in [
            "vp64-package-.json",
            "vp64-package-a/b.json",
            "xvp64-package.json",
        ] {
            assert!(!is_package_file(name), "{name}");
        }
    }

    /// The zip holds what the file lists, all of it and nothing else, each with its hash.
    #[test]
    fn a_zip_that_is_not_the_listed_one_is_refused() {
        let package = read_sample(&sample()).unwrap().package;
        let zip = package.zip(false).unwrap();
        let unpacked = |files: &[(&str, Vec<u8>)]| {
            let dir = tempfile::tempdir().unwrap();
            let archive = dir.path().join("a.zip");
            let files: Vec<(&str, &[u8])> = files
                .iter()
                .map(|(name, bytes)| (*name, bytes.as_slice()))
                .collect();
            fs::write(&archive, zip_of(&files, false)).unwrap();
            let folder = dir.path().join("in/here");
            fs::create_dir_all(&folder).unwrap();
            let result = unpack(&archive, &folder, &package, zip);
            assert!(!dir.path().join("in/evil").exists() && !dir.path().join("evil").exists());
            result
        };
        assert_eq!(unpacked(&zip_files()), Ok(()));
        let mut missing = zip_files();
        missing.pop();
        assert!(unpacked(&missing).unwrap_err().contains("not in the zip"));
        let mut other = zip_files();
        other[0].1 = b"another".to_vec();
        assert!(unpacked(&other).unwrap_err().contains("SHA-256"));
        for name in ["payload/extra.txt", "../evil", "payload/vpproxy.ini"] {
            let mut extra = zip_files();
            extra.push((name, b"mode=on\r\n".to_vec()));
            assert!(
                unpacked(&extra).unwrap_err().contains("not listed"),
                "{name}"
            );
        }
    }
}
