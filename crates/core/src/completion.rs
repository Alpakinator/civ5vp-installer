//! Modinfo Completion: a managed mod's `.modinfo`, as deployed, gains what its `.civ5proj` lists
//! and the committed file lacks - and nothing else changes (ADR-0014).
//!
//! Upstream treats the `.civ5proj` (the ModBuddy project) as the source and the `.modinfo` as a
//! build output: ModBuddy's Build writes it, and so does `scripts/generate_modinfo.py` for a
//! Release. Between Releases contributors keep the committed one in step by hand, and sometimes
//! forget. A ModBuddy user never sees that, because Build regenerates the file; this installer
//! has no ModBuddy, so it completes the file instead.
//!
//! Add only, never replace: the committed modinfo has been right while the `.civ5proj` was behind
//! (upstream's 5.2 Release lost a load-order fix by regenerating), so what is there stays where it
//! is, byte for byte. Each added line takes its place after its nearest `.civ5proj` neighbour that
//! the modinfo already has, in the format `generate_modinfo.py` writes. A modinfo that lacks
//! nothing deploys unchanged, which is what keeps a Release install identical to the official
//! installer's.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::civ5proj::{Project, ProjectAction};
use crate::claimed::ClaimedFolder;
use crate::error::InstallError;
use crate::md5::md5_hex_upper;
use crate::plan::FolderDeployment;
use crate::progress::{ProgressReporter, Stage};
use crate::xml_scan::{self, Element};

/// A managed mod's `.modinfo` as this Deployment deploys it.
#[derive(Debug, Clone)]
pub(crate) struct ManagedModinfo {
    pub(crate) claimed: ClaimedFolder,
    /// The file's name, at the top of the mod folder - where the copy puts it too.
    pub(crate) file_name: std::ffi::OsString,
    /// The completed file, or `None` when the committed one deploys unchanged.
    pub(crate) completed: Option<Vec<u8>>,
    /// What the game will read: the completed text, or the committed one.
    pub(crate) text: String,
}

/// Work out the `.modinfo` a managed mod deploys, from its folder in the Installation Source.
///
/// Read-only: the source is a Local Repo's checkout as often as the Upstream Cache, and neither is
/// ever written to (rule 6). `None` for a folder without a modinfo (the DLC folders) or one whose
/// modinfo this Deployment does not take. A `.civ5proj` that is missing or cannot be read is not a
/// failure - the committed modinfo deploys, as it did before completion existed - but it is said.
pub(crate) fn managed_modinfo(
    deployment: &FolderDeployment,
    source_folder: &Path,
    progress: &ProgressReporter,
) -> Result<Option<ManagedModinfo>, InstallError> {
    let Some(modinfo_path) = crate::modinfo::find(source_folder)? else {
        return generated_modinfo(deployment, source_folder, progress);
    };
    let Some(file_name) = modinfo_path.file_name().map(std::ffi::OsStr::to_os_string) else {
        return Ok(None);
    };
    if !file_name
        .to_str()
        .is_some_and(|name| deployment.selection.admits(name))
    {
        return Ok(None);
    }
    let committed = std::fs::read(&modinfo_path).map_err(|cause| InstallError::Deployment {
        action: "read",
        path: modinfo_path.clone(),
        cause,
    })?;
    let folder = deployment.claimed.folder_name();
    let as_committed = |completed: Option<Vec<u8>>| {
        let text = String::from_utf8_lossy(completed.as_deref().unwrap_or(&committed)).into_owned();
        Ok(Some(ManagedModinfo {
            claimed: deployment.claimed,
            file_name: file_name.clone(),
            completed,
            text,
        }))
    };

    let Some(project_path) = find_project(source_folder) else {
        progress.report(
            Stage::Fetch,
            format!("{folder} has no .civ5proj, so its .modinfo is installed as it is."),
        );
        return as_committed(None);
    };
    let project_name = project_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let project = match std::fs::read(&project_path)
        .map_err(|cause| cause.to_string())
        .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_owned()))
        .and_then(|text| crate::civ5proj::parse(&text))
    {
        Ok(project) => project,
        Err(why) => {
            progress.heads_up(
                Stage::Fetch,
                format!(
                    "Could not read {folder}'s {project_name} ({why}), so its .modinfo is \
                     installed as it is."
                ),
            );
            return as_committed(None);
        }
    };
    let deployed = |relative: &str| {
        deployed_file(source_folder, relative, &|top| {
            deployment.selection.admits(top)
        })
    };
    match complete(&committed, &project, &deployed) {
        Ok(None) => as_committed(None),
        Ok(Some(completion)) => {
            progress.heads_up(
                Stage::Fetch,
                format!(
                    "Completed {folder}'s .modinfo from its .civ5proj, as ModBuddy would \
                     have: added the {}.",
                    completion.added.join(", the ")
                ),
            );
            as_committed(Some(completion.bytes))
        }
        Err(why) => {
            progress.heads_up(
                Stage::Fetch,
                format!(
                    "Could not complete {folder}'s .modinfo from its .civ5proj ({why}), so it \
                     is installed as it is."
                ),
            );
            as_committed(None)
        }
    }
}

