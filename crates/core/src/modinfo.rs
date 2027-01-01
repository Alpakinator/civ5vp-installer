//! Reading a mod's `.modinfo` - the manifest the game itself goes by.
//!
//! Shared by the Modpack assembly, which needs the database updates and UI
//! entry points, and by the Dev-mode manifest validation, which compares a Local Repo's
//! folders against the file list. A scanning parser, like the toolchain's vcxproj reader:
//! modinfos are machine-written XML, and these few shapes are all that is needed.

use std::path::{Path, PathBuf};

use crate::error::InstallError;

/// The mod's `.modinfo`, at the mod root - the folder that holds it is the mod.
pub(crate) fn find(mod_root: &Path) -> Result<Option<PathBuf>, InstallError> {
    let entries = std::fs::read_dir(mod_root).map_err(|cause| InstallError::Deployment {
        action: "read",
        path: mod_root.to_path_buf(),
        cause,
    })?;
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort_unstable();
    for entry in paths {
        if let Some(name) = entry.file_name().and_then(|name| name.to_str())
            && name.to_ascii_lowercase().ends_with(".modinfo")
            && entry.is_file()
        {
            return Ok(Some(entry));
        }
    }
    Ok(None)
}

/// Every mod root under `folder`: the folder itself if it holds a `.modinfo`, otherwise
/// the outermost subfolders that do. The game finds a mod at any depth under MODS, so a
/// download unpacked into a folder of its own (`Trade_Scanner_v25/Trade Scanner (v 25)/`)
/// is a mod too. Sorted; symlinked folders are not followed.
pub(crate) fn mod_roots(folder: &Path) -> Result<Vec<PathBuf>, InstallError> {
    if find(folder)?.is_some() {
        return Ok(vec![folder.to_path_buf()]);
    }
    let entries = std::fs::read_dir(folder).map_err(|cause| InstallError::Deployment {
        action: "read",
        path: folder.to_path_buf(),
        cause,
    })?;
    let mut subfolders: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect();
    subfolders.sort_unstable();
    let mut roots = Vec::new();
    for subfolder in subfolders {
        roots.extend(mod_roots(&subfolder)?);
    }
    Ok(roots)
}

/// The `id="…"` of the root `<Mod>` element.
pub(crate) fn mod_id(modinfo: &str) -> Option<String> {
    let modinfo = without_comments(modinfo);
    let start = modinfo.find("<Mod")?;
    let rest = &modinfo[start + "<Mod".len()..];
    let end = rest.find('>')?;
    attribute_value(&rest[..end], "id")
}

/// The `version="…"` of the root `<Mod>` element, which the game keys a mod by beside its ID.
pub(crate) fn mod_version(modinfo: &str) -> Option<u32> {
    let modinfo = without_comments(modinfo);
    let start = modinfo.find("<Mod")?;
    let rest = &modinfo[start + "<Mod".len()..];
    let end = rest.find('>')?;
    Some(version_number(&attribute_value(&rest[..end], "version")?))
}

/// A mod's version as the game files it: the whole number it starts with, the rest dropped -
/// `4.1` is version 4, in its mods database as in its Mods menu (seen in a test game,
/// 2026-12-07: "(7a) VP Events Overhaul" at `version="4.1"` was registered as 4). Read as a
/// whole number only, such a mod was left off the page altogether (a player's report).
pub(crate) fn version_number(written: &str) -> u32 {
    let digits: String = written
        .trim_start()
        .trim_start_matches('+')
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().unwrap_or(0)
}

