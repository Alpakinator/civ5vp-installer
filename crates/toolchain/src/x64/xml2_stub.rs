//! A stand-in `libxml2.so.2` for the Linux linker of LLVM 19.1.7.
//!
//! llvm.org's Linux build of `lld` names `libxml2.so.2` among the libraries it cannot start
//! without. It uses it for one thing, merging manifest files given with `/manifestinput`,
//! which the DLL's link never does - and libxml2 2.14 renamed the library (`libxml2.so.16`),
//! so current Arch and Fedora have no `libxml2.so.2` at all (2026-11-30: the linker did not
//! start on the owner's machine). The compiler itself does not ask for it.
//!
//! So the bootstrap writes this file to `lib/` beside the tools, where the linker's own
//! search path (`$ORIGIN/../lib`) looks before the system's: a shared object that defines the
//! sixteen names `lld` takes from libxml2, under the two symbol versions it asks for, and
//! holds no code. The same file on every Linux, whatever libxml2 the system has. A link that
//! did merge a manifest would crash in it; none here does.
//!
//! Written byte by byte, since making it with a linker would need the linker it is for.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{ToolchainError, io_error};

/// The name the linker asks for.
pub(crate) const SONAME: &str = "libxml2.so.2";

/// The symbol versions `lld` 19.1.7 asks libxml2 for; version index 2 and 3 in the file.
const VERSIONS: [&str; 2] = ["LIBXML2_2.4.30", "LIBXML2_2.6.0"];

/// What `lld` 19.1.7 imports from libxml2 (`readelf --dyn-syms`): the name, which of
/// [`VERSIONS`] it is asked for under, and whether it is a variable rather than a function.
const SYMBOLS: [(&str, usize, bool); 16] = [
    ("xmlFreeDoc", 0, false),
    ("xmlSetGenericErrorFunc", 0, false),
    ("xmlReadMemory", 1, false),
    ("xmlDocGetRootElement", 0, false),
    ("xmlNewDoc", 0, false),
    ("xmlDocSetRootElement", 0, false),
    ("xmlDocDumpFormatMemoryEnc", 0, false),
    ("xmlUnlinkNode", 0, false),
    ("xmlFreeNode", 0, false),
    ("xmlAddChild", 0, false),
    ("xmlNewProp", 0, false),
    ("xmlNewNs", 0, false),
    ("xmlStrdup", 0, false),
    ("xmlCopyNamespace", 0, false),
    ("xmlFreeNs", 0, false),
    ("xmlFree", 0, true),
];

/// Where the stand-in goes under the unpacked compiler.
pub(crate) fn path(llvm_root: &Path) -> PathBuf {
    llvm_root.join("lib").join(SONAME)
}

/// Write the stand-in beside the tools in `llvm_root`.
pub(crate) fn write(llvm_root: &Path) -> Result<(), ToolchainError> {
    let path = path(llvm_root);
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)
            .map_err(|error| io_error("create the compiler's library folder", folder, &error))?;
    }
    fs::write(&path, image())
        .map_err(|error| io_error("write the linker's stand-in library", &path, &error))
}

/// The System V ABI's hash of a name: what a version definition is found by.
fn elf_hash(name: &str) -> u32 {
    let mut hash = 0_u32;
    for byte in name.bytes() {
        hash = (hash << 4).wrapping_add(u32::from(byte));
        let high = hash & 0xf000_0000;
        if high != 0 {
            hash ^= high >> 24;
        }
        hash &= !high;
    }
    hash
}

/// A little-endian ELF image under construction.
#[derive(Default)]
struct Image(Vec<u8>);