/// The `.modinfo` ModBuddy's Build would have written for a mod folder that has a `.civ5proj` and
/// no `.modinfo` - in practice the 1.x Versions up to 1.1.4, whose release build ran ModBuddy
/// outside the repository (ADR-0016). `None` for a folder with neither, which is not a mod: the
/// DLC folders.
///
/// Unlike completion this is not optional. Without a `.modinfo` the game does not see the mod at
/// all, so a project that cannot be read stops the install before the game is touched.
fn generated_modinfo(
    deployment: &FolderDeployment,
    source_folder: &Path,
    progress: &ProgressReporter,
) -> Result<Option<ManagedModinfo>, InstallError> {
    let Some(project_path) = find_project(source_folder) else {
        return Ok(None);
    };
    let folder = deployment.claimed.folder_name();
    let deployed = |relative: &str| deployed_with_dll(deployment, source_folder, relative);
    let generated = std::fs::read(&project_path)
        .map_err(|cause| cause.to_string())
        .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_owned()))
        .and_then(|text| crate::civ5proj::parse(&text))
        .and_then(|project| generate(&project, &deployed));
    match generated {
        Ok(Generated { file_name, bytes }) => {
            progress.report(
                Stage::Fetch,
                format!(
                    "This version has no .modinfo for {folder}, so it is written from its \
                     .civ5proj, as ModBuddy's build would have: {file_name}."
                ),
            );
            Ok(Some(ManagedModinfo {
                claimed: deployment.claimed,
                file_name: file_name.into(),
                text: String::from_utf8_lossy(&bytes).into_owned(),
                completed: Some(bytes),
            }))
        }
        Err(why) => {
            let project_name = project_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            progress.heads_up(
                Stage::Fetch,
                format!(
                    "{folder} has no .modinfo, and one could not be written from its \
                     {project_name}: {why}."
                ),
            );
            Err(InstallError::MissingInSource {
                item: crate::error::SourceItem::Contents,
                name: folder.to_owned(),
                path: source_folder.to_path_buf(),
            })
        }
    }
}

/// [`deployed_file`], and the DLL at the top of `(1)` as well. The copy leaves that out
/// (`tree::is_excluded`) because Sync places the one DLL itself; it is deployed all the same, and
/// a written modinfo must name it: its `OnGetDLLPath` action is what makes the game load it.
fn deployed_with_dll(
    deployment: &FolderDeployment,
    source_folder: &Path,
    relative: &str,
) -> Option<PathBuf> {
    let is_the_dll = relative
        .trim_start_matches(['/', '\\'])
        .eq_ignore_ascii_case(crate::BUILT_DLL_FILE_NAME);
    if deployment.claimed == ClaimedFolder::CommunityPatch && is_the_dll {
        return crate::modinfo::resolve_case_insensitive(source_folder, relative);
    }
    deployed_file(source_folder, relative, &|top| {
        deployment.selection.admits(top)
    })
}

/// A whole `.modinfo`, written from a `.civ5proj`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Generated {
    /// `<Name> (v <ModVersion>).modinfo`, as `generate_modinfo.py` and ModBuddy name it.
    pub(crate) file_name: String,
    pub(crate) bytes: Vec<u8>,
}

