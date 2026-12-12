//! The maths functions LuaJIT calls come from musl, compiled into the engine.
//!
//! `math.sin`, `math.cos`, `math.exp`, `^` and the rest end in the functions of the C runtime,
//! and those answer differently from machine to machine in the last bit. Measured 2026-12-12
//! with one Lua probe, run by the original `lua51_Win32.dll` of the game and by this engine, on
//! Windows 11 and under Wine (system Wine 11.23 and Proton 11, which agree): of 963 arguments,
//! `sin` differed in 158, `cos` 160, `tan` 172, `sinh` 206, `cosh` 148, `tanh` 72, `acos` 72,
//! `asin` 49, `atan` 42, `exp` 4, `log10` 6, and `atan2` in 50 of 300 - for both engines alike,
//! since both take them from the C runtime. On Windows itself the Universal CRT picks its code
//! by the processor (with FMA or without). Arithmetic, `sqrt`, `floor`, `fmod`, `log` and `pow`
//! agreed everywhere in that probe, which is luck rather than a promise.
//!
//! In a multiplayer game, Lua that decides what happens runs on the machine of every player -
//! the `GameEvents` handlers of mods, and the map script if each machine generates the map from
//! the seed (Communitu and Continental Drift of Vox Populi call `math.sin` and `math.cos` while
//! they shape it) - so a last bit that differs can grow into a different result, and the game
//! into a desync. The functions of musl are portable C over doubles, compiled here with SSE2
//! and no FMA: the same bits on every machine and every processor. They are also, by and large,
//! the code the C runtime of Wine uses, so on Linux the answers do not change, and on Windows
//! they come to match.
//!
//! How every caller is reached, with no change to what LuaJIT does:
//!
//! - the C library sources include `lj_detmath.h` (from `lj_def.h`, [`DETMATH_INCLUDE`]), which
//!   names `sin` and the rest `lj_det_sin` and so on after `<math.h>` is in - the JIT's call
//!   table (`lj_ircall.h`), constant folding (`lj_vmmath.c`) and `math.log` with a base;
//! - the interpreter, which is assembly, calls them by name ([`DETMATH_VM_CALLS`],
//!   [`DETMATH_VM_POW`]);
//! - each musl source is compiled as a wrapper `lj_dm_<name>.c` beside the sources of LuaJIT,
//!   under the same names, so the source list of the build
//!   ([`crate::luajit::build::library_sources`]) takes it in.
//!
//! The musl files are musl 1.2.5's (`musl-1.2.5.tar.gz`, SHA-256
//! `a9a118bbe84d8764da0ea0d28b3ab3fae8477fc7e4085d90102b8596fc7c75e4`), unchanged, under musl's
//! MIT licence (`detmath/musl/COPYRIGHT`). `libm.h` is musl's internal header with the two
//! includes a Windows target lacks taken out; `features.h` holds the one thing its data headers
//! take from musl's; `c99.h` the C99 names the build's `<math.h>`, Visual C++ 2008's, lacks.
//! The engine cache names an engine by everything under `src/`, these files included, so a
//! change here builds a new engine.

use std::path::Path;

use crate::error::ToolchainError;

/// musl's sources, by the name of the file in musl's `src/math`.
const MUSL_SOURCES: [(&str, &str); 33] = [
    ("sin", include_str!("detmath/musl/sin.c")),
    ("cos", include_str!("detmath/musl/cos.c")),
    ("tan", include_str!("detmath/musl/tan.c")),
    ("__sin", include_str!("detmath/musl/__sin.c")),
    ("__cos", include_str!("detmath/musl/__cos.c")),
    ("__tan", include_str!("detmath/musl/__tan.c")),
    ("__rem_pio2", include_str!("detmath/musl/__rem_pio2.c")),
    ("__rem_pio2_large", include_str!("detmath/musl/__rem_pio2_large.c")),
    ("asin", include_str!("detmath/musl/asin.c")),
    ("acos", include_str!("detmath/musl/acos.c")),
    ("atan", include_str!("detmath/musl/atan.c")),
    ("atan2", include_str!("detmath/musl/atan2.c")),
    ("sinh", include_str!("detmath/musl/sinh.c")),
    ("cosh", include_str!("detmath/musl/cosh.c")),
    ("tanh", include_str!("detmath/musl/tanh.c")),
    ("expm1", include_str!("detmath/musl/expm1.c")),
    ("__expo2", include_str!("detmath/musl/__expo2.c")),
    ("exp", include_str!("detmath/musl/exp.c")),
    ("exp_data", include_str!("detmath/musl/exp_data.c")),
    ("log", include_str!("detmath/musl/log.c")),
    ("log_data", include_str!("detmath/musl/log_data.c")),
    ("log10", include_str!("detmath/musl/log10.c")),
    ("log2", include_str!("detmath/musl/log2.c")),
    ("log2_data", include_str!("detmath/musl/log2_data.c")),
    ("pow", include_str!("detmath/musl/pow.c")),
    ("pow_data", include_str!("detmath/musl/pow_data.c")),
    ("fmod", include_str!("detmath/musl/fmod.c")),
    ("scalbn", include_str!("detmath/musl/scalbn.c")),
    ("__math_oflow", include_str!("detmath/musl/__math_oflow.c")),
    ("__math_uflow", include_str!("detmath/musl/__math_uflow.c")),
    ("__math_xflow", include_str!("detmath/musl/__math_xflow.c")),
    ("__math_invalid", include_str!("detmath/musl/__math_invalid.c")),
    ("__math_divzero", include_str!("detmath/musl/__math_divzero.c")),
];