impl Image {
    fn u8(&mut self, value: u8) {
        self.0.push(value);
    }
    fn u16(&mut self, value: u16) {
        self.0.extend(value.to_le_bytes());
    }
    fn u32(&mut self, value: u32) {
        self.0.extend(value.to_le_bytes());
    }
    fn u64(&mut self, value: u64) {
        self.0.extend(value.to_le_bytes());
    }
    fn align(&mut self, to: usize) {
        while !self.0.len().is_multiple_of(to) {
            self.0.push(0);
        }
    }
    fn at(&self) -> u64 {
        self.0.len() as u64
    }
    fn set_u64(&mut self, at: usize, value: u64) {
        self.0[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }
}

/// The file: an x86-64 ELF shared object of one read-write segment, loaded at its file
/// offsets, with a symbol table, the classic hash table and version definitions - all a
/// dynamic loader reads - and no sections.
pub(crate) fn image() -> Vec<u8> {
    const PROGRAM_HEADERS: u16 = 3;
    const PT_LOAD: u32 = 1;
    const PT_DYNAMIC: u32 = 2;
    const PT_GNU_STACK: u32 = 0x6474_e551;
    const READ_WRITE: u32 = 6;

    // The names first: every table points into them.
    let mut names = vec![0_u8];
    let mut name = |text: &str| {
        let at = names.len() as u32;
        names.extend(text.as_bytes());
        names.push(0);
        at
    };
    let soname = name(SONAME);
    let versions = VERSIONS.map(&mut name);
    let symbols = SYMBOLS.map(|(symbol, _, _)| name(symbol));
    let count = SYMBOLS.len() as u32 + 1;

    let mut image = Image::default();
    // The ELF header.
    image.0.extend([0x7f, b'E', b'L', b'F', 2, 1, 1, 0]);
    image.0.extend([0_u8; 8]);
    image.u16(3); // a shared object
    image.u16(62); // x86-64
    image.u32(1);
    image.u64(0); // no entry point
    image.u64(64); // the program headers follow this header
    image.u64(0); // no sections
    image.u32(0);
    image.u16(64);
    image.u16(56);
    image.u16(PROGRAM_HEADERS);
    image.u16(64);
    image.u16(0);
    image.u16(0);

    // The program headers; the sizes and the dynamic table's place are filled in below.
    let program = |image: &mut Image, kind: u32, align: u64| {
        image.u32(kind);
        image.u32(READ_WRITE);
        for _ in 0..5 {
            image.u64(0); // offset, address, physical address, size in file, size in memory
        }
        image.u64(align);
    };
    let load = image.0.len();
    program(&mut image, PT_LOAD, 0x1000);
    let dynamic = image.0.len();
    program(&mut image, PT_DYNAMIC, 8);
    // Without this header a loader takes the library to need an executable stack.
    program(&mut image, PT_GNU_STACK, 16);

    // The one thing every symbol points at: eight zero bytes. `xmlFree` is a pointer, null
    // here; the functions are never called.
    let slot = image.at();
    image.u64(0);

    // The symbol table: the empty symbol, then the sixteen.
    let symbol_table = image.at();
    image.0.extend([0_u8; 24]);
    for (index, (_, _, variable)) in SYMBOLS.iter().enumerate() {
        image.u32(symbols[index]);
        image.u8(0x10 | if *variable { 1 } else { 2 }); // global; an object or a function
        image.u8(0);
        image.u16(1); // defined (any section index but 0; there are no sections)
        image.u64(slot);
        image.u64(8);
    }

    // Each symbol's version index: 0 for the empty symbol, 2 and 3 for the two versions.
    let version_indexes = image.at();
    image.u16(0);
    for (_, version, _) in SYMBOLS {
        image.u16(version as u16 + 2);
    }
    image.align(4);

    // The version definitions: the file itself (index 1, the base), then the two versions.
    let version_definitions = image.at();
    let definitions = [(soname, SONAME, 1_u16)]
        .into_iter()
        .chain((0..VERSIONS.len()).map(|index| (versions[index], VERSIONS[index], 0)))
        .collect::<Vec<_>>();
    for (index, (name_at, text, flags)) in definitions.iter().enumerate() {
        image.u16(1);
        image.u16(*flags);
        image.u16(index as u16 + 1);
        image.u16(1); // one name
        image.u32(elf_hash(text));
        image.u32(20); // the name record follows this one
        image.u32(if index + 1 < definitions.len() { 28 } else { 0 });
        image.u32(*name_at);
        image.u32(0);
    }

    // The hash table, with one bucket: a chain through every symbol, last to first.
    let hash_table = image.at();
    image.u32(1);
    image.u32(count);
    image.u32(count - 1);
    image.u32(0);
    for index in 1..count {
        image.u32(index - 1);
    }

    // The dynamic table.
    image.align(8);
    let dynamic_table = image.at();
    for (tag, value) in [
        (14_u64, u64::from(soname)),   // DT_SONAME
        (4, hash_table),               // DT_HASH
        (5, 0),                        // DT_STRTAB, set below
        (6, symbol_table),             // DT_SYMTAB
        (10, names.len() as u64),      // DT_STRSZ
        (11, 24),                      // DT_SYMENT
        (0x6fff_fff0, version_indexes), // DT_VERSYM
        (0x6fff_fffc, version_definitions), // DT_VERDEF
        (0x6fff_fffd, definitions.len() as u64), // DT_VERDEFNUM
        (0, 0),
    ] {
        image.u64(tag);
        image.u64(value);
    }
    let dynamic_size = image.at() - dynamic_table;

    let string_table = image.at();
    image.0.extend(&names);
    image.set_u64(dynamic_table as usize + 2 * 16 + 8, string_table);

    // A program header: type, flags, then offset, address, physical address and the two sizes.
    let size = image.at();
    for field in [32, 40] {
        image.set_u64(load + field, size);
    }
    for field in [8, 16, 24] {
        image.set_u64(dynamic + field, dynamic_table);
    }
    for field in [32, 40] {
        image.set_u64(dynamic + field, dynamic_size);
    }
    image.0
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// The hashes a loader compares before the names: `readelf -V` shows the same for the
    /// real library's definitions.
    #[test]
    fn the_version_hashes_are_the_abis() {
        assert_eq!(elf_hash(""), 0);
        assert_eq!(elf_hash("GLIBC_2.2.5"), 0x0969_1a75);
        assert_eq!(elf_hash("GLIBC_2.34"), 0x0696_91b4);
    }

    #[test]
    fn the_image_is_a_shared_object_naming_every_symbol_the_linker_asks_for() {
        let image = image();
        assert_eq!(&image[..4], b"\x7fELF");
        assert_eq!(u16::from_le_bytes([image[16], image[17]]), 3);
        assert!(image.len() < 4096, "{}", image.len());
        let has = |text: &str| {
            let mut wanted = vec![0_u8];
            wanted.extend(text.as_bytes());
            wanted.push(0);
            image.windows(wanted.len()).any(|window| window == wanted)
        };
        assert!(has(SONAME));
        for version in VERSIONS {
            assert!(has(version), "{version}");
        }
        for (symbol, _, _) in SYMBOLS {
            assert!(has(symbol), "{symbol}");
        }
    }

    /// The system's own loader takes it: preloaded into a program that does nothing, it
    /// draws no complaint (a file the loader refuses is reported on stderr and skipped). That
    /// the linker finds its sixteen symbols in it, under their versions, is the real build's
    /// to show (`tests/real_patch64_build.rs`).
    #[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
    #[test]
    #[allow(
        clippy::disallowed_methods,
        reason = "the test has the system's own dynamic loader read the file"
    )]
    fn the_dynamic_loader_takes_it() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path()).unwrap();
        let Ok(output) = std::process::Command::new("/bin/true")
            .env("LD_PRELOAD", path(dir.path()))
            .output()
        else {
            return;
        };
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stderr), "");
    }
}