/// The mod's name as the Mods menu shows it: `<Properties><Name>`, without the game's
/// `[COLOR_…]`/`[ENDCOLOR]`/`[ICON_…]` markup.
pub(crate) fn mod_name(modinfo: &str) -> Option<String> {
    let modinfo = without_comments(modinfo);
    let properties = element_payloads_raw(&modinfo, "Properties")
        .into_iter()
        .next()?;
    let name = element_payloads_raw(properties, "Name")
        .into_iter()
        .next()?;
    let mut shown = String::new();
    let mut rest = unescape_xml(name);
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find(']') else {
            break;
        };
        let tag = &rest[open + 1..open + close];
        shown.push_str(&rest[..open]);
        if !tag
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        {
            shown.push_str(&rest[open..=open + close]);
        }
        rest = rest[open + close + 1..].to_owned();
    }
    shown.push_str(&rest);
    let shown = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    (!shown.is_empty()).then_some(shown)
}

/// A `<Properties>` child's text as the mod wrote it, the game's text markup kept
/// (`[NEWLINE]`, `[COLOR_GREEN]`...`[ENDCOLOR]`, `[ICON_...]`): for a player to read, laid out
/// by whoever shows it. Nothing when it is missing or empty.
pub(crate) fn property(modinfo: &str, name: &str) -> Option<String> {
    let modinfo = without_comments(modinfo);
    let properties = element_payloads_raw(&modinfo, "Properties")
        .into_iter()
        .next()?;
    let value = element_payloads_raw(properties, name).into_iter().next()?;
    let value = unescape_xml(value);
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

/// An `<EntryPoint>` of a modinfo: its addin type and the file it names.
pub(crate) struct EntryPoint {
    pub(crate) addin_type: String,
    pub(crate) file: String,
}

/// Every `<EntryPoint type="..." file="...">` in document order.
pub(crate) fn entry_points(modinfo: &str) -> Vec<EntryPoint> {
    let modinfo = without_comments(modinfo);
    element_payloads_raw(&modinfo, "EntryPoints")
        .into_iter()
        .flat_map(|section| tag_attributes(section, "<EntryPoint"))
        .filter_map(|attributes| {
            Some(EntryPoint {
                addin_type: attribute_value(attributes, "type")?,
                file: attribute_value(attributes, "file")?,
            })
        })
        .collect()
}

/// [`entry_points`] in the order the game lists one mod's entry points of a type (ADR-0042):
/// by `<Name>`, then `<Description>`, then file, byte by byte. The game asks its mods
/// database for them with no order (`SELECT * FROM ModEntryPoints inner join Mods ... WHERE
/// Mods.Activated = 1 AND ModEntryPoints.Type = ?`), and its SQLite 3.7.17, with no index to
/// use, builds one on the join's columns and the rest in the table's order - `Name`,
/// `Description`, `File` - and reads each mod's rows through it. Seen in the game: the
/// Community Patch's ten addins, listed by the in-game Maker in `<Name>` order (2026-12-09).
/// Document order when the names cannot be read.
pub(crate) fn entry_points_in_game_order(modinfo: &str) -> Vec<EntryPoint> {
    use crate::xml_scan;
    let points = entry_points(modinfo);
    let masked = xml_scan::mask_comments(modinfo.strip_prefix('\u{feff}').unwrap_or(modinfo));
    let xml = masked.as_str();
    let named: Vec<(String, String)> = xml_scan::first(xml, 0..xml.len(), "Mod")
        .and_then(|root| xml_scan::first(xml, root.inner, "EntryPoints"))
        .map(|section| {
            xml_scan::elements(xml, section.inner, "EntryPoint")
                .iter()
                .map(|point| {
                    (
                        unescape_xml(xml_scan::child_text(xml, point, "Name")),
                        unescape_xml(xml_scan::child_text(xml, point, "Description")),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    if named.len() != points.len() {
        return points;
    }
    let mut sorted: Vec<((String, String), EntryPoint)> = named.into_iter().zip(points).collect();
    // Stable: rows the same in every column keep their order, as the index keeps them.
    sorted.sort_by(|(a, a_point), (b, b_point)| {
        a.0.as_bytes()
            .cmp(b.0.as_bytes())
            .then_with(|| a.1.as_bytes().cmp(b.1.as_bytes()))
            .then_with(|| a_point.file.as_bytes().cmp(b_point.file.as_bytes()))
    });
    sorted.into_iter().map(|(_, point)| point).collect()
}

/// A mod named in another mod's `<Dependencies>` or `<Blocks>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NamedMod {
    /// Lowercase: the game does not go by the case of a mod ID.
    pub(crate) id: String,
    /// What the modinfo calls it, for the player. Falls back on the ID.
    pub(crate) title: String,
    /// The versions of it that are meant.
    pub(crate) versions: VersionRange,
}

/// The `minversion` and `maxversion` of a named mod, both included. One that is not written,
/// or is no number, sets no limit, as in the game's mods database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VersionRange {
    min: u32,
    max: u32,
}

impl VersionRange {
    pub(crate) const ANY: Self = Self { min: 0, max: u32::MAX };

    fn of(attributes: &str) -> Self {
        let limit = |name: &str| {
            attribute_value(attributes, name)
                .filter(|written| {
                    let written = written.trim_start().trim_start_matches('+');
                    written.starts_with(|c: char| c.is_ascii_digit())
                })
                .map(|written| version_number(&written))
        };
        Self {
            min: limit("minversion").unwrap_or(Self::ANY.min),
            max: limit("maxversion").unwrap_or(Self::ANY.max),
        }
    }

    /// Whether `version` is among them. One that is not known (`None`) is taken to be.
    pub(crate) fn holds(self, version: Option<u32>) -> bool {
        version.is_none_or(|version| (self.min..=self.max).contains(&version))
    }
}

/// Every `<Dependencies><Mod id="..." title="..."/></Dependencies>`, in document order.
pub(crate) fn dependencies(modinfo: &str) -> Vec<NamedMod> {
    mods_named_in(modinfo, "Dependencies")
}

/// Every `<References><Mod id="..." title="..."/></References>`, in document order: the mods
/// it works with but does not need. No rule of what may go together goes by them, but the
/// game's activation order does ([`activation_order`]).
pub(crate) fn references(modinfo: &str) -> Vec<NamedMod> {
    mods_named_in(modinfo, "References")
}

/// The IDs a mod is activated after when they are active too: its `<Dependencies>`, then its
/// `<References>`, each in document order, lowercase.
pub(crate) fn loads_after(modinfo: &str) -> Vec<String> {
    dependencies(modinfo)
        .into_iter()
        .chain(references(modinfo))
        .map(|named| named.id)
        .collect()
}

/// One mod as [`activation_order`] sees it: its IDs (lowercase; a folder of several mods has
/// several) and [`loads_after`] of it.
pub(crate) struct Activated {
    pub(crate) ids: Vec<String>,
    pub(crate) after: Vec<String>,
}

/// The order the game activates `mods` in, as indices into them (ADR-0042): their order here,
/// with each moved after the mods among them it names under `<Dependencies>` or
/// `<References>`. A depth-first walk: each mod in turn is placed after the ones it names,
/// placed first in the order it names them, each after the ones it names in turn. So a mod
/// never runs before one it names, and mods that name none of each other keep their order. A
/// name of a mod not among them, or of itself, is passed over, and a loop - two mods naming
/// each other - is cut where the walk comes back to a mod it is placing.
pub(crate) fn activation_order(mods: &[Activated]) -> Vec<usize> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Mark {
        Waiting,
        Placing,
        Placed,
    }
    fn place(at: usize, mods: &[Activated], marks: &mut [Mark], order: &mut Vec<usize>) {
        if marks[at] != Mark::Waiting {
            return;
        }
        marks[at] = Mark::Placing;
        for named in &mods[at].after {
            for (other, candidate) in mods.iter().enumerate() {
                if other != at && candidate.ids.contains(named) {
                    place(other, mods, marks, order);
                }
            }
        }
        marks[at] = Mark::Placed;
        order.push(at);
    }
    let mut marks = vec![Mark::Waiting; mods.len()];
    let mut order = Vec::with_capacity(mods.len());
    for at in 0..mods.len() {
        place(at, mods, &mut marks, &mut order);
    }
    order
}

/// Every `<Blocks><Mod id="..." title="..."/></Blocks>`, in document order. Only the
/// [`NamedMod::versions`] of it are blocked: a mod can block the old versions of another and
/// run beside the new ones (issue 6).
pub(crate) fn blocks(modinfo: &str) -> Vec<NamedMod> {
    mods_named_in(modinfo, "Blocks")
}

/// Every `<Blocks><Dlc id="..."/></Blocks>`: the DLC the game switches off while this mod is
/// active, by package GUID - upper case, without braces, as a `.Civ5Pkg` writes it inside
/// them. Vox Populi blocks the Explorer's Map Pack, whose map scripts and maps it brings in
/// versions of its own.
pub(crate) fn blocked_dlc(modinfo: &str) -> Vec<String> {
    let modinfo = without_comments(modinfo);
    element_payloads_raw(&modinfo, "Blocks")
        .into_iter()
        .flat_map(|section| tag_attributes(section, "<Dlc"))
        .filter_map(|attributes| attribute_value(attributes, "id"))
        .map(|id| package_guid(&id))
        .filter(|id| !id.is_empty())
        .collect()
}

/// A package GUID as [`blocked_dlc`] gives it: braces and blanks off, upper case.
pub(crate) fn package_guid(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('{')
        .trim_end_matches('}')
        .trim()
        .to_ascii_uppercase()
}

/// The `<Mod>` entries of a `section`. Mods only: the `<Dlc>` and `<Game>` lines those sections
/// can hold are between the mod and the game.
fn mods_named_in(modinfo: &str, section: &str) -> Vec<NamedMod> {
    let modinfo = without_comments(modinfo);
    element_payloads_raw(&modinfo, section)
        .into_iter()
        .flat_map(|section| tag_attributes(section, "<Mod"))
        .filter_map(|attributes| {
            let id = attribute_value(attributes, "id")?.to_ascii_lowercase();
            let title = attribute_value(attributes, "title")
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_else(|| format!("the mod {id}"));
            Some(NamedMod {
                id,
                title,
                versions: VersionRange::of(attributes),
            })
        })
        .collect()
}

/// The attribute list of every tag in `section` opening with `open` - `<Mod`, say.
fn tag_attributes<'a>(section: &'a str, open: &str) -> Vec<&'a str> {
    let mut found = Vec::new();
    let mut rest = section;
    while let Some(start) = rest.find(open) {
        rest = &rest[start + open.len()..];
        let Some(end) = rest.find('>') else {
            break;
        };
        found.push(&rest[..end]);
        rest = &rest[end + 1..];
    }
    found
}

/// Active database actions only, in document order. Comments and other lifecycle
/// actions (such as OnModDeactivated) must not change the baked database.
pub(crate) fn update_database_entries(modinfo: &str) -> Vec<String> {
    let modinfo = without_comments(modinfo);
    element_payloads_raw(&modinfo, "Actions")
        .into_iter()
        .flat_map(|actions| element_payloads_raw(actions, "OnModActivated"))
        .flat_map(|active| element_payloads_raw(active, "UpdateDatabase"))
        .map(unescape_xml)
        .collect()
}

/// The element name of every action under `<Actions><OnModActivated>`, in document order -
/// `UpdateDatabase` and whatever else a mod asks the game to do on activation.
pub(crate) fn activation_actions(modinfo: &str) -> Vec<String> {
    let modinfo = without_comments(modinfo);
    let mut names = Vec::new();
    for active in element_payloads_raw(&modinfo, "Actions")
        .into_iter()
        .flat_map(|actions| element_payloads_raw(actions, "OnModActivated"))
    {
        let mut rest = active;
        while let Some(start) = rest.find('<') {
            rest = &rest[start + 1..];
            if rest.starts_with('/') {
                continue;
            }
            let name: String = rest
                .chars()
                .take_while(|c| !c.is_whitespace() && *c != '>' && *c != '/')
                .collect();
            if !name.is_empty() {
                names.push(name);
            }
        }
    }
    names
}

/// Every `<File …>…</File>` payload - the manifest of what the game will load. The game
/// ignores anything in the mod folder that is not listed here, which is exactly what the
/// Dev-mode validation warns about.
pub(crate) fn listed_files(modinfo: &str) -> Vec<String> {
    let modinfo = without_comments(modinfo);
    element_payloads_raw(&modinfo, "Files")
        .into_iter()
        .flat_map(|files| element_payloads_raw(files, "File"))
        .map(unescape_xml)
        .collect()
}

/// Every `<File import="…">` and whether the game imports it, so that it is found by its name
/// from anywhere: `import="1"`. Without the attribute it is not, as the game's scan has it.
pub(crate) fn imports(modinfo: &str) -> Vec<(String, bool)> {
    use crate::xml_scan;
    let masked = xml_scan::mask_comments(modinfo.strip_prefix('\u{feff}').unwrap_or(modinfo));
    let xml = masked.as_str();
    xml_scan::first(xml, 0..xml.len(), "Mod")
        .and_then(|root| xml_scan::first(xml, root.inner, "Files"))
        .map(|files| {
            xml_scan::elements(xml, files.inner, "File")
                .iter()
                .map(|file| {
                    let imported = xml_scan::raw_attribute(xml, file, "import")
                        .and_then(|import| import.trim().parse::<i64>().ok())
                        .is_some_and(|import| import != 0);
                    (unescape_xml(xml_scan::text(xml, file)), imported)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Comments often contain disabled actions or examples. They are not manifest data.
fn without_comments(xml: &str) -> std::borrow::Cow<'_, str> {
    if !xml.contains("<!--") {
        return std::borrow::Cow::Borrowed(xml);
    }
    let mut result = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(start) = rest.find("<!--") {
        result.push_str(&rest[..start]);
        let comment = &rest[start + 4..];
        let Some(end) = comment.find("-->") else {
            return std::borrow::Cow::Owned(result);
        };
        rest = &comment[end + 3..];
    }
    result.push_str(rest);
    std::borrow::Cow::Owned(result)
}

/// The text payloads of every `<name …>payload</name>` element, in document order.
fn element_payloads_raw<'a>(modinfo: &'a str, name: &str) -> Vec<&'a str> {
    let open = format!("<{name}");
    let close = format!("</{name}>");
    let mut entries = Vec::new();
    let mut rest = modinfo;
    while let Some(start) = rest.find(&open) {
        rest = &rest[start + open.len()..];
        // Still inside the tag name? `<File` must not match `<Files>`.
        if rest
            .chars()
            .next()
            .is_some_and(|c| !c.is_whitespace() && c != '>' && c != '/')
        {
            continue;
        }
        let Some(tag_end) = rest.find('>') else {
            break;
        };
        if rest[..tag_end].ends_with('/') {
            // Self-closing: no payload.
            rest = &rest[tag_end + 1..];
            continue;
        }
        rest = &rest[tag_end + 1..];
        let Some(end) = rest.find(&close) else {
            break;
        };
        // Decode only the final text payload, never an enclosing XML section: decoding
        // early could turn an escaped example into a real action tag.
        let payload = rest[..end].trim();
        if !payload.is_empty() {
            entries.push(payload);
        }
        rest = &rest[end..];
    }
    entries
}

/// The value of `name="…"` (either quote style) inside a tag's attribute list.
pub(crate) fn attribute_value(attributes: &str, name: &str) -> Option<String> {
    let mut rest = attributes;
    loop {
        let start = rest.find(name)?;
        let after = &rest[start + name.len()..];
        // Guard against matching the tail of a longer attribute name.
        let preceded_ok = start == 0
            || rest[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_whitespace());
        let after_eq = after.trim_start();
        if preceded_ok && let Some(quoted) = after_eq.strip_prefix('=') {
            let quoted = quoted.trim_start();
            let quote = quoted.chars().next()?;
            if quote == '"' || quote == '\'' {
                let inner = &quoted[1..];
                let end = inner.find(quote)?;
                return Some(unescape_xml(&inner[..end]));
            }
        }
        rest = &rest[start + name.len()..];
    }
}

pub(crate) fn unescape_xml(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Compare a Local Repo mod folder against the `.modinfo` it deploys with (Dev mode) - the
/// completed one, when Modinfo Completion added to it, because that is what the game reads.
///
/// Two mismatches, both said out loud and neither stopping the Deployment:
/// - a **listed file that is gone** is skipped by the game - it registers the mod anyway, as every
///   EUI install shows, where `(1)` and `(2)` list the `LUA/` files EUI strips (ADR-0013) - so the
///   developer hears which entries now point at nothing, and the line is kept in the log file;
/// - an **unlisted extra file** is deployed but silently ignored by the game - the classic
///   "why does my change do nothing" of mod development.
///
/// A modinfo with no `<Files>` list checks nothing.
pub(crate) fn validate_dev_manifest(
    folder_name: &str,
    source_folder: &Path,
    modinfo: &str,
    progress: &crate::progress::ProgressReporter,
) -> Result<(), InstallError> {
    let listed = listed_files(modinfo);
    if listed.is_empty() {
        return Ok(());
    }

    let missing: Vec<String> = listed
        .iter()
        .filter(|entry| resolve_case_insensitive(source_folder, entry).is_none())
        .cloned()
        .collect();
    if !missing.is_empty() {
        progress.heads_up(
            crate::progress::Stage::Fetch,
            format!(
                "The .modinfo of {folder_name} lists {} file(s) that are not in the folder. \
                 The game will skip them: {}",
                missing.len(),
                first_few(&missing, 5)
            ),
        );
    }

    let listed_set: std::collections::BTreeSet<String> =
        listed.iter().map(|entry| normalized(entry)).collect();
    let mut extra = Vec::new();
    collect_unlisted(source_folder, String::new(), &listed_set, &mut extra)?;
    if !extra.is_empty() {
        progress.report(
            crate::progress::Stage::Fetch,
            format!(
                "Heads-up: {folder_name} holds {} file(s) that its .modinfo does not list. \
                 The game will ignore them: {}",
                extra.len(),
                first_few(&extra, 5)
            ),
        );
    }
    Ok(())
}

/// The first `count` of `names`, comma-separated, then "… and N more" for the rest.
pub(crate) fn first_few(names: &[String], count: usize) -> String {
    let mut named: Vec<&str> = names.iter().take(count).map(String::as_str).collect();
    let more = names.len().saturating_sub(named.len());
    if more > 0 {
        named.push("…");
        format!("{} and {more} more", named.join(", "))
    } else {
        named.join(", ")
    }
}

/// Files under `dir` (as `/`-relative paths) that the manifest does not list. The standard
/// exclusions and the modinfo itself are not the mod's payload and are never reported.
fn collect_unlisted(
    dir: &Path,
    prefix: String,
    listed: &std::collections::BTreeSet<String>,
    extra: &mut Vec<String>,
) -> Result<(), InstallError> {
    let entries = std::fs::read_dir(dir).map_err(|cause| InstallError::Deployment {
        action: "read",
        path: dir.to_path_buf(),
        cause,
    })?;
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort_unstable();
    for entry in paths {
        let Some(name) = entry.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if crate::tree::is_excluded(name) || name.to_ascii_lowercase().ends_with(".modinfo") {
            continue;
        }
        let relative = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}/{name}")
        };
        if entry.is_dir() {
            collect_unlisted(&entry, relative, listed, extra)?;
        } else if !listed.contains(&normalized(&relative)) {
            extra.push(relative);
        }
    }
    Ok(())
}

/// One spelling for comparing manifest entries with what is on disk: forward slashes,
/// ASCII-lowercased - modinfo paths are written for Windows.
fn normalized(path: &str) -> String {
    path.replace('\\', "/").to_ascii_lowercase()
}

/// `relative` resolved under `root`, matching each segment without case - modinfo paths are
/// written for Windows, where case never mattered.
pub(crate) fn resolve_case_insensitive(root: &Path, relative: &str) -> Option<PathBuf> {
    let mut current = root.to_path_buf();
    for segment in relative
        .split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
    {
        let next = current.join(segment);
        if next.exists() {
            current = next;
            continue;
        }
        let found = std::fs::read_dir(&current).ok()?.flatten().find(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.eq_ignore_ascii_case(segment))
        })?;
        current = found.path();
    }
    current.is_file().then_some(current)
}