/// The `.modinfo` `generate_modinfo.py` writes for `project`: its header - the `<Mod>` element,
/// the properties, dependencies, references and blocks - in that script's exact lines, and an
/// empty `<Files>` section, completed with everything else. Completion already writes the
/// script's lines for files, actions and entry points, in its order, and leaves out what
/// `deployed` says this Deployment does not take. UTF-8 with a BOM and `\n` line ends, as the
/// script writes the file.
///
/// Measured against the modinfos ModBuddy itself wrote for `Release-1.2`: the same lines, but
/// for the md5 of text files git checks out with other line ends here (the game does not check
/// it, ADR-0013) and the final newline.
pub(crate) fn generate(
    project: &Project,
    deployed: &dyn Fn(&str) -> Option<PathBuf>,
) -> Result<Generated, String> {
    let header = &project.header;
    let raw = |name: &str| header.property(name).unwrap_or_default();
    // `escape_xml(get_text(...))`: ElementTree unescapes, the script escapes again.
    let text = |name: &str| escape_xml(&crate::modinfo::unescape_xml(raw(name)));
    let value = |name: &str, default: &str| match header.property(name) {
        Some(found) => crate::modinfo::unescape_xml(found),
        None => default.to_owned(),
    };
    let flag = |name: &str, default: &str| {
        if value(name, default).eq_ignore_ascii_case("true") {
            "1"
        } else {
            "0"
        }
    };

    let name = crate::modinfo::unescape_xml(raw("Name"));
    let mod_version = value("ModVersion", "1");
    if name.trim().is_empty()
        || name.ends_with(['.', ' '])
        || name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        return Err(format!(
            "its <Name> {name:?} cannot be the name of a .modinfo file"
        ));
    }
    let guid = value("Guid", "");
    if guid.is_empty() {
        return Err("it has no <Guid>, the mod's ID".to_owned());
    }

    let mut lines = vec![
        r#"<?xml version="1.0" encoding="utf-8"?>"#.to_owned(),
        format!(r#"<Mod id="{guid}" version="{mod_version}">"#),
        "  <Properties>".to_owned(),
        format!("    <Name>{}</Name>", text("Name")),
        format!("    <Teaser>{}</Teaser>", text("Teaser")),
        format!("    <Description>{}</Description>", text("Description")),
        format!("    <Authors>{}</Authors>", text("Authors")),
    ];
    let special_thanks = raw("SpecialThanks").trim();
    if !special_thanks.is_empty() {
        lines.push(format!(
            "    <SpecialThanks>{}</SpecialThanks>",
            escape_xml(&crate::modinfo::unescape_xml(special_thanks))
        ));
    }
    lines.push(format!(
        "    <HideSetupGame>{}</HideSetupGame>",
        flag("HideSetupGame", "false")
    ));
    let homepage = raw("Homepage").trim();
    if !homepage.is_empty() {
        lines.push(format!(
            "    <Homepage>{}</Homepage>",
            escape_xml(&crate::modinfo::unescape_xml(homepage))
        ));
    }
    lines.push(format!(
        "    <AffectsSavedGames>{}</AffectsSavedGames>",
        flag("AffectsSavedGames", "true")
    ));
    let min_save = value("MinCompatibleSaveVersion", "0");
    if min_save != "0" {
        lines.push(format!(
            "    <MinCompatibleSaveVersion>{min_save}</MinCompatibleSaveVersion>"
        ));
    }
    for (property, default) in [
        ("SupportsSinglePlayer", "true"),
        ("SupportsMultiplayer", "true"),
        ("SupportsHotSeat", "false"),
        ("SupportsMac", "true"),
        ("ReloadAudioSystem", "false"),
        ("ReloadLandmarkSystem", "false"),
        ("ReloadStrategicViewSystem", "false"),
        ("ReloadUnitSystem", "false"),
    ] {
        lines.push(format!(
            "    <{property}>{}</{property}>",
            flag(property, default)
        ));
    }
    lines.push("  </Properties>".to_owned());

    let versions = |association: &crate::civ5proj::Association| {
        let or = |found: &str, default: &str| {
            if found.is_empty() {
                default.to_owned()
            } else {
                crate::modinfo::unescape_xml(found)
            }
        };
        format!(
            r#"minversion="{}" maxversion="{}""#,
            or(&association.min_version, "0"),
            or(&association.max_version, "999")
        )
    };
    let id =
        |association: &crate::civ5proj::Association| crate::modinfo::unescape_xml(&association.id);
    let title = |association: &crate::civ5proj::Association| {
        escape_xml(&crate::modinfo::unescape_xml(&association.name))
    };
    let mut section = |name: &str, entries: Vec<String>| {
        if entries.is_empty() {
            lines.push(format!("  <{name} />"));
        } else {
            lines.push(format!("  <{name}>"));
            lines.extend(entries.into_iter().map(|entry| format!("    {entry}")));
            lines.push(format!("  </{name}>"));
        }
    };
    section(
        "Dependencies",
        header
            .dependencies
            .iter()
            .filter_map(|dependency| match dependency.kind.as_str() {
                "Game" => Some(format!("<Game {} />", versions(dependency))),
                "Dlc" => Some(format!(
                    r#"<Dlc id="{}" {} />"#,
                    id(dependency),
                    versions(dependency)
                )),
                "Mod" => Some(format!(
                    r#"<Mod id="{}" {} title="{}" />"#,
                    id(dependency),
                    versions(dependency),
                    title(dependency)
                )),
                _ => None,
            })
            .collect(),
    );
    section(
        "References",
        header
            .references
            .iter()
            .map(|reference| {
                format!(
                    r#"<Mod id="{}" {} title="{}" />"#,
                    id(reference),
                    versions(reference),
                    title(reference)
                )
            })
            .collect(),
    );
    section(
        "Blocks",
        header
            .blocks
            .iter()
            .map(|block| match block.kind.as_str() {
                "Dlc" => format!(r#"<Dlc id="{}" {} />"#, id(block), versions(block)),
                _ => format!(
                    r#"<Mod id="{}" {} title="{}" />"#,
                    id(block),
                    versions(block),
                    title(block)
                ),
            })
            .collect(),
    );
    lines.push("  <Files>".to_owned());
    lines.push("  </Files>".to_owned());
    lines.push("</Mod>".to_owned());
    lines.push(String::new());

    let mut skeleton = b"\xEF\xBB\xBF".to_vec();
    skeleton.extend_from_slice(lines.join("\n").as_bytes());
    let bytes = match complete(&skeleton, project, deployed)? {
        Some(completion) => completion.bytes,
        None => skeleton,
    };
    Ok(Generated {
        file_name: format!("{name} (v {mod_version}).modinfo"),
        bytes,
    })
}

/// Write `claimed`'s completed `.modinfo`, if it has one, over the copy just made at
/// `destination` - in MODS for a Mods Deployment, inside the Modpack's stage for a Modpack one.
pub(crate) fn write_completed(
    modinfos: &[ManagedModinfo],
    claimed: ClaimedFolder,
    destination: &Path,
) -> Result<(), InstallError> {
    let completed = modinfos
        .iter()
        .filter(|modinfo| modinfo.claimed == claimed)
        .find_map(|modinfo| Some((&modinfo.file_name, modinfo.completed.as_ref()?)));
    match completed {
        Some((file_name, bytes)) => crate::tree::write_file(&destination.join(file_name), bytes),
        None => Ok(()),
    }
}

/// The mod's ModBuddy project, at the top of its folder. Sorted, so the same one every time;
/// upstream has exactly one per mod.
pub(crate) fn find_project(folder: &Path) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.to_ascii_lowercase().ends_with(".civ5proj"))
        })
        .collect();
    found.sort_unstable();
    found.into_iter().next()
}

