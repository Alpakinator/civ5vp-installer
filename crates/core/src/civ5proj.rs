//! Reading a mod's `.civ5proj` - the ModBuddy project upstream treats as the source of the mod's
//! `.modinfo`.
//!
//! What Modinfo Completion may add is read (ADR-0014) - the actions, the entry points and the
//! files - and the header a whole `.modinfo` is written from where a Version has none (ADR-0016).
//! Read the way upstream's `scripts/generate_modinfo.py` (`parse_civ5proj`) reads them, which
//! is the way ModBuddy's Build does, so a line written from here is the line either would write:
//!
//! - the header: the first `<PropertyGroup>`'s own `<Guid>`, `<Name>`, … and its
//!   `<ModDependencies>`, `<ModReferences>` and `<ModBlockers>`;
//! - actions: `<ModActions><Action>` with `Set`, `Type` and `FileName`, in the first
//!   `<PropertyGroup>`;
//! - entry points: `<ModContent><Content>` with `Type`, `Name`, `Description` and `FileName`, in
//!   the same group, kept only with a type and a file;
//! - files: every `<ItemGroup><Content Include="…">`, imported into the VFS when its
//!   `<ImportIntoVFS>` says `True`.
//!
//! Values are kept as written - XML-escaped - because that is how they go back out.

use crate::xml_scan;

/// What a `.civ5proj` says the mod's `.modinfo` should hold, in the project's order.
#[derive(Debug, Clone, Default)]
pub(crate) struct Project {
    pub(crate) header: ProjectHeader,
    pub(crate) actions: Vec<ProjectAction>,
    pub(crate) entry_points: Vec<ProjectEntryPoint>,
    pub(crate) files: Vec<ProjectFile>,
}

/// The first `<PropertyGroup>`'s own elements, each the raw text between its tags (still
/// XML-escaped) or `None` when the element is missing or empty - `generate_modinfo.py`'s
/// `get_text`, which gives the default in both cases.
#[derive(Debug, Clone, Default)]
pub(crate) struct ProjectHeader {
    properties: Vec<(String, String)>,
    pub(crate) dependencies: Vec<Association>,
    pub(crate) references: Vec<Association>,
    pub(crate) blocks: Vec<Association>,
}

impl ProjectHeader {
    /// The property `name` as written, if the project gives it a value.
    pub(crate) fn property(&self, name: &str) -> Option<&str> {
        self.properties
            .iter()
            .find(|(found, _)| found == name)
            .map(|(_, value)| value.as_str())
            .filter(|value| !value.is_empty())
    }
}

/// One `<Association>` of a dependency, reference or block list, each value as written.
#[derive(Debug, Clone, Default)]
pub(crate) struct Association {
    pub(crate) kind: String,
    pub(crate) name: String,
    pub(crate) id: String,
    pub(crate) min_version: String,
    pub(crate) max_version: String,
}

/// `<Set><Type>FileName</Type></Set>` in the modinfo: `OnModActivated`, `UpdateDatabase`, a path.
#[derive(Debug, Clone)]
pub(crate) struct ProjectAction {
    pub(crate) set: String,
    pub(crate) kind: String,
    pub(crate) file: String,
}

/// An `<EntryPoint>`: its addin type, the file it names, and its name and description.
#[derive(Debug, Clone)]
pub(crate) struct ProjectEntryPoint {
    pub(crate) kind: String,
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) file: String,
}

/// A `<File>` of the modinfo: the path as the project spells it, and whether the game imports it
/// into its virtual file system.
#[derive(Debug, Clone)]
pub(crate) struct ProjectFile {
    pub(crate) path: String,
    pub(crate) import: bool,
}

/// Read a `.civ5proj`'s text, or say in a few words why it is not one.
pub(crate) fn parse(text: &str) -> Result<Project, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let xml = xml_scan::mask_comments(text);
    let project = xml_scan::first(&xml, 0..xml.len(), "Project")
        .filter(|project| !project.self_closing)
        .ok_or("it has no <Project> element")?;
    // The first group, as `generate_modinfo.py` takes it: the later ones are build
    // configurations.
    let properties = xml_scan::first(&xml, project.inner.clone(), "PropertyGroup")
        .filter(|group| !group.self_closing)
        .ok_or("it has no <PropertyGroup>")?;

    let mut parsed = Project::default();
    for (name, element) in xml_scan::children(&xml, properties.inner.clone()) {
        let associations = match name.as_str() {
            "ModDependencies" => &mut parsed.header.dependencies,
            "ModReferences" => &mut parsed.header.references,
            "ModBlockers" => &mut parsed.header.blocks,
            _ => {
                // The text up to the first child, as ElementTree's `.text` - a property is
                // plain text, so that is all of it.
                let inner = &xml[element.inner.clone()];
                let text = inner.split('<').next().unwrap_or_default();
                if !parsed
                    .header
                    .properties
                    .iter()
                    .any(|(found, _)| *found == name)
                {
                    parsed.header.properties.push((name, text.to_owned()));
                }
                continue;
            }
        };
        for association in xml_scan::elements(&xml, element.inner.clone(), "Association") {
            let value = |field: &str| xml_scan::child_text(&xml, &association, field).to_owned();
            associations.push(Association {
                kind: value("Type"),
                name: value("Name"),
                id: value("Id"),
                min_version: value("MinVersion"),
                max_version: value("MaxVersion"),
            });
        }
    }
    if let Some(actions) = xml_scan::first(&xml, properties.inner.clone(), "ModActions") {
        for action in xml_scan::elements(&xml, actions.inner.clone(), "Action") {
            let set = xml_scan::child_text(&xml, &action, "Set");
            let kind = xml_scan::child_text(&xml, &action, "Type");
            let file = xml_scan::child_text(&xml, &action, "FileName");
            // The script would write `<>file</>` for a typeless one; nothing worth copying.
            if set.is_empty() || kind.is_empty() || file.is_empty() {
                continue;
            }
            parsed.actions.push(ProjectAction {
                set: set.to_owned(),
                kind: kind.to_owned(),
                file: file.to_owned(),
            });
        }
    }
    if let Some(content) = xml_scan::first(&xml, properties.inner.clone(), "ModContent") {
        for entry in xml_scan::elements(&xml, content.inner.clone(), "Content") {
            let kind = xml_scan::child_text(&xml, &entry, "Type");
            let file = xml_scan::child_text(&xml, &entry, "FileName");
            if kind.is_empty() || file.is_empty() {
                continue;
            }
            parsed.entry_points.push(ProjectEntryPoint {
                kind: kind.to_owned(),
                name: xml_scan::child_text(&xml, &entry, "Name").to_owned(),
                description: xml_scan::child_text(&xml, &entry, "Description").to_owned(),
                file: file.to_owned(),
            });
        }
    }
    for group in xml_scan::elements(&xml, project.inner.clone(), "ItemGroup") {
        for content in xml_scan::elements(&xml, group.inner.clone(), "Content") {
            let Some(path) = xml_scan::raw_attribute(&xml, &content, "Include") else {
                continue;
            };
            if path.is_empty() {
                continue;
            }
            parsed.files.push(ProjectFile {
                path: path.to_owned(),
                // Exactly `True`, as the script compares it.
                import: !content.self_closing
                    && xml_scan::child_text(&xml, &content, "ImportIntoVFS") == "True",
            });
        }
    }
    Ok(parsed)
}