#[cfg(test)]
mod tests {
    use super::{Activated, activation_order};

    /// A mod as `ids` naming `after`.
    fn named(ids: &[&str], after: &[&str]) -> Activated {
        Activated {
            ids: ids.iter().map(|id| (*id).to_owned()).collect(),
            after: after.iter().map(|id| (*id).to_owned()).collect(),
        }
    }

    #[test]
    fn a_mods_entry_points_are_listed_by_name_then_description_then_file() {
        let modinfo = "<Mod id=\"m\" version=\"1\"><EntryPoints>\
            <EntryPoint type=\"InGameUIAddin\" file=\"b.lua\"><Name>beta lower</Name></EntryPoint>\
            <!-- <EntryPoint type=\"InGameUIAddin\" file=\"gone.lua\"><Name>A</Name></EntryPoint> -->\
            <EntryPoint type=\"InGameUIAddin\" file=\"d.lua\"><Name>Same</Name><Description>z</Description></EntryPoint>\
            <EntryPoint type=\"InGameUIAddin\" file=\"c.lua\"><Name>Same</Name><Description>a</Description></EntryPoint>\
            <EntryPoint type=\"InGameUIAddin\" file=\"a.lua\"><Name>Beta Upper</Name></EntryPoint>\
            </EntryPoints></Mod>";
        let files: Vec<String> = super::entry_points_in_game_order(modinfo)
            .into_iter()
            .map(|point| point.file)
            .collect();
        // Byte order: capitals first, so "Beta Upper" before "Same" before "beta lower".
        assert_eq!(files, ["a.lua", "c.lua", "d.lua", "b.lua"]);
    }