/// What a committed `.modinfo` lists that `project` does not: the lines regenerating it from the
/// project, as ModBuddy's Build does, would delete. Each is a short phrase, as
/// [`Completion::added`] has them.
pub(crate) fn not_in_project(modinfo: &str, project: &Project) -> Vec<String> {
    let xml = xml_scan::mask_comments(modinfo);
    let Some(root) = xml_scan::first(&xml, 0..xml.len(), "Mod").filter(|root| !root.self_closing)
    else {
        return Vec::new();
    };
    let mut lost = Vec::new();

    let files: BTreeSet<String> = project.files.iter().map(|file| path_key(&file.path)).collect();
    if let Some(section) = xml_scan::first(&xml, root.inner.clone(), "Files")
        .filter(|section| !section.self_closing)
    {
        for file in xml_scan::elements(&xml, section.inner.clone(), "File") {
            let path = xml_scan::text(&xml, &file);
            if !files.contains(&path_key(path)) {
                lost.push(format!(
                    "file {}",
                    forward_slashes(&crate::modinfo::unescape_xml(path.trim()))
                ));
            }
        }
    }

    let actions: BTreeSet<(String, String, String)> = project
        .actions
        .iter()
        .map(|action| {
            (
                action.set.to_ascii_lowercase(),
                action.kind.to_ascii_lowercase(),
                path_key(&action.file),
            )
        })
        .collect();
    if let Some(section) = xml_scan::first(&xml, root.inner.clone(), "Actions")
        .filter(|section| !section.self_closing)
    {
        for (set, element) in xml_scan::children(&xml, section.inner.clone()) {
            if element.self_closing {
                continue;
            }
            for (kind, action) in xml_scan::children(&xml, element.inner.clone()) {
                let path = xml_scan::text(&xml, &action);
                let key = (
                    set.to_ascii_lowercase(),
                    kind.to_ascii_lowercase(),
                    path_key(path),
                );
                if !actions.contains(&key) {
                    lost.push(format!(
                        "action {}",
                        forward_slashes(&crate::modinfo::unescape_xml(path.trim()))
                    ));
                }
            }
        }
    }

    let points: BTreeSet<(String, String)> = project
        .entry_points
        .iter()
        .map(|point| (point.kind.to_ascii_lowercase(), path_key(&point.file)))
        .collect();
    if let Some(section) = xml_scan::first(&xml, root.inner.clone(), "EntryPoints")
        .filter(|section| !section.self_closing)
    {
        for point in xml_scan::elements(&xml, section.inner.clone(), "EntryPoint") {
            let kind = xml_scan::raw_attribute(&xml, &point, "type").unwrap_or_default();
            let file = xml_scan::raw_attribute(&xml, &point, "file").unwrap_or_default();
            if !points.contains(&(kind.to_ascii_lowercase(), path_key(file))) {
                lost.push(format!(
                    "entry point {}",
                    forward_slashes(&crate::modinfo::unescape_xml(file))
                ));
            }
        }
    }
    lost
}

