//! Reading 64-bit Windows DLLs: headers, sections, exports, imports.
//!
//! Two jobs. The import libraries for the three runtime DLLs the patch ships are made from
//! their export tables, which needs every export's name and whether it is code or data (data
//! exports are marked `DATA` in the `.def`, or the linker would make a call thunk for a
//! variable). And the built DLL is checked against the release's before it is used: the same
//! exports, and from `CvGameDatabase_x64.dll` no import the release does not have - the patch's
//! server refuses a DLL that fails either (ADR-0023).
//!
//! The patch's recipe reads these with `llvm-readobj`; the installer runs no tool it did not
//! bootstrap for compiling, and the format is a handful of fixed-layout tables, so they are
//! read here. Like `luajit/exports.rs`, a reader rather than a loader: bounds-checked, and an
//! input it cannot make sense of is an error, never a guess.

use std::collections::{BTreeMap, BTreeSet};

/// `IMAGE_FILE_MACHINE_AMD64`.
pub const MACHINE_AMD64: u16 = 0x8664;
/// `IMAGE_FILE_DLL`.
pub const CHARACTERISTIC_DLL: u16 = 0x2000;
/// The PE32+ optional-header magic.
pub const MAGIC_PE32_PLUS: u16 = 0x20b;
/// `IMAGE_SCN_MEM_EXECUTE`.
pub const SECTION_EXECUTE: u32 = 0x2000_0000;

const DIRECTORY_EXPORTS: usize = 0;
const DIRECTORY_IMPORTS: usize = 1;
const DIRECTORY_DELAY_IMPORTS: usize = 13;

/// One section-table entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub virtual_address: u32,
    pub virtual_size: u32,
    raw_size: u32,
    raw_offset: u32,
    pub characteristics: u32,
}

/// One export, in export-address-table order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Export {
    /// `None` for an export by ordinal only.
    pub name: Option<String>,
    pub ordinal: u32,
    pub rva: u32,
}

/// What the build needs to know about one image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub machine: u16,
    pub characteristics: u16,
    pub magic: u16,
    pub sections: Vec<Section>,
    pub exports: Vec<Export>,
    /// By lower-cased DLL name: the names imported from it (by-ordinal imports as `#<n>`),
    /// delay-loaded ones included.
    pub imports: BTreeMap<String, BTreeSet<String>>,
}

impl Image {
    pub fn is_amd64_dll(&self) -> bool {
        self.machine == MACHINE_AMD64
            && self.magic == MAGIC_PE32_PLUS
            && self.characteristics & CHARACTERISTIC_DLL != 0
    }

    /// The section an RVA falls in.
    pub fn section_of(&self, rva: u32) -> Option<&Section> {
        self.sections.iter().find(|section| {
            rva >= section.virtual_address
                && rva - section.virtual_address < section.virtual_size.max(1)
        })
    }

    /// Whether an export points at data rather than code: anything outside an executable
    /// section, as the patch's `build_implibs` decides it.
    pub fn is_data_export(&self, export: &Export) -> bool {
        self.section_of(export.rva)
            .is_some_and(|section| section.characteristics & SECTION_EXECUTE == 0)
    }

    pub fn export_names(&self) -> BTreeSet<String> {
        self.exports.iter().filter_map(|e| e.name.clone()).collect()
    }
}