    #[test]
    fn mods_naming_none_of_each_other_keep_their_order() {
        let mods = [named(&["a"], &[]), named(&["b"], &["vp"]), named(&["c"], &[])];
        assert_eq!(activation_order(&mods), [0, 1, 2]);
    }

    #[test]
    fn a_mod_goes_after_what_it_names_and_that_after_what_it_names() {
        // a names b, b names c: c, b, a - and d, naming none, stays after them.
        let mods = [
            named(&["a"], &["b"]),
            named(&["b"], &["c"]),
            named(&["c"], &[]),
            named(&["d"], &[]),
        ];
        assert_eq!(activation_order(&mods), [2, 1, 0, 3]);
    }

    #[test]
    fn the_mods_a_mod_names_go_before_it_in_the_order_it_names_them() {
        let mods = [named(&["z"], &["c", "b"]), named(&["b"], &[]), named(&["c"], &[])];
        assert_eq!(activation_order(&mods), [2, 1, 0]);
    }

    #[test]
    fn a_folder_of_several_mods_goes_after_what_any_of_them_names() {
        let mods = [named(&["a1", "a2"], &["b"]), named(&["b"], &["a1"])];
        // A loop: a names b, b names a. Cut where the walk comes back: b first, as a placed it.
        assert_eq!(activation_order(&mods), [1, 0]);
    }

    #[test]
    fn a_name_of_itself_or_of_a_mod_not_there_is_passed_over() {
        let mods = [named(&["a"], &["a", "gone"]), named(&["b"], &[])];
        assert_eq!(activation_order(&mods), [0, 1]);
    }
}