/// How many of a committed `.modinfo`'s `<File>` md5s no longer match the file in `folder`,
/// with either line ends. The game does not check them (ADR-0013); a Release rewrites them all.
pub(crate) fn stale_md5s(modinfo: &str, folder: &Path) -> usize {
    let xml = xml_scan::mask_comments(modinfo);
    let Some(section) = xml_scan::first(&xml, 0..xml.len(), "Files")
        .filter(|section| !section.self_closing)
    else {
        return 0;
    };
    xml_scan::elements(&xml, section.inner.clone(), "File")
        .into_iter()
        .filter(|file| {
            let Some(listed) = xml_scan::raw_attribute(&xml, file, "md5") else {
                return false;
            };
            let path = crate::modinfo::unescape_xml(xml_scan::text(&xml, file).trim());
            crate::modinfo::resolve_case_insensitive(folder, &path)
                .and_then(|on_disk| std::fs::read(on_disk).ok())
                .is_some_and(|bytes| {
                    // The md5s are written on Windows, where git checks text files out with
                    // CRLF; here they come out with LF. Either is the same file.
                    !md5_hex_upper(&bytes).eq_ignore_ascii_case(listed)
                        && !md5_hex_upper(&with_crlf(&bytes)).eq_ignore_ascii_case(listed)
                })
        })
        .count()
}

/// `bytes` with every bare `\n` made `\r\n`: the file as a Windows checkout holds it.
fn with_crlf(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + bytes.len() / 32);
    let mut previous = 0u8;
    for &byte in bytes {
        if byte == b'\n' && previous != b'\r' {
            out.push(b'\r');
        }
        out.push(byte);
        previous = byte;
    }
    out
}

/// What completing one modinfo did: the bytes to deploy, and a short phrase per added line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Completion {
    pub(crate) bytes: Vec<u8>,
    pub(crate) added: Vec<String>,
}

/// Complete `modinfo` (the committed file's bytes) from `project`.
///
/// `deployed` resolves one of the project's paths (unescaped) to the file this Deployment will
/// deploy there, or `None` when it deploys none: a line is added only for a file that exists and
/// that this configuration takes - never a listed-but-missing entry.
///
/// `Ok(None)` when nothing is missing. `Err` says why the modinfo could not be completed, and the
/// caller deploys it as committed.
pub(crate) fn complete(
    modinfo: &[u8],
    project: &Project,
    deployed: &dyn Fn(&str) -> Option<PathBuf>,
) -> Result<Option<Completion>, String> {
    const BOM: &[u8] = b"\xEF\xBB\xBF";
    let (bom, body) = match modinfo.strip_prefix(BOM) {
        Some(body) => (true, body),
        None => (false, modinfo),
    };
    let text = std::str::from_utf8(body).map_err(|_| "it is not UTF-8 text".to_owned())?;
    let xml = xml_scan::mask_comments(text);
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let root = xml_scan::first(&xml, 0..xml.len(), "Mod")
        .filter(|root| !root.self_closing)
        .ok_or("it has no <Mod> element")?;

    let mut edits = Edits::default();
    let mut added = Vec::new();
    complete_files(
        &xml, &root, project, deployed, newline, &mut edits, &mut added,
    )?;
    complete_actions(
        &xml, &root, project, deployed, newline, &mut edits, &mut added,
    );
    complete_entry_points(
        &xml, &root, project, deployed, newline, &mut edits, &mut added,
    );
    if added.is_empty() {
        return Ok(None);
    }

    let mut bytes = Vec::with_capacity(modinfo.len() + 256);
    if bom {
        bytes.extend_from_slice(BOM);
    }
    bytes.extend_from_slice(edits.apply(text).as_bytes());
    Ok(Some(Completion { bytes, added }))
}

/// One spelling for comparing paths: forward slashes, ASCII-lowercased - the game runs on
/// Windows, where neither the separator nor the case of a path matters.
fn path_key(raw: &str) -> String {
    crate::modinfo::unescape_xml(raw)
        .trim()
        .replace('\\', "/")
        .to_ascii_lowercase()
}