/// Parse a PE image's headers, section table, export and import tables.
pub fn parse(bytes: &[u8]) -> Result<Image, String> {
    if bytes.get(..2) != Some(b"MZ".as_slice()) {
        return Err("no MZ header".into());
    }
    let pe = u32_at(bytes, 0x3c)? as usize;
    if bytes.get(pe..pe + 4) != Some(b"PE\0\0".as_slice()) {
        return Err("no PE signature".into());
    }
    let coff = pe + 4;
    let machine = u16_at(bytes, coff)?;
    let section_count = usize::from(u16_at(bytes, coff + 2)?);
    let optional_size = usize::from(u16_at(bytes, coff + 16)?);
    let characteristics = u16_at(bytes, coff + 18)?;
    let optional = coff + 20;
    let magic = u16_at(bytes, optional)?;
    let directories = match magic {
        MAGIC_PE32_PLUS => optional + 112,
        0x10b => optional + 96,
        other => return Err(format!("unknown optional-header magic {other:#x}")),
    };
    let directory_count = u32_at(bytes, directories - 4)? as usize;

    let table = optional + optional_size;
    let mut sections = Vec::with_capacity(section_count);
    for index in 0..section_count {
        let entry = table + index * 40;
        let raw_name = bytes.get(entry..entry + 8).ok_or("section table truncated")?;
        let end = raw_name.iter().position(|b| *b == 0).unwrap_or(8);
        sections.push(Section {
            name: String::from_utf8_lossy(&raw_name[..end]).into_owned(),
            virtual_size: u32_at(bytes, entry + 8)?,
            virtual_address: u32_at(bytes, entry + 12)?,
            raw_size: u32_at(bytes, entry + 16)?,
            raw_offset: u32_at(bytes, entry + 20)?,
            characteristics: u32_at(bytes, entry + 36)?,
        });
    }
    let reader = Reader {
        bytes,
        sections: &sections,
        wide_thunks: magic == MAGIC_PE32_PLUS,
    };
    let directory = |index: usize| -> Result<Option<(u32, u32)>, String> {
        if index >= directory_count {
            return Ok(None);
        }
        let at = directories + index * 8;
        let rva = u32_at(bytes, at)?;
        let size = u32_at(bytes, at + 4)?;
        Ok((rva != 0).then_some((rva, size)))
    };

    let exports = match directory(DIRECTORY_EXPORTS)? {
        Some((rva, _)) => reader.exports(rva)?,
        None => Vec::new(),
    };
    let mut imports = BTreeMap::new();
    if let Some((rva, _)) = directory(DIRECTORY_IMPORTS)? {
        reader.imports(rva, 20, 12, 0, 16, &mut imports)?;
    }
    if let Some((rva, _)) = directory(DIRECTORY_DELAY_IMPORTS)? {
        // ImgDelayDescr: attributes, name, module handle, IAT, INT, ... (32 bytes).
        reader.imports(rva, 32, 4, 16, 12, &mut imports)?;
    }
    Ok(Image {
        machine,
        characteristics,
        magic,
        sections,
        exports,
        imports,
    })
}

struct Reader<'a> {
    bytes: &'a [u8],
    sections: &'a [Section],
    wide_thunks: bool,
}

impl Reader<'_> {
    fn offset(&self, rva: u32) -> Result<usize, String> {
        self.sections
            .iter()
            .find_map(|section| {
                let within = rva.checked_sub(section.virtual_address)?;
                (within < section.virtual_size.max(section.raw_size))
                    .then(|| section.raw_offset as usize + within as usize)
            })
            .ok_or_else(|| format!("RVA {rva:#x} is in no section"))
    }

    fn u32_rva(&self, rva: u32) -> Result<u32, String> {
        u32_at(self.bytes, self.offset(rva)?)
    }

    fn string_rva(&self, rva: u32) -> Result<String, String> {
        let start = self.offset(rva)?;
        let rest = self.bytes.get(start..).ok_or("string past the end")?;
        let end = rest
            .iter()
            .position(|b| *b == 0)
            .ok_or("unterminated string")?;
        String::from_utf8(rest[..end].to_vec()).map_err(|_| format!("non-UTF-8 name at {rva:#x}"))
    }

    fn exports(&self, directory: u32) -> Result<Vec<Export>, String> {
        let base = self.u32_rva(directory + 16)?;
        let function_count = self.u32_rva(directory + 20)?;
        let name_count = self.u32_rva(directory + 24)?;
        let functions = self.u32_rva(directory + 28)?;
        let names = self.u32_rva(directory + 32)?;
        let ordinals = self.u32_rva(directory + 36)?;
        if function_count > 1 << 20 || name_count > 1 << 20 {
            return Err("an export table of implausible size".into());
        }
        let mut by_index: BTreeMap<u32, String> = BTreeMap::new();
        for index in 0..name_count {
            let name = self.string_rva(self.u32_rva(names + index * 4)?)?;
            let ordinal_at = self.offset(ordinals + index * 2)?;
            let function_index = u32::from(u16_at(self.bytes, ordinal_at)?);
            by_index.insert(function_index, name);
        }
        let mut exports = Vec::new();
        for index in 0..function_count {
            let rva = self.u32_rva(functions + index * 4)?;
            if rva == 0 {
                continue;
            }
            exports.push(Export {
                name: by_index.remove(&index),
                ordinal: base + index,
                rva,
            });
        }
        Ok(exports)
    }

    /// Walk a descriptor table of `size`-byte entries, each with its DLL name at `name_at` and
    /// its name table at `names_at` (falling back to the address table at `addresses_at`).
    fn imports(
        &self,
        table: u32,
        size: u32,
        name_at: u32,
        names_at: u32,
        addresses_at: u32,
        into: &mut BTreeMap<String, BTreeSet<String>>,
    ) -> Result<(), String> {
        for index in 0..4096u32 {
            let entry = table + index * size;
            let dll_name = self.u32_rva(entry + name_at)?;
            if dll_name == 0 {
                return Ok(());
            }
            let dll = self.string_rva(dll_name)?.to_ascii_lowercase();
            let mut thunks = self.u32_rva(entry + names_at)?;
            if thunks == 0 {
                thunks = self.u32_rva(entry + addresses_at)?;
            }
            let names = into.entry(dll).or_default();
            let step = if self.wide_thunks { 8 } else { 4 };
            for slot in 0..65536u32 {
                let at = self.offset(thunks + slot * step)?;
                let (thunk, by_ordinal) = if self.wide_thunks {
                    let value = u64_at(self.bytes, at)?;
                    (value, value & (1 << 63) != 0)
                } else {
                    let value = u64::from(u32_at(self.bytes, at)?);
                    (value, value & (1 << 31) != 0)
                };
                if thunk == 0 {
                    break;
                }
                if by_ordinal {
                    names.insert(format!("#{}", thunk & 0xFFFF));
                } else {
                    let hint_name = u32::try_from(thunk & 0x7FFF_FFFF).map_err(|_| "thunk")?;
                    names.insert(self.string_rva(hint_name + 2)?);
                }
            }
        }
        Err("an import table with no end".into())
    }
}

