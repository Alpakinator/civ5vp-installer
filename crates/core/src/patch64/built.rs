//! A 64-bit DLL compiled here going in instead of the release's (ADR-0023).
//!
//! Nothing in the patch is signed. With `pack=1` the proxy checks three hashes in the pack's
//! `VP64` folder: the x64 DLL against `manifest.json`'s `x64_dll.sha256`, `purity.tsv` against
//! `manifest.json`'s `purity.sha256`, and `purity.tsv`'s own `dll_sha256` line. A DLL built here
//! goes in with those three rewritten for it, as the patch's own packing tool writes them.
//!
//! The rewrite is a text substitution of the old 64-hex values rather than a JSON edit: the Core
//! has no JSON parser, and a hash is a token nothing else in either file can contain by
//! accident. Each old value must occur exactly once, so a manifest laid out differently is
//! refused rather than half-rewritten.

use std::path::{Path, PathBuf};

use super::Patch64Pack;

/// Where the pack keeps the x64 DLL, its manifest and its purity table.
pub(crate) const X64_DLL: &str = "VP64/CvGameCore_Expansion2_x64.dll";
pub(crate) const MANIFEST: &str = "VP64/manifest.json";
pub(crate) const PURITY: &str = "VP64/purity.tsv";
/// The patch's server, whose hash the manifest names too.
const SERVER: &str = "VP64/VP64Server.exe";
/// The proxy and the compositor, and the file with the hash of each: the proxy loads only the
/// compositor it is paired with.
const PROXY: &str = "CvGameCore_Expansion2.dll";
const COMPOSITOR: &str = "shell_composite.dll";
const PAIRING: &str = "shell_composite.sha256";

/// The compiled DLL - here, or by the author of a DLL mod - and the two files rewritten for it.
#[derive(Debug, Clone)]
pub(crate) struct Built {
    pub dll: PathBuf,
    pub manifest: String,
    pub purity: String,
    /// Programs of the patch a DLL mod brings, by their place in the pack (ADR-0048).
    programs: Vec<(&'static str, PathBuf)>,
    /// The compositor's pairing file, rewritten when one of the pair is a mod's.
    pairing: Option<String>,
    /// [`Changed::tag`], with mods.
    tag: Option<String>,
}

/// What DLL mods change in a pack beside the DLL itself.
pub(crate) struct Changed<'a> {
    /// What the merge named itself ([`crate::dll_mods::Merged::tag`]).
    pub tag: &'a str,
    pub mods: &'a [crate::dll_mods::DllMod],
}

impl Built {
    pub(crate) fn tag(&self) -> Option<&str> {
        self.tag.as_deref()
    }

    /// What goes in at `relative` instead of the pack's own file, if anything.
    pub(crate) fn replacement(&self, relative: &str) -> Option<Replacement<'_>> {
        if let Some((_, program)) = self.programs.iter().find(|(place, _)| *place == relative) {
            return Some(Replacement::Copy(program));
        }
        match relative {
            PAIRING => self
                .pairing
                .as_ref()
                .map(|text| Replacement::Write(text.as_bytes())),
            X64_DLL => Some(Replacement::Copy(&self.dll)),
            MANIFEST => Some(Replacement::Write(self.manifest.as_bytes())),
            PURITY => Some(Replacement::Write(self.purity.as_bytes())),
            _ => None,
        }
    }
}