/// A path as `generate_modinfo.py` writes it into a `<File>` line or an entry point.
fn forward_slashes(raw: &str) -> String {
    raw.replace('\\', "/")
}

/// `escape_xml` of `generate_modinfo.py`: applied to an entry point's name and description only.
fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn complete_files(
    xml: &str,
    root: &Element,
    project: &Project,
    deployed: &dyn Fn(&str) -> Option<PathBuf>,
    newline: &str,
    edits: &mut Edits,
    added: &mut Vec<String>,
) -> Result<(), String> {
    let section = xml_scan::first(xml, root.inner.clone(), "Files");
    let mut present: BTreeMap<String, usize> = BTreeMap::new();
    if let Some(section) = section.as_ref().filter(|section| !section.self_closing) {
        for file in xml_scan::elements(xml, section.inner.clone(), "File") {
            present
                .entry(path_key(xml_scan::text(xml, &file)))
                .or_insert(file.end);
        }
    }

    let mut neighbour: Option<usize> = None;
    let mut new_lines = Vec::new();
    let mut seen = BTreeSet::new();
    for file in &project.files {
        let key = path_key(&file.path);
        if let Some(&end) = present.get(&key) {
            neighbour = Some(end);
            continue;
        }
        if !seen.insert(key) {
            continue;
        }
        let unescaped = crate::modinfo::unescape_xml(&file.path);
        let Some(on_disk) = deployed(&unescaped) else {
            continue;
        };
        let bytes = std::fs::read(&on_disk)
            .map_err(|cause| format!("{} could not be read: {cause}", on_disk.display()))?;
        let line = format!(
            "<File md5=\"{}\" import=\"{}\">{}</File>",
            md5_hex_upper(&bytes),
            if file.import { "1" } else { "0" },
            forward_slashes(&file.path)
        );
        added.push(format!("file {}", forward_slashes(&unescaped)));
        match (neighbour, &section) {
            (Some(end), _) => edits.insert(end, format!("{newline}    {line}")),
            (None, Some(section)) if !section.self_closing => {
                edits.insert(section.inner.start, format!("{newline}    {line}"));
            }
            _ => new_lines.push(format!("    {line}")),
        }
    }
    if !new_lines.is_empty() {
        let block = section_block("Files", &new_lines, newline);
        match &section {
            Some(self_closing) => edits.replace_self_closing(xml, self_closing, block, newline),
            None => {
                let before = ["<Actions", "<EntryPoints", "</Mod>"]
                    .iter()
                    .find_map(|tag| first_tag(xml, root, tag))
                    .unwrap_or(root.inner.end);
                edits.insert_lines_before(xml, before, &block, newline);
            }
        }
    }
    Ok(())
}

/// One action set of the modinfo (`OnModActivated`, …): its name, the element, and where each
/// action in it ends, by lowercase type and path.
type ActionSet = (String, Element, BTreeMap<(String, String), usize>);