/// The `.def` the import library is made from: every export by name, data ones marked `DATA`.
/// An export by ordinal only cannot be named in a `.def` and is refused, as the patch refuses it.
pub fn import_def(dll_name: &str, image: &Image) -> Result<(String, usize), String> {
    let mut lines = vec![format!("LIBRARY {dll_name}"), "EXPORTS".to_owned()];
    let mut data = 0;
    for export in &image.exports {
        let Some(name) = &export.name else {
            return Err(format!(
                "{dll_name}: export {} has no name",
                export.ordinal
            ));
        };
        if image.is_data_export(export) {
            data += 1;
            lines.push(format!("    {name} DATA"));
        } else {
            lines.push(format!("    {name}"));
        }
    }
    lines.push(String::new());
    Ok((lines.join("\n"), data))
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, String> {
    bytes
        .get(at..at + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| format!("truncated at {at:#x}"))
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, String> {
    bytes
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| format!("truncated at {at:#x}"))
}

fn u64_at(bytes: &[u8], at: usize) -> Result<u64, String> {
    bytes
        .get(at..at + 8)
        .and_then(|b| b.try_into().ok())
        .map(u64::from_le_bytes)
        .ok_or_else(|| format!("truncated at {at:#x}"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
pub(crate) mod tests {
    use super::*;

    /// A small PE32+ DLL built byte by byte: a `.text` section (code) and a `.rdata` section
    /// (data) holding an export table and an import table.
    pub(crate) struct Fixture {
        /// `(name, in .text?)`; `None` for an export by ordinal only.
        pub exports: Vec<(Option<&'static str>, bool)>,
        /// `(dll, names)`.
        pub imports: Vec<(&'static str, Vec<&'static str>)>,
        pub machine: u16,
        pub dll: bool,
    }

    impl Fixture {
        pub(crate) fn dll(exports: &[&'static str], imports: &[(&'static str, &[&'static str])]) -> Self {
            Self {
                exports: exports.iter().map(|name| (Some(*name), true)).collect(),
                imports: imports
                    .iter()
                    .map(|(dll, names)| (*dll, names.to_vec()))
                    .collect(),
                machine: MACHINE_AMD64,
                dll: true,
            }
        }

        pub(crate) fn build(&self) -> Vec<u8> {
            const TEXT_RVA: u32 = 0x1000;
            const DATA_RVA: u32 = 0x2000;
            const TEXT_RAW: u32 = 0x200;
            const DATA_RAW: u32 = 0x400;
            // .rdata contents, addressed from DATA_RVA.
            let mut data: Vec<u8> = Vec::new();
            let here = |data: &Vec<u8>| DATA_RVA + data.len() as u32;
            let put_u16 = |data: &mut Vec<u8>, v: u16| data.extend_from_slice(&v.to_le_bytes());
            let put_u32 = |data: &mut Vec<u8>, v: u32| data.extend_from_slice(&v.to_le_bytes());
            let put_str = |data: &mut Vec<u8>, s: &str| {
                data.extend_from_slice(s.as_bytes());
                data.push(0);
            };

            // A data export points into .rdata itself, at offset 0.
            let data_target = DATA_RVA;
            put_u32(&mut data, 0xDEAD_BEEF);

            // Export directory.
            let export_dir = here(&data);
            data.resize(data.len() + 40, 0);
            let functions = here(&data);
            for (index, (_, code)) in self.exports.iter().enumerate() {
                put_u32(&mut data, if *code { TEXT_RVA + index as u32 * 16 } else { data_target });
            }
            // Names sorted, as a linker writes them.
            let mut named: Vec<(usize, &str)> = self
                .exports
                .iter()
                .enumerate()
                .filter_map(|(i, (name, _))| name.map(|n| (i, n)))
                .collect();
            named.sort_by_key(|(_, name)| *name);
            let mut name_rvas = Vec::new();
            for (_, name) in &named {
                name_rvas.push(here(&data));
                put_str(&mut data, name);
            }
            let names = here(&data);
            for rva in &name_rvas {
                put_u32(&mut data, *rva);
            }
            let ordinals = here(&data);
            for (index, _) in &named {
                put_u16(&mut data, *index as u16);
            }
            let dll_name = here(&data);
            put_str(&mut data, "fixture.dll");
            let at = (export_dir - DATA_RVA) as usize;
            let fields = [
                0,
                0,
                0,
                dll_name,
                1,
                self.exports.len() as u32,
                named.len() as u32,
                functions,
                names,
                ordinals,
            ];
            for (i, value) in fields.iter().enumerate() {
                data[at + i * 4..at + i * 4 + 4].copy_from_slice(&value.to_le_bytes());
            }

            // Import descriptors, then per DLL its name and an 8-byte thunk array.
            while !data.len().is_multiple_of(8) {
                data.push(0);
            }
            let import_dir = here(&data);
            data.resize(data.len() + 20 * (self.imports.len() + 1), 0);
            for (index, (dll, imported)) in self.imports.iter().enumerate() {
                let name_rva = here(&data);
                put_str(&mut data, dll);
                let mut hint_names = Vec::new();
                for name in imported {
                    while !data.len().is_multiple_of(2) {
                        data.push(0);
                    }
                    hint_names.push(here(&data));
                    put_u16(&mut data, 0);
                    put_str(&mut data, name);
                }
                while !data.len().is_multiple_of(8) {
                    data.push(0);
                }
                let thunks = here(&data);
                for rva in hint_names {
                    data.extend_from_slice(&u64::from(rva).to_le_bytes());
                }
                data.extend_from_slice(&0u64.to_le_bytes());
                let entry = (import_dir - DATA_RVA) as usize + index * 20;
                data[entry..entry + 4].copy_from_slice(&thunks.to_le_bytes());
                data[entry + 12..entry + 16].copy_from_slice(&name_rva.to_le_bytes());
                data[entry + 16..entry + 20].copy_from_slice(&thunks.to_le_bytes());
            }

            let mut image = vec![0u8; DATA_RAW as usize];
            image[0..2].copy_from_slice(b"MZ");
            let pe = 0x80usize;
            image[0x3c..0x40].copy_from_slice(&(pe as u32).to_le_bytes());
            image[pe..pe + 4].copy_from_slice(b"PE\0\0");
            let coff = pe + 4;
            image[coff..coff + 2].copy_from_slice(&self.machine.to_le_bytes());
            image[coff + 2..coff + 4].copy_from_slice(&2u16.to_le_bytes());
            let optional_size: u16 = 112 + 16 * 8;
            image[coff + 16..coff + 18].copy_from_slice(&optional_size.to_le_bytes());
            let characteristics: u16 = if self.dll { 0x2022 } else { 0x0022 };
            image[coff + 18..coff + 20].copy_from_slice(&characteristics.to_le_bytes());
            let optional = coff + 20;
            image[optional..optional + 2].copy_from_slice(&MAGIC_PE32_PLUS.to_le_bytes());
            image[optional + 108..optional + 112].copy_from_slice(&16u32.to_le_bytes());
            let dirs = optional + 112;
            image[dirs..dirs + 4].copy_from_slice(&export_dir.to_le_bytes());
            image[dirs + 4..dirs + 8].copy_from_slice(&40u32.to_le_bytes());
            image[dirs + 8..dirs + 12].copy_from_slice(&import_dir.to_le_bytes());
            image[dirs + 12..dirs + 16].copy_from_slice(&20u32.to_le_bytes());
            let table = optional + optional_size as usize;
            let data_size = data.len() as u32;
            for (index, (name, rva, size, raw, flags)) in [
                (b".text\0\0\0", TEXT_RVA, 0x100u32, TEXT_RAW, 0x6000_0020u32),
                (b".rdata\0\0", DATA_RVA, data_size, DATA_RAW, 0x4000_0040u32),
            ]
            .into_iter()
            .enumerate()
            {
                let entry = table + index * 40;
                image[entry..entry + 8].copy_from_slice(name);
                image[entry + 8..entry + 12].copy_from_slice(&size.to_le_bytes());
                image[entry + 12..entry + 16].copy_from_slice(&rva.to_le_bytes());
                image[entry + 16..entry + 20].copy_from_slice(&size.to_le_bytes());
                image[entry + 20..entry + 24].copy_from_slice(&raw.to_le_bytes());
                image[entry + 36..entry + 40].copy_from_slice(&flags.to_le_bytes());
            }
            image.extend_from_slice(&data);
            image
        }
    }

    #[test]
    fn headers_exports_and_imports_are_read() {
        let mut fixture = Fixture::dll(
            &["DllGetGameContext", "DllGetOutOfProcessInterfaceVersion"],
            &[
                ("CvGameDatabase_x64.dll", &["?Execute@Connection@Database@@QEAA_NXZ"]),
                ("KERNEL32.dll", &["GetTickCount", "Sleep"]),
            ],
        );
        fixture.exports.push((Some("g_data"), false));
        let image = parse(&fixture.build()).unwrap();

        assert!(image.is_amd64_dll());
        assert_eq!(image.sections.len(), 2);
        assert_eq!(
            image.export_names(),
            ["DllGetGameContext", "DllGetOutOfProcessInterfaceVersion", "g_data"]
                .into_iter()
                .map(String::from)
                .collect()
        );
        assert_eq!(image.exports[0].ordinal, 1);
        assert!(!image.is_data_export(&image.exports[0]));
        assert!(image.is_data_export(&image.exports[2]));
        assert_eq!(
            image.imports["cvgamedatabase_x64.dll"],
            ["?Execute@Connection@Database@@QEAA_NXZ".to_owned()].into()
        );
        assert_eq!(image.imports["kernel32.dll"].len(), 2);
    }

    #[test]
    fn the_def_names_every_export_and_marks_data() {
        let mut fixture = Fixture::dll(&["lua_call", "lua_pushnil"], &[]);
        fixture.exports.push((Some("luaO_nilobject_"), false));
        let image = parse(&fixture.build()).unwrap();

        let (def, data) = import_def("lua51_x64.dll", &image).unwrap();

        assert_eq!(
            def,
            "LIBRARY lua51_x64.dll\nEXPORTS\n    lua_call\n    lua_pushnil\n    luaO_nilobject_ DATA\n"
        );
        assert_eq!(data, 1);
    }

    #[test]
    fn an_export_by_ordinal_only_is_refused_for_a_def() {
        let mut fixture = Fixture::dll(&["named"], &[]);
        fixture.exports.push((None, true));
        let image = parse(&fixture.build()).unwrap();
        assert!(import_def("x.dll", &image).unwrap_err().contains("no name"));
    }

    #[test]
    fn not_a_dll_and_not_amd64_are_told_apart() {
        let mut fixture = Fixture::dll(&["a"], &[]);
        fixture.dll = false;
        assert!(!parse(&fixture.build()).unwrap().is_amd64_dll());
        let mut fixture = Fixture::dll(&["a"], &[]);
        fixture.machine = 0x014c;
        assert!(!parse(&fixture.build()).unwrap().is_amd64_dll());
        assert!(parse(b"not a pe").is_err());
        assert!(parse(b"MZ").is_err());
    }
}