/// The headers, by their path under the checkout's `src/`.
const HEADERS: [(&str, &str); 8] = [
    ("lj_detmath.h", include_str!("detmath/lj_detmath.h")),
    ("detmath/c99.h", include_str!("detmath/c99.h")),
    ("detmath/libm.h", include_str!("detmath/libm.h")),
    ("detmath/features.h", include_str!("detmath/features.h")),
    ("detmath/exp_data.h", include_str!("detmath/musl/exp_data.h")),
    ("detmath/log_data.h", include_str!("detmath/musl/log_data.h")),
    ("detmath/log2_data.h", include_str!("detmath/musl/log2_data.h")),
    ("detmath/pow_data.h", include_str!("detmath/musl/pow_data.h")),
];

/// musl's licence, which goes with every copy of the engine beside LuaJIT's.
pub const MUSL_COPYRIGHT: &str = include_str!("detmath/musl/COPYRIGHT");

/// The folder the musl files go in, under the checkout's `src/`; the library compile names it
/// as an include folder, for the data headers' `<features.h>`.
pub const FOLDER: &str = "detmath";

/// Every file this puts into the checkout's `src/`, by its path there, with its contents.
pub fn files() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = HEADERS
        .iter()
        .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
        .collect();
    for (name, text) in MUSL_SOURCES {
        files.push((format!("{FOLDER}/{name}.c"), text.to_owned()));
        files.push((
            format!("lj_dm_{name}.c"),
            format!(
                "/* Civ 5 VP Installer: musl's {name}.c, under the names lj_detmath.h gives.\n\
                 ** See crates/toolchain/src/luajit/detmath.rs. */\n\
                 #include \"lj_detmath.h\"\n#include \"{FOLDER}/c99.h\"\n\
                 #include \"{FOLDER}/{name}.c\"\n"
            ),
        ));
    }
    files
}

/// Put the files into the checkout's `src/`. Idempotent: a file already as it should be is
/// left alone, so the checkout, fetched once and reused, keeps its times as well as its bytes.
pub fn write(src: &Path) -> Result<(), ToolchainError> {
    std::fs::create_dir_all(src.join(FOLDER))
        .map_err(|error| crate::error::io_error("add the maths sources", src, &error))?;
    for (path, text) in files() {
        let path = src.join(path);
        if std::fs::read(&path).is_ok_and(|there| there == text.as_bytes()) {
            continue;
        }
        std::fs::write(&path, text)
            .map_err(|error| crate::error::io_error("add the maths sources", &path, &error))?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn every_file_goes_in_and_a_second_run_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path()).unwrap();
        for (path, text) in files() {
            assert_eq!(std::fs::read_to_string(dir.path().join(&path)).unwrap(), text, "{path}");
        }
        let modified = |path: &str| {
            std::fs::metadata(dir.path().join(path)).unwrap().modified().unwrap()
        };
        let before = modified("lj_dm_sin.c");
        write(dir.path()).unwrap();
        assert_eq!(modified("lj_dm_sin.c"), before);
    }

    /// Each wrapper is a library source by the rule of the build, and names the file it wraps.
    #[test]
    fn the_wrappers_are_library_sources() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path()).unwrap();
        let sources = crate::luajit::build::library_sources(dir.path()).unwrap();
        assert_eq!(sources.len(), MUSL_SOURCES.len());
        assert!(sources.contains(&"lj_dm___rem_pio2_large.c".to_owned()));
        let wrapper = std::fs::read_to_string(dir.path().join("lj_dm_pow.c")).unwrap();
        assert!(wrapper.contains("#include \"detmath/pow.c\""));
    }

    /// Every public function musl defines here is renamed, so none is defined under the C
    /// runtime name - where the C runtime's `<math.h>` already declared it - and none
    /// is left calling the C runtime's.
    #[test]
    fn every_function_musl_defines_is_renamed() {
        let header = HEADERS[0].1;
        for name in [
            "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "sinh", "cosh", "tanh", "exp",
            "expm1", "log", "log10", "log2", "pow", "fmod", "scalbn",
        ] {
            assert!(
                header.contains(&format!("#define {name} lj_det_{name}\n")),
                "{name} is not renamed"
            );
            assert!(MUSL_SOURCES.iter().any(|(file, _)| *file == name), "{name} has no source");
        }
    }
}