fn complete_actions(
    xml: &str,
    root: &Element,
    project: &Project,
    deployed: &dyn Fn(&str) -> Option<PathBuf>,
    newline: &str,
    edits: &mut Edits,
    added: &mut Vec<String>,
) {
    let section = xml_scan::first(xml, root.inner.clone(), "Actions");
    // Each set the modinfo has (`OnModActivated`, …): where its inside starts, and every action
    // in it by type and file.
    let mut sets: Vec<ActionSet> = Vec::new();
    if let Some(section) = section.as_ref().filter(|section| !section.self_closing) {
        for (name, set) in xml_scan::children(xml, section.inner.clone()) {
            let mut actions = BTreeMap::new();
            if !set.self_closing {
                for (kind, action) in xml_scan::children(xml, set.inner.clone()) {
                    actions
                        .entry((
                            kind.to_ascii_lowercase(),
                            path_key(xml_scan::text(xml, &action)),
                        ))
                        .or_insert(action.end);
                }
            }
            sets.push((name, set, actions));
        }
    }

    // Per set: the neighbour so far, and the lines for a set the modinfo does not have yet.
    let mut neighbours: BTreeMap<String, usize> = BTreeMap::new();
    let mut new_sets: Vec<(String, Vec<String>)> = Vec::new();
    let mut seen = BTreeSet::new();
    for action in &project.actions {
        let ProjectAction { set, kind, file } = action;
        let set_key = set.to_ascii_lowercase();
        let key = (kind.to_ascii_lowercase(), path_key(file));
        let existing = sets
            .iter()
            .find(|(name, _, _)| name.eq_ignore_ascii_case(set));
        if let Some(&end) = existing.and_then(|(_, _, actions)| actions.get(&key)) {
            neighbours.insert(set_key, end);
            continue;
        }
        if !seen.insert((set_key.clone(), key)) {
            continue;
        }
        if deployed(&crate::modinfo::unescape_xml(file)).is_none() {
            continue;
        }
        let line = format!("<{kind}>{file}</{kind}>");
        added.push(format!(
            "action {}",
            forward_slashes(&crate::modinfo::unescape_xml(file))
        ));
        match (neighbours.get(&set_key), existing) {
            (Some(&end), _) => edits.insert(end, format!("{newline}      {line}")),
            (None, Some((_, set_element, _))) if !set_element.self_closing => {
                edits.insert(set_element.inner.start, format!("{newline}      {line}"));
            }
            _ => match new_sets.iter_mut().find(|(name, _)| name == set) {
                Some((_, lines)) => lines.push(format!("      {line}")),
                None => new_sets.push((set.clone(), vec![format!("      {line}")])),
            },
        }
    }
    if new_sets.is_empty() {
        return;
    }

    let mut set_lines = Vec::new();
    for (set, lines) in &new_sets {
        set_lines.push(format!("    <{set}>"));
        set_lines.extend(lines.iter().cloned());
        set_lines.push(format!("    </{set}>"));
    }
    match section {
        Some(section) if !section.self_closing => {
            let mut block = set_lines.join(newline);
            block.push_str(newline);
            let closing = section.inner.end;
            edits.insert_lines_before(xml, closing, &block, newline);
        }
        Some(self_closing) => edits.replace_self_closing(
            xml,
            &self_closing,
            section_block("Actions", &set_lines, newline),
            newline,
        ),
        None => {
            let before = ["<EntryPoints", "</Mod>"]
                .iter()
                .find_map(|tag| first_tag(xml, root, tag))
                .unwrap_or(root.inner.end);
            edits.insert_lines_before(
                xml,
                before,
                &section_block("Actions", &set_lines, newline),
                newline,
            );
        }
    }
}

fn complete_entry_points(
    xml: &str,
    root: &Element,
    project: &Project,
    deployed: &dyn Fn(&str) -> Option<PathBuf>,
    newline: &str,
    edits: &mut Edits,
    added: &mut Vec<String>,
) {
    let section = xml_scan::first(xml, root.inner.clone(), "EntryPoints");
    let mut present: BTreeMap<(String, String), usize> = BTreeMap::new();
    if let Some(section) = section.as_ref().filter(|section| !section.self_closing) {
        for point in xml_scan::elements(xml, section.inner.clone(), "EntryPoint") {
            let kind = xml_scan::raw_attribute(xml, &point, "type").unwrap_or_default();
            let file = xml_scan::raw_attribute(xml, &point, "file").unwrap_or_default();
            present
                .entry((kind.to_ascii_lowercase(), path_key(file)))
                .or_insert(point.end);
        }
    }

    let mut neighbour: Option<usize> = None;
    let mut new_lines = Vec::new();
    let mut seen = BTreeSet::new();
    for point in &project.entry_points {
        let key = (point.kind.to_ascii_lowercase(), path_key(&point.file));
        if let Some(&end) = present.get(&key) {
            neighbour = Some(end);
            continue;
        }
        if !seen.insert(key) {
            continue;
        }
        let unescaped = crate::modinfo::unescape_xml(&point.file);
        if deployed(&unescaped).is_none() {
            continue;
        }
        let lines = [
            format!(
                "    <EntryPoint type=\"{}\" file=\"{}\">",
                point.kind,
                forward_slashes(&point.file)
            ),
            format!(
                "      <Name>{}</Name>",
                escape_xml(&crate::modinfo::unescape_xml(&point.name))
            ),
            format!(
                "      <Description>{}</Description>",
                escape_xml(&crate::modinfo::unescape_xml(&point.description))
            ),
            "    </EntryPoint>".to_owned(),
        ];
        added.push(format!("entry point {}", forward_slashes(&unescaped)));
        let inline: String = lines
            .iter()
            .map(|line| format!("{newline}{line}"))
            .collect();
        match (neighbour, &section) {
            (Some(end), _) => edits.insert(end, inline),
            (None, Some(section)) if !section.self_closing => {
                edits.insert(section.inner.start, inline);
            }
            _ => new_lines.extend(lines),
        }
    }
    if new_lines.is_empty() {
        return;
    }
    let block = section_block("EntryPoints", &new_lines, newline);
    match &section {
        Some(self_closing) => edits.replace_self_closing(xml, self_closing, block, newline),
        None => {
            let before = first_tag(xml, root, "</Mod>").unwrap_or(root.inner.end);
            edits.insert_lines_before(xml, before, &block, newline);
        }
    }
}