pub(crate) enum Replacement<'a> {
    Copy(&'a Path),
    Write(&'a [u8]),
}

/// `pack`'s manifest and purity table, rewritten for the DLL at `dll`.
///
/// A DLL of a changed source (`changed`) gets an empty purity table, as the patch's build notes
/// ask: the table lists the functions whose answers the proxy may keep, audited for the release's
/// source, and a function a mod changed may no longer be one. The proxy then asks the server each
/// time, which is slower and never wrong.
pub(crate) fn restamp(
    pack: &Patch64Pack,
    dll: &Path,
    changed: Option<&Changed<'_>>,
) -> Result<Built, String> {
    let read = |relative: &str| {
        std::fs::read(pack.root.join(relative)).map_err(|error| format!("read {relative}: {error}"))
    };
    let hash_of = |path: &Path| {
        crate::sha256::sha256_hex_of_file(path)
            .map_err(|error| format!("read {}: {error}", path.display()))
    };
    let old_dll = hash_of(&pack.root.join(X64_DLL))?;
    let new_dll = hash_of(dll)?;
    let manifest = String::from_utf8(read(MANIFEST)?).map_err(|_| "manifest.json is not UTF-8")?;
    let purity_bytes = read(PURITY)?;
    let old_purity = crate::sha256::sha256_hex(&purity_bytes);
    let purity = String::from_utf8(purity_bytes).map_err(|_| "purity.tsv is not UTF-8")?;

    let line = format!("dll_sha256\t{old_dll}");
    if !purity.lines().any(|candidate| candidate.trim_end() == line) {
        return Err(format!("purity.tsv has no line \"dll_sha256\t{old_dll}\""));
    }
    let purity = match changed {
        None => replace_once(&purity, &old_dll, &new_dll, "purity.tsv")?,
        Some(changed) => format!(
            "# vp64-purity 1\ndll_sha256\t{new_dll}\nderived_from\t-\tmods.{}\n",
            changed.tag
        ),
    };
    let new_purity = crate::sha256::sha256_hex(purity.as_bytes());
    let manifest = replace_once(&manifest, &old_dll, &new_dll, "manifest.json")?;
    let mut manifest = replace_once(&manifest, &old_purity, &new_purity, "manifest.json")?;
    let mut programs = Vec::new();
    let mut pairing = None;
    if let Some(changed) = changed {
        // The tag is hexadecimal digits: nothing in it needs escaping.
        manifest = replace_once(
            &manifest,
            "\"built\": {",
            &format!(
                "\"built\": {{\n  \"origin\": \"local: Vox Populi Launcher mods.{}\",",
                changed.tag
            ),
            "manifest.json",
        )?;
        programs = changed
            .mods
            .iter()
            .flat_map(crate::dll_mods::DllMod::parts)
            .map(|part| (part.place, part.path.clone()))
            .collect();
        let program = |place: &str| programs.iter().find(|(known, _)| *known == place);
        if let Some((_, server)) = program(SERVER) {
            let old = hash_of(&pack.root.join(SERVER))?;
            manifest = replace_once(&manifest, &old, &hash_of(server)?, "manifest.json")?;
        }
        if program(PROXY).is_some() || program(COMPOSITOR).is_some() {
            let hash_in_place = |place: &str| match program(place) {
                Some((_, path)) => hash_of(path),
                None => hash_of(&pack.root.join(place)),
            };
            pairing = Some(format!(
                "# {PAIRING} - written by the Vox Populi Launcher\nproxy {}\ncomposite {}\n",
                hash_in_place(PROXY)?,
                hash_in_place(COMPOSITOR)?
            ));
        }
    }
    Ok(Built {
        dll: dll.to_path_buf(),
        manifest,
        purity,
        programs,
        pairing,
        tag: changed.map(|changed| changed.tag.to_owned()),
    })
}

/// `text` with the one occurrence of `old` replaced; an error unless there is exactly one.
fn replace_once(text: &str, old: &str, new: &str, file: &str) -> Result<String, String> {
    match text.matches(old).count() {
        1 => Ok(text.replacen(old, new, 1)),
        count => Err(format!("{file} names {old} {count} times, not once")),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn pack_in(dir: &Path) -> Patch64Pack {
        let dll = b"the release's x64 DLL";
        let dll_hash = crate::sha256::sha256_hex(dll);
        let purity = format!("# vp64-purity 1\r\ndll_sha256\t{dll_hash}\r\nmethod\tX\r\n");
        let purity_hash = crate::sha256::sha256_hex(purity.as_bytes());
        let manifest = format!(
            "{{\"x64_dll\": {{\"file\": \"CvGameCore_Expansion2_x64.dll\", \"sha256\": \"{dll_hash}\"}},\n \
             \"purity\": {{\"file\": \"purity.tsv\", \"sha256\": \"{purity_hash}\"}}}}\n"
        );
        std::fs::create_dir_all(dir.join("VP64")).unwrap();
        std::fs::write(dir.join(X64_DLL), dll).unwrap();
        std::fs::write(dir.join(PURITY), purity).unwrap();
        std::fs::write(dir.join(MANIFEST), manifest).unwrap();
        Patch64Pack {
            forty_three_civs: false,
            root: dir.to_path_buf(),
            accepted_dlls: Vec::new(),
            files: Vec::new(),
            release_options: Vec::new(),
            fork_commit: None,
            tools_commit: None,
        }
    }

    #[test]
    fn the_three_hashes_name_the_built_dll_and_its_purity_table() {
        let dir = tempfile::tempdir().unwrap();
        let pack = pack_in(&dir.path().join("pack"));
        let dll = dir.path().join("built.dll");
        std::fs::write(&dll, b"a DLL compiled here").unwrap();
        let built = restamp(&pack, &dll, None).unwrap();

        let new_dll = crate::sha256::sha256_hex(b"a DLL compiled here");
        assert!(built.purity.contains(&format!("dll_sha256\t{new_dll}\r\n")));
        assert!(
            built.purity.ends_with("method\tX\r\n"),
            "the rest is kept byte for byte"
        );
        let new_purity = crate::sha256::sha256_hex(built.purity.as_bytes());
        assert!(
            built
                .manifest
                .contains(&format!("\"sha256\": \"{new_dll}\""))
        );
        assert!(
            built
                .manifest
                .contains(&format!("\"sha256\": \"{new_purity}\""))
        );
    }

    #[test]
    fn a_manifest_that_names_the_dll_twice_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let pack = pack_in(dir.path());
        let manifest = std::fs::read_to_string(dir.path().join(MANIFEST)).unwrap();
        let dll_hash = crate::sha256::sha256_hex(b"the release's x64 DLL");
        std::fs::write(
            dir.path().join(MANIFEST),
            format!("{manifest}{{\"again\": \"{dll_hash}\"}}"),
        )
        .unwrap();
        let error = restamp(&pack, &dir.path().join(X64_DLL), None).unwrap_err();
        assert!(error.contains("2 times"), "{error}");
    }

    #[test]
    fn a_purity_table_for_another_dll_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let pack = pack_in(dir.path());
        std::fs::write(dir.path().join(X64_DLL), b"some other DLL").unwrap();
        let error = restamp(&pack, &dir.path().join(X64_DLL), None).unwrap_err();
        assert!(error.contains("purity.tsv has no line"), "{error}");
    }
}