/// `  <name>`, the lines, `  </name>`, each line ending in `newline` - a whole section.
fn section_block(name: &str, lines: &[String], newline: &str) -> String {
    let mut block = format!("  <{name}>{newline}");
    for line in lines {
        block.push_str(line);
        block.push_str(newline);
    }
    block.push_str(&format!("  </{name}>{newline}"));
    block
}

/// Where `tag` first appears inside the root element, or its own closing tag for `</Mod>`.
fn first_tag(xml: &str, root: &Element, tag: &str) -> Option<usize> {
    if tag == "</Mod>" {
        return Some(root.inner.end);
    }
    let name = tag.trim_start_matches('<');
    xml_scan::first(xml, root.inner.clone(), name).map(|element| element.start)
}

/// The changes to make to the committed text, applied all at once so that every position still
/// refers to the committed text. Several insertions at one place keep the order they were made in.
#[derive(Default)]
struct Edits {
    /// Start, end (`== start` for an insertion), replacement.
    changes: Vec<(usize, usize, String)>,
}

impl Edits {
    fn insert(&mut self, at: usize, text: String) {
        self.changes.push((at, at, text));
    }

    /// A block of whole lines (each ending in a newline) in front of the line holding `at`.
    fn insert_lines_before(&mut self, xml: &str, at: usize, block: &str, newline: &str) {
        match xml_scan::line_start_before(xml, at) {
            Some(line_start) => self.insert(line_start, block.to_owned()),
            // `at` shares its line with something before it: start a line of our own.
            None => self.insert(at, format!("{newline}{block}")),
        }
    }

    /// Replace a self-closing `<Name />` with a whole section in its place.
    fn replace_self_closing(&mut self, xml: &str, element: &Element, block: String, newline: &str) {
        // The block carries its own indentation and line end; the tag's line already has both.
        let (start, end) = match xml_scan::line_start_before(xml, element.start) {
            Some(line_start) => {
                let end = if xml[element.end..].starts_with(newline) {
                    element.end + newline.len()
                } else {
                    element.end
                };
                (line_start, end)
            }
            None => (element.start, element.end),
        };
        self.changes.push((start, end, block));
    }

    fn apply(mut self, text: &str) -> String {
        // Stable: insertions at the same place stay in the order they were made.
        self.changes.sort_by_key(|(start, _, _)| *start);
        let mut out = String::with_capacity(text.len() + 256);
        let mut cursor = 0;
        for (start, end, replacement) in self.changes {
            if start >= cursor {
                out.push_str(&text[cursor..start]);
                cursor = start;
            }
            out.push_str(&replacement);
            cursor = cursor.max(end);
        }
        out.push_str(&text[cursor..]);
        out
    }
}

/// Resolve a project path inside `source_folder` the way the game would find it - either slash,
/// any case - and say whether the Deployment takes that file: its top-level entry admitted by
/// `admits`, and no part of it one of the standard exclusions.
pub(crate) fn deployed_file(
    source_folder: &Path,
    relative: &str,
    admits: &dyn Fn(&str) -> bool,
) -> Option<PathBuf> {
    let on_disk = crate::modinfo::resolve_case_insensitive(source_folder, relative)?;
    let inside = on_disk.strip_prefix(source_folder).ok()?;
    let mut parts = inside.components().map(|part| part.as_os_str().to_str());
    let top = parts.next()??;
    if !admits(top) || crate::tree::is_excluded(top) {
        return None;
    }
    for part in parts {
        if crate::tree::is_excluded(part?) {
            return None;
        }
    }
    Some(on_disk)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// 5.5's modinfos were written on Windows: an md5 of the CRLF file is current for the same
    /// file checked out here with LF. Only a changed file is stale.
    #[test]
    fn an_md5_of_the_windows_line_ends_is_not_stale() {
        let folder = std::env::temp_dir().join(format!("civ5vp-md5-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Same.lua"), "a\nb\n").unwrap();
        std::fs::write(folder.join("Changed.lua"), "a\nc\n").unwrap();
        let windows = md5_hex_upper(b"a\r\nb\r\n");
        let modinfo = format!(
            "<Mod><Files>\
             <File md5=\"{windows}\" import=\"1\">Same.lua</File>\
             <File md5=\"{windows}\" import=\"1\">Changed.lua</File>\
             </Files></Mod>"
        );

        let stale = stale_md5s(&modinfo, &folder);
        std::fs::remove_dir_all(&folder).unwrap();

        assert_eq!(stale, 1);
    }
}
